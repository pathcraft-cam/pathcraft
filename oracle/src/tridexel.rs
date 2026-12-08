//! The tri-dexel stock model (docs/oracle.md §2 step 3): material as sorted intervals along
//! rays in three directions, for box stock and the +Z tool axis (M5.47, D90).
//!
//! Source: M. O. Benouamer and D. Michelucci, "Bridging the gap between CSG and Brep via a
//! triple ray representation", Proc. 4th ACM Symposium on Solid Modeling and Applications,
//! 1997, pp. 68–79 (the authors' copy, read in full): §3.1 the ray representation as a matrix
//! of dexel lists sorted by depth, each dexel an entering and an exiting hit; §2.2 three
//! orthogonal ray representations sample a surface that one direction misses (their Figure 1);
//! §3.3 Remark 1, NC milling as the stock's triple ray representation minus each tool move's;
//! §5.2 the three directions can disagree near a boundary. T. Van Hook, "Real-time shaded NC
//! milling display", SIGGRAPH 1986, introduced the dexel; its full text was not available, and
//! nothing here relies on it beyond what Benouamer and Michelucci report of it.
//!
//! What is ours, not the paper's: the sweep is exact per ray instead of the paper's discrete
//! instances of motion (§3.5.2). Every cutter here is convex and, as the heightmap takes it,
//! reaches upward without end (oracle.md §2 step 3), so the solid a straight move sweeps is the
//! Minkowski sum of a convex solid and a segment, convex itself, and meets every line in one
//! interval:
//! - a Z ray at `(x, y)` loses `[h, ∞)`, `h` the heightmap's own [`cutter_min_z`], so the Z
//!   rays carry the heightmap's heights exactly;
//! - an X ray at `(y₀, z₀)` meets the cutter's section at height `z₀`, a disc of radius
//!   `s(z₀ − z(t))` about the tip's `(x(t), y(t))`. The section radius `s` is concave and
//!   nondecreasing in the height above the tip for every convex profile, so along the move
//!   `s(t) − |y₀ − y(t)|` is concave (the stretch of the move whose disc reaches the ray is one
//!   interval) and the chord's ends `x(t) ± √(s² − (y₀ − y)²)` are concave and convex in `t`
//!   (the square root of a product of two nonnegative affine-or-concave terms). The interval
//!   is their extremes: closed forms when the section does not change along the move
//!   (horizontal moves) or the tip does not move in XY (plunges), golden-section and bisection
//!   searches to `sweep_search_mm` of tip travel otherwise, as the heightmap's;
//! - a Y ray likewise, with X and Y exchanged.
//!
//! The order-dependent observations of a feed move (shank, start height, deepest, changed
//! cells, contact) are the heightmap's, taken on the Z rays, so both models report the same
//! (the corpus test holds them to it).

use crate::fk::PoseSegment;
use crate::heightmap::CellRect;
use crate::heightmap::Contact;
use crate::heightmap::FeedContact;
use crate::heightmap::Grid;
use crate::heightmap::RapidContact;
use crate::heightmap::StockModel;
use crate::heightmap::Unsupported;
use crate::heightmap::box_dist;
use crate::heightmap::cutter_min_z;
use crate::heightmap::flat_min_z;
use crate::heightmap::require_z;
use crate::heightmap::rows;
use crate::heightmap::union_rect;
use crate::input::Resolution;
use crate::input::StockShape;
use crate::profile::CutterShape;
use pathcraft_geom::Vec3;

/// Golden-section and bisection steps: as the heightmap's, far more than 1e-7 mm of tip travel
/// needs on any move.
const STEPS: usize = 120;
/// Stop once the bracket is this short along the move (mm), oracle.md §3 "Sweep accuracy".
const T_ACCURACY_MM: f64 = 1e-7;

/// One direction's rays: each ray's first interval inline, the rest in a pool.
#[derive(Debug, Clone, Default)]
struct Rays {
    /// `[lo, hi]` of the lowest interval; `lo > hi` for a ray without material.
    head: Vec<[f32; 2]>,
    /// 1 + the pool slot of the ray's further intervals, 0 for none.
    more: Vec<u32>,
    pool: Vec<Vec<[f32; 2]>>,
    free: Vec<u32>,
}

const EMPTY: [f32; 2] = [f32::INFINITY, f32::NEG_INFINITY];

