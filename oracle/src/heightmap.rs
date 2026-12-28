//! The stock model (docs/oracle.md §2 step 3): the `StockModel` trait and v1's `Heightmap`, a
//! regular XY grid with one `f32` top-of-material per cell, sampled at the cell centre.
//!
//! Source: the sweep is the exact per-cell minimum of oracle.md §2 step 3 ("exact at cell
//! centres"): for a flat cutter of radius R moving from `a` to `b`, the cell centre `q` is under
//! the cutter for the `t` where `|q − xy(t)| ≤ R`, a quadratic inequality in `t` (one interval);
//! `z(t)` is linear, so the lowest tip height over that interval is at one of its ends. The
//! heightmap ("z-buffer") stock model is R. B. Jerard, R. L. Drysdale et al., "Methods for
//! detecting errors in numerically controlled machining of sculptured surfaces", IEEE CG&A 9(1),
//! 1989 (the "lawn mower" model); here it is sampled at cell centres without stamping. A necked
//! cutter (#41) lowers a column only where its flutes reach the column's top or its shank passes
//! over it ([`neck`]); the hollow its flutes cut under stock is not recorded.

use crate::fk::PoseSegment;
use crate::input::Resolution;
use crate::input::StockShape;
use crate::profile::CutterShape;
use pathcraft_geom::UnitVec3;
use pathcraft_geom::Vec3;
use pathcraft_mesh::Mesh;

/// Motion or stock the model cannot represent.
#[derive(Debug, Clone, PartialEq)]
pub struct Unsupported {
    /// `unsupported_axis_mode` or `unsupported` (report codes).
    pub code: &'static str,
    pub message: String,
}

/// What one sweep removed.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Contact {
    pub removed_volume: f64,
    /// Largest lowering of a cell with material (mm).
    pub max_depth: f64,
    /// Cells with material that were lowered.
    pub cells: u64,
}

/// A stock model the simulator can sweep tools through.
pub trait StockModel: Sized {
    /// A model of `shape` at resolution `res`, with `margin` (the largest tool radius) around it.
    fn from_stock(
        shape: &StockShape,
        res: &Resolution,
        margin: f64,
        cap: u64,
        coarser: &[f64],
    ) -> Result<Self, Unsupported>;
    /// Remove the volume swept by `cutter` moving along `seg` (tip and tool axis in the
    /// workpiece frame); report contact. Motion the model cannot represent is an error.
    fn sweep(&mut self, cutter: &CutterShape, seg: &PoseSegment) -> Result<Contact, Unsupported>;
}

/// Extra queries for models with one height per XY column (3-axis only).
pub trait HeightField: StockModel {
    fn height_at(&self, x: f64, y: f64) -> Option<f64>;
}

/// The cell lattice: cell `(i, j)` has its centre at `((i0 + i + ½)·cell, (j0 + j + ½)·cell)`,
/// so grids of different stocks share one global lattice (translations by whole cells and
/// quarter turns about the origin map cells onto cells).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Grid {
    pub cell: f64,
    pub i0: i64,
    pub j0: i64,
    pub nx: usize,
    pub ny: usize,
}

impl Grid {
    pub fn cx(&self, i: usize) -> f64 {
        ((self.i0 + i as i64) as f64 + 0.5) * self.cell
    }

    pub fn cy(&self, j: usize) -> f64 {
        ((self.j0 + j as i64) as f64 + 0.5) * self.cell
    }

    pub fn cells(&self) -> usize {
        self.nx * self.ny
    }

    /// Column range whose centres may lie in `[lo, hi]` (one extra cell each side; callers test
    /// each centre exactly).
    pub fn i_range(&self, lo: f64, hi: f64) -> (usize, usize) {
        range(lo, hi, self.cell, self.i0, self.nx)
    }

    pub fn j_range(&self, lo: f64, hi: f64) -> (usize, usize) {
        range(lo, hi, self.cell, self.j0, self.ny)
    }

    /// The cell whose centre is nearest to `(x, y)`, if inside the grid.
    pub fn cell_of(&self, x: f64, y: f64) -> Option<(usize, usize)> {
        let i = (x / self.cell - 0.5).round() as i64 - self.i0;
        let j = (y / self.cell - 0.5).round() as i64 - self.j0;
        let i = usize::try_from(i).ok().filter(|&i| i < self.nx)?;
        let j = usize::try_from(j).ok().filter(|&j| j < self.ny)?;
        Some((i, j))
    }
}

/// Half-open index range `[a, b)` clamped to `[0, n)`.
fn range(lo: f64, hi: f64, cell: f64, k0: i64, n: usize) -> (usize, usize) {
    if !(lo.is_finite() && hi.is_finite()) || lo > hi {
        return (0, 0);
    }
    let a = ((lo / cell - 0.5).ceil() as i64)
        .saturating_sub(k0 + 1)
        .max(0);
    let b = ((hi / cell - 0.5).floor() as i64)
        .saturating_sub(k0 - 2)
        .max(0);
    let n = n as i64;
    (a.min(n) as usize, b.min(n) as usize)
}

/// The lowest tip height of a flat cutter of radius `r` moving from `a` to `b` while the cell
/// centre `(qx, qy)` is under it, or `None` if it never is. Exact up to rounding: the clipped
/// parameter interval comes from a quadratic, and `z` is linear in it.
pub fn flat_min_z(qx: f64, qy: f64, a: Vec3, b: Vec3, r: f64) -> Option<f64> {
    let (dx, dy) = (a.x - qx, a.y - qy);
    let (ex, ey) = (b.x - a.x, b.y - a.y);
    let aa = ex * ex + ey * ey;
    let c = dx * dx + dy * dy - r * r;
    let z = |t: f64| a.z + t * (b.z - a.z);
    if aa == 0.0 {
        return (c <= 0.0).then(|| a.z.min(b.z));
    }
    let bb = dx * ex + dy * ey;
    let disc = bb * bb - aa * c;
    if disc < 0.0 || !disc.is_finite() {
        return None;
    }
    let s = disc.sqrt();
    let lo = ((-bb - s) / aa).max(0.0);
    let hi = ((-bb + s) / aa).min(1.0);
    if lo > hi {
        return None;
    }
    Some(z(lo).min(z(hi)))
}

