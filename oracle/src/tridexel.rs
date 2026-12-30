//! The tri-dexel stock model (docs/oracle.md §2 step 3): material as sorted intervals along
//! rays in three directions, for box stock and the +Z tool axis (M5.47, D90), and for cylinder
//! stock and any fixed tool axis through [`crate::tilted`] (M6.7).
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
//! - a Z ray at `(x, y)` loses `[h, ∞)`, `h` the heightmap's own
//!   [`crate::heightmap::cutter_min_z`], so the Z rays carry the heightmap's heights exactly;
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
//! A necked cutter (#41, its shank narrower than itself) is two convex pieces instead: its flutes,
//! the cutter cut off at the flute length (a half-space, so still convex, and the stretch of the
//! move within the cap below a line one interval), and the shank's column from their top up. A
//! Z ray loses the flutes' interval where they pass under stock they do not reach the top of
//! ([`crate::heightmap::neck`]); X and Y rays lose both pieces' chords.
//!
//! The order-dependent observations of a feed move (shank, start height, deepest, changed
//! cells, contact) are the heightmap's, taken on the Z rays, so both models report the same
//! (the corpus test holds them to it). After a necked cutter's hollow they may read lower: the
//! heightmap keeps a column's top over the hollow and counts its stock again.

use crate::fk::PoseSegment;
use crate::heightmap::CellRect;
use crate::heightmap::Contact;
use crate::heightmap::FeedContact;
use crate::heightmap::Grid;
use crate::heightmap::Neck;
use crate::heightmap::RapidContact;
use crate::heightmap::RapidSweep;
use crate::heightmap::Skips;
use crate::heightmap::StockModel;
use crate::heightmap::Unsupported;
use crate::heightmap::box_dist;
use crate::heightmap::flat_min_z;
use crate::heightmap::neck;
use crate::heightmap::require_z;
use crate::heightmap::rows;
use crate::heightmap::sweep_min_z;
use crate::heightmap::union_rect;
use crate::input::Resolution;
use crate::input::StockShape;
use crate::par;
use crate::profile::CutterShape;
use crate::tilted;
use crate::tilted::Ray;
use pathcraft_geom::Vec3;

/// Golden-section and bisection steps: as the heightmap's, far more than 1e-7 mm of tip travel
/// needs on any move.
const STEPS: usize = 120;
/// Stop once the bracket is this short along the move (mm), oracle.md §3 "Sweep accuracy".
const T_ACCURACY_MM: f64 = 1e-7;

/// One direction's rays: each ray's first interval inline, the rest in a list the ray owns, so
/// the rays of a layer can be cut on several cores (M6.20).
#[derive(Debug, Clone, Default)]
struct Rays {
    /// `[lo, hi]` of the lowest interval; `lo > hi` for a ray without material.
    head: Vec<[f32; 2]>,
    /// The ray's further intervals.
    more: Vec<More>,
    /// Rays per layer (X: rows, Y: columns), 0 for a family without blocks (Z).
    width: usize,
    /// Per block of [`BLOCK`] neighbouring rays of a layer: a span holding all their material
    /// (`EMPTY` for none). It may be wider than the material, never narrower: a cut only
    /// removes material, and the blocks a sweep cuts are measured again after it (M6.20).
    span: Vec<[f32; 2]>,
}

/// Two families of rays are equal when their material is: the blocks' spans are a cache.
impl PartialEq for Rays {
    fn eq(&self, o: &Rays) -> bool {
        self.head == o.head && self.more == o.more && self.width == o.width
    }
}

/// Rays per block of a layer: a sweep tests a block's span before its rays.
const BLOCK: usize = 16;

const EMPTY: [f32; 2] = [f32::INFINITY, f32::NEG_INFINITY];

/// How far the machine's axes at a rapid may be from orthonormal (dot products from 0 or 1):
/// the forward kinematics' rounding, not a tolerance on motion.
const FRAME_ROUNDING: f64 = 1e-9;

/// How far a chord's end, searched to `T_ACCURACY_MM` of travel along the move, may lie from
/// the same surface's end on a ray (mm): the measured agreement of the general sweep with the
/// +Z path, where a chord's end moves faster than the tip near tangency (`tilted`'s tests).
/// It tells a touch from an overlap in a cut, and, through [`touch`], how far a rapid's tool
/// may reach across its axis into stock before that is contact (#140, an existing value in a
/// new use for the owner): on a ray across the axis that is the ends' rounding, on a ray along
/// it (the Z rays at a tool axis of +Z) a real allowance of about 1e-5 mm.
const CHORD_END_MM: f64 = 2e-6;

/// The longest overlap of a ray's material `[m0, m1]` (f32) with a searched chord `[l, h]` that
/// is a touch: the f32 spacing at the largest of the four ends plus [`CHORD_END_MM`].
fn touch(m0: f32, m1: f32, l: f64, h: f64) -> f64 {
    let m = f64::from(m0.abs().max(m1.abs())).max(l.abs()).max(h.abs());
    m * f64::from(f32::EPSILON) + CHORD_END_MM
}

/// The overlap `(p, q)` of a ray's material `[m0, m1]` with the shank's chord `[l, h]`, or
/// `None` when they only touch: the material's ends are f32 and the chord's are searched, so
/// an overlap no longer than [`touch`] is within their rounding and the search's accuracy
/// (review of #601, N1). Anything longer is contact.
fn shank_overlap(m0: f32, m1: f32, l: f64, h: f64) -> Option<(f64, f64)> {
    let (p, q) = (f64::from(m0).max(l), f64::from(m1).min(h));
    (q - p > touch(m0, m1, l, h)).then_some((p, q))
}

/// A ray's intervals past its first, owned by the ray: `None` for none, never an empty list.
type More = Option<Box<Vec<[f32; 2]>>>;

/// The intervals of `more` (empty for none).
fn rest_of(more: &More) -> &[[f32; 2]] {
    more.as_deref().map_or(&[][..], Vec::as_slice)
}

/// Whether removing `[lo, hi]` changes the ray `(head, more)` at all: an interval meets it.
/// Sorted and disjoint: after the head, the first interval ending above `lo` is the only
/// candidate.
fn ray_hit(head: [f32; 2], more: &More, lo: f32, hi: f32) -> bool {
    let hit = |iv: &[f32; 2]| !(iv[1] <= lo || iv[0] >= hi);
    if head[0] > head[1] {
        return false;
    }
    if hit(&head) {
        return true;
    }
    let rest = rest_of(more);
    rest.get(rest.partition_point(|iv| iv[1] <= lo))
        .is_some_and(hit)
}

/// An upper bound on the intervals of the ray `(head, more)` after removing `[lo, hi]`: at most
/// one more than before.
fn after_bound(head: [f32; 2], more: &More) -> usize {
    if head[0] > head[1] {
        return 0;
    }
    rest_of(more).len() + 2
}

/// Removes `[lo, hi]` from the ray `(head, more)`; the removed length, or `Err` past `max`
/// intervals, the ray then unchanged. A ray of one interval that keeps at most one is changed
/// in place, and so are its further intervals when the first stays.
fn cut_ray(
    head: &mut [f32; 2],
    more: &mut More,
    lo: f32,
    hi: f32,
    max: usize,
    buf: &mut Vec<[f32; 2]>,
) -> Result<f64, ()> {
    let h = *head;
    if h[0] > h[1] {
        return Ok(0.0);
    }
    if more.is_none() {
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
            *head = nh;
            return Ok(removed);
        }
    }
    // A ray whose intervals all miss `[lo, hi]` keeps them: nothing to copy.
    if !ray_hit(h, more, lo, hi) {
        return Ok(0.0);
    }
    let head_hit = !(h[1] <= lo || h[0] >= hi);
    // The head stays: only the further intervals change, in place.
    if !head_hit && let Some(v) = more.as_deref_mut() {
        let p = Cut::plan(v, lo, hi);
        if p.removed > 0.0 {
            let after = v.len() + 1 - (p.last - p.first) + p.keep.iter().flatten().count();
            if after > max {
                return Err(());
            }
            p.apply(v);
            if v.is_empty() {
                *more = None;
            }
        }
        return Ok(p.removed);
    }
    buf.clear();
    buf.push(h);
    buf.extend_from_slice(rest_of(more));
    let removed = subtract(buf, lo, hi);
    if removed > 0.0 {
        if buf.len() > max {
            return Err(());
        }
        write_ray(head, more, buf);
    }
    Ok(removed)
}

/// The span of block `b` of one layer's rays `(head, more)`: from the lowest start to the
/// highest end of their material, `EMPTY` for none.
fn block_span(head: &[[f32; 2]], more: &[More], b: usize) -> [f32; 2] {
    let lo = b.saturating_mul(BLOCK);
    let hi = lo.saturating_add(BLOCK).min(head.len());
    let mut span = EMPTY;
    for (h, m) in head
        .get(lo..hi)
        .unwrap_or(&[])
        .iter()
        .zip(more.get(lo..hi).unwrap_or(&[]))
    {
        if h[0] > h[1] {
            continue;
        }
        let top = rest_of(m).last().map_or(h[1], |l| l[1]);
        span = [span[0].min(h[0]), span[1].max(top)];
    }
    span
}

/// `[lo, hi]` widened as [`material_near`] widens a reach.
fn near_bounds(lo: f64, hi: f64) -> (f64, f64) {
    let slack = 2.0 * lo.abs().max(hi.abs()) * f64::from(f32::EPSILON) + 10.0 * CHORD_END_MM;
    (lo - slack, hi + slack)
}