impl Rays {
    fn new(n: usize) -> Rays {
        Rays {
            head: vec![EMPTY; n],
            more: vec![0; n],
            pool: Vec::new(),
            free: Vec::new(),
        }
    }

    /// The ray's intervals into `out` (cleared first), sorted and disjoint.
    fn read(&self, k: usize, out: &mut Vec<[f32; 2]>) {
        out.clear();
        let Some(&h) = self.head.get(k) else { return };
        if h[0] > h[1] {
            return;
        }
        out.push(h);
        if let Some(&m) = self.more.get(k)
            && m > 0
            && let Some(rest) = self.pool.get(m as usize - 1)
        {
            out.extend_from_slice(rest);
        }
    }

    fn top(&self, k: usize) -> Option<f32> {
        let h = *self.head.get(k)?;
        if h[0] > h[1] {
            return None;
        }
        match self.more.get(k) {
            Some(&m) if m > 0 => self
                .pool
                .get(m as usize - 1)
                .and_then(|r| r.last())
                .map(|l| l[1]),
            _ => Some(h[1]),
        }
    }

    /// Removes `[lo, hi]` from ray `k`; the removed length, or `Err` past `max` intervals. A
    /// ray of one interval that keeps at most one is changed in place.
    fn cut(
        &mut self,
        k: usize,
        lo: f32,
        hi: f32,
        max: usize,
        buf: &mut Vec<[f32; 2]>,
    ) -> Result<f64, ()> {
        let Some(&h) = self.head.get(k) else {
            return Ok(0.0);
        };
        if h[0] > h[1] {
            return Ok(0.0);
        }
        if self.more.get(k).copied().unwrap_or(0) == 0 {
            let [a, b] = h;
            if b <= lo || a >= hi {
                return Ok(0.0);
            }
            let removed = f64::from(b.min(hi)) - f64::from(a.max(lo));
            let next = match (a < lo, b > hi) {
                (true, true) => None,
                (true, false) => Some([a, lo]),
                (false, true) => Some([hi, b]),
                (false, false) => Some(EMPTY),
            };
            if let Some(nh) = next {
                if let Some(slot) = self.head.get_mut(k) {
                    *slot = nh;
                }
                return Ok(removed);
            }
        }
        self.read(k, buf);
        let removed = subtract(buf, lo, hi);
        if removed > 0.0 {
            if buf.len() > max {
                return Err(());
            }
            self.write(k, buf);
        }
        Ok(removed)
    }

    fn write(&mut self, k: usize, iv: &[[f32; 2]]) {
        let old = self.more.get(k).copied().unwrap_or(0);
        if let Some(h) = self.head.get_mut(k) {
            *h = iv.first().copied().unwrap_or(EMPTY);
        }
        let rest = iv.get(1..).unwrap_or(&[]);
        if rest.is_empty() {
            if old > 0 {
                if let Some(v) = self.pool.get_mut(old as usize - 1) {
                    v.clear();
                }
                self.free.push(old);
                if let Some(m) = self.more.get_mut(k) {
                    *m = 0;
                }
            }
            return;
        }
        let slot = if old > 0 {
            old
        } else if let Some(f) = self.free.pop() {
            f
        } else {
            self.pool.push(Vec::new());
            self.pool.len() as u32
        };
        if let Some(v) = self.pool.get_mut(slot as usize - 1) {
            v.clear();
            v.extend_from_slice(rest);
        }
        if let Some(m) = self.more.get_mut(k) {
            *m = slot;
        }
    }
}

/// Removes `[lo, hi]` from sorted disjoint intervals; returns the removed length.
fn subtract(iv: &mut Vec<[f32; 2]>, lo: f32, hi: f32) -> f64 {
    let mut removed = 0.0;
    let mut out: Vec<[f32; 2]> = Vec::with_capacity(iv.len() + 1);
    for &[a, b] in iv.iter() {
        if b <= lo || a >= hi {
            out.push([a, b]);
            continue;
        }
        removed += f64::from(b.min(hi)) - f64::from(a.max(lo));
        if a < lo {
            out.push([a, lo]);
        }
        if b > hi {
            out.push([hi, b]);
        }
    }
    *iv = out;
    removed
}

/// The z lattice: ray `k` at `z = (k0 + k + ½)·cell`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ZLattice {
    pub k0: i64,
    pub nz: usize,
}