/// Golden-section steps: far more than the 1e-7 mm of tip travel needs on any move the grid
/// holds (0.618^120 · 10⁶ mm < 1e-18 mm).
const GOLDEN_STEPS: usize = 120;
/// Stop once the bracket is this short along the move (mm), oracle.md §3 "Sweep accuracy".
const T_ACCURACY_MM: f64 = 1e-7;

/// The lowest height the cutter's lower envelope reaches over the cell centre `(qx, qy)` while
/// its tip moves from `a` to `b`, or `None` if the centre is never under it: `min_t z(t) +
/// profile(ρ(t))` over the stretch where `ρ(t) = |q − xy(t)| ≤ R` (oracle.md §2 step 3). Flat
/// cutters take the closed form of [`flat_min_z`]. For the others the function is convex in `t`
/// (a convex nondecreasing profile of the convex `ρ`, plus the linear `z`), so a golden-section
/// search on the clipped stretch finds its single minimum, to 1e-7 mm of tip travel; the ends
/// of the stretch are candidates too.
pub fn cutter_min_z(shape: &CutterShape, qx: f64, qy: f64, a: Vec3, b: Vec3) -> Option<f64> {
    cutter_min_z_within(shape, qx, qy, a, b, shape.radius())
}

/// The radius within which a necked cutter's flutes reach (#41): its section at the flutes'
/// top, at most its radius. Beyond it the profile stands higher than the flutes, which do not
/// reach that far. `None` for a cutter whose shank is at least as wide as itself.
pub fn necked_radius(shape: &CutterShape) -> Option<f64> {
    let (r, rs) = (shape.radius(), shape.shank_radius());
    // Only a shank narrower than the cutter is a neck (both are finite, from `from_tool`).
    if rs.partial_cmp(&r) != Some(std::cmp::Ordering::Less) {
        return None;
    }
    let top = crate::tridexel::section_radius(shape, shape.flute_length()).unwrap_or(0.0);
    Some(r.min(top).max(rs))
}

/// The lowest height the tool's swept cutter reaches over `(qx, qy)`: [`cutter_min_z`], for a
/// necked cutter within [`necked_radius`].
pub fn sweep_min_z(shape: &CutterShape, qx: f64, qy: f64, a: Vec3, b: Vec3) -> Option<f64> {
    match necked_radius(shape) {
        Some(r) => cutter_min_z_within(shape, qx, qy, a, b, r),
        None => cutter_min_z(shape, qx, qy, a, b),
    }
}

/// [`cutter_min_z`] over the stretch of the move within `r` (at most the cutter's radius) of the
/// cell centre.
fn cutter_min_z_within(
    shape: &CutterShape,
    qx: f64,
    qy: f64,
    a: Vec3,
    b: Vec3,
    r: f64,
) -> Option<f64> {
    if let CutterShape::Flat { .. } = shape {
        return flat_min_z(qx, qy, a, b, r);
    }
    let (lo, hi) = disc_stretch(qx, qy, a, b, r)?;
    let f = |t: f64| {
        let (x, y) = (a.x + t * (b.x - a.x), a.y + t * (b.y - a.y));
        let rho = ((x - qx) * (x - qx) + (y - qy) * (y - qy)).sqrt().min(r);
        let h = crate::profile::height(shape, rho).unwrap_or(0.0);
        a.z + t * (b.z - a.z) + h
    };
    let mut best = f(lo).min(f(hi));
    let len = (b - a).length();
    if !(hi > lo && len > 0.0 && len.is_finite()) {
        return Some(best);
    }
    let phi = (5.0f64.sqrt() - 1.0) / 2.0;
    let (mut l, mut h) = (lo, hi);
    let mut x1 = h - phi * (h - l);
    let mut x2 = l + phi * (h - l);
    let (mut f1, mut f2) = (f(x1), f(x2));
    for _ in 0..GOLDEN_STEPS {
        if (h - l) * len < T_ACCURACY_MM {
            break;
        }
        if f1 <= f2 {
            h = x2;
            x2 = x1;
            f2 = f1;
            x1 = h - phi * (h - l);
            f1 = f(x1);
        } else {
            l = x1;
            x1 = x2;
            f1 = f2;
            x2 = l + phi * (h - l);
            f2 = f(x2);
        }
    }
    best = best.min(f1).min(f2).min(f(0.5 * (l + h)));
    Some(best)
}

/// How a necked cutter's sweep meets the column over the cell centre `(qx, qy)` with its top at
/// `old` (#41, oracle.md §2 step 3, "A necked cutter"). The tool is its cutter, the profile up
/// to `flute_length` above the tip, and above it the shank of `shank_radius`; a straight move
/// sweeps each of the two convex pieces into a convex solid. The cutter's meets the column in
/// one interval, from the lowest envelope height ([`sweep_min_z`]) up to the highest flute top
/// over the stretch whose flutes are over the cell (within [`necked_radius`]), `top`. When the
/// shank also passes over the cell, or the flutes reach the column's top, the column is lowered
/// as for any cutter. Else the
/// flutes cut under stock they do not reach the top of: the stock above `top` stays, and a
/// height per cell cannot hold the hollow below it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Neck {
    /// The column is lowered to the cutter's envelope, as for a cutter without a neck.
    Lowers,
    /// The flutes pass under the column's top, up to `top`: it keeps its height.
    Undercuts { top: f64 },
}

/// [`Neck`] for `shape` over `(qx, qy)` while the tip moves from `a` to `b`. A cutter whose shank
/// is at least as wide as itself always [`Neck::Lowers`].
pub fn neck(shape: &CutterShape, qx: f64, qy: f64, a: Vec3, b: Vec3, old: f64) -> Neck {
    let Some(r) = necked_radius(shape) else {
        return Neck::Lowers;
    };
    if flat_min_z(qx, qy, a, b, shape.shank_radius()).is_some() {
        return Neck::Lowers;
    }
    let Some((lo, hi)) = disc_stretch(qx, qy, a, b, r) else {
        return Neck::Lowers;
    };
    let z = |t: f64| a.z + t * (b.z - a.z);
    let top = z(lo).max(z(hi)) + shape.flute_length();
    if old <= top {
        Neck::Lowers
    } else {
        Neck::Undercuts { top }
    }
}