/// Sets the ray `(head, more)` to the sorted disjoint intervals `iv`.
fn write_ray(head: &mut [f32; 2], more: &mut More, iv: &[[f32; 2]]) {
    *head = iv.first().copied().unwrap_or(EMPTY);
    let rest = iv.get(1..).unwrap_or(&[]);
    if rest.is_empty() {
        *more = None;
    } else if let Some(v) = more.as_deref_mut() {
        v.clear();
        v.extend_from_slice(rest);
    } else {
        *more = Some(Box::new(rest.to_vec()));
    }
}

impl Rays {
    /// `n` rays without material, `width` to a layer (0: no blocks).
    fn new(n: usize, width: usize) -> Rays {
        let blocks = match n.checked_div(width) {
            Some(layers) => layers.saturating_mul(width.div_ceil(BLOCK)),
            None => 0,
        };
        Rays {
            head: vec![EMPTY; n],
            more: vec![None; n],
            width,
            span: vec![EMPTY; blocks],
        }
    }

    /// Blocks per layer.
    fn blocks(&self) -> usize {
        self.width.div_ceil(BLOCK)
    }

    /// Measures every block's span again.
    fn refresh_all(&mut self) {
        let w = self.width;
        let nb = self.blocks();
        if w == 0 || nb == 0 {
            return;
        }
        for ((head, more), span) in self
            .head
            .chunks(w)
            .zip(self.more.chunks(w))
            .zip(self.span.chunks_mut(nb))
        {
            for (b, s) in span.iter_mut().enumerate() {
                *s = block_span(head, more, b);
            }
        }
    }

    /// The intervals of ray `k` past its first.
    fn rest(&self, k: usize) -> &[[f32; 2]] {
        self.more.get(k).map_or(&[][..], rest_of)
    }

    /// The ray's intervals into `out` (cleared first), sorted and disjoint.
    fn read(&self, k: usize, out: &mut Vec<[f32; 2]>) {
        out.clear();
        let Some(&h) = self.head.get(k) else { return };
        if h[0] > h[1] {
            return;
        }
        out.push(h);
        out.extend_from_slice(self.rest(k));
    }

    /// Whether ray `k` is one interval starting at or below `bottom`.
    fn single_from(&self, k: usize, bottom: f32) -> bool {
        let one = self.more.get(k).is_none_or(Option::is_none);
        one && self
            .head
            .get(k)
            .is_some_and(|h| h[0] <= h[1] && h[0] <= bottom)
    }

    fn top(&self, k: usize) -> Option<f32> {
        let h = *self.head.get(k)?;
        if h[0] > h[1] {
            return None;
        }
        Some(self.rest(k).last().map_or(h[1], |l| l[1]))
    }

    /// Removes `[lo, hi]` from ray `k` ([`cut_ray`]).
    fn cut(
        &mut self,
        k: usize,
        lo: f32,
        hi: f32,
        max: usize,
        buf: &mut Vec<[f32; 2]>,
    ) -> Result<f64, ()> {
        match (self.head.get_mut(k), self.more.get_mut(k)) {
            (Some(h), Some(m)) => cut_ray(h, m, lo, hi, max, buf),
            _ => Ok(0.0),
        }
    }

    #[cfg(test)]
    fn write(&mut self, k: usize, iv: &[[f32; 2]]) {
        if let (Some(h), Some(m)) = (self.head.get_mut(k), self.more.get_mut(k)) {
            write_ray(h, m, iv);
        }
    }

    /// The intervals past the first in all rays.
    fn further(&self) -> u64 {
        self.more.iter().map(|m| rest_of(m).len() as u64).sum()
    }
}

/// Rows of Z rays one thread takes at least in one piece (`par::map`): a row is a few hundred
/// cells at most, so fewer would cost more in hand-over than they save.
const ROWS_PER_ITEM: usize = 4;

/// Rays of a tilted sweep one thread takes at least in one piece (`par::map`, M7.21): a ray's
/// chords take a few searches of some dozen steps each, so a piece of this many is long against
/// a hand-over. It changes the time only, never the result.
const RAYS_PER_ITEM: usize = 32;

/// A layer's rays of one family (heads, further intervals) and the chords that change them
/// (global ray index, `lo`, `hi`).
type LayerRays<'a> = (&'a mut [[f32; 2]], &'a mut [More], Vec<(usize, f32, f32)>);

/// One layer's share of a feed move's X and Y ray cuts (M6.20): the layer's rays of each family,
/// the chords that change them (global ray index, `lo`, `hi`), and the lengths removed, in
/// order.
struct LayerCut<'a> {
    x: LayerRays<'a>,
    y: LayerRays<'a>,
    /// The layer's block spans of each family, measured again where the cut changed a ray.
    spans: (&'a mut [[f32; 2]], &'a mut [[f32; 2]]),
    removed: (Vec<f64>, Vec<f64>),
    /// A ray past `max` intervals or out of the layer: never, after the check before the cut.
    failed: bool,
}

/// What a feed move does to one Z ray, measured on the stock before the move: the shank's
/// excess over it, and the lower top the cutter leaves.
struct ZCell {
    i: usize,
    shank: Option<f64>,
    new: Option<f32>,
    /// A necked cutter's flutes under stock they do not reach the top of (#41): their highest
    /// top over the cell ([`Neck::Undercuts`]).
    undercut: Option<f64>,
}

/// What removing `[lo, hi]` does to sorted disjoint intervals: the intervals it meets are
/// `first..last` (consecutive: those ending above `lo` and starting below `hi`), replaced by
/// the pieces `keep` that stick out of it; `removed` is the length removed, summed over them
/// in order.
struct Cut {
    first: usize,
    last: usize,
    keep: [Option<[f32; 2]>; 2],
    removed: f64,
}

impl Cut {
    fn plan(iv: &[[f32; 2]], lo: f32, hi: f32) -> Cut {
        let first = iv.partition_point(|x| x[1] <= lo);
        let last = first
            + iv.get(first..)
                .map_or(0, |r| r.partition_point(|x| x[0] < hi));
        let met = iv.get(first..last).unwrap_or(&[]);
        let mut removed = 0.0;
        for &[a, b] in met {
            removed += f64::from(b.min(hi)) - f64::from(a.max(lo));
        }
        let keep = match (met.first(), met.last()) {
            (Some(&[a, _]), Some(&[_, b])) => {
                [(a < lo).then_some([a, lo]), (b > hi).then_some([hi, b])]
            }
            _ => [None, None],
        };
        Cut {
            first,
            last,
            keep,
            removed,
        }
    }

    fn apply(&self, iv: &mut Vec<[f32; 2]>) {
        if self.first < self.last && self.last <= iv.len() {
            iv.splice(self.first..self.last, self.keep.into_iter().flatten());
        }
    }
}