/// What a sweep removed along the X and Y rays (the Z rays' removal is the [`Contact`]).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct SideRemoval {
    pub x_mm3: f64,
    pub y_mm3: f64,
}

/// The tri-dexel stock (module docs).
#[derive(Debug, Clone)]
pub struct TriDexel {
    /// The XY lattice of the Z rays, the heightmap's own (with the tool margin around the box).
    pub grid: Grid,
    /// The heights of the X and Y rays.
    pub zl: ZLattice,
    z: Rays,
    /// X rays by `k * ny + j`, Y rays by `k * nx + i`.
    x: Rays,
    y: Rays,
    bottom: f64,
    top: f64,
    max_intervals: usize,
    pub coarsened: bool,
    /// Removal along the X and Y rays so far.
    pub side: SideRemoval,
}

impl TriDexel {
    /// The model of a box stock at `res` with the tool `margin` around it in XY, at most `cap`
    /// rays in all (coarsening along `coarser`) and `max_intervals` per ray.
    pub fn from_stock_capped(
        shape: &StockShape,
        res: &Resolution,
        margin: f64,
        cap: u64,
        coarser: &[f64],
        max_intervals: u32,
    ) -> Result<TriDexel, Unsupported> {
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
            let k0 = (min.z / cell).floor();
            let k1 = (max.z / cell).ceil();
            let (nx, ny, nz) = (i1 - i0, j1 - j0, k1 - k0);
            if !(nx.is_finite() && ny.is_finite() && nz.is_finite())
                || i0.abs() > 1e15
                || j0.abs() > 1e15
                || k0.abs() > 1e15
            {
                return Err(bad(
                    "stock coordinates are too large for the grid".to_owned()
                ));
            }
            if nx * ny + ny * nz + nx * nz > cap as f64 {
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
            let zl = ZLattice {
                k0: k0 as i64,
                nz: nz as usize,
            };
            let mut t = TriDexel {
                grid,
                zl,
                z: Rays::new(grid.nx * grid.ny),
                x: Rays::new(grid.ny * zl.nz),
                y: Rays::new(grid.nx * zl.nz),
                bottom: min.z,
                top: max.z,
                max_intervals: max_intervals.max(1) as usize,
                coarsened,
                side: SideRemoval::default(),
            };
            let inx = |x: f64| (min.x..=max.x).contains(&x);
            let iny = |y: f64| (min.y..=max.y).contains(&y);
            let inz = |z: f64| (min.z..=max.z).contains(&z);
            let zr = [min.z as f32, max.z as f32];
            for j in 0..grid.ny {
                for i in 0..grid.nx {
                    if inx(grid.cx(i))
                        && iny(grid.cy(j))
                        && let Some(h) = t.z.head.get_mut(j * grid.nx + i)
                    {
                        *h = zr;
                    }
                }
            }
            for k in 0..zl.nz {
                if !inz(t.cz(k)) {
                    continue;
                }
                for j in 0..grid.ny {
                    if iny(grid.cy(j))
                        && let Some(h) = t.x.head.get_mut(k * grid.ny + j)
                    {
                        *h = [min.x as f32, max.x as f32];
                    }
                }
                for i in 0..grid.nx {
                    if inx(grid.cx(i))
                        && let Some(h) = t.y.head.get_mut(k * grid.nx + i)
                    {
                        *h = [min.y as f32, max.y as f32];
                    }
                }
            }
            return Ok(t);
        }
        Err(Unsupported {
            code: crate::code::UNSUPPORTED,
            message: format!(
                "the stock needs more than {cap} tri-dexel rays even at the coarsest cell size"
            ),
        })
    }

    /// The height of the X and Y rays of index `k`.
    pub fn cz(&self, k: usize) -> f64 {
        ((self.zl.k0 + k as i64) as f64 + 0.5) * self.grid.cell
    }

    pub fn bottom(&self) -> f64 {
        self.bottom
    }

    /// Rays in all three directions.
    pub fn rays(&self) -> usize {
        self.z.head.len() + self.x.head.len() + self.y.head.len()
    }

    /// The top of the material on the Z ray of cell `(i, j)`, if any.
    pub fn z_top(&self, i: usize, j: usize) -> Option<f32> {
        let k = j.checked_mul(self.grid.nx)?.checked_add(i)?;
        self.z.top(k)
    }