/// The parameter stretch `[lo, hi] ⊆ [0, 1]` of the move `a → b` whose XY lies within `r` of
/// `(qx, qy)`, if any.
fn disc_stretch(qx: f64, qy: f64, a: Vec3, b: Vec3, r: f64) -> Option<(f64, f64)> {
    let (dx, dy) = (a.x - qx, a.y - qy);
    let (ex, ey) = (b.x - a.x, b.y - a.y);
    let aa = ex * ex + ey * ey;
    let c = dx * dx + dy * dy - r * r;
    if aa == 0.0 {
        return (c <= 0.0).then_some((0.0, 1.0));
    }
    let bb = dx * ex + dy * ey;
    let disc = bb * bb - aa * c;
    if disc < 0.0 || !disc.is_finite() {
        return None;
    }
    let s = disc.sqrt();
    let lo = ((-bb - s) / aa).max(0.0);
    let hi = ((-bb + s) / aa).min(1.0);
    (lo <= hi).then_some((lo, hi))
}

/// Distance in XY from `(x, y)` to the segment `a b`.
fn xy_distance(x: f64, y: f64, a: Vec3, b: Vec3) -> f64 {
    let (ex, ey) = (b.x - a.x, b.y - a.y);
    let ee = ex * ex + ey * ey;
    let t = if ee > 0.0 {
        (((x - a.x) * ex + (y - a.y) * ey) / ee).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let (dx, dy) = (a.x + t * ex - x, a.y + t * ey - y);
    (dx * dx + dy * dy).sqrt()
}

/// Distance in XY from `(x, y)` to the box `[x0, x1] × [y0, y1]`.
pub(crate) fn box_dist(x: f64, y: f64, x0: f64, x1: f64, y0: f64, y1: f64) -> f64 {
    let dx = (x0 - x).max(x - x1).max(0.0);
    let dy = (y0 - y).max(y - y1).max(0.0);
    (dx * dx + dy * dy).sqrt()
}

/// The strip of points within `reach` of the line through a move, as a column range per row:
/// a superset of the cells the tool can be over, so restricting a sweep to it skips only cells
/// the sweep would have passed over without effect.
struct Strip {
    /// `x = x0 + (y − y0)·slope ± half` bounds the strip in a row; `None` for a move along X
    /// or without XY travel (the move's box is the strip then).
    line: Option<(f64, f64, f64, f64)>,
}

impl Strip {
    fn new(a: Vec3, b: Vec3, reach: f64, cell: f64) -> Strip {
        let (ex, ey) = (b.x - a.x, b.y - a.y);
        let len = (ex * ex + ey * ey).sqrt();
        if ey == 0.0 || !len.is_finite() {
            return Strip { line: None };
        }
        let slope = ex / ey;
        // Half the strip's width along X, with two cells of slack for rounding.
        let half = reach * len / ey.abs() + 2.0 * cell;
        if !(slope.is_finite() && half.is_finite()) {
            return Strip { line: None };
        }
        Strip {
            line: Some((a.x, a.y, slope, half)),
        }
    }

    /// The columns of `i_lo..i_hi` whose centres in the row at `y` may lie in the strip.
    fn columns(&self, g: &Grid, y: f64, i_lo: usize, i_hi: usize) -> (usize, usize) {
        let Some((x0, y0, slope, half)) = self.line else {
            return (i_lo, i_hi);
        };
        let x = x0 + (y - y0) * slope;
        if !x.is_finite() {
            return (i_lo, i_hi);
        }
        let (lo, hi) = g.i_range(x - half, x + half);
        (lo.max(i_lo), hi.min(i_hi).max(lo.max(i_lo)))
    }
}

/// The work [`Heightmap::cut`] skips on one feed move because its result is known beforehand
/// (its docs), shared with the tri-dexel stock's Z rays, which carry the same heights.
pub(crate) struct Skips {
    a: Vec3,
    b: Vec3,
    shank_low: f64,
    tip_low: f64,
    tip_low32: f32,
    rounded: bool,
    strip: Strip,
}

/// A guard below a height `z`: far more than the rounding of a height interpolated along a move.
fn guard(z: f64) -> f64 {
    1e-9 * (1.0 + z.abs())
}

impl Skips {
    /// The skips of a move of `cutter` along `seg` (+Z tool axis), its shank checked `grow`
    /// wider and lower, whose cutter or shank reaches `reach` across the move on a grid of
    /// `cell`.
    pub(crate) fn new(
        cutter: &CutterShape,
        seg: &PoseSegment,
        grow: f64,
        reach: f64,
        cell: f64,
    ) -> Skips {
        let (a, b) = (seg.from.p, seg.to.p);
        let fl = cutter.flute_length();
        // No point of the shank is below `shank_low`, and no point of the cutter below
        // `tip_low32`. Each stands a guard below the lowest end of the move, so a skipped test
        // could not have fired.
        let shank_tip = a.z.min(b.z) - grow;
        let shank_low = shank_tip + fl - guard(shank_tip + fl);
        let tip_low = a.z.min(b.z);
        Skips {
            a,
            b,
            shank_low,
            tip_low,
            tip_low32: (tip_low - guard(tip_low)) as f32,
            rounded: !matches!(cutter, CutterShape::Flat { .. }),
            strip: Strip::new(a, b, reach, cell),
        }
    }

    /// The columns of `i_lo..i_hi` in the row at `y` that the cutter or the shank may be over.
    pub(crate) fn columns(&self, g: &Grid, y: f64, i_lo: usize, i_hi: usize) -> (usize, usize) {
        self.strip.columns(g, y, i_lo, i_hi)
    }

    /// Whether the shank test can fire over stock of height `old`.
    pub(crate) fn shank_may(&self, old: f64) -> bool {
        old > self.shank_low
    }

    /// Whether the cutter can lower stock of height `old32` at `(x, y)`.
    pub(crate) fn cutter_may(&self, cutter: &CutterShape, x: f64, y: f64, old32: f32) -> bool {
        // The cutter's lowest point is at or above the tip's, and rounding to f32 keeps the
        // order: stock at or below it cannot be lowered.
        if old32 <= self.tip_low32 {
            return false;
        }
        // A rounded cutter is higher away from its axis: over this cell it never comes lower
        // than the lowest tip plus its profile at the cell's distance from the move (the
        // profile does not decrease with the distance; the distance is taken a little short,
        // so rounding cannot overstate the height).
        if self.rounded {
            let d = (xy_distance(x, y, self.a, self.b) - 1e-9).max(0.0);
            if let Some(up) = crate::profile::height(cutter, d)
                && old32 <= (self.tip_low + up - guard(self.tip_low + up)) as f32
            {
                return false;
            }
        }
        true
    }
}

/// A rectangle of grid cells: columns `i0..i1` and rows `j0..j1` (ends excluded).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CellRect {
    pub i0: usize,
    pub j0: usize,
    pub i1: usize,
    pub j1: usize,
}