/// Removes `[lo, hi]` from sorted disjoint intervals in place; returns the removed length.
fn subtract(iv: &mut Vec<[f32; 2]>, lo: f32, hi: f32) -> f64 {
    let p = Cut::plan(iv, lo, hi);
    p.apply(iv);
    p.removed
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
#[derive(Debug, Clone, PartialEq)]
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
    /// The stock's bounding box: every ray's material lies within it.
    lo: Vec3,
    hi: Vec3,
    /// Cylinder stock (M6.7).
    round: bool,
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
        let (min, max) = stock_box(shape)?;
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
                z: Rays::new(grid.nx * grid.ny, 0),
                x: Rays::new(grid.ny * zl.nz, grid.ny),
                y: Rays::new(grid.nx * zl.nz, grid.nx),
                bottom: min.z,
                top: max.z,
                lo: min,
                hi: max,
                round: matches!(shape, StockShape::Cylinder { .. }),
                max_intervals: max_intervals.max(1) as usize,
                coarsened,
                side: SideRemoval::default(),
            };
            t.fill(shape);
            t.x.refresh_all();
            t.y.refresh_all();
            // A cylinder thinner than the lattice's spacing can miss every ray of a family: the
            // model would hold no material in it and judge nothing there (review of #601, N7).
            if t.round {
                let some = |r: &Rays| r.head.iter().any(|h| h[0] <= h[1]);
                if !(some(&t.z) && some(&t.x) && some(&t.y)) {
                    return Err(Unsupported {
                        code: crate::code::UNSUPPORTED,
                        message: format!(
                            "the cylinder stock is too thin for the tri-dexel lattice at {cell} mm: \
                             a family of rays holds no material"
                        ),
                    });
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

    /// Every ray's material at the start: the box's extent along it, or its chord through the
    /// cylinder (`tilted::line_cylinder`).
    fn fill(&mut self, shape: &StockShape) {
        let (min, max) = (self.lo, self.hi);
        let g = self.grid;
        let span = |d: Vec3, o: Vec3| start_span(shape, min, max, d, o);
        let (ex, ey, ez) = (
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec3::new(0.0, 0.0, 1.0),
        );
        for j in 0..g.ny {
            for i in 0..g.nx {
                let o = Vec3::new(g.cx(i), g.cy(j), 0.0);
                if let Some(h) = self.z.head.get_mut(j * g.nx + i) {
                    *h = span(ez, o);
                }
            }
        }
        for k in 0..self.zl.nz {
            let z = self.cz(k);
            for j in 0..g.ny {
                let o = Vec3::new(0.0, g.cy(j), z);
                if let Some(h) = self.x.head.get_mut(k * g.ny + j) {
                    *h = span(ex, o);
                }
            }
            for i in 0..g.nx {
                let o = Vec3::new(g.cx(i), 0.0, z);
                if let Some(h) = self.y.head.get_mut(k * g.nx + i) {
                    *h = span(ey, o);
                }
            }
        }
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

    /// Rays in all three directions plus their further intervals: the model's size for the
    /// snapshot cap (M6.10).
    pub fn intervals(&self) -> u64 {
        [&self.z, &self.x, &self.y]
            .iter()
            .map(|r| r.head.len() as u64 + r.further())
            .sum()
    }

    /// The bytes its rays hold: 8 per entry of [`TriDexel::intervals`] (an interval's two
    /// `f32` ends), as [`crate::MAX_SNAPSHOT_CELLS`] counts a snapshot's entries.
    pub fn memory_bytes(&self) -> usize {
        usize::try_from(self.intervals())
            .unwrap_or(usize::MAX)
            .saturating_mul(8)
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
    ///
    /// It gives exactly what [`TriDexel::cut_reference`] gives, on any number of threads, and
    /// skips only work whose result is known beforehand (M6.20, D93): on the Z rays the
    /// heightmap's skips (cells out of the tool's reach, the shank and the cutter where the
    /// stock stands too low for them), on the X and Y rays those without material within the
    /// cutter's reach along them. A necked cutter (#41) undercuts Z rays and cuts each X and Y
    /// ray with its two pieces as the reference does. The tests of the rays (heights, chords)
    /// read only the stock before the move, each ray's own, so they run on several cores
    /// (`par`). The Z rays are
    /// then cut on the calling thread in the reference's order, the X and Y rays one layer an
    /// item on several cores (each layer's rays are its own), the removed lengths summed in the
    /// reference's order; a move one of whose rays could pass `max_intervals` is cut on the
    /// calling thread in that order, where the reference stops.
    pub fn cut(
        &mut self,
        cutter: &CutterShape,
        seg: &PoseSegment,
        grow: f64,
    ) -> Result<FeedContact, Unsupported> {
        if require_z(seg).is_err() {
            return self.cut_tilted(cutter, seg, grow);
        }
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
        // Z rays, by the heightmap's rules and with its skips. Each row's tests read only the
        // stock before the move (a Z ray loses material only at its own cell), so the rows are
        // measured on several cores and applied here in the heightmap's order (oracle.md §3,
        // "Several cores").
        let skips = Skips::new(cutter, seg, grow, reach, g.cell);
        let max = self.max_intervals;
        let z = &self.z;
        let bottom = self.bottom;
        let rows = par::map(j_hi.saturating_sub(j_lo), ROWS_PER_ITEM, |n| {
            let j = j_lo + n;
            let y = g.cy(j);
            let (i0, i1) = skips.columns(&g, y, i_lo, i_hi);
            let mut cells: Vec<ZCell> = Vec::new();
            for i in i0..i1 {
                let x = g.cx(i);
                let k = j * g.nx + i;
                let Some(old32) = z.top(k) else { continue };
                let old = f64::from(old32);
                if old <= bottom {
                    continue;
                }
                let shank = if skips.shank_may(old) {
                    flat_min_z(x, y, sa, sb, rs_check)
                        .filter(|&zs| old > zs + fl)
                        .map(|zs| old - (zs + fl))
                } else {
                    None
                };
                let new = if skips.cutter_may(cutter, x, y, old32) {
                    sweep_min_z(cutter, x, y, a, b)
                        .map(|z| z as f32)
                        .filter(|&n| n < old32)
                } else {
                    None
                };
                // Read on the stock before the move, as the reference reads it: only this
                // cell's own cut changes its ray.
                let undercut = match new.map(|_| neck(cutter, x, y, a, b, old)) {
                    Some(Neck::Undercuts { top }) => Some(top),
                    _ => None,
                };
                if shank.is_some() || new.is_some() {
                    cells.push(ZCell {
                        i,
                        shank,
                        new,
                        undercut,
                    });
                }
            }
            cells
        });
        for (n, cells) in rows.into_iter().enumerate() {
            let j = j_lo + n;
            let y = g.cy(j);
            for ZCell {
                i,
                shank,
                new,
                undercut,
            } in cells
            {
                let x = g.cx(i);
                if let Some(e) = shank
                    && e > shank_excess
                {
                    shank_excess = e;
                    out.shank = Some([x, y, shank_excess]);
                }
                let Some(new32) = new else { continue };
                let k = j * g.nx + i;
                let old = self.z.top(k).map_or(f64::NEG_INFINITY, f64::from);
                let new = f64::from(new32);
                // A necked cutter's flutes under stock they do not reach the top of (#41), as
                // in the reference: the ray loses what they sweep, up to their highest top.
                if let Some(top) = undercut {
                    if self.z.cut(k, new32, top as f32, max, &mut buf).is_err() {
                        return Err(self.too_many());
                    }
                    let removed = (top - new.max(self.bottom)).max(0.0);
                    out.contact.cells += 1;
                    out.contact.removed_volume += removed * area;
                    if removed > deepest {
                        deepest = removed;
                        out.deepest = Some([x, y, new]);
                    }
                    if new32 < a.z as f32 && out.below_start.is_none() {
                        out.below_start = Some([x, y, new]);
                    }
                    if out.undercut.is_none() {
                        out.undercut = Some([x, y, new]);
                    }
                    continue;
                }
                // A box's Z ray that is still one interval from its bottom loses `old − new`,
                // as before (bit for bit). A cylinder's Z rays end at their chord, and a ray
                // that a cut at another axis split (a tunnel) loses what the cut removes.
                let whole = !self.round && self.z.single_from(k, self.bottom as f32);
                // Never more intervals than before: cutting off the top.
                let cut = self.z.cut(k, new32, f32::INFINITY, usize::MAX, &mut buf);
                let removed = if whole {
                    old - new.max(self.bottom)
                } else {
                    cut.unwrap_or(0.0)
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
                out.changed = union_rect(out.changed, Some(CellRect::cell(i, j)));
            }
        }
        out.contact.max_depth = deepest;
        // X and Y rays: every ray at or above the move's lowest tip whose row or column the
        // cutter's reach covers and that holds material there. A ray's chord does not depend on
        // the other rays, so the layers' chords are found on several cores and cut here in
        // layer order, the X rays of a layer before its Y rays.
        let z_lo = a.z.min(b.z);
        let ks = self.k_from(z_lo);
        let (x0, x1) = (a.x.min(b.x) - r, a.x.max(b.x) + r);
        let (y0, y1) = (a.y.min(b.y) - r, a.y.max(b.y) + r);
        let (ji, jh) = g.j_range(y0, y1);
        let (ii, ih) = g.i_range(x0, x1);
        let swap = |p: Vec3| Vec3::new(p.y, p.x, p.z);
        let (xr, yr) = (&self.x, &self.y);
        // A necked cutter (#41) is two convex pieces, each cutting its own chord of a ray, the
        // flutes' before the shank's, as in the reference; any other is one piece. A piece's
        // chord lies within the cutter's reach (the shank is narrower), so the reach's filters
        // hold for both.
        let pieces = necked_pieces(cutter, a, b);
        // Each piece's cut adds at most one interval to a ray.
        let extra = pieces.len().saturating_sub(1);
        let layers = par::map(self.zl.nz.saturating_sub(ks), 1, |n| {
            let k = ks + n;
            let zk = self.cz(k);
            // Only the chords that change a ray, tested on the stock before the move (a chord
            // that misses it misses it after the earlier pieces' cuts too); whether a ray could
            // pass `max` intervals.
            let mut risky = false;
            let mut keep = |rays: &Rays, n: usize, lo: f32, hi: f32| {
                let (Some(&h), Some(m)) = (rays.head.get(n), rays.more.get(n)) else {
                    return false;
                };
                let hit = ray_hit(h, m, lo, hi);
                risky |= hit && after_bound(h, m).saturating_add(extra) > max;
                hit
            };
            let mut xs: Vec<(usize, f32, f32)> = Vec::new();
            for j in in_blocks(xr, k, ji, jh, x0, x1) {
                let n = k * g.ny + j;
                if !material_near(xr, n, x0, x1) {
                    continue;
                }
                for (c, cap, pa, pb) in &pieces {
                    if let Some((lo, hi)) = line_chord_capped(c, *pa, *pb, g.cy(j), zk, *cap) {
                        let (lo, hi) = (lo as f32, hi as f32);
                        if keep(xr, n, lo, hi) {
                            xs.push((n, lo, hi));
                        }
                    }
                }
            }
            let mut ys: Vec<(usize, f32, f32)> = Vec::new();
            for i in in_blocks(yr, k, ii, ih, y0, y1) {
                let n = k * g.nx + i;
                if !material_near(yr, n, y0, y1) {
                    continue;
                }
                for (c, cap, pa, pb) in &pieces {
                    if let Some((lo, hi)) =
                        line_chord_capped(c, swap(*pa), swap(*pb), g.cx(i), zk, *cap)
                    {
                        let (lo, hi) = (lo as f32, hi as f32);
                        if keep(yr, n, lo, hi) {
                            ys.push((n, lo, hi));
                        }
                    }
                }
            }
            (xs, ys, risky)
        });
        // A ray that might pass `max` intervals stops the reference at it with the rays before
        // it cut and those after it not: such a move is cut in that order on this thread. Any
        // other cannot fail, and its layers' rays (disjoint ranges of each family) are cut on
        // several cores; the removed lengths are summed afterwards in the reference's order. A
        // ray no chord meets adds nothing.
        if layers.iter().any(|l| l.2) {
            for (xs, ys, _) in layers {
                for (n, lo, hi) in xs {
                    match self.x.cut(n, lo, hi, max, &mut buf) {
                        Ok(d) => self.side.x_mm3 += d * area,
                        Err(()) => return Err(self.too_many()),
                    }
                }
                for (n, lo, hi) in ys {
                    match self.y.cut(n, lo, hi, max, &mut buf) {
                        Ok(d) => self.side.y_mm3 += d * area,
                        Err(()) => return Err(self.too_many()),
                    }
                }
            }
            return Ok(out);
        }
        let (nx, ny) = (g.nx.max(1), g.ny.max(1));
        let (nbx, nby) = (self.x.blocks().max(1), self.y.blocks().max(1));
        let Rays {
            head: xh,
            more: xm,
            span: xsp,
            ..
        } = &mut self.x;
        let Rays {
            head: yh,
            more: ym,
            span: ysp,
            ..
        } = &mut self.y;
        let mut items: Vec<LayerCut> = xh
            .chunks_mut(ny)
            .zip(xm.chunks_mut(ny))
            .zip(yh.chunks_mut(nx).zip(ym.chunks_mut(nx)))
            .zip(xsp.chunks_mut(nbx).zip(ysp.chunks_mut(nby)))
            .skip(ks)
            .zip(layers)
            .map(|((((xh, xm), (yh, ym)), (sx, sy)), (xs, ys, _))| LayerCut {
                x: (xh, xm, xs),
                y: (yh, ym, ys),
                spans: (sx, sy),
                removed: (Vec::new(), Vec::new()),
                failed: false,
            })
            .collect();
        par::for_each_mut(&mut items, |n, item| {
            let k = ks + n;
            let mut buf = Vec::new();
            let mut cut = |head: &mut [[f32; 2]],
                           more: &mut [More],
                           rays: &[(usize, f32, f32)],
                           width: usize,
                           out: &mut Vec<f64>,
                           failed: &mut bool| {
                for &(r, lo, hi) in rays {
                    let at = r.saturating_sub(k * width);
                    match (head.get_mut(at), more.get_mut(at)) {
                        (Some(h), Some(m)) => match cut_ray(h, m, lo, hi, max, &mut buf) {
                            Ok(d) => out.push(d),
                            Err(()) => *failed = true,
                        },
                        _ => *failed = true,
                    }
                }
            };
            let LayerCut {
                x,
                y,
                spans,
                removed,
                failed,
            } = item;
            cut(x.0, x.1, &x.2, ny, &mut removed.0, failed);
            cut(y.0, y.1, &y.2, nx, &mut removed.1, failed);
            // The blocks of the rays cut (ascending within each family), measured once each.
            let refresh = |head: &[[f32; 2]],
                           more: &[More],
                           rays: &[(usize, f32, f32)],
                           width: usize,
                           span: &mut [[f32; 2]]| {
                let mut last = None;
                for &(r, _, _) in rays {
                    let b = r.saturating_sub(k * width) / BLOCK;
                    if last != Some(b) {
                        if let Some(s) = span.get_mut(b) {
                            *s = block_span(head, more, b);
                        }
                        last = Some(b);
                    }
                }
            };
            refresh(x.0, x.1, &x.2, ny, spans.0);
            refresh(y.0, y.1, &y.2, nx, spans.1);
        });
        let mut failed = false;
        for item in &items {
            failed |= item.failed;
            for d in &item.removed.0 {
                self.side.x_mm3 += d * area;
            }
            for d in &item.removed.1 {
                self.side.y_mm3 += d * area;
            }
        }
        if failed {
            return Err(self.too_many());
        }
        Ok(out)
    }

    /// [`TriDexel::cut`] as the plain loops over every Z ray of the move's box and every X and Y
    /// ray of its rows, columns and layers, on one thread (oracle.md §3, "slow and simple"): the
    /// reference the tests hold `cut` to, bit for bit.
    pub fn cut_reference(
        &mut self,
        cutter: &CutterShape,
        seg: &PoseSegment,
        grow: f64,
    ) -> Result<FeedContact, Unsupported> {
        if require_z(seg).is_err() {
            return self.cut_tilted(cutter, seg, grow);
        }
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
                let Some(z) = sweep_min_z(cutter, x, y, a, b) else {
                    continue;
                };
                let new32 = z as f32;
                if new32 >= old32 {
                    continue;
                }
                let new = f64::from(new32);
                // A necked cutter's flutes under stock they do not reach the top of (#41): the
                // ray loses what they sweep, up to their highest top, and keeps the stock above.
                // The observations are the heightmap's, which keeps the column's height.
                if let Neck::Undercuts { top } = neck(cutter, x, y, a, b, old) {
                    let max = self.max_intervals;
                    if self.z.cut(k, new32, top as f32, max, &mut buf).is_err() {
                        return Err(self.too_many());
                    }
                    let removed = (top - new.max(self.bottom)).max(0.0);
                    out.contact.cells += 1;
                    out.contact.removed_volume += removed * area;
                    if removed > deepest {
                        deepest = removed;
                        out.deepest = Some([x, y, new]);
                    }
                    if new32 < a.z as f32 && out.below_start.is_none() {
                        out.below_start = Some([x, y, new]);
                    }
                    if out.undercut.is_none() {
                        out.undercut = Some([x, y, new]);
                    }
                    continue;
                }
                // A box's Z ray that is still one interval from its bottom loses `old − new`,
                // as before (bit for bit). A cylinder's Z rays end at their chord, and a ray
                // that a cut at another axis split (a tunnel) loses what the cut removes.
                let whole = !self.round && self.z.single_from(k, self.bottom as f32);
                // Never more intervals than before: cutting off the top.
                let cut = self.z.cut(k, new32, f32::INFINITY, usize::MAX, &mut buf);
                let removed = if whole {
                    old - new.max(self.bottom)
                } else {
                    cut.unwrap_or(0.0)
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
        // A necked cutter (#41) is two convex pieces: its flutes, cut off at their length, and
        // the shank's column from their top up. Any other is one piece reaching up without end.
        let pieces = necked_pieces(cutter, a, b);
        for k in ks..self.zl.nz {
            let zk = self.cz(k);
            for j in ji..jh {
                let n = k * g.ny + j;
                if !overlaps(&self.x, n, x0, x1) {
                    continue;
                }
                for (c, cap, pa, pb) in &pieces {
                    let Some((lo, hi)) = line_chord_capped(c, *pa, *pb, g.cy(j), zk, *cap) else {
                        continue;
                    };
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
                for (c, cap, pa, pb) in &pieces {
                    let Some((lo, hi)) =
                        line_chord_capped(c, swap(*pa), swap(*pb), g.cx(i), zk, *cap)
                    else {
                        continue;
                    };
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

    /// The box of the stock whose rays [`TriDexel::cut`] may change along `seg`: the cutter's
    /// reach, unbounded along the tool axis and clipped to the stock's box, as both cut paths
    /// walk it (review of #609, B1). `None` when it misses the stock.
    pub(crate) fn cut_reach(
        &self,
        cutter: &CutterShape,
        seg: &PoseSegment,
        grow: f64,
    ) -> Option<(Vec3, Vec3)> {
        let u = seg.from.axis.get();
        let (lo, hi) = self.reach(&[seg.from.p, seg.to.p], u, cut_radius(cutter, grow));
        (lo.x <= hi.x && lo.y <= hi.y && lo.z <= hi.z).then_some((lo, hi))
    }

    /// The box of the stock that a cutter of radius `r` with the axis `u` can reach while its
    /// tip moves through the points `pts`: every point within `r` across `u` of a tip, from the
    /// tip along `+u` without end, clipped to the stock's box.
    fn reach(&self, pts: &[Vec3], u: Vec3, r: f64) -> (Vec3, Vec3) {
        let comp = |v: Vec3, i: usize| match i {
            0 => v.x,
            1 => v.y,
            _ => v.z,
        };
        let mut lo = [0.0f64; 3];
        let mut hi = [0.0f64; 3];
        for (i, (l, h)) in lo.iter_mut().zip(hi.iter_mut()).enumerate() {
            let ui = comp(u, i);
            // A disc of radius r across u reaches r·√(1 − uᵢ²) along axis i.
            let across = r * (1.0 - ui * ui).max(0.0).sqrt();
            let tmin = pts
                .iter()
                .map(|&p| comp(p, i))
                .fold(f64::INFINITY, f64::min);
            let tmax = pts
                .iter()
                .map(|&p| comp(p, i))
                .fold(f64::NEG_INFINITY, f64::max);
            *l = if ui < 0.0 {
                f64::NEG_INFINITY
            } else {
                tmin - across
            };
            *h = if ui > 0.0 {
                f64::INFINITY
            } else {
                tmax + across
            };
            *l = l.max(comp(self.lo, i));
            *h = h.min(comp(self.hi, i));
        }
        (
            Vec3::new(lo[0], lo[1], lo[2]),
            Vec3::new(hi[0], hi[1], hi[2]),
        )
    }

    /// The rays within the box `[bl, bh]` as (family, index): the Z rays, then per layer the X
    /// and Y rays. The iterator holds copies of the ranges, not the model, so a caller may cut
    /// while it walks them; nothing is collected (review of #601, N5).
    fn ray_indices(&self, bl: Vec3, bh: Vec3) -> impl Iterator<Item = (usize, usize)> + use<> {
        let g = self.grid;
        let ok = bl.x <= bh.x && bl.y <= bh.y && bl.z <= bh.z;
        let (i0, i1) = if ok { g.i_range(bl.x, bh.x) } else { (0, 0) };
        let (j0, j1) = if ok { g.j_range(bl.y, bh.y) } else { (0, 0) };
        let (k0, k1) = if ok {
            (
                self.k_from(bl.z),
                self.k_from(bh.z).saturating_add(1).min(self.zl.nz),
            )
        } else {
            (0, 0)
        };
        let (nx, ny) = (g.nx, g.ny);
        let z = (j0..j1).flat_map(move |j| (i0..i1).map(move |i| (0usize, j * nx + i)));
        let xy = (k0..k1).flat_map(move |k| {
            (j0..j1)
                .map(move |j| (1usize, k * ny + j))
                .chain((i0..i1).map(move |i| (2usize, k * nx + i)))
        });
        z.chain(xy)
    }

    /// Ray `n` of family `fam` (0: Z, 1: X, 2: Y) over the stock's extent.
    fn ray_of(&self, fam: usize, n: usize) -> Ray {
        let g = self.grid;
        let (lo, hi) = (self.lo, self.hi);
        let (nx, ny) = (g.nx.max(1), g.ny.max(1));
        match fam {
            0 => Ray {
                o: Vec3::new(g.cx(n % nx), g.cy(n / nx), 0.0),
                d: Vec3::new(0.0, 0.0, 1.0),
                lo: lo.z,
                hi: hi.z,
            },
            1 => Ray {
                o: Vec3::new(0.0, g.cy(n % ny), self.cz(n / ny)),
                d: Vec3::new(1.0, 0.0, 0.0),
                lo: lo.x,
                hi: hi.x,
            },
            _ => Ray {
                o: Vec3::new(g.cx(n % nx), 0.0, self.cz(n / nx)),
                d: Vec3::new(0.0, 1.0, 0.0),
                lo: lo.y,
                hi: hi.y,
            },
        }
    }

    /// Every ray with material at the start (M6.8): its family (0 Z, 1 X, 2 Y), the ray, the
    /// material it held at the start of `shape` (the stock this model was built for) and the
    /// material it holds now, both sorted along it.
    pub(crate) fn each_material(
        &self,
        shape: &StockShape,
        mut f: impl FnMut(usize, &Ray, [f32; 2], &[[f32; 2]]),
    ) {
        let (lo, hi) = (self.lo, self.hi);
        let mut now: Vec<[f32; 2]> = Vec::new();
        // No list of the rays (review of #601, N5): each is rebuilt from its index.
        for (fam, n) in self.ray_indices(lo, hi) {
            let ray = self.ray_of(fam, n);
            let start = start_span(shape, lo, hi, ray.d, ray.o);
            if start[0] > start[1] {
                continue;
            }
            let rays = match fam {
                0 => &self.z,
                1 => &self.x,
                _ => &self.y,
            };
            rays.read(n, &mut now);
            f(fam, &ray, start, &now);
        }
    }

    fn family(&mut self, fam: usize) -> &mut Rays {
        match fam {
            0 => &mut self.z,
            1 => &mut self.x,
            _ => &mut self.y,
        }
    }

    /// A feed move at a fixed tool axis other than +Z (M6.7, module docs and
    /// `crate::tilted`): every ray in the three directions loses the cutter's chord, and the
    /// order-dependent observations are those of the +Z path measured along the tool axis `u`
    /// instead of Z (at `u = +Z` they are the +Z path's):
    /// - removed volume, cells and changed cells on the Z rays, as the +Z path counts them;
    /// - deepest: the longest removed piece of a ray, times the cosine of its direction to `u`
    ///   (at +Z a Z ray's lowering), at the piece's end lowest along `u`;
    /// - below start: removed material lower along `u` than the tip at the move's start;
    /// - shank: the shank (radius `shank + grow` from `tip + (flute − grow)·u`) swept the same
    ///   way, against the material before the move; the excess is the material's height along
    ///   `u` above the shank's lowest start.
    fn cut_tilted(
        &mut self,
        cutter: &CutterShape,
        seg: &PoseSegment,
        grow: f64,
    ) -> Result<FeedContact, Unsupported> {
        if seg.from.axis != seg.to.axis {
            return Err(Unsupported {
                code: crate::code::UNSUPPORTED_AXIS_MODE,
                message: "a tool axis that turns during a move (roadmap M7.6)".to_owned(),
            });
        }
        let u = seg.from.axis.get();
        let (a, b) = (seg.from.p, seg.to.p);
        let grow = if grow.is_finite() { grow.max(0.0) } else { 0.0 };
        let rs = cutter.shank_radius() + grow;
        let shank = CutterShape::Flat {
            radius: rs,
            flute_length: f64::INFINITY,
            shank_radius: rs,
        };
        let lift = u * (cutter.flute_length() - grow);
        let (sa, sb) = (a + lift, b + lift);
        let shank_low = sa.dot(u).min(sb.dot(u));
        let start = a.dot(u);
        let g = self.grid;
        let area = g.cell * g.cell;
        let (bl, bh) = self.reach(&[a, b], u, cut_radius(cutter, grow));
        let pieces = necked_pieces_along(cutter, u, a, b);
        let mut out = FeedContact::default();
        let mut deepest = 0.0f64;
        let mut shank_excess = 0.0f64;
        let mut buf: Vec<[f32; 2]> = Vec::new();
        let max = self.max_intervals;
        // The chords are geometry alone (the cutter, the move, the ray), and the searches that
        // find them are most of a tilted sweep's time (M7.21): they run on every core
        // (`par::map`, in ray order), and the rays are then read and cut in that order on this
        // thread exactly as one ray after the other, so the result is the same on any number of
        // threads. A ray without material needs no chord.
        let rays_in: Vec<(usize, usize)> = self.ray_indices(bl, bh).collect();
        let this = &*self;
        let chords = par::map(rays_in.len(), RAYS_PER_ITEM, |k| {
            let &(fam, n) = rays_in.get(k)?;
            let fam_rays = match fam {
                0 => &this.z,
                1 => &this.x,
                _ => &this.y,
            };
            if fam_rays.top(n).is_none() && fam_rays.rest(n).is_empty() {
                return None;
            }
            let ray = this.ray_of(fam, n);
            let shank_chord = tilted::chord(&shank, u, sa, sb, &ray, T_ACCURACY_MM);
            let piece_chords: Vec<Option<(f64, f64)>> = pieces
                .iter()
                .map(|(c, cap, pa, pb)| {
                    tilted::chord_capped(c, u, *pa, *pb, &ray, *cap, T_ACCURACY_MM)
                })
                .collect();
            Some((shank_chord, piece_chords))
        });
        for (&(fam, n), chord) in rays_in.iter().zip(chords) {
            let ray = self.ray_of(fam, n);
            let rays = self.family(fam);
            rays.read(n, &mut buf);
            if buf.is_empty() {
                continue;
            }
            let Some((shank_chord, piece_chords)) = chord else {
                return Err(Unsupported {
                    code: crate::code::INVALID_INPUT,
                    message: "a ray with material had no chord computed (internal)".to_owned(),
                });
            };
            if let Some((l, h)) = shank_chord {
                for &[m0, m1] in &buf {
                    let Some((p, q)) = shank_overlap(m0, m1, l, h) else {
                        continue;
                    };
                    // The higher end along u of the overlap.
                    let top = ray.at(p).dot(u).max(ray.at(q).dot(u));
                    if top - shank_low > shank_excess {
                        shank_excess = top - shank_low;
                        let w = if ray.at(p).dot(u) >= ray.at(q).dot(u) {
                            p
                        } else {
                            q
                        };
                        let pt = ray.at(w);
                        out.shank = Some([pt.x, pt.y, shank_excess]);
                    }
                }
            }
            // A necked cutter (#41) is two convex pieces along u, as on the +Z path.
            let mut removed = 0.0;
            for chord in &piece_chords {
                let Some((l, h)) = *chord else {
                    continue;
                };
                let du = ray.d.dot(u).abs();
                for &[m0, m1] in &buf {
                    let (p, q) = (f64::from(m0).max(l), f64::from(m1).min(h));
                    if p >= q {
                        continue;
                    }
                    let low = if ray.at(p).dot(u) <= ray.at(q).dot(u) {
                        p
                    } else {
                        q
                    };
                    let lp = ray.at(low);
                    if (q - p) * du > deepest {
                        deepest = (q - p) * du;
                        out.deepest = Some([lp.x, lp.y, lp.z]);
                    }
                    if lp.dot(u) < start && out.below_start.is_none() {
                        out.below_start = Some([lp.x, lp.y, lp.z]);
                    }
                }
                let rays = self.family(fam);
                match rays.cut(n, l as f32, h as f32, max, &mut buf) {
                    Ok(d) => removed += d,
                    Err(()) => return Err(self.too_many()),
                }
                // The next piece sees the ray as this one left it.
                self.family(fam).read(n, &mut buf);
            }
            if removed > 0.0 {
                match fam {
                    0 => {
                        out.contact.cells += 1;
                        out.contact.removed_volume += removed * area;
                        let (i, j) = (n % g.nx, n / g.nx);
                        out.changed = union_rect(out.changed, Some(CellRect::cell(i, j)));
                    }
                    1 => self.side.x_mm3 += removed * area,
                    _ => self.side.y_mm3 += removed * area,
                }
            }
        }
        out.contact.max_depth = deepest;
        Ok(out)
    }

    /// The holder and shank pieces (M6.9, [`crate::holder`]) against the stock as it stands,
    /// while the tip moves from `a` to `b` at the fixed axis `u` (a unit vector): the deepest
    /// point of any material interval inside a swept piece by more than `noise`, as
    /// `(depth, point, piece index)`. The pieces do not cut, so nothing changes. An interval is
    /// skipped when its heights along `u` miss the piece's range over the move or its distance
    /// across `u` from the tip's path exceeds the piece's larger radius; the rest are measured
    /// exactly ([`crate::holder::Frustum::segment_depth`]).
    pub(crate) fn probe_pieces(
        &self,
        pieces: &[crate::holder::Frustum],
        u: Vec3,
        a: Vec3,
        b: Vec3,
        noise: f64,
    ) -> Option<(f64, Vec3, usize)> {
        let flat = |p: Vec3| p - u * p.dot(u);
        let (ta, tb) = (a.dot(u), b.dot(u));
        let mut best: Option<(f64, Vec3, usize)> = None;
        let mut buf: Vec<[f32; 2]> = Vec::new();
        for (i, f) in pieces.iter().enumerate() {
            let r = f.rmax();
            let pts = [a + u * f.z0, b + u * f.z0, a + u * f.z1, b + u * f.z1];
            let (bl, bh) = self.reach_bounded(&pts, u, r);
            // No list of the rays (M6.7's review, N5): each is rebuilt from its index.
            for (fam, n) in self.ray_indices(bl, bh) {
                let ray = self.ray_of(fam, n);
                let fam_rays = match fam {
                    0 => &self.z,
                    1 => &self.x,
                    _ => &self.y,
                };
                fam_rays.read(n, &mut buf);
                for &[m0, m1] in &buf {
                    let (p, q) = (ray.at(f64::from(m0)), ray.at(f64::from(m1)));
                    let (hp, hq) = (p.dot(u), q.dot(u));
                    if hp.max(hq) - ta.min(tb) < f.z0 || hp.min(hq) - ta.max(tb) > f.z1 {
                        continue;
                    }
                    if tilted::segment_distance(flat(a), flat(b), flat(p), flat(q)) > r {
                        continue;
                    }
                    let (d, at) = f.segment_depth(u, a, b, p, q);
                    if d > noise && best.is_none_or(|w| d > w.0) {
                        best = Some((d, at, i));
                    }
                }
            }
        }
        best
    }

    /// [`TriDexel::probe_pieces`] for a rapid whose tip may be anywhere in the box with the
    /// corners `corners` (the box its machine axes span, M6.8): each piece taken as the cylinder
    /// of its larger radius, from its bottom over the box's lowest point along `u` to its top
    /// over the highest, around the box's outline across `u`. That holds the piece at every tip
    /// in the box, so it can only over-report, by at most the piece's taper. The depth of a point
    /// is its distance to the nearest face of that solid: concave along a material interval.
    pub(crate) fn probe_pieces_box(
        &self,
        pieces: &[crate::holder::Frustum],
        u: Vec3,
        corners: &[Vec3],
        noise: f64,
    ) -> Option<(f64, Vec3, usize)> {
        let flat = |p: Vec3| p - u * p.dot(u);
        let fc: Vec<Vec3> = corners.iter().map(|&p| flat(p)).collect();
        let inside = hull_contains(&fc, u);
        let across = |q: Vec3| -> f64 {
            let fq = flat(q);
            if inside(fq) {
                return 0.0;
            }
            let mut d = f64::INFINITY;
            for (i, &p) in fc.iter().enumerate() {
                for &s in fc.iter().skip(i + 1) {
                    d = d.min(tilted::segment_distance(p, s, fq, fq));
                }
            }
            d
        };
        let lo = corners
            .iter()
            .map(|p| p.dot(u))
            .fold(f64::INFINITY, f64::min);
        let hi = corners
            .iter()
            .map(|p| p.dot(u))
            .fold(f64::NEG_INFINITY, f64::max);
        let mut best: Option<(f64, Vec3, usize)> = None;
        let mut buf: Vec<[f32; 2]> = Vec::new();
        for (i, f) in pieces.iter().enumerate() {
            let r = f.rmax();
            let (h0, h1) = (lo + f.z0, hi + f.z1);
            let pts: Vec<Vec3> = corners
                .iter()
                .flat_map(|&c| [c + u * f.z0, c + u * f.z1])
                .collect();
            let (bl, bh) = self.reach_bounded(&pts, u, r);
            // No list of the rays (M6.7's review, N5): each is rebuilt from its index.
            for (fam, n) in self.ray_indices(bl, bh) {
                let ray = self.ray_of(fam, n);
                let fam_rays = match fam {
                    0 => &self.z,
                    1 => &self.x,
                    _ => &self.y,
                };
                fam_rays.read(n, &mut buf);
                for &[m0, m1] in &buf {
                    let (p, q) = (ray.at(f64::from(m0)), ray.at(f64::from(m1)));
                    let depth = |s: f64| {
                        let x = p + (q - p) * s;
                        let h = x.dot(u);
                        (h - h0).min(h1 - h).min(r - across(x))
                    };
                    let (s, d) = crate::holder::max_concave(&depth, (q - p).length());
                    if d > noise && best.is_none_or(|w| d > w.0) {
                        best = Some((d, p + (q - p) * s, i));
                    }
                }
            }
        }
        best
    }

    /// [`TriDexel::reach`] for a bounded solid: every point within `r` across `u` of the points
    /// `pts`, clipped to the stock's box.
    fn reach_bounded(&self, pts: &[Vec3], u: Vec3, r: f64) -> (Vec3, Vec3) {
        let mut lo = Vec3::new(f64::INFINITY, f64::INFINITY, f64::INFINITY);
        let mut hi = Vec3::new(f64::NEG_INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
        let across = |ui: f64| r * (1.0 - ui * ui).max(0.0).sqrt();
        let e = Vec3::new(across(u.x), across(u.y), across(u.z));
        for &p in pts {
            lo = Vec3::new(
                lo.x.min(p.x - e.x),
                lo.y.min(p.y - e.y),
                lo.z.min(p.z - e.z),
            );
            hi = Vec3::new(
                hi.x.max(p.x + e.x),
                hi.y.max(p.y + e.y),
                hi.z.max(p.z + e.z),
            );
        }
        (
            Vec3::new(
                lo.x.max(self.lo.x),
                lo.y.max(self.lo.y),
                lo.z.max(self.lo.z),
            ),
            Vec3::new(
                hi.x.min(self.hi.x),
                hi.y.min(self.hi.y),
                hi.z.min(self.hi.z),
            ),
        )
    }

    /// Rapid contact at any fixed tool axis (M6.7): the controller moves its linear axes
    /// independently, so the tip may be anywhere in the box the move spans in machine
    /// coordinates, whose axes in the workpiece frame are `frame` (unit vectors; at a fixed
    /// rotary angle a turned box). As the +Z path, conservatively: the tool's cylinder of
    /// `radius` (and the shank's of `shank_radius` from `flute_length` up) over that box's
    /// outline across `u`, from the box's lowest point along `u` up. Stock reaching more than
    /// `noise` into it along `u`, and further across `u` than the rounding of its ray's ends
    /// ([`touch`]; #140: a wall the tool cut ends on the footprint's edge), is contact; the
    /// penetration is its height along `u` above the tool's bottom there (the shank's above the
    /// flutes).
    pub fn rapid_contact_frame(
        &self,
        cutter: &CutterShape,
        seg: &PoseSegment,
        frame: [Vec3; 3],
        noise: f64,
    ) -> Result<RapidContact, Unsupported> {
        if seg.from.axis != seg.to.axis {
            return Err(Unsupported {
                code: crate::code::UNSUPPORTED_AXIS_MODE,
                message: "a tool axis that turns during a rapid (roadmap M7.6)".to_owned(),
            });
        }
        // The machine's axes in the workpiece frame, from the forward kinematics: finite and
        // orthonormal within its rounding (review of #601, N4). Any other frame would turn the
        // box into one that misses the stock: an error, never a silent pass.
        let ortho = (0..3).all(|i| {
            (0..3).all(|j| {
                let (Some(fi), Some(fj)) = (frame.get(i), frame.get(j)) else {
                    return false;
                };
                let want = if i == j { 1.0 } else { 0.0 };
                fi.is_finite() && (fi.dot(*fj) - want).abs() <= FRAME_ROUNDING
            })
        });
        if !ortho {
            return Err(Unsupported {
                code: crate::code::INVALID_INPUT,
                message: "the machine's axes at a rapid are not a finite orthonormal frame"
                    .to_owned(),
            });
        }
        let u = seg.from.axis.get();
        let (a, b) = (seg.from.p, seg.to.p);
        let c = [
            (b - a).dot(frame[0]),
            (b - a).dot(frame[1]),
            (b - a).dot(frame[2]),
        ];
        let corners: Vec<Vec3> = (0..8)
            .map(|m| {
                let pick = |bit: usize, k: usize| {
                    if m & bit == 0 {
                        0.0
                    } else {
                        c.get(k).copied().unwrap_or(0.0)
                    }
                };
                a + frame[0] * pick(1, 0) + frame[1] * pick(2, 1) + frame[2] * pick(4, 2)
            })
            .collect();
        let zl = corners
            .iter()
            .map(|p| p.dot(u))
            .fold(f64::INFINITY, f64::min);
        let (r, fl, rs) = (
            cutter.radius(),
            cutter.flute_length(),
            cutter.shank_radius(),
        );
        // The box's outline across u, as segments: every pair of corners (the outline's edges
        // are among them, and the distance to the outline is the least over them, or 0 inside).
        let flat = |p: Vec3| p - u * p.dot(u);
        let fc: Vec<Vec3> = corners.iter().map(|&p| flat(p)).collect();
        let inside = hull_contains(&fc, u);
        let dist = |q: Vec3| -> f64 {
            let fq = flat(q);
            if inside(fq) {
                return 0.0;
            }
            let mut d = f64::INFINITY;
            for (i, &p) in fc.iter().enumerate() {
                for &s in fc.iter().skip(i + 1) {
                    d = d.min(tilted::segment_distance(p, s, fq, fq));
                }
            }
            d
        };
        let mut out = RapidContact::default();
        let mut worst = 0.0f64;
        let mut buf: Vec<[f32; 2]> = Vec::new();
        let (bl, bh) = self.reach(&corners, u, r.max(rs));
        for (fam, n) in self.ray_indices(bl, bh) {
            let ray = self.ray_of(fam, n);
            let fam_rays = match fam {
                0 => &self.z,
                1 => &self.x,
                _ => &self.y,
            };
            fam_rays.read(n, &mut buf);
            let mut pen_ray = f64::NEG_INFINITY;
            let mut at = None;
            for &[m0, m1] in &buf {
                // Along the material: the distance across u is convex, the height affine.
                for (reach, floor) in [(r, zl), (rs, zl + fl)] {
                    // Only the material more than `noise` above the floor can reach into the
                    // tool: the stretch of the ray where its height along u passes it.
                    let Some((p, q)) =
                        above_floor(&ray, f64::from(m0), f64::from(m1), u, floor + noise)
                    else {
                        continue;
                    };
                    let dfun = |s: f64| dist(ray.at(s)) - reach;
                    let sm = tilted::golden(p, q, 1.0, T_ACCURACY_MM, &dfun);
                    let best = [p, q, sm]
                        .into_iter()
                        .min_by(|x, y| dfun(*x).total_cmp(&dfun(*y)))
                        .unwrap_or(sm);
                    // Material that reaches no further across u into the tool's footprint than
                    // [`touch`] only touches it (#140): a wall the tool cut ends on the
                    // footprint's edge, within the rounding of its ray's ends, as the heightmap's
                    // cells beside the tool carry the height its cut left them. Across u the
                    // distance changes no faster than along the ray, so stock reaching further
                    // in is still contact. On a ray along u the distance across it is exact, and
                    // `touch` there is an allowance of its own (about 1e-5 mm), not rounding.
                    if -dfun(best) <= touch(m0, m1, p, q) {
                        continue;
                    }
                    let l = if dfun(p) <= 0.0 {
                        p
                    } else {
                        tilted::bisect(p, best, 1.0, T_ACCURACY_MM, &|s| dfun(s) <= 0.0)
                    };
                    let h = if dfun(q) <= 0.0 {
                        q
                    } else {
                        tilted::bisect(q, best, 1.0, T_ACCURACY_MM, &|s| dfun(s) <= 0.0)
                    };
                    for s in [l, h] {
                        let pen = ray.at(s).dot(u) - floor;
                        if pen > noise && pen > pen_ray {
                            pen_ray = pen;
                            at = Some(ray.at(s));
                        }
                    }
                }
            }
            if let Some(p) = at {
                out.cells += 1;
                if pen_ray > worst {
                    worst = pen_ray;
                    out.worst = Some([p.x, p.y, pen_ray]);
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
                let Some(h32) = self.z.top(j * g.nx + i) else {
                    continue;
                };
                let h = f64::from(h32);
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

    /// The stock's top `z` (the box's).
    pub fn stock_top(&self) -> f64 {
        self.top
    }
}

/// The material a ray `o + s·d` (`d` a lattice direction) holds at the start: the stock box
/// `[min, max]`'s extent along it, or its chord through the cylinder.
fn start_span(shape: &StockShape, min: Vec3, max: Vec3, d: Vec3, o: Vec3) -> [f32; 2] {
    match *shape {
        StockShape::Box { .. } => {
            let inside = |v: f64, a: f64, b: f64| (a..=b).contains(&v);
            if d.z != 0.0 {
                if inside(o.x, min.x, max.x) && inside(o.y, min.y, max.y) {
                    return [min.z as f32, max.z as f32];
                }
            } else if d.x != 0.0 {
                if inside(o.y, min.y, max.y) && inside(o.z, min.z, max.z) {
                    return [min.x as f32, max.x as f32];
                }
            } else if inside(o.x, min.x, max.x) && inside(o.z, min.z, max.z) {
                return [min.y as f32, max.y as f32];
            }
            EMPTY
        }
        StockShape::Cylinder {
            base,
            axis,
            radius,
            length,
        } => tilted::line_cylinder(o, d, base, axis.get(), radius, length)
            .map_or(EMPTY, |(a, b)| [a as f32, b as f32]),
    }
}

/// The bounding box of the stock: the heightmap's checks for a box; for a cylinder (M6.7) a
/// finite base and axis, a radius and length above 0, and the box of its two end discs.
fn stock_box(shape: &StockShape) -> Result<(Vec3, Vec3), Unsupported> {
    match *shape {
        StockShape::Box { .. } => rows(shape),
        StockShape::Cylinder {
            base,
            axis,
            radius,
            length,
        } => {
            if !(base.is_finite()
                && radius.is_finite()
                && radius > 0.0
                && length.is_finite()
                && length > 0.0)
            {
                return Err(Unsupported {
                    code: crate::code::INVALID_INPUT,
                    message: format!(
                        "cylinder stock needs a finite base, radius and length above 0, not radius {radius}, length {length}"
                    ),
                });
            }
            let a = axis.get();
            let end = base + a * length;
            // A disc of radius r across the axis a reaches r·√(1 − aᵢ²) along axis i.
            let ext = |c: f64| radius * (1.0 - c * c).max(0.0).sqrt();
            let e = Vec3::new(ext(a.x), ext(a.y), ext(a.z));
            Ok((base.min(end) - e, base.max(end) + e))
        }
    }
}

/// The stretch of a ray's material `[p, q]` whose height along `u` passes `floor` (the height
/// is affine along the ray), or `None` when none does.
fn above_floor(ray: &Ray, p: f64, q: f64, u: Vec3, floor: f64) -> Option<(f64, f64)> {
    let (h0, slope) = (ray.o.dot(u) - floor, ray.d.dot(u));
    let (p, q) = if slope == 0.0 {
        if h0 <= 0.0 {
            return None;
        }
        (p, q)
    } else {
        // The height passes the floor past `s`, upward along the ray or downward.
        let s = -h0 / slope;
        if slope > 0.0 {
            (p.max(s), q)
        } else {
            (p, q.min(s))
        }
    };
    (p <= q && p.is_finite() && q.is_finite()).then_some((p, q))
}

/// Whether a point across `u` lies in the convex hull of `pts` (all across `u`): on the inner
/// side of every edge of the hull, tested as the points' extreme sides.
fn hull_contains(pts: &[Vec3], u: Vec3) -> impl Fn(Vec3) -> bool + '_ {
    // A hull without area across u (a rapid along u, or none) holds no point: the distance to
    // its edges decides alone.
    let has_area = pts.iter().enumerate().any(|(i, &p)| {
        pts.iter().skip(i + 1).any(|&s| {
            let nrm = u.cross(s - p);
            pts.iter().any(|&x| (x - p).dot(nrm).abs() > 1e-9)
        })
    });
    move |q: Vec3| {
        if !has_area {
            return false;
        }
        // q is inside the hull iff no plane through q along u has all the points strictly on
        // one side; tested against every edge direction of the point set.
        for (i, &p) in pts.iter().enumerate() {
            for &s in pts.iter().skip(i + 1) {
                let e = s - p;
                let nrm = u.cross(e);
                if nrm.length() == 0.0 {
                    continue;
                }
                let side = |x: Vec3| (x - p).dot(nrm);
                let all_pos = pts.iter().all(|&x| side(x) >= -1e-12);
                let all_neg = pts.iter().all(|&x| side(x) <= 1e-12);
                if (all_pos && side(q) < -1e-12) || (all_neg && side(q) > 1e-12) {
                    return false;
                }
            }
        }
        true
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

/// The rays `from..to` of layer `k` whose block's span meets the reach `[lo, hi]` widened as
/// [`material_near`] widens it: a superset of the rays it passes.
fn in_blocks(
    rays: &Rays,
    k: usize,
    from: usize,
    to: usize,
    lo: f64,
    hi: f64,
) -> impl Iterator<Item = usize> + '_ {
    let (lo, hi) = near_bounds(lo, hi);
    let nb = rays.blocks();
    let blocks = if from < to {
        from / BLOCK..(to - 1) / BLOCK + 1
    } else {
        0..0
    };
    blocks
        .filter(move |&bi| {
            let b = k.saturating_mul(nb).saturating_add(bi);
            rays.span
                .get(b)
                .is_none_or(|s| f64::from(s[1]) > lo && f64::from(s[0]) < hi)
        })
        .flat_map(move |bi| {
            let start = bi.saturating_mul(BLOCK);
            start.max(from)..start.saturating_add(BLOCK).min(to)
        })
}

/// Whether ray `n` may lose material to a chord within the cutter's reach `[lo, hi]` along it:
/// [`overlaps`], and one of its intervals meets `[lo, hi]` widened on each side by twice the
/// f32 spacing there plus ten times [`CHORD_END_MM`]. A chord lies within the reach (the
/// section radius never passes the cutter's radius) up to its search's accuracy
/// ([`CHORD_END_MM`]) and its rounding to f32 (half the spacing), so a ray this rejects loses
/// nothing to it: a gap in the material (a slot already cut) costs no chord.
fn material_near(rays: &Rays, n: usize, lo: f64, hi: f64) -> bool {
    if !overlaps(rays, n, lo, hi) {
        return false;
    }
    let (lo, hi) = near_bounds(lo, hi);
    let meets = |iv: &[f32; 2]| f64::from(iv[1]) > lo && f64::from(iv[0]) < hi;
    let Some(h) = rays.head.get(n) else {
        return false;
    };
    if meets(h) {
        return true;
    }
    let rest = rays.rest(n);
    rest.get(rest.partition_point(|iv| f64::from(iv[1]) <= lo))
        .is_some_and(meets)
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
    line_chord_capped(c, a, b, y0, z0, f64::INFINITY)
}

/// [`line_chord`] for the cutter cut off `cap` above its tip (a necked tool's flutes, #41): the
/// cutter and the half-space below its cap are both convex, so the move sweeps a convex solid
/// still, and the stretch of the move whose tip lies within `cap` below the line is one
/// interval. An infinite `cap` is [`line_chord`] itself.
pub fn line_chord_capped(
    c: &CutterShape,
    a: Vec3,
    b: Vec3,
    y0: f64,
    z0: f64,
    cap: f64,
) -> Option<(f64, f64)> {
    let (ex, ey, ez) = (b.x - a.x, b.y - a.y, b.z - a.z);
    let len = (ex * ex + ey * ey + ez * ez).sqrt();
    if !len.is_finite() {
        return None;
    }
    // The stretch of the move with its tip at or below the line, and no more than `cap`
    // below it.
    let (mut t0, mut t1) = (0.0f64, 1.0f64);
    if ez == 0.0 {
        if a.z > z0 || a.z < z0 - cap {
            return None;
        }
    } else {
        let tz = (z0 - a.z) / ez;
        if ez > 0.0 {
            t1 = t1.min(tz);
        } else {
            t0 = t0.max(tz);
        }
        if cap.is_finite() {
            let tc = (z0 - cap - a.z) / ez;
            if ez > 0.0 {
                t0 = t0.max(tc);
            } else {
                t1 = t1.min(tc);
            }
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

/// The chords of `x` that the tool sweeps on the line `y = y0, z = z0` while its tip moves
/// from `a` to `b` at +Z: [`line_chord`] for a cutter reaching up without end, one chord per
/// piece for a necked one (#41, [`necked_pieces`]).
pub(crate) fn tool_chords(c: &CutterShape, a: Vec3, b: Vec3, y0: f64, z0: f64) -> Vec<(f64, f64)> {
    necked_pieces(c, a, b)
        .iter()
        .filter_map(|(p, cap, pa, pb)| line_chord_capped(p, *pa, *pb, y0, z0, *cap))
        .collect()
}

/// The convex pieces a feed move sweeps, as `(shape, cap above its tip, tip at the start, tip at
/// the end)`: a cutter whose shank is at least as wide as itself is one piece reaching up without
/// end (module docs); a necked one (#41) is its flutes, cut off at their length, and its shank,
/// a flat column of the shank's radius from the flutes' top up.
fn necked_pieces(cutter: &CutterShape, a: Vec3, b: Vec3) -> Vec<(CutterShape, f64, Vec3, Vec3)> {
    necked_pieces_along(cutter, Vec3::new(0.0, 0.0, 1.0), a, b)
}

/// [`necked_pieces`] for the tool axis `u` (a unit vector): the shank's column starts
/// `flute_length` along `u` from the tip.
fn necked_pieces_along(
    cutter: &CutterShape,
    u: Vec3,
    a: Vec3,
    b: Vec3,
) -> Vec<(CutterShape, f64, Vec3, Vec3)> {
    let (rs, fl) = (cutter.shank_radius(), cutter.flute_length());
    if rs.partial_cmp(&cutter.radius()) != Some(std::cmp::Ordering::Less) {
        return vec![(*cutter, f64::INFINITY, a, b)];
    }
    let shank = CutterShape::Flat {
        radius: rs,
        flute_length: f64::INFINITY,
        shank_radius: rs,
    };
    let up = u * fl;
    vec![(*cutter, fl, a, b), (shank, f64::INFINITY, a + up, b + up)]
}

/// The radius across the tool axis within which a cut may change a ray: the cutter's, or the
/// shank's grown by `grow` where that is wider (the shank is measured, not cut, but the
/// Z rays are walked to its reach). `grow` cleaned as [`TriDexel::cut`] cleans it.
fn cut_radius(cutter: &CutterShape, grow: f64) -> f64 {
    let grow = if grow.is_finite() { grow.max(0.0) } else { 0.0 };
    cutter.radius().max(cutter.shank_radius() + grow)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The touch rule's limit (review of #601, R1): an overlap of the shank's chord with
    /// material just past `touch` (by 1e-6 mm) is contact; one just inside it is a touch. With
    /// ends up to 12 mm the limit is 12 · 2⁻²³ + 2e-6 ≈ 3.4e-6 mm.
    #[test]
    fn an_overlap_just_past_the_touch_limit_is_contact() {
        let (m0, m1) = (-10.0f32, 10.0f32);
        let lim = touch(m0, m1, 9.0, 12.0);
        assert!(lim > 3.0e-6 && lim < 3.5e-6, "{lim}");
        let l = 10.0 - lim - 1e-6;
        let (p, q) = shank_overlap(m0, m1, l, 12.0).expect("contact past the limit");
        assert!((q - p - (lim + 1e-6)).abs() < 1e-9, "{p} {q}");
        // Just inside the limit (at it exactly, the subtraction's rounding decides).
        assert_eq!(shank_overlap(m0, m1, 10.0 - (lim - 1e-7), 12.0), None);
        assert_eq!(shank_overlap(m0, m1, 10.0 - 0.5 * lim, 12.0), None);
        assert_eq!(shank_overlap(m0, m1, 10.0, 12.0), None);
    }

    /// `hull_contains` (review of #601, N6): a square across +Z holds its centre and a point
    /// near an edge inside, not points outside or beyond a corner; a hull without area across
    /// u (collinear points, a single point) holds nothing.
    #[test]
    fn a_hull_holds_the_points_inside_it() {
        let v = |x: f64, y: f64| Vec3::new(x, y, 0.0);
        let u = Vec3::new(0.0, 0.0, 1.0);
        let square = [v(0.0, 0.0), v(4.0, 0.0), v(4.0, 4.0), v(0.0, 4.0)];
        let inside = hull_contains(&square, u);
        assert!(inside(v(2.0, 2.0)));
        assert!(inside(v(3.9, 0.1)));
        assert!(!inside(v(5.0, 2.0)));
        assert!(!inside(v(-0.1, 2.0)));
        assert!(!inside(v(4.5, 4.5)));
        let line = [v(0.0, 0.0), v(2.0, 2.0), v(4.0, 4.0)];
        assert!(!hull_contains(&line, u)(v(2.0, 2.0)));
        let one = [v(1.0, 1.0)];
        assert!(!hull_contains(&one, u)(v(1.0, 1.0)));
    }

    /// The plain subtraction a ray's cut replaced (M6.20): every interval visited, a new list.
    fn subtract_plain(iv: &[[f32; 2]], lo: f32, hi: f32) -> (Vec<[f32; 2]>, f64) {
        let mut removed = 0.0;
        let mut out = Vec::new();
        for &[a, b] in iv {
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
        (out, removed)
    }

    /// A ray's cut, through its single-interval, in-place and copying paths, leaves the
    /// intervals, the removed length and the error past `max` of the plain subtraction, bit for
    /// bit, over thousands of generated cuts on rays that split, empty and refill.
    #[test]
    fn a_ray_cut_is_the_plain_subtraction() {
        let mut seed = 0x9E37_79B9_7F4A_7C15u64;
        let mut next = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed >> 11) as f64 / (1u64 << 53) as f64
        };
        let n = 16;
        let mut rays = Rays::new(n, 0);
        let mut plain: Vec<Vec<[f32; 2]>> = vec![Vec::new(); n];
        let mut buf = Vec::new();
        let (mut errors, mut splits) = (0, 0);
        for step in 0..20_000 {
            let k = (next() * n as f64) as usize % n;
            if step % 97 == 0 {
                let iv = vec![[0.0f32, 100.0]];
                rays.write(k, &iv);
                plain[k] = iv;
                continue;
            }
            // Ends on a coarse lattice now and then, so cuts meet ends exactly.
            let mut end = || {
                let x = next() * 110.0 - 5.0;
                if next() < 0.3 {
                    x.round() as f32
                } else {
                    x as f32
                }
            };
            let (p, q) = (end(), end());
            let (lo, hi) = if next() < 0.95 {
                (p.min(q), p.max(q))
            } else {
                (p, q)
            };
            let max = 1 + (next() * 6.0) as usize;
            let got = rays.cut(k, lo, hi, max, &mut buf);
            let (after, removed) = subtract_plain(&plain[k], lo, hi);
            let want = if removed > 0.0 && after.len() > max {
                Err(())
            } else {
                Ok(removed)
            };
            assert_eq!(got.map(f64::to_bits), want.map(f64::to_bits), "step {step}");
            match want {
                Err(()) => errors += 1,
                Ok(r) if r > 0.0 => {
                    splits += usize::from(after.len() > plain[k].len());
                    plain[k] = after;
                }
                Ok(_) => {}
            }
            rays.read(k, &mut buf);
            assert_eq!(buf, plain[k], "step {step}, ray {k}");
        }
        assert!(
            errors > 100 && splits > 100,
            "{errors} errors, {splits} splits"
        );
    }
}