    /// The intervals of the Z ray of cell `(i, j)`.
    pub fn z_ray(&self, i: usize, j: usize) -> Vec<[f32; 2]> {
        let mut v = Vec::new();
        if let Some(k) = j.checked_mul(self.grid.nx).and_then(|k| k.checked_add(i)) {
            self.z.read(k, &mut v);
        }
        v
    }

    /// The intervals of the X ray at row `j`, height index `k`.
    pub fn x_ray(&self, j: usize, k: usize) -> Vec<[f32; 2]> {
        let mut v = Vec::new();
        if let Some(n) = k.checked_mul(self.grid.ny).and_then(|n| n.checked_add(j)) {
            self.x.read(n, &mut v);
        }
        v
    }

    /// The intervals of the Y ray at column `i`, height index `k`.
    pub fn y_ray(&self, i: usize, k: usize) -> Vec<[f32; 2]> {
        let mut v = Vec::new();
        if let Some(n) = k.checked_mul(self.grid.nx).and_then(|n| n.checked_add(i)) {
            self.y.read(n, &mut v);
        }
        v
    }

    fn too_many(&self) -> Unsupported {
        Unsupported {
            code: crate::code::UNSUPPORTED,
            message: format!(
                "a tri-dexel ray needs more than {} material intervals",
                self.max_intervals
            ),
        }
    }

    /// Sweeps the cutter along a feed move: the heightmap's [`crate::heightmap::Heightmap::cut`]
    /// observations on the Z rays (module docs), and the X and Y rays cut by the move's chords.
    pub fn cut(
        &mut self,
        cutter: &CutterShape,
        seg: &PoseSegment,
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
        let mut buf: Vec<[f32; 2]> = Vec::new();
        // Z rays, in the heightmap's order and by its rules.
        for j in j_lo..j_hi {
            let y = g.cy(j);
            for i in i_lo..i_hi {
                let x = g.cx(i);
                let k = j * g.nx + i;
                let Some(old32) = self.z.top(k) else { continue };
                let old = f64::from(old32);
                if old <= self.bottom {
                    continue;
                }
                if let Some(zs) = flat_min_z(x, y, sa, sb, rs_check)
                    && old > zs + fl
                    && old - (zs + fl) > shank_excess
                {
                    shank_excess = old - (zs + fl);
                    out.shank = Some([x, y, shank_excess]);
                }
                let Some(z) = cutter_min_z(cutter, x, y, a, b) else {
                    continue;
                };
                let new32 = z as f32;
                if new32 >= old32 {
                    continue;
                }
                let new = f64::from(new32);
                let removed = old - new.max(self.bottom);
                out.contact.cells += 1;
                out.contact.removed_volume += removed * area;
                if removed > deepest {
                    deepest = removed;
                    out.deepest = Some([x, y, new]);
                }
                if new32 < a.z as f32 && out.below_start.is_none() {
                    out.below_start = Some([x, y, new]);
                }
                // Never more intervals than before: cutting off the top.
                let _ = self.z.cut(k, new32, f32::INFINITY, usize::MAX, &mut buf);
                out.changed = union_rect(out.changed, Some(CellRect::cell(i, j)));
            }
        }
        out.contact.max_depth = deepest;
        // X and Y rays: every ray at or above the move's lowest tip whose row or column the
        // cutter's reach covers.
        let z_lo = a.z.min(b.z);
        let ks = self.k_from(z_lo);
        let (x0, x1) = (a.x.min(b.x) - r, a.x.max(b.x) + r);
        let (y0, y1) = (a.y.min(b.y) - r, a.y.max(b.y) + r);
        let (ji, jh) = g.j_range(y0, y1);
        let (ii, ih) = g.i_range(x0, x1);
        let swap = |p: Vec3| Vec3::new(p.y, p.x, p.z);
        for k in ks..self.zl.nz {
            let zk = self.cz(k);
            for j in ji..jh {
                let n = k * g.ny + j;
                if !overlaps(&self.x, n, x0, x1) {
                    continue;
                }
                if let Some((lo, hi)) = line_chord(cutter, a, b, g.cy(j), zk) {
                    let max = self.max_intervals;
                    match self.x.cut(n, lo as f32, hi as f32, max, &mut buf) {
                        Ok(d) => self.side.x_mm3 += d * area,
                        Err(()) => return Err(self.too_many()),
                    }
                }
            }
            for i in ii..ih {
                let n = k * g.nx + i;
                if !overlaps(&self.y, n, y0, y1) {
                    continue;
                }
                if let Some((lo, hi)) = line_chord(cutter, swap(a), swap(b), g.cx(i), zk) {
                    let max = self.max_intervals;
                    match self.y.cut(n, lo as f32, hi as f32, max, &mut buf) {
                        Ok(d) => self.side.y_mm3 += d * area,
                        Err(()) => return Err(self.too_many()),
                    }
                }
            }
        }
        Ok(out)
    }