impl CellRect {
    /// The single cell `(i, j)`.
    pub fn cell(i: usize, j: usize) -> CellRect {
        CellRect {
            i0: i,
            j0: j,
            i1: i.saturating_add(1),
            j1: j.saturating_add(1),
        }
    }

    /// The smallest rectangle holding both.
    pub fn union(self, o: CellRect) -> CellRect {
        CellRect {
            i0: self.i0.min(o.i0),
            j0: self.j0.min(o.j0),
            i1: self.i1.max(o.i1),
            j1: self.j1.max(o.j1),
        }
    }

    /// Whether cell `(i, j)` is in it.
    pub fn contains(&self, i: usize, j: usize) -> bool {
        (self.i0..self.i1).contains(&i) && (self.j0..self.j1).contains(&j)
    }
}

/// The union of two optional rectangles.
pub fn union_rect(a: Option<CellRect>, b: Option<CellRect>) -> Option<CellRect> {
    match (a, b) {
        (Some(a), Some(b)) => Some(a.union(b)),
        (a, None) => a,
        (None, b) => b,
    }
}

/// What a feed move did, with the order-dependent observations of oracle.md §2 step 3.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct FeedContact {
    pub contact: Contact,
    /// The removing cell with the largest lowering: `(x, y, new height)`.
    pub deepest: Option<[f64; 3]>,
    /// A cell lowered below the tip height at the move's start: `(x, y, new height)`.
    pub below_start: Option<[f64; 3]>,
    /// Shank contact: largest height of stock above `tip + flute_length` under the shank,
    /// `(x, y, excess)`.
    pub shank: Option<[f64; 3]>,
    /// The smallest rectangle holding every cell the move lowered (`None`: it lowered none).
    pub changed: Option<CellRect>,
    /// The first cell where a necked cutter's flutes cut under stock they do not reach the top
    /// of (#41): `(x, y, lowest height)`.
    pub undercut: Option<[f64; 3]>,
}

/// How a rapid sweeps the cutter (oracle.md §2 step 3, "Rapids").
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RapidSweep {
    /// The cylinder of the cutter's radius from its tip, whatever the move.
    Cylinder,
    /// The cutter's own profile (flat, ball, bull-nose, cone) for a rapid along the tool axis
    /// (start and end at the same XY), the cylinder for every other rapid (owner decision,
    /// issue #13): a move along the axis sweeps exactly the profile at its lower end and the
    /// cylinder above it, so the profile loses nothing there; a move across the axis keeps the
    /// conservative dog-leg box.
    ProfileAlongAxis,
}

impl RapidSweep {
    /// The height above the rapid's lower tip of the cutter's bottom at the distance `d`
    /// (`0 ≤ d ≤ radius`) from the rapid's XY box: the profile's lower envelope for a rapid
    /// along the axis under [`RapidSweep::ProfileAlongAxis`], capped at the flute length (above
    /// it the shank is judged on its own), else 0 (the cylinder).
    pub fn floor(self, cutter: &CutterShape, a: Vec3, b: Vec3, d: f64) -> f64 {
        let along = a.x == b.x && a.y == b.y;
        match self {
            RapidSweep::ProfileAlongAxis if along => crate::profile::height(cutter, d)
                .unwrap_or(0.0)
                .min(cutter.flute_length())
                .max(0.0),
            _ => 0.0,
        }
    }
}

/// Rapid contact over the conservative dog-leg box (oracle.md §2 step 3, "Rapids").
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct RapidContact {
    pub cells: u64,
    /// The worst cell: `(x, y, stock height above the tool's bottom)`.
    pub worst: Option<[f64; 3]>,
}

/// The v1 stock model: one top-of-material height per cell centre.
#[derive(Debug, Clone)]
pub struct Heightmap {
    pub grid: Grid,
    /// Top of material per cell, row-major (`j * nx + i`); `-∞` where there never was stock.
    h: Vec<f32>,
    /// Per cell: the tag of the move that produced its height (0: never cut). The earliest move
    /// wins ties because later equal heights do not replace it.
    blame: Vec<u32>,
    /// Bottom of the stock (material exists in a cell while its height is above it).
    bottom: f64,
    pub coarsened: bool,
    /// Per cell, once a necked cutter's flutes have cut under a column's top (#41): the lowest
    /// height they reached there and the tag of the move, `(+∞, 0)` where none did. Empty until
    /// the first such cut. The gouge checks read it, as the column's height cannot show it.
    hollow: Vec<(f32, u32)>,
}

pub(crate) fn rows(shape: &StockShape) -> Result<(Vec3, Vec3), Unsupported> {
    match *shape {
        StockShape::Box { min, max } => {
            if !(min.is_finite() && max.is_finite())
                || min.x >= max.x
                || min.y >= max.y
                || min.z >= max.z
            {
                return Err(Unsupported {
                    code: crate::code::INVALID_INPUT,
                    message: format!("stock box {min} to {max} is empty or not finite"),
                });
            }
            Ok((min, max))
        }
        StockShape::Cylinder { .. } => Err(Unsupported {
            code: crate::code::UNSUPPORTED_AXIS_MODE,
            message: "cylindrical stock needs the tri-dexel model (roadmap M6)".to_owned(),
        }),
    }
}

impl StockModel for Heightmap {
    fn from_stock(
        shape: &StockShape,
        res: &Resolution,
        margin: f64,
        cap: u64,
        coarser: &[f64],
    ) -> Result<Self, Unsupported> {
        let (min, max) = rows(shape)?;
        let bad = |m: String| Unsupported {
            code: crate::code::INVALID_INPUT,
            message: m,
        };
        if !(res.cell.is_finite() && res.cell > 0.0) {
            return Err(bad(format!(
                "cell size {} must be finite and above 0",
                res.cell
            )));
        }
        if !(margin.is_finite() && margin >= 0.0) {
            return Err(bad(format!("tool radius margin {margin} is not finite")));
        }
        let mut coarsened = false;
        for &cell in std::iter::once(&res.cell).chain(coarser.iter().filter(|&&c| c > res.cell)) {
            let i0 = ((min.x - margin) / cell).floor();
            let i1 = ((max.x + margin) / cell).ceil();
            let j0 = ((min.y - margin) / cell).floor();
            let j1 = ((max.y + margin) / cell).ceil();
            let nx = i1 - i0;
            let ny = j1 - j0;
            if !(nx.is_finite() && ny.is_finite()) || i0.abs() > 1e15 || j0.abs() > 1e15 {
                return Err(bad(
                    "stock coordinates are too large for the grid".to_owned()
                ));
            }
            if nx * ny > cap as f64 {
                coarsened = true;
                continue;
            }
            let grid = Grid {
                cell,
                i0: i0 as i64,
                j0: j0 as i64,
                nx: nx as usize,
                ny: ny as usize,
            };
            let mut h = vec![f32::NEG_INFINITY; grid.cells()];
            for j in 0..grid.ny {
                let y = grid.cy(j);
                if !(min.y..=max.y).contains(&y) {
                    continue;
                }
                for i in 0..grid.nx {
                    let x = grid.cx(i);
                    if (min.x..=max.x).contains(&x)
                        && let Some(c) = h.get_mut(j * grid.nx + i)
                    {
                        *c = max.z as f32;
                    }
                }
            }
            return Ok(Heightmap {
                grid,
                blame: vec![0; grid.cells()],
                h,
                bottom: min.z,
                coarsened,
                hollow: Vec::new(),
            });
        }
        Err(Unsupported {
            code: crate::code::UNSUPPORTED,
            message: format!(
                "the stock needs more than {cap} heightmap cells even at the coarsest cell size"
            ),
        })
    }

    fn sweep(&mut self, cutter: &CutterShape, seg: &PoseSegment) -> Result<Contact, Unsupported> {
        self.cut(cutter, seg, 0, 0.0).map(|c| c.contact)
    }
}

impl HeightField for Heightmap {
    fn height_at(&self, x: f64, y: f64) -> Option<f64> {
        let (i, j) = self.grid.cell_of(x, y)?;
        let h = *self.h.get(j * self.grid.nx + i)?;
        h.is_finite().then_some(h as f64)
    }
}

/// The heightmap supports tool axis +Z only.
pub fn require_z(seg: &PoseSegment) -> Result<(), Unsupported> {
    let ok = |a: UnitVec3| a.get() == UnitVec3::Z.get();
    if ok(seg.from.axis) && ok(seg.to.axis) {
        Ok(())
    } else {
        Err(Unsupported {
            code: crate::code::UNSUPPORTED_AXIS_MODE,
            message: format!(
                "tool axis {} is not +Z; the heightmap is 3-axis only (tri-dexel: roadmap M6)",
                if ok(seg.from.axis) {
                    seg.to.axis.get()
                } else {
                    seg.from.axis.get()
                }
            ),
        })
    }
}

impl Heightmap {
    /// The bytes its cells hold: a height (`f32`) and a blame tag (`u32`) per cell, 8 in all,
    /// as [`crate::MAX_SNAPSHOT_CELLS`] counts a snapshot's cells.
    pub fn memory_bytes(&self) -> usize {
        self.h
            .len()
            .saturating_mul(std::mem::size_of::<f32>())
            .saturating_add(self.blame.len().saturating_mul(std::mem::size_of::<u32>()))
    }

    /// The stock on the cells of `grid` alone: a tile of a finer lattice (the 0.01 mm tiles
    /// over an engraving region, oracle.md §3). Cells whose centre lies in the stock box start
    /// at its top, the others hold no stock.
    pub fn tile(shape: &StockShape, grid: Grid) -> Result<Heightmap, Unsupported> {
        let (min, max) = rows(shape)?;
        let mut h = vec![f32::NEG_INFINITY; grid.cells()];
        for j in 0..grid.ny {
            let y = grid.cy(j);
            if !(min.y..=max.y).contains(&y) {
                continue;
            }
            for i in 0..grid.nx {
                if (min.x..=max.x).contains(&grid.cx(i))
                    && let Some(c) = h.get_mut(j * grid.nx + i)
                {
                    *c = max.z as f32;
                }
            }
        }
        Ok(Heightmap {
            grid,
            blame: vec![0; grid.cells()],
            h,
            bottom: min.z,
            coarsened: false,
            hollow: Vec::new(),
        })
    }

    pub fn bottom(&self) -> f64 {
        self.bottom
    }

    /// The lowest height a necked cutter's flutes cut to under cell `(i, j)`'s kept top, and the
    /// tag of that move (#41); `None` where they cut under none.
    pub fn hollow(&self, i: usize, j: usize) -> Option<(f32, u32)> {
        if i >= self.grid.nx {
            return None;
        }
        let &(z, tag) = self
            .hollow
            .get(j.checked_mul(self.grid.nx)?.checked_add(i)?)?;
        z.is_finite().then_some((z, tag))
    }

    /// Records a necked cutter's cut under cell `k`'s kept top down to `z` by move `tag`.
    fn record_hollow(&mut self, k: usize, z: f32, tag: u32) {
        if self.hollow.is_empty() {
            self.hollow = vec![(f32::INFINITY, 0); self.h.len()];
        }
        if let Some(c) = self.hollow.get_mut(k)
            && z < c.0
        {
            *c = (z, tag);
        }
    }

    /// Height and blame tag of cell `(i, j)`.
    pub fn cell(&self, i: usize, j: usize) -> Option<(f32, u32)> {
        let k = j.checked_mul(self.grid.nx)?.checked_add(i)?;
        Some((*self.h.get(k)?, *self.blame.get(k)?))
    }

    /// Heights in row-major order.
    pub fn heights(&self) -> &[f32] {
        &self.h
    }

    /// Initial height of the stock at the centre of cell `(i, j)` (`-∞` outside it).
    pub fn initial(&self, shape: &StockShape, i: usize, j: usize) -> f64 {
        match *shape {
            StockShape::Box { min, max } => {
                let (x, y) = (self.grid.cx(i), self.grid.cy(j));
                if (min.x..=max.x).contains(&x) && (min.y..=max.y).contains(&y) {
                    max.z as f32 as f64
                } else {
                    f64::NEG_INFINITY
                }
            }
            StockShape::Cylinder { .. } => f64::NEG_INFINITY,
        }
    }