    /// The first height index whose rays lie at or above `z`.
    fn k_from(&self, z: f64) -> usize {
        let k = ((z / self.grid.cell - 0.5).ceil() as i64).saturating_sub(self.zl.k0 + 1);
        usize::try_from(k.max(0)).unwrap_or(0).min(self.zl.nz)
    }

    /// The heightmap's [`crate::heightmap::Heightmap::rapid_contact`] on the Z rays' tops.
    pub fn rapid_contact(
        &self,
        cutter: &CutterShape,
        seg: &PoseSegment,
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
                let Some(h32) = self.z.top(j * g.nx + i) else {
                    continue;
                };
                let h = f64::from(h32);
                if h <= self.bottom {
                    continue;
                }
                let d = box_dist(x, y, x0, x1, y0, y1);
                let pen = if d <= r && h > zl + noise {
                    h - zl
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

    /// The stock's top `z` (the box's).
    pub fn stock_top(&self) -> f64 {
        self.top
    }
}

/// Whether ray `n` has material in `[lo, hi]` (along the ray).
fn overlaps(rays: &Rays, n: usize, lo: f64, hi: f64) -> bool {
    let Some(&h) = rays.head.get(n) else {
        return false;
    };
    if h[0] > h[1] {
        return false;
    }
    let top = rays.top(n).map_or(f64::NEG_INFINITY, f64::from);
    f64::from(h[0]) <= hi && top >= lo
}

impl StockModel for TriDexel {
    fn from_stock(
        shape: &StockShape,
        res: &Resolution,
        margin: f64,
        cap: u64,
        coarser: &[f64],
    ) -> Result<Self, Unsupported> {
        TriDexel::from_stock_capped(shape, res, margin, cap, coarser, u32::MAX)
    }

    fn sweep(&mut self, cutter: &CutterShape, seg: &PoseSegment) -> Result<Contact, Unsupported> {
        self.cut(cutter, seg, 0.0).map(|c| c.contact)
    }
}

/// The radius of the cutter's section at height `h` above its tip, the cutter reaching upward
/// without end (module docs): `None` below the tip. Concave and nondecreasing in `h`.
pub fn section_radius(c: &CutterShape, h: f64) -> Option<f64> {
    if h.is_nan() || h < 0.0 {
        return None;
    }
    let r = c.radius();
    if let Some(k) = c.cone() {
        return Some((k.tip + h * k.tan).min(r));
    }
    let corner = c.corner().unwrap_or(0.0);
    if h >= corner {
        return Some(r);
    }
    // The corner's arc: a circle of radius `corner` about (r − corner, corner).
    Some(r - corner + (h * (2.0 * corner - h)).max(0.0).sqrt())
}

/// The interval of `x` that the cutter, its tip moving from `a` to `b` with the axis +Z,
/// sweeps on the line `y = y0, z = z0` (module docs), if it reaches the line.
pub fn line_chord(c: &CutterShape, a: Vec3, b: Vec3, y0: f64, z0: f64) -> Option<(f64, f64)> {
    let (ex, ey, ez) = (b.x - a.x, b.y - a.y, b.z - a.z);
    let len = (ex * ex + ey * ey + ez * ez).sqrt();
    if !len.is_finite() {
        return None;
    }
    // The stretch of the move with its tip at or below the line.
    let (mut t0, mut t1) = (0.0f64, 1.0f64);
    if ez == 0.0 {
        if a.z > z0 {
            return None;
        }
    } else {
        let tz = (z0 - a.z) / ez;
        if ez > 0.0 {
            t1 = t1.min(tz);
        } else {
            t0 = t0.max(tz);
        }
        if t0 > t1 {
            return None;
        }
    }
    let s = |t: f64| section_radius(c, z0 - (a.z + t * ez)).unwrap_or(f64::NEG_INFINITY);
    let d = |t: f64| y0 - (a.y + t * ey);
    let cx = |t: f64| a.x + t * ex;
    // Zero where the section misses the line (or the tip is above it, `s = −∞`): the
    // searches' outer ends may lie a rounding step outside the stretch.
    let half = |t: f64| {
        let (st, dt) = (s(t), d(t));
        if st < dt.abs() {
            0.0
        } else {
            (st * st - dt * dt).sqrt()
        }
    };
    if ex == 0.0 && ey == 0.0 {
        // A plunge or a still tip: the widest section is at the lowest tip.
        let t = if ez > 0.0 { t0 } else { t1 };
        let (st, dt) = (s(t), d(t));
        if st < dt.abs() {
            return None;
        }
        let w = half(t);
        return Some((a.x - w, a.x + w));
    }
    // The stretch whose section reaches the line: g = s − |d| is concave.
    let g = |t: f64| s(t) - d(t).abs();
    let (tl, tr) = if ez == 0.0 {
        // A constant section: |d(t)| ≤ s is linear.
        let st = s(0.0);
        if ey == 0.0 {
            if d(0.0).abs() > st {
                return None;
            }
            (t0, t1)
        } else {
            let ta = (y0 - st - a.y) / ey;
            let tb = (y0 + st - a.y) / ey;
            let (lo, hi) = (ta.min(tb).max(t0), ta.max(tb).min(t1));
            if lo > hi {
                return None;
            }
            (lo, hi)
        }
    } else {
        let tm = golden(t0, t1, len, &|t| -g(t));
        if g(tm) < 0.0 {
            return None;
        }
        let tl = if g(t0) >= 0.0 {
            t0
        } else {
            bisect(t0, tm, len, &|t| g(t) >= 0.0)
        };
        let tr = if g(t1) >= 0.0 {
            t1
        } else {
            bisect(t1, tm, len, &|t| g(t) >= 0.0)
        };
        (tl, tr)
    };
    let upper = |t: f64| cx(t) + half(t);
    let lower = |t: f64| cx(t) - half(t);
    let (hi, lo) = if ez == 0.0 {
        // Closed form: the stationary point of x(t) ± √(s² − d(t)²), clamped to the stretch.
        let st = s(0.0);
        let stat = |sign: f64| -> Option<f64> {
            if ey == 0.0 {
                return None;
            }
            let m = sign * ex / ey;
            let dd = m * st / (1.0 + m * m).sqrt();
            Some(((y0 - a.y - dd) / ey).clamp(tl, tr))
        };
        let mut hi = upper(tl).max(upper(tr));
        let mut lo = lower(tl).min(lower(tr));
        if let Some(t) = stat(-1.0) {
            hi = hi.max(upper(t));
        }
        if let Some(t) = stat(1.0) {
            lo = lo.min(lower(t));
        }
        (hi, lo)
    } else {
        let tu = golden(tl, tr, len, &|t| -upper(t));
        let tw = golden(tl, tr, len, &lower);
        (
            upper(tl).max(upper(tr)).max(upper(tu)),
            lower(tl).min(lower(tr)).min(lower(tw)),
        )
    };
    (lo <= hi && lo.is_finite() && hi.is_finite()).then_some((lo, hi))
}

/// The minimum of a unimodal `f` on `[l, h]` by golden section, to `T_ACCURACY_MM` of travel
/// along a move of length `len`; returns where.
fn golden(l: f64, h: f64, len: f64, f: &dyn Fn(f64) -> f64) -> f64 {
    let phi = (5.0f64.sqrt() - 1.0) / 2.0;
    let (mut l, mut h) = (l, h);
    let mut x1 = h - phi * (h - l);
    let mut x2 = l + phi * (h - l);
    let (mut f1, mut f2) = (f(x1), f(x2));
    for _ in 0..STEPS {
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
    0.5 * (l + h)
}

/// The point between `out` (where `inside` fails) and `inn` (where it holds) where it starts
/// to hold, to `T_ACCURACY_MM` of travel, on the side of `inn`.
fn bisect(out: f64, inn: f64, len: f64, inside: &dyn Fn(f64) -> bool) -> f64 {
    let (mut o, mut n) = (out, inn);
    for _ in 0..STEPS {
        if (n - o).abs() * len < T_ACCURACY_MM {
            break;
        }
        let m = 0.5 * (o + n);
        if inside(m) {
            n = m;
        } else {
            o = m;
        }
    }
    // The outer end, so the chord is never short by the bracket.
    o
}