    /// Sweeps the cutter along a feed move and records what it removed; `tag` blames the
    /// cells it lowers. Checks of the shank and of the start height see the stock before the
    /// move (oracle.md §2 step 3, "Order"). `grow` (mm) widens and lowers the shank for its
    /// check, so that a chord stands for every point of its arc within that distance.
    ///
    /// It gives exactly what [`Heightmap::cut_reference`] gives and skips only work whose
    /// result is known beforehand: cells farther from the move's line than the tool reaches
    /// (neither cutter nor shank is over them), the shank test where the stock stands no higher
    /// than the shank's lowest point, and the cutter where the stock already stands no higher
    /// than the tip's lowest point, or, for a ball or bull-nose cutter, than that point plus the
    /// cutter's profile at the cell's distance from the move (the sweep could not lower it).
    pub fn cut(
        &mut self,
        cutter: &CutterShape,
        seg: &PoseSegment,
        tag: u32,
        grow: f64,
    ) -> Result<FeedContact, Unsupported> {
        require_z(seg)?;
        let (a, b) = (seg.from.p, seg.to.p);
        let (r, fl, rs) = (
            cutter.radius(),
            cutter.flute_length(),
            cutter.shank_radius(),
        );
        let grow = if grow.is_finite() { grow.max(0.0) } else { 0.0 };
        let rs_check = rs + grow;
        let down = Vec3::new(0.0, 0.0, grow);
        let (sa, sb) = (a - down, b - down);
        let reach = r.max(rs_check);
        let g = self.grid;
        let (i_lo, i_hi) = g.i_range(a.x.min(b.x) - reach, a.x.max(b.x) + reach);
        let (j_lo, j_hi) = g.j_range(a.y.min(b.y) - reach, a.y.max(b.y) + reach);
        let area = g.cell * g.cell;
        let mut out = FeedContact::default();
        let mut deepest = 0.0f64;
        let mut shank_excess = 0.0f64;
        let skips = Skips::new(cutter, seg, grow, reach, g.cell);
        for j in j_lo..j_hi {
            let y = g.cy(j);
            let (i_lo, i_hi) = skips.columns(&g, y, i_lo, i_hi);
            for i in i_lo..i_hi {
                let x = g.cx(i);
                let k = j * g.nx + i;
                let Some(&old32) = self.h.get(k) else {
                    continue;
                };
                let old = old32 as f64;
                if old <= self.bottom {
                    continue; // no material in this column
                }
                // Shank: a flat cutter of the shank radius at tip + flute length.
                if skips.shank_may(old)
                    && let Some(zs) = flat_min_z(x, y, sa, sb, rs_check)
                    && old > zs + fl
                    && old - (zs + fl) > shank_excess
                {
                    shank_excess = old - (zs + fl);
                    out.shank = Some([x, y, shank_excess]);
                }
                if !skips.cutter_may(cutter, x, y, old32) {
                    continue;
                }
                let Some(z) = sweep_min_z(cutter, x, y, a, b) else {
                    continue;
                };
                let new32 = z as f32;
                if new32 >= old32 {
                    continue;
                }
                let new = new32 as f64;
                // A necked cutter's flutes under stock they do not reach the top of (#41): the
                // column keeps its height, and the hollow's floor is kept for the gouge checks.
                // The contact counts as if the hollow they cut were still stock.
                let undercut = match neck(cutter, x, y, a, b, old) {
                    Neck::Lowers => None,
                    Neck::Undercuts { top } => Some(top),
                };
                let removed = match undercut {
                    None => old - new.max(self.bottom),
                    Some(top) => (top - new.max(self.bottom)).max(0.0),
                };
                out.contact.cells += 1;
                out.contact.removed_volume += removed * area;
                if removed > deepest {
                    deepest = removed;
                    out.deepest = Some([x, y, new]);
                }
                if new32 < a.z as f32 && out.below_start.is_none() {
                    out.below_start = Some([x, y, new]);
                }
                if undercut.is_some() {
                    if out.undercut.is_none() {
                        out.undercut = Some([x, y, new]);
                    }
                    self.record_hollow(k, new32, tag);
                    continue;
                }
                if let Some(c) = self.h.get_mut(k) {
                    *c = new32;
                }
                if let Some(c) = self.blame.get_mut(k) {
                    *c = tag;
                }
                out.changed = union_rect(out.changed, Some(CellRect::cell(i, j)));
            }
        }
        out.contact.max_depth = deepest;
        Ok(out)
    }

    /// [`Heightmap::cut`] as the plain loop over every cell of the move's box (oracle.md §3,
    /// "slow and simple"): the reference the tests hold `cut` to, bit for bit.
    ///
    /// Sweeps the cutter along a feed move and records what it removed; `tag` blames the
    /// cells it lowers. Checks of the shank and of the start height see the stock before the
    /// move (oracle.md §2 step 3, "Order"). `grow` (mm) widens and lowers the shank for its
    /// check, so that a chord stands for every point of its arc within that distance.
    pub fn cut_reference(
        &mut self,
        cutter: &CutterShape,
        seg: &PoseSegment,
        tag: u32,
        grow: f64,
    ) -> Result<FeedContact, Unsupported> {
        require_z(seg)?;
        let (a, b) = (seg.from.p, seg.to.p);
        let (r, fl, rs) = (
            cutter.radius(),
            cutter.flute_length(),
            cutter.shank_radius(),
        );
        let grow = if grow.is_finite() { grow.max(0.0) } else { 0.0 };
        let rs_check = rs + grow;
        let down = Vec3::new(0.0, 0.0, grow);
        let (sa, sb) = (a - down, b - down);
        let reach = r.max(rs_check);
        let g = self.grid;
        let (i_lo, i_hi) = g.i_range(a.x.min(b.x) - reach, a.x.max(b.x) + reach);
        let (j_lo, j_hi) = g.j_range(a.y.min(b.y) - reach, a.y.max(b.y) + reach);
        let area = g.cell * g.cell;
        let mut out = FeedContact::default();
        let mut deepest = 0.0f64;
        let mut shank_excess = 0.0f64;
        for j in j_lo..j_hi {
            let y = g.cy(j);
            for i in i_lo..i_hi {
                let x = g.cx(i);
                let k = j * g.nx + i;
                let Some(&old32) = self.h.get(k) else {
                    continue;
                };
                let old = old32 as f64;
                if old <= self.bottom {
                    continue; // no material in this column
                }
                // Shank: a flat cutter of the shank radius at tip + flute length.
                if let Some(zs) = flat_min_z(x, y, sa, sb, rs_check)
                    && old > zs + fl
                    && old - (zs + fl) > shank_excess
                {
                    shank_excess = old - (zs + fl);
                    out.shank = Some([x, y, shank_excess]);
                }
                let Some(z) = sweep_min_z(cutter, x, y, a, b) else {
                    continue;
                };
                let new32 = z as f32;
                if new32 >= old32 {
                    continue;
                }
                let new = new32 as f64;
                // A necked cutter's flutes under stock they do not reach the top of (#41): the
                // column keeps its height, and the hollow's floor is kept for the gouge checks.
                // The contact counts as if the hollow they cut were still stock.
                let undercut = match neck(cutter, x, y, a, b, old) {
                    Neck::Lowers => None,
                    Neck::Undercuts { top } => Some(top),
                };
                let removed = match undercut {
                    None => old - new.max(self.bottom),
                    Some(top) => (top - new.max(self.bottom)).max(0.0),
                };
                out.contact.cells += 1;
                out.contact.removed_volume += removed * area;
                if removed > deepest {
                    deepest = removed;
                    out.deepest = Some([x, y, new]);
                }
                if new32 < a.z as f32 && out.below_start.is_none() {
                    out.below_start = Some([x, y, new]);
                }
                if undercut.is_some() {
                    if out.undercut.is_none() {
                        out.undercut = Some([x, y, new]);
                    }
                    self.record_hollow(k, new32, tag);
                    continue;
                }
                if let Some(c) = self.h.get_mut(k) {
                    *c = new32;
                }
                if let Some(c) = self.blame.get_mut(k) {
                    *c = tag;
                }
                out.changed = union_rect(out.changed, Some(CellRect::cell(i, j)));
            }
        }
        out.contact.max_depth = deepest;
        Ok(out)
    }

    /// Rapid contact: the tool (cutter and shank) swept over the XY box spanned by start and end
    /// at the lower of the two tip heights, the cutter's bottom as `sweep` sets it. Stock
    /// reaching at most `noise` into the tool is not contact (f32 heights and post rounding).
    /// Does not change the stock.
    pub fn rapid_contact(
        &self,
        cutter: &CutterShape,
        seg: &PoseSegment,
        sweep: RapidSweep,
        noise: f64,
    ) -> Result<RapidContact, Unsupported> {
        require_z(seg)?;
        let (a, b) = (seg.from.p, seg.to.p);
        let (x0, x1, y0, y1) = (a.x.min(b.x), a.x.max(b.x), a.y.min(b.y), a.y.max(b.y));
        let zl = a.z.min(b.z);
        let (r, fl, rs) = (
            cutter.radius(),
            cutter.flute_length(),
            cutter.shank_radius(),
        );
        let reach = r.max(rs);
        let g = self.grid;
        let (i_lo, i_hi) = g.i_range(x0 - reach, x1 + reach);
        let (j_lo, j_hi) = g.j_range(y0 - reach, y1 + reach);
        let mut out = RapidContact::default();
        let mut worst = 0.0f64;
        for j in j_lo..j_hi {
            let y = g.cy(j);
            for i in i_lo..i_hi {
                let x = g.cx(i);
                let Some(&h32) = self.h.get(j * g.nx + i) else {
                    continue;
                };
                let h = h32 as f64;
                if h <= self.bottom {
                    continue;
                }
                let d = box_dist(x, y, x0, x1, y0, y1);
                let floor = if d <= r {
                    zl + sweep.floor(cutter, a, b, d)
                } else {
                    zl
                };
                let pen = if d <= r && h > floor + noise {
                    h - floor
                } else if d <= rs && h > zl + fl + noise {
                    h - zl - fl
                } else {
                    continue;
                };
                out.cells += 1;
                if pen > worst {
                    worst = pen;
                    out.worst = Some([x, y, pen]);
                }
            }
        }
        Ok(out)
    }

    /// The deepest stock point inside one of `pieces` (M6.21, [`crate::holder`]: the holder
    /// stack of a +Z tool) swept while the tip moves from `a` to `b`, more than `noise` deep:
    /// `(depth, point, piece index)`. Each column within a piece's reach is the vertical segment
    /// of its material, from the stock's bottom (or the piece's lowest reach) to its height,
    /// judged with [`crate::holder::Frustum::column_depth`]: the search along the move of
    /// [`crate::holder::Frustum::segment_depth`], the code the tri-dexel and the exact check use,
    /// with the column's deepest point at each tip place in closed form. A column whose bound
    /// ([`crate::holder::Frustum::column_bound`]) is within `noise` or no deeper than the deepest
    /// found so far is skipped without a search: it cannot replace that one (#276).
    pub(crate) fn probe_pieces(
        &self,
        pieces: &[crate::holder::Frustum],
        a: Vec3,
        b: Vec3,
        noise: f64,
    ) -> Option<(f64, Vec3, usize)> {
        let g = self.grid;
        let tmin = a.z.min(b.z);
        let flat = |p: Vec3| Vec3::new(p.x, p.y, 0.0);
        let mut best: Option<(f64, Vec3, usize)> = None;
        for (k, f) in pieces.iter().enumerate() {
            let r = f.rmax();
            let low = tmin + f.z0;
            let (i_lo, i_hi) = g.i_range(a.x.min(b.x) - r, a.x.max(b.x) + r);
            let (j_lo, j_hi) = g.j_range(a.y.min(b.y) - r, a.y.max(b.y) + r);
            for j in j_lo..j_hi {
                for i in i_lo..i_hi {
                    let Some(&h32) = self.h.get(j * g.nx + i) else {
                        continue;
                    };
                    let h = f64::from(h32);
                    if h <= self.bottom || h - low <= noise {
                        continue;
                    }
                    let c = Vec3::new(g.cx(i), g.cy(j), 0.0);
                    let dist = crate::tilted::segment_distance(flat(a), flat(b), c, c);
                    if dist > r {
                        continue;
                    }
                    // No point of the column can be deeper than this: a column that cannot
                    // beat the noise or the deepest found so far is not searched (#276).
                    let bound = f.column_bound(dist, h - tmin);
                    if bound <= noise || best.is_some_and(|w| bound <= w.0) {
                        continue;
                    }
                    let (d, at) = f.column_depth(a, b, c, self.bottom.max(low), h);
                    if d > noise && best.is_none_or(|w| d > w.0) {
                        best = Some((d, at, k));
                    }
                }
            }
        }
        best
    }

    /// [`Heightmap::probe_pieces`] for a rapid whose tip may be anywhere in the axis-aligned box
    /// from `lo` to `hi` (the dog-leg box): each piece taken as the cylinder of its larger
    /// radius from its bottom over the box's lowest point to its top over the highest, around
    /// the box's rectangle. That holds the piece at every tip in the box, so it can only
    /// over-report, by at most the piece's taper. The depth of a column point is its distance
    /// to the nearest face of that solid, largest at the column's top or the solid's middle.
    pub(crate) fn probe_pieces_box(
        &self,
        pieces: &[crate::holder::Frustum],
        lo: Vec3,
        hi: Vec3,
        noise: f64,
    ) -> Option<(f64, Vec3, usize)> {
        let g = self.grid;
        let mut best: Option<(f64, Vec3, usize)> = None;
        for (k, f) in pieces.iter().enumerate() {
            let r = f.rmax();
            let (z0, z1) = (lo.z + f.z0, hi.z + f.z1);
            let mid = 0.5 * (z0 + z1);
            let (i_lo, i_hi) = g.i_range(lo.x - r, hi.x + r);
            let (j_lo, j_hi) = g.j_range(lo.y - r, hi.y + r);
            for j in j_lo..j_hi {
                for i in i_lo..i_hi {
                    let Some(&h32) = self.h.get(j * g.nx + i) else {
                        continue;
                    };
                    let h = f64::from(h32);
                    if h <= self.bottom || h - z0 <= noise {
                        continue;
                    }
                    let (x, y) = (g.cx(i), g.cy(j));
                    let dx = (lo.x - x).max(x - hi.x).max(0.0);
                    let dy = (lo.y - y).max(y - hi.y).max(0.0);
                    let across = r - (dx * dx + dy * dy).sqrt();
                    let z = h.min(mid);
                    let d = (z - z0).min(z1 - z).min(across);
                    if d > noise && best.is_none_or(|w| d > w.0) {
                        best = Some((d, Vec3::new(x, y, z), k));
                    }
                }
            }
        }
        best
    }

    /// Highest stock under a disc of radius `r` around `(x, y)`, if any stock is there.
    pub fn max_under(&self, x: f64, y: f64, r: f64) -> Option<f64> {
        let g = self.grid;
        let (i_lo, i_hi) = g.i_range(x - r, x + r);
        let (j_lo, j_hi) = g.j_range(y - r, y + r);
        let mut best: Option<f64> = None;
        for j in j_lo..j_hi {
            let dy = g.cy(j) - y;
            for i in i_lo..i_hi {
                let dx = g.cx(i) - x;
                if dx * dx + dy * dy > r * r {
                    continue;
                }
                let Some(&h32) = self.h.get(j * g.nx + i) else {
                    continue;
                };
                let h = h32 as f64;
                if h > self.bottom {
                    best = Some(best.map_or(h, |b| b.max(h)));
                }
            }
        }
        best
    }
}

const EDGE_EPS: f64 = 1e-9;

/// The part's upper envelope at every cell centre (oracle.md §2 step 4): the highest triangle
/// covering the centre, `-∞` where none does. Vertical triangles cover no centre on their own;
/// their neighbours' shared edges do (edges count as covered).
pub fn part_heights(mesh: &Mesh, g: &Grid) -> Vec<f32> {
    part_surface(mesh, g).0
}

/// [`part_heights`] and, per cell, `cos θ` of the facet that gives the height (`|n_z|` of its
/// unit normal; 1 where no triangle covers the centre): the slope the normal leftover measure
/// divides out (oracle.md §2 step 4, D54). On a tie (a centre on a shared edge, both facets at
/// the same height) the larger `cos θ` is kept, the measure closer to the axial one.
pub fn part_surface(mesh: &Mesh, g: &Grid) -> (Vec<f32>, Vec<f32>) {
    part_surface_of(mesh.iter_triangles(), g)
}

/// [`part_surface`] of the given triangles (for a tile: those whose box meets it).
pub fn part_surface_of(
    triangles: impl IntoIterator<Item = [Vec3; 3]>,
    g: &Grid,
) -> (Vec<f32>, Vec<f32>) {
    let mut out = vec![f32::NEG_INFINITY; g.cells()];
    let mut cos = vec![1.0f32; g.cells()];
    for [p, q, r] in triangles {
        let det = (q.x - p.x) * (r.y - p.y) - (r.x - p.x) * (q.y - p.y);
        if det == 0.0 || !det.is_finite() {
            continue;
        }
        let n = (q - p).cross(r - p);
        let len = n.length();
        let c = if len > 0.0 && len.is_finite() {
            (n.z.abs() / len) as f32
        } else {
            1.0
        };
        let (i_lo, i_hi) = g.i_range(p.x.min(q.x).min(r.x), p.x.max(q.x).max(r.x));
        let (j_lo, j_hi) = g.j_range(p.y.min(q.y).min(r.y), p.y.max(q.y).max(r.y));
        for j in j_lo..j_hi {
            let y = g.cy(j);
            for i in i_lo..i_hi {
                let x = g.cx(i);
                // Barycentric coordinates of the centre; inside (edges included) when all ≥ 0.
                let u = ((q.x - x) * (r.y - y) - (r.x - x) * (q.y - y)) / det;
                let v = ((r.x - x) * (p.y - y) - (p.x - x) * (r.y - y)) / det;
                let w = 1.0 - u - v;
                // A small negative margin keeps centres on a shared edge from falling between
                // both triangles by rounding.
                if u < -EDGE_EPS || v < -EDGE_EPS || w < -EDGE_EPS {
                    continue;
                }
                let z = (u * p.z + v * q.z + w * r.z) as f32;
                let k = j * g.nx + i;
                if let (Some(h), Some(cc)) = (out.get_mut(k), cos.get_mut(k)) {
                    if z > *h {
                        *h = z;
                        *cc = c;
                    } else if z == *h {
                        *cc = cc.max(c);
                    }
                }
            }
        }
    }
    (out, cos)
}
