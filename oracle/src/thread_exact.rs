//! The exact check of a thread mill's moves (docs/oracle.md §2c item 4, M5.51; D91): how deep
//! a point of the part's surface lies inside the tool, over every position of each feed move,
//! measured without the thread region's rays. It is a smaller gate beside the region: a defect
//! thinner than a cell in two directions, which no ray meets, is found here.
//!
//! * **The tool** is the union of its teeth, its neck and its shank: a solid of revolution,
//!   whose right half-section is the region under `ρ_U(h)`, the largest radius of any piece at
//!   height `h` above the tip ([`Section`]). A point's depth in the tool is its 2-D distance,
//!   in the meridian plane through it, to the boundary of that section (signed: negative
//!   outside). It is the exact depth of the whole tool, so no piece-wise rule and no
//!   inside-corner bound is needed; it is 1-Lipschitz in the point and in the tool's position.
//! * **The surface** is the part's, where the thread decides and where the mesh does:
//!   - each thread's wall `r = W(s)` over its Z range, parametrised by `(θ, z)`;
//!   - the mesh's triangles, except in a thread's ring and the skin `tol.gouge` thick on its
//!     air side, within its Z range ([`in_ring_or_skin`]). In the ring the wall is the part's
//!     surface and the mesh's (an internal thread's plain bore, an external one's major
//!     cylinder) is not. In the skin a drilled bore a little inside the minor diameter (outside
//!     the major) leaves material the groove cuts through, and no point of it lies deeper in
//!     the part than its thickness, under `tol.gouge`, by the rays' measure (its distance to
//!     the bore): it holds no gouge. A cut through it into the thread's material is measured
//!     on the wall, which stays searched.
//!
//!   Every kept point is part material (its closure), so a kept point `d` inside the tool means
//!   the tool holds a ball of radius `d` about a point of the part. The thread's end faces
//!   (the annulus at `z_lo` and `z_hi`) are left to the region's rays: they are planes normal
//!   to the Z rays.
//! * **The witness** (issue #494). A mesh point's depth in the tool overstates the gouge in
//!   material thinner than that depth (a skin the tooth holds whole). So a mesh point counts
//!   only up to its witness depth ([`witness_depth`]): the deepest the part reaches, by the
//!   rays' measure, at samples along the triangle's inward normal within its depth in the
//!   tool, so inside the tool. A reported mesh gouge is such a point: removed, and deeper in
//!   the part than `tol.gouge` by the rays' own definition. A cell's bound is then also at
//!   most its centre's witness bound plus that measure's Lipschitz constant times its spread.
//!   The wall needs no witness: behind it lies the thread's own material, whose depth grows
//!   with the depth in the tool.
//! * **The search.** Per move and surface piece, an outer best-first branch and bound over the
//!   two surface parameters, and per surface point an inner one over the move's `u` (S. A.
//!   Piyavskii's bound, the tool's speed as the constant) for the largest depth over the move.
//!   That maximum is 1-Lipschitz in the point, so a cell's bound is its centre's inner bound
//!   plus each parameter's Lipschitz constant (per cell, for a triangle's sliver near a
//!   vertex) times its half-width. The inner search looks only where the tool's axis comes
//!   within the tool's reach of the point ([`reach_window`]); elsewhere the point lies outside
//!   the tool. A cell certified to hold no kept point is dropped.
//!   - **On the thread's screw** (a helix about the thread's axis) the tool at `u` is the tool
//!     at 0 moved by the screw and then along the axis by `(k′ − c)·ψ`, and the screw leaves
//!     the wall in place ([`WallScrew`]): the inner constant is `|k′ − c|·|sweep|`, 0 on the
//!     thread's own lead, where one evaluation per wall point is exact and the search is
//!     two-dimensional. A posted helix's centre is rounded off the axis; [`screw_fit`] fits
//!     the coaxial helix through its tool positions and grows the depth by how far the tool
//!     strays from it (on the safe side), when that is at most `tol.gouge/4`.
//!   - **Deciding.** Below the limit, a cell whose bound does not pass `tol.gouge + DIST_EPS`
//!     is dropped, so a gouge deeper than that is never missed. Once a kept point passes
//!     `tol.gouge` the move is a gouge and its search stops: the reported depth is a true
//!     depth past the limit, at most the deepest (a helix's radius drift is added on the safe
//!     side, as the region grows its pieces).
//!   - The verifier reports these gouges for the moves the rays did not blame. A move that
//!     starts where the one before it ended, inside that move's gouge, holds the same points
//!     as deep, and is reported again only where it reaches deeper.
//! * **Bounds.** A move past its evaluation budget or its open cells is `unsupported`, never a
//!   shortened answer. A tool wholly inside the part meets no surface point; the region's rays
//!   find that.
//!
//! Source: branch and bound with Lipschitz bounds (R. Horst and H. Tuy, "Global Optimization:
//! Deterministic Approaches", 3rd ed., 1996, ch. XI; S. A. Piyavskii, "An algorithm for finding
//! the absolute extremum of a function", USSR Comput. Math. 12(4), 1972); the distance from a
//! point to a segment and to a circular arc (elementary geometry); the ISO 68-1 basic profile
//! as [`crate::thread::ThreadSpec`] gives it.

use crate::solid::Bvh;
use crate::thread::Helix;
use crate::thread::MillShape;
use crate::thread::ThreadSpec;
use crate::thread_region::MillPath;
use pathcraft_geom::Vec3;
use pathcraft_geom::m;
use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::collections::BinaryHeap;
use std::f64::consts::TAU;

/// Slack of the certified searches (mm), the region's (oracle.md §3, D95).
pub const DIST_EPS: f64 = 1e-4;

/// Most depth evaluations one move may spend; past it the check is `unsupported`.
pub const MOVE_EVALS: u64 = 40_000_000;

/// How close the inner search brings a kept point's value to its maximum over the move (mm).
const BEST_ETA: f64 = 1e-5;

/// How much deeper than at a move's start (mm) a point must lie to be a fresh gouge of a move
/// that continues the previous move's: without it the depth at the start sits on the limit,
/// and no search could settle there.
pub const FRESH: f64 = 1e-3;

/// Most cells one search keeps open (about 80 B each); past it the check is `unsupported`.
pub const MAX_OPEN: usize = 2_000_000;

/// The height of the shank's top in [`Section`] (mm above the tip): beyond any part.
const SHANK_TOP: f64 = 1.0e5;

/// One element of the section's right-half boundary in `(ρ, h)`.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Elem {
    Seg((f64, f64), (f64, f64)),
    /// The arc of the circle about `c` of radius `r` from angle `a0` to `a1` (radians,
    /// `−π/2 < a0 < a1 < π/2`: its right half, so `ρ` is a function of `h` on it).
    Arc {
        c: (f64, f64),
        r: f64,
        a0: f64,
        a1: f64,
    },
}

impl Elem {
    fn dist(&self, p: (f64, f64)) -> f64 {
        match *self {
            Elem::Seg(a, b) => seg_dist(p, a, b),
            Elem::Arc { c, r, a0, a1 } => {
                let (dx, dy) = (p.0 - c.0, p.1 - c.1);
                let ang = m::atan2(dy, dx);
                if (a0..=a1).contains(&ang) {
                    ((dx * dx + dy * dy).sqrt() - r).abs()
                } else {
                    let e0 = (c.0 + r * m::cos(a0), c.1 + r * m::sin(a0));
                    let e1 = (c.0 + r * m::cos(a1), c.1 + r * m::sin(a1));
                    hypot(p.0 - e0.0, p.1 - e0.1).min(hypot(p.0 - e1.0, p.1 - e1.1))
                }
            }
        }
    }

    /// `ρ` at height `h` where the element is not horizontal and spans `h`.
    fn rho_at(&self, h: f64) -> Option<f64> {
        match *self {
            Elem::Seg(a, b) => {
                let (lo, hi) = if a.1 <= b.1 { (a, b) } else { (b, a) };
                if hi.1 > lo.1 && (lo.1..=hi.1).contains(&h) {
                    Some(lo.0 + (hi.0 - lo.0) * (h - lo.1) / (hi.1 - lo.1))
                } else {
                    None
                }
            }
            Elem::Arc { c, r, a0, a1 } => {
                let (h0, h1) = (c.1 + r * m::sin(a0), c.1 + r * m::sin(a1));
                (h0..=h1).contains(&h).then(|| {
                    let dy = h - c.1;
                    c.0 + (r * r - dy * dy).max(0.0).sqrt()
                })
            }
        }
    }

    /// The part of the element within `lo ≤ h ≤ hi`, if any.
    fn clip(&self, lo: f64, hi: f64) -> Option<Elem> {
        match *self {
            Elem::Seg(a, b) => {
                let at = |h: f64| -> (f64, f64) {
                    if b.1 == a.1 {
                        (a.0, h)
                    } else {
                        (a.0 + (b.0 - a.0) * (h - a.1) / (b.1 - a.1), h)
                    }
                };
                let (ha, hb) = (a.1.clamp(lo, hi), b.1.clamp(lo, hi));
                if a.1 == b.1 {
                    return (lo..=hi).contains(&a.1).then_some(*self);
                }
                if ha == hb {
                    return None;
                }
                let na = if ha == a.1 { a } else { at(ha) };
                let nb = if hb == b.1 { b } else { at(hb) };
                Some(Elem::Seg(na, nb))
            }
            Elem::Arc { c, r, a0, a1 } => {
                let ang = |h: f64| {
                    let x = ((h - c.1) / r).clamp(-1.0, 1.0);
                    m::atan2(x, (1.0 - x * x).max(0.0).sqrt())
                };
                let (b0, b1) = (a0.max(ang(lo)), a1.min(ang(hi)));
                (b1 > b0).then_some(Elem::Arc {
                    c,
                    r,
                    a0: b0,
                    a1: b1,
                })
            }
        }
    }
}

fn hypot(a: f64, b: f64) -> f64 {
    (a * a + b * b).sqrt()
}

fn seg_dist(p: (f64, f64), a: (f64, f64), b: (f64, f64)) -> f64 {
    let (ex, ey) = (b.0 - a.0, b.1 - a.1);
    let l2 = ex * ex + ey * ey;
    let t = if l2 > 0.0 {
        (((p.0 - a.0) * ex + (p.1 - a.1) * ey) / l2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    hypot(p.0 - (a.0 + t * ex), p.1 - (a.1 + t * ey))
}

/// The thread mill's whole meridian section, teeth, neck and shank together: the region
/// `0 ≤ h ≤ top`, `0 ≤ ρ ≤ ρ_U(h)` of its right half (module docs).
#[derive(Debug, Clone, PartialEq)]
pub struct Section {
    elems: Vec<Elem>,
    top: f64,
}

impl Section {
    /// The section of `shape`, built from its pieces: each tooth's boundary (its lower chain,
    /// its crest, its upper chain) clipped half a tooth pitch from its centre where the next
    /// tooth is nearer, the neck's cylinder where no tooth covers it, and the shank above.
    pub fn new(shape: &MillShape) -> Section {
        let mut elems = Vec::new();
        let rn = shape.neck.radius();
        elems.push(Elem::Seg((0.0, 0.0), (rn, 0.0)));
        let centre = |p: &crate::thread::Piece| {
            let lo = p.bot.first().map_or(0.0, |q| q.1);
            let hi = p.top.first().map_or(0.0, |q| q.1);
            (0.5 * (lo + hi), 0.5 * (hi - lo))
        };
        let n = shape.teeth.len();
        let centres: Vec<(f64, f64)> = shape.teeth.iter().map(centre).collect();
        for (k, tooth) in shape.teeth.iter().enumerate() {
            let (c, s_max) = centres.get(k).copied().unwrap_or((0.0, 0.0));
            let lo = match k.checked_sub(1).and_then(|j| centres.get(j)) {
                Some(&(cp, _)) => (0.5 * (cp + c)).max(c - s_max),
                None => c - s_max,
            };
            let hi = match centres.get(k + 1) {
                Some(&(cn, _)) => (0.5 * (c + cn)).min(c + s_max),
                None => c + s_max,
            };
            let mut own: Vec<Elem> = Vec::new();
            let nb = tooth.bot.len();
            let nt = tooth.top.len();
            let skip_last = usize::from(tooth.crest.is_some());
            for w in tooth
                .bot
                .get(1..nb.saturating_sub(skip_last))
                .unwrap_or(&[])
                .windows(2)
            {
                if let [a, b] = w {
                    own.push(Elem::Seg(*a, *b));
                }
            }
            match tooth.crest {
                Some(cr) => {
                    let a0 = match tooth.bot.get(nb.saturating_sub(2)) {
                        Some(&(r0, h0)) => m::atan2(h0 - cr.h_c, r0 - cr.rho_c),
                        None => 0.0,
                    };
                    own.push(Elem::Arc {
                        c: (cr.rho_c, cr.h_c),
                        r: cr.r,
                        a0,
                        a1: -a0,
                    });
                }
                None => {
                    if let (Some(&b), Some(&t)) = (tooth.bot.last(), tooth.top.last())
                        && b != t
                    {
                        own.push(Elem::Seg(b, t));
                    }
                }
            }
            let top_end = nt.saturating_sub(skip_last);
            let top_part: Vec<(f64, f64)> = tooth
                .top
                .get(1..top_end)
                .unwrap_or(&[])
                .iter()
                .rev()
                .copied()
                .collect();
            for w in top_part.windows(2) {
                if let [a, b] = w {
                    own.push(Elem::Seg(*a, *b));
                }
            }
            elems.extend(own.iter().filter_map(|e| e.clip(lo, hi)));
            // The neck shows up to the next tooth where the two do not meet.
            let gap_end = match centres.get(k + 1) {
                Some(&(cn, sn)) => cn - sn,
                None => shape.neck_top,
            };
            if gap_end > c + s_max {
                elems.push(Elem::Seg((rn, c + s_max), (rn, gap_end)));
            }
        }
        if n == 0 {
            elems.push(Elem::Seg((rn, 0.0), (rn, shape.neck_top)));
        }
        let rs = shape.shank_radius;
        let top = shape.neck_top + SHANK_TOP;
        elems.push(Elem::Seg((rn, shape.neck_top), (rs, shape.neck_top)));
        elems.push(Elem::Seg((rs, shape.neck_top), (rs, top)));
        elems.push(Elem::Seg((rs, top), (0.0, top)));
        Section { elems, top }
    }

    /// The section's radius at height `h`, `None` outside `[0, top]`.
    pub fn radius_at(&self, h: f64) -> Option<f64> {
        if !(0.0..=self.top).contains(&h) {
            return None;
        }
        self.elems
            .iter()
            .filter_map(|e| e.rho_at(h))
            .reduce(f64::max)
    }

    /// The signed depth of `(ρ, h)` (`ρ ≥ 0`) in the section: the distance to its boundary,
    /// positive inside, negative outside.
    pub fn depth(&self, rho: f64, h: f64) -> f64 {
        let d = self
            .elems
            .iter()
            .map(|e| e.dist((rho, h)))
            .fold(f64::INFINITY, f64::min);
        let inside = self.radius_at(h).is_some_and(|r| rho <= r);
        if inside { d } else { -d }
    }
}

/// One thread-mill feed move as the region logged it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MillMove {
    pub tool: u32,
    pub path: MillPath,
    pub tag: u32,
}

/// What the exact check found.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ExactResult {
    /// The deepest gouge of each move by tag: (depth, the surface point).
    pub gouges: BTreeMap<u32, (f64, [f64; 3])>,
    /// Moves whose gouge only continues the move before them: the same tool, starting where
    /// it ended inside its gouge, and no point past the limit deeper than at the start.
    pub continued: BTreeSet<u32>,
    /// Set when a move passed its budget.
    pub unsupported: Option<String>,
    /// Depth evaluations spent.
    pub evals: u64,
}

/// The tool tip along a move, `u ∈ [0, 1]`.
#[derive(Debug, Clone, Copy)]
struct Tip {
    path: MillPath,
}

impl Tip {
    fn at(&self, u: f64) -> [f64; 3] {
        match self.path {
            MillPath::Line(a, b) => [
                a[0] + u * (b[0] - a[0]),
                a[1] + u * (b[1] - a[1]),
                a[2] + u * (b[2] - a[2]),
            ],
            MillPath::Helix(h, _) => {
                let a = h.alpha0 + u * h.sweep;
                [
                    h.cx + h.e * m::cos(a),
                    h.cy + h.e * m::sin(a),
                    h.z0 + h.k * u * h.sweep.abs(),
                ]
            }
        }
    }

    /// The tip's speed in `u`.
    fn speed(&self) -> f64 {
        match self.path {
            MillPath::Line(a, b) => hypot(hypot(b[0] - a[0], b[1] - a[1]), b[2] - a[2]),
            MillPath::Helix(h, _) => h.sweep.abs() * hypot(h.e, h.k),
        }
    }

    /// The radius drift a helix's pieces grow by, added to every depth on the safe side.
    fn grow(&self) -> f64 {
        match self.path {
            MillPath::Line(..) => 0.0,
            MillPath::Helix(_, d) => 0.5 * d.abs(),
        }
    }
}

/// The `u` over which the tool's axis comes within `reach` of `p` in XY (the hull of the
/// windows), or `None` where it never does. Outside them every point near `p` lies outside
/// the tool, at a depth below 0.
fn reach_window(path: &MillPath, p: [f64; 3], reach: f64) -> Option<[f64; 2]> {
    match *path {
        MillPath::Line(a, b) => {
            // |a + u (b − a) − p|² ≤ reach² in XY: a quadratic in u.
            let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
            let (fx, fy) = (a[0] - p[0], a[1] - p[1]);
            let qa = dx * dx + dy * dy;
            let qb = 2.0 * (fx * dx + fy * dy);
            let qc = fx * fx + fy * fy - reach * reach;
            if qa == 0.0 {
                return (qc <= 0.0).then_some([0.0, 1.0]);
            }
            let disc = qb * qb - 4.0 * qa * qc;
            if disc < 0.0 {
                return None;
            }
            let sq = disc.sqrt();
            let (u0, u1) = ((-qb - sq) / (2.0 * qa), (-qb + sq) / (2.0 * qa));
            let (u0, u1) = (u0.max(0.0), u1.min(1.0));
            (u0 <= u1).then_some([u0, u1])
        }
        MillPath::Helix(h, _) => {
            let (px, py) = (p[0] - h.cx, p[1] - h.cy);
            let d = hypot(px, py);
            if h.e == 0.0 || d == 0.0 {
                // The distance stays |e − d| = e + d: one of them is 0.
                return (h.e + d <= reach).then_some([0.0, 1.0]);
            }
            if h.sweep == 0.0 {
                let (ax, ay) = (h.e * m::cos(h.alpha0), h.e * m::sin(h.alpha0));
                return (hypot(ax - px, ay - py) <= reach).then_some([0.0, 1.0]);
            }
            // e² + d² − 2ed cos(α − β) ≤ reach²: α within w of β.
            let cosv = (h.e * h.e + d * d - reach * reach) / (2.0 * h.e * d);
            if cosv > 1.0 {
                return None;
            }
            if cosv <= -1.0 {
                return Some([0.0, 1.0]);
            }
            let w = m::atan2((1.0 - cosv * cosv).max(0.0).sqrt(), cosv);
            let beta = m::atan2(py, px);
            // δ(u) = s·(α(u) − β) runs from δ0 over |sweep|, s the sweep's sign.
            let s = h.sweep.signum();
            let span = h.sweep.abs();
            let d0 = s * (h.alpha0 - beta);
            let k0 = ((d0 - w) / TAU).floor() - 1.0;
            let mut hull: Option<[f64; 2]> = None;
            let mut k = k0;
            while TAU * k - w <= d0 + span {
                let (a, b) = ((TAU * k - w - d0) / span, (TAU * k + w - d0) / span);
                let (a, b) = (a.max(0.0), b.min(1.0));
                if a <= b {
                    hull = Some(match hull {
                        Some([x, y]) => [x.min(a), y.max(b)],
                        None => [a, b],
                    });
                }
                k += 1.0;
                if k - k0 > 1.0e6 {
                    return Some([0.0, 1.0]);
                }
            }
            hull
        }
    }
}

/// The wall point of `t` at angle `th` and height `z`.
fn wall_point(t: &ThreadSpec, th: f64, z: f64) -> [f64; 3] {
    let r = t.wall_radius(t.phase(th, z));
    [
        t.axis_point[0] + r * m::cos(th),
        t.axis_point[1] + r * m::sin(th),
        z,
    ]
}

/// The wall's Lipschitz constants in `θ` and `z`: `W` changes by `(r₂ − r₁)/(5P/16)` per mm
/// of phase, and the phase by `P/2π` per radian and 1 per mm of `z`.
fn wall_lip(t: &ThreadSpec) -> (f64, f64) {
    let (r1, r2) = (0.5 * t.minor_d(), 0.5 * t.major_d);
    let slope = (r2 - r1) / (5.0 * t.pitch / 16.0);
    (r2 + slope * t.pitch / TAU, hypot(1.0, slope))
}

/// The thread's screw: its rise per radian turned counter-clockwise, `±P/2π`.
fn screw_rise(t: &ThreadSpec) -> f64 {
    match t.hand {
        crate::thread::Hand::Right => t.pitch / TAU,
        crate::thread::Hand::Left => -t.pitch / TAU,
    }
}

/// The tool's signed depth at the world point `p` with the tip at `q`.
fn depth_at(section: &Section, p: [f64; 3], q: [f64; 3]) -> f64 {
    section.depth(hypot(p[0] - q[0], p[1] - q[1]), p[2] - q[2])
}

/// One search problem (module docs): a surface piece over two parameters, and the move over
/// `u ∈ [0, 1]`. The outer search covers the surface; for each surface point the inner one
/// finds the largest depth over the move.
trait Problem {
    /// The surface's parameter box, `[lo, hi]` per parameter.
    fn domain(&self) -> [[f64; 2]; 2];
    /// The surface point's Lipschitz constant in each parameter over the cell `c ± h`.
    fn lip(&self, c: [f64; 2], h: [f64; 2]) -> [f64; 2];
    /// The depth's Lipschitz constant in `u`.
    fn lip_u(&self) -> f64;
    /// The surface point at `c`.
    fn point(&self, c: [f64; 2]) -> [f64; 3];
    /// The depth of the surface point `p` with the move at `u`.
    fn depth(&self, p: [f64; 3], u: f64) -> f64;
    /// The `u` at which the point at `c` is a point of the part, or `None` where it never is.
    fn kept_u(&self, c: [f64; 2]) -> Option<[f64; 2]>;
    /// The `u` over which some point of the cell may be a point of the part, or `None` where
    /// the cell certainly holds none.
    fn cell_u(&self, c: [f64; 2], h: [f64; 2]) -> Option<[f64; 2]>;
    /// Where the point at `c` lies in the workpiece when the move is at `u`.
    fn world(&self, c: [f64; 2], u: f64) -> [f64; 3];
    /// The witness depth of the point at `c` held `d` deep in the tool (module docs, "The
    /// witness"): how deep the part reaches there by the rays' measure. `d` itself where the
    /// surface has no witness to give. Once a sample reaches `enough` the sampling stops and
    /// returns it: the result is the witness depth where below `enough`, else at least `enough`.
    fn witness(&self, _c: [f64; 2], d: f64, _enough: f64) -> f64 {
        d
    }
    /// An upper bound of the witness depth over every `t ≤ d` on its line, not only the
    /// samples: the sampled value plus the measure's change over half a sample step. Where the
    /// bound reaches `enough` it may stop early and return any value at least `enough`.
    fn witness_bound(&self, c: [f64; 2], d: f64, enough: f64) -> f64 {
        self.witness(c, d, enough)
    }
    /// The witness's Lipschitz constant in the surface point, as a multiple of the point's.
    fn witness_lip(&self) -> f64 {
        0.0
    }
}

/// The largest depth of `p` over `u ∈ [u0, u1]`, by Piyavskii's bound `f(mid) + L·w/2`:
/// returns the best value found, where, and an upper bound of the maximum. It stops when the
/// bound is within `eta` of the best, or at most `stop` (the caller then needs no more).
fn inner(
    pr: &dyn Problem,
    p: [f64; 3],
    [u0, u1]: [f64; 2],
    stop: f64,
    eta: f64,
    budget: &mut u64,
) -> (f64, f64, f64) {
    let l = pr.lip_u();
    let f = |u: f64, budget: &mut u64| {
        *budget = budget.saturating_sub(1);
        pr.depth(p, u)
    };
    let mid = 0.5 * (u0 + u1);
    let fm = f(mid, budget);
    if l == 0.0 || u1 <= u0 {
        return (fm, mid, fm);
    }
    let mut best = (fm, mid);
    // Intervals by their bound: (bound, centre, half-width).
    let mut heap: BinaryHeap<(Key, u64)> = BinaryHeap::new();
    let mut seq = 0u64;
    heap.push((Key(fm + l * 0.5 * (u1 - u0), mid, 0.5 * (u1 - u0)), seq));
    let mut upper = fm + l * 0.5 * (u1 - u0);
    while let Some((Key(bound, c, w), _)) = heap.pop() {
        upper = bound;
        if bound <= best.0 + eta || bound <= stop || *budget == 0 || w < 1e-12 {
            break;
        }
        for s in [-0.5, 0.5] {
            let cc = c + s * w;
            let fc = f(cc, budget);
            if fc > best.0 {
                best = (fc, cc);
            }
            seq += 1;
            heap.push((Key(fc + l * 0.5 * w, cc, 0.5 * w), seq));
        }
        upper = heap.peek().map_or(best.0, |k| k.0.0.max(best.0));
    }
    (best.0, best.1, upper.max(best.0))
}

/// A float key ordered by `total_cmp` (the first field), for the heaps.
#[derive(Debug, Clone, Copy)]
struct Key(f64, f64, f64);

impl PartialEq for Key {
    fn eq(&self, o: &Self) -> bool {
        self.cmp(o) == Ordering::Equal
    }
}
impl Eq for Key {}
impl PartialOrd for Key {
    fn partial_cmp(&self, o: &Self) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}
impl Ord for Key {
    fn cmp(&self, o: &Self) -> Ordering {
        self.0
            .total_cmp(&o.0)
            .then_with(|| o.1.total_cmp(&self.1))
            .then_with(|| o.2.total_cmp(&self.2))
    }
}

/// A thread's wall against a move that is not on the thread's screw: `(θ, z)`, kept always.
struct WallMove<'a> {
    t: &'a ThreadSpec,
    tip: Tip,
    section: &'a Section,
    /// The tool's widest radius, grown by the drift.
    reach: f64,
}

impl Problem for WallMove<'_> {
    fn domain(&self) -> [[f64; 2]; 2] {
        [[0.0, TAU], [self.t.z_lo, self.t.z_hi]]
    }
    fn lip(&self, _: [f64; 2], _: [f64; 2]) -> [f64; 2] {
        let (lt, lz) = wall_lip(self.t);
        [lt, lz]
    }
    fn lip_u(&self) -> f64 {
        self.tip.speed()
    }
    fn point(&self, c: [f64; 2]) -> [f64; 3] {
        wall_point(self.t, c[0], c[1])
    }
    fn depth(&self, p: [f64; 3], u: f64) -> f64 {
        depth_at(self.section, p, self.tip.at(u))
    }
    fn kept_u(&self, c: [f64; 2]) -> Option<[f64; 2]> {
        reach_window(&self.tip.path, self.point(c), self.reach)
    }
    fn cell_u(&self, c: [f64; 2], h: [f64; 2]) -> Option<[f64; 2]> {
        let l = self.lip(c, h);
        let rad = l[0] * h[0] + l[1] * h[1];
        reach_window(&self.tip.path, self.point(c), self.reach + rad)
    }
    fn world(&self, c: [f64; 2], _: f64) -> [f64; 3] {
        self.point(c)
    }
}

/// A thread's wall against a helix about the thread's axis (oracle.md §2c item 4, "Why this
/// is exact"). With `ψ = u·sweep` the angle turned, the tool at `u` is the tool at 0 moved by
/// the thread's screw through `ψ` and then along the axis by `δ = (k′ − c)·ψ`, `k′` the
/// helix's rise per radian turned counter-clockwise and `c` the screw's. The screw leaves the
/// wall in place, so the wall point `(θ′, z′)` taken back by it has the depth
/// `depth((θ′, z′) − tip(0) − δ ẑ)`, and it is a point of the thread where `z′ + c ψ` lies in
/// its Z range. The depth's constant in `u` is `|k′ − c|·|sweep|`: 0 on the thread's own lead,
/// where one evaluation per wall point is exact.
struct WallScrew<'a> {
    t: &'a ThreadSpec,
    h: Helix,
    section: &'a Section,
    /// `k′ − c` and `c`.
    dk: f64,
    c: f64,
    /// How far the move's tool axis strays from the fitted helix ([`screw_fit`]), added to
    /// every depth.
    off: f64,
}

impl WallScrew<'_> {
    fn psi(&self, u: f64) -> f64 {
        u * self.h.sweep
    }
    fn tip0(&self) -> [f64; 3] {
        let a = self.h.alpha0;
        [
            self.h.cx + self.h.e * m::cos(a),
            self.h.cy + self.h.e * m::sin(a),
            self.h.z0,
        ]
    }
    /// The `u` in `[0, 1]` at which heights in `[z0, z1]` (taken back by the screw) lie in the
    /// thread's range: where `[z0, z1] + c·ψ(u)` meets `[z_lo, z_hi]`.
    fn u_meeting(&self, z0: f64, z1: f64) -> Option<[f64; 2]> {
        let slope = self.c * self.h.sweep;
        let (lo, hi) = (self.t.z_lo, self.t.z_hi);
        if slope == 0.0 {
            return (z1 >= lo && z0 <= hi).then_some([0.0, 1.0]);
        }
        // z1 + slope·u ≥ lo and z0 + slope·u ≤ hi.
        let (a, b) = ((lo - z1) / slope, (hi - z0) / slope);
        let (ua, ub) = if slope > 0.0 { (a, b) } else { (b, a) };
        let (u0, u1) = (ua.max(0.0), ub.min(1.0));
        (u0 <= u1).then_some([u0, u1])
    }
}

impl Problem for WallScrew<'_> {
    fn domain(&self) -> [[f64; 2]; 2] {
        let (a, b) = (self.c * self.psi(0.0), self.c * self.psi(1.0));
        [[0.0, TAU], [self.t.z_lo - a.max(b), self.t.z_hi - a.min(b)]]
    }
    fn lip(&self, _: [f64; 2], _: [f64; 2]) -> [f64; 2] {
        let (lt, lz) = wall_lip(self.t);
        [lt, lz]
    }
    fn lip_u(&self) -> f64 {
        (self.dk * self.h.sweep).abs()
    }
    fn point(&self, c: [f64; 2]) -> [f64; 3] {
        wall_point(self.t, c[0], c[1])
    }
    fn depth(&self, p: [f64; 3], u: f64) -> f64 {
        let mut q = self.tip0();
        q[2] += self.dk * self.psi(u);
        depth_at(self.section, p, q) + self.off
    }
    fn kept_u(&self, c: [f64; 2]) -> Option<[f64; 2]> {
        self.u_meeting(c[1], c[1])
    }
    fn cell_u(&self, c: [f64; 2], h: [f64; 2]) -> Option<[f64; 2]> {
        self.u_meeting(c[1] - h[1], c[1] + h[1])
    }
    fn world(&self, c: [f64; 2], u: f64) -> [f64; 3] {
        let psi = self.psi(u);
        wall_point(self.t, c[0] + psi, c[1] + self.c * psi)
    }
}

/// A mesh triangle against a move: `(s, t)`, the point `A + s (B − A) + s t (C − B)`. A point
/// a thread decides is not kept: there the wall is the part's surface.
struct TriMove<'a> {
    tri: [Vec3; 3],
    tip: Tip,
    section: &'a Section,
    threads: &'a [ThreadSpec],
    bvh: &'a Bvh,
    /// The tool's widest radius, grown by the drift.
    reach: f64,
    /// The skin `tol.gouge` thick on the air side of a thread's ring, within its Z range, which
    /// is not kept (module docs, "The surface").
    skin: f64,
}

impl TriMove<'_> {
    fn at(&self, s: f64, t: f64) -> [f64; 3] {
        let [a, b, c] = self.tri;
        let q = a + (b - a) * s + (c - b) * (s * t);
        [q.x, q.y, q.z]
    }
}

impl Problem for TriMove<'_> {
    fn witness(&self, c: [f64; 2], d: f64, enough: f64) -> f64 {
        witness_depth(self.threads, self.bvh, &self.tri, self.point(c), d, enough)
    }
    fn witness_bound(&self, c: [f64; 2], d: f64, enough: f64) -> f64 {
        let slack = WITNESS_LIP * 0.5 * d.max(0.0) / f64::from(witness_samples(d));
        self.witness(c, d, enough - slack) + slack
    }
    fn witness_lip(&self) -> f64 {
        WITNESS_LIP
    }
    fn domain(&self) -> [[f64; 2]; 2] {
        [[0.0, 1.0], [0.0, 1.0]]
    }
    fn lip(&self, c: [f64; 2], h: [f64; 2]) -> [f64; 2] {
        // ∂/∂s = (B − A) + t (C − B), a segment's points: its length is largest at an end of
        // the cell's t-range. ∂/∂t = s (C − B).
        let [pa, pb, pc] = self.tri;
        let (t0, t1) = ((c[1] - h[1]).max(0.0), (c[1] + h[1]).min(1.0));
        let ds = ((pb - pa) + (pc - pb) * t0)
            .length()
            .max(((pb - pa) + (pc - pb) * t1).length());
        let s1 = (c[0] + h[0]).clamp(0.0, 1.0);
        [ds, s1 * (pc - pb).length()]
    }
    fn lip_u(&self) -> f64 {
        self.tip.speed()
    }
    fn point(&self, c: [f64; 2]) -> [f64; 3] {
        self.at(c[0], c[1])
    }
    fn depth(&self, p: [f64; 3], u: f64) -> f64 {
        depth_at(self.section, p, self.tip.at(u))
    }
    fn kept_u(&self, c: [f64; 2]) -> Option<[f64; 2]> {
        let p = self.point(c);
        if self
            .threads
            .iter()
            .any(|t| in_ring_or_skin(t, p, self.skin))
        {
            return None;
        }
        reach_window(&self.tip.path, p, self.reach)
    }
    fn cell_u(&self, c: [f64; 2], h: [f64; 2]) -> Option<[f64; 2]> {
        // The cell's image is a bilinear patch, inside the convex hull of its four corners:
        // its heights lie between theirs, its distance from an axis at most their largest and
        // at least the hull's (the distance from the axis to the projected corners' hull).
        let corners = [(-1.0, -1.0), (-1.0, 1.0), (1.0, -1.0), (1.0, 1.0)]
            .map(|(i, j)| self.at(c[0] + i * h[0], c[1] + j * h[1]));
        let zlo = corners.iter().map(|p| p[2]).fold(f64::INFINITY, f64::min);
        let zhi = corners
            .iter()
            .map(|p| p[2])
            .fold(f64::NEG_INFINITY, f64::max);
        let decided = self.threads.iter().any(|t| {
            let (ax, ay) = (t.axis_point[0], t.axis_point[1]);
            let xy = corners.map(|p| (p[0] - ax, p[1] - ay));
            let rmax = xy.iter().map(|q| hypot(q.0, q.1)).fold(0.0, f64::max);
            let rmin = hull_distance(&xy);
            let (r_in, r_out) = ring_with_skin(t, self.skin);
            zlo >= t.z_lo - RING_SLACK
                && zhi <= t.z_hi + RING_SLACK
                && rmin >= r_in
                && rmax <= r_out
        });
        if decided {
            return None;
        }
        let l = self.lip(c, h);
        reach_window(
            &self.tip.path,
            self.point(c),
            self.reach + l[0] * h[0] + l[1] * h[1],
        )
    }
    fn world(&self, c: [f64; 2], _: f64) -> [f64; 3] {
        self.point(c)
    }
}

/// The witness's sampling step along the inward normal (mm): at least 8 samples, at most 512.
const WITNESS_STEP: f64 = 5e-4;

/// The number of witness samples for a depth `d`.
fn witness_samples(d: f64) -> u32 {
    let n = (d / WITNESS_STEP).ceil();
    if n.is_finite() {
        n.clamp(8.0, 512.0) as u32
    } else {
        512
    }
}

/// The rays' measure's Lipschitz constant in space, on the safe side: 1 for the mesh's
/// distance, `√(1 + (P/2πr)²)` for a thread's axial distance (1.0033 for M6×1 at its minor
/// radius), and the measure is 0 off the part, where it meets the part's surface.
const WITNESS_LIP: f64 = 1.05;

/// The witness depth of a mesh point `y` held `d` deep in the tool (module docs): the deepest
/// the part reaches, by the rays' measure (`thread_region::gouge_distance`, 0 off the part),
/// at the points `y − n·t` for `t = d·k/N`, `k = 1..N` ([`witness_samples`]), `n` the
/// triangle's outward normal, deepest first: once a sample reaches `enough` it is returned
/// (the deepest sample is then at least `enough`, all a caller asks).
/// Each lies within `d` of `y`, so inside the tool: a witness past `tol.gouge` is a point the
/// tool removed that deep in the part. Over a cell, at one `d`, every sample moves with the
/// point, so the value moves by at most [`WITNESS_LIP`] times the point's motion; and the
/// deepest point on the whole line exceeds the deepest sample by at most that times half a
/// step. Without a normal (a degenerate triangle) it is `d`.
fn witness_depth(
    threads: &[ThreadSpec],
    bvh: &Bvh,
    tri: &[Vec3; 3],
    y: [f64; 3],
    d: f64,
    enough: f64,
) -> f64 {
    if d.is_nan() || d <= 0.0 {
        return d;
    }
    let [a, b, c] = *tri;
    let n = (b - a).cross(c - a);
    let len = n.length();
    if !(len > 0.0 && len.is_finite()) {
        return d;
    }
    let n = n * (1.0 / len);
    let count = witness_samples(d);
    let mut deepest = 0.0_f64;
    for k in (1..=count).rev() {
        let t = d * f64::from(k) / f64::from(count);
        let x = [y[0] - n.x * t, y[1] - n.y * t, y[2] - n.z * t];
        let material = match threads.iter().find(|th| th.decides(x)) {
            Some(th) => th.is_material(x),
            None => bvh.inside(Vec3::new(x[0], x[1], x[2])),
        };
        if material {
            deepest = deepest.max(crate::thread_region::gouge_distance(threads, bvh, x));
            if deepest >= enough {
                break;
            }
        }
    }
    deepest
}

/// How far a mesh point may lie outside a thread's ring or range (mm) and still count as
/// decided by it: rounding in the mesh's coordinates.
const RING_SLACK: f64 = 1e-9;

/// The distance from the origin to the convex hull of four points: 0 inside one of the
/// triangles they span (whose union is the hull), else the nearest of their segments.
fn hull_distance(q: &[(f64, f64); 4]) -> f64 {
    let o = (0.0, 0.0);
    let cross = |a: (f64, f64), b: (f64, f64)| a.0 * b.1 - a.1 * b.0;
    let in_tri = |a: (f64, f64), b: (f64, f64), c: (f64, f64)| {
        // A triangle without area holds nothing its segments do not.
        if cross((b.0 - a.0, b.1 - a.1), (c.0 - a.0, c.1 - a.1)) == 0.0 {
            return false;
        }
        let d1 = cross((b.0 - a.0, b.1 - a.1), (o.0 - a.0, o.1 - a.1));
        let d2 = cross((c.0 - b.0, c.1 - b.1), (o.0 - b.0, o.1 - b.1));
        let d3 = cross((a.0 - c.0, a.1 - c.1), (o.0 - c.0, o.1 - c.1));
        (d1 >= 0.0 && d2 >= 0.0 && d3 >= 0.0) || (d1 <= 0.0 && d2 <= 0.0 && d3 <= 0.0)
    };
    let [a, b, c, d] = *q;
    if in_tri(a, b, c) || in_tri(a, b, d) || in_tri(a, c, d) || in_tri(b, c, d) {
        return 0.0;
    }
    let mut best = f64::INFINITY;
    for (i, &p0) in q.iter().enumerate() {
        for &p1 in q.iter().skip(i + 1) {
            best = best.min(seg_dist(o, p0, p1));
        }
    }
    best
}

/// The radii a thread's ring spans with its air-side skin of thickness `skin` (module docs,
/// "The surface"): from `D₁/2 − skin` to `D/2` for an internal thread, from `D₁/2` to
/// `D/2 + skin` for an external one, each widened by [`RING_SLACK`].
fn ring_with_skin(t: &ThreadSpec, skin: f64) -> (f64, f64) {
    let (r1, r2) = (0.5 * t.minor_d(), 0.5 * t.major_d);
    match t.kind {
        crate::thread::ThreadKind::Internal => (r1 - skin - RING_SLACK, r2 + RING_SLACK),
        crate::thread::ThreadKind::External => (r1 - RING_SLACK, r2 + skin + RING_SLACK),
    }
}

/// Whether `p` lies in `t`'s ring or its air-side skin, within its Z range.
fn in_ring_or_skin(t: &ThreadSpec, p: [f64; 3], skin: f64) -> bool {
    let (r, _, z) = t.cylindrical(p);
    let (r_in, r_out) = ring_with_skin(t, skin);
    (t.z_lo - RING_SLACK..=t.z_hi + RING_SLACK).contains(&z) && (r_in..=r_out).contains(&r)
}

/// The deepest kept point so far: its depth, where it lies and the move's `u` there.
type Best = Option<(f64, [f64; 3], f64)>;

/// A cell of the outer search: centre, half-widths and bound.
#[derive(Debug, Clone, Copy)]
struct Cell2 {
    c: [f64; 2],
    h: [f64; 2],
    bound: f64,
}

impl PartialEq for Cell2 {
    fn eq(&self, o: &Self) -> bool {
        self.cmp(o) == Ordering::Equal
    }
}
impl Eq for Cell2 {}
impl PartialOrd for Cell2 {
    fn partial_cmp(&self, o: &Self) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}
impl Ord for Cell2 {
    fn cmp(&self, o: &Self) -> Ordering {
        self.bound
            .total_cmp(&o.bound)
            .then_with(|| o.c[0].total_cmp(&self.c[0]))
            .then_with(|| o.c[1].total_cmp(&self.c[1]))
    }
}

/// The best-first branch and bound of one problem (module docs). `best` carries the move's
/// deepest kept depth (with `grow` added) and where; `budget` counts evaluations down.
/// Returns false when the budget ran out.
fn search(pr: &dyn Problem, grow: f64, tol: f64, best: &mut Best, budget: &mut u64) -> bool {
    let dom = pr.domain();
    if !pr.lip_u().is_finite()
        || dom
            .iter()
            .any(|[a, b]| !(a.is_finite() && b.is_finite() && a <= b))
    {
        *budget = 0;
        return false;
    }
    // Below the limit every cell that could pass it is searched; once a kept point passes it
    // the move is a gouge, and the search stops with that depth (a true depth, at most the
    // deepest).
    let floor = |best: &Best| {
        if best.is_some_and(|b| b.0 > tol) {
            f64::INFINITY
        } else {
            tol + DIST_EPS
        }
    };
    // Makes a cell: notes its centre's depth where kept, and bounds the cell.
    let make = |c: [f64; 2], h: [f64; 2], best: &mut Best, budget: &mut u64| {
        let range = pr.cell_u(c, h)?;
        let lips = pr.lip(c, h);
        if !lips.iter().all(|l| l.is_finite()) {
            *budget = 0;
            return None;
        }
        let spread = lips[0] * h[0] + lips[1] * h[1];
        let p = pr.point(c);
        let stop = floor(best) - spread - grow;
        let own = pr.kept_u(c);
        // The bound needs the inner maximum only to a share of the cell's spread. Each value
        // found is a true depth, and as cells shrink it comes within BEST_ETA of the maximum.
        let loose = (0.25 * spread).max(BEST_ETA);
        // A kept point's value: its depth in the tool, at most its witness depth.
        // The witness only lowers a value, so one that cannot beat the best needs none.
        let note = |d: f64, u: f64, best: &mut Best| {
            let d = d + grow;
            if best.is_some_and(|b| d <= b.0) {
                return;
            }
            let v = d.min(pr.witness(c, d, d));
            if best.is_none_or(|b| v > b.0) {
                *best = Some((v, pr.world(c, u), u));
            }
        };
        let up = if own == Some(range) {
            let (d, u, up) = inner(pr, p, range, stop, loose, budget);
            note(d, u, best);
            up
        } else {
            if let Some(own) = own {
                let (d, u, _) = inner(pr, p, own, stop, loose, budget);
                note(d, u, best);
            }
            inner(pr, p, range, stop, loose, budget).2
        };
        let b = up + grow + spread;
        // The witness prunes the cell only below the floor; once it reaches the floor the
        // sampling stops, and the cell keeps its bound `b`.
        let bound = if pr.witness_lip() > 0.0 && b > floor(best) {
            let room = floor(best) - pr.witness_lip() * spread;
            let w = pr.witness_bound(c, b, room) + pr.witness_lip() * spread;
            if w > floor(best) { b } else { b.min(w) }
        } else {
            b
        };
        Some(Cell2 { c, h, bound })
    };
    let centre = dom.map(|[a, b]| 0.5 * (a + b));
    let half = dom.map(|[a, b]| 0.5 * (b - a));
    let mut heap = BinaryHeap::new();
    if let Some(root) = make(centre, half, best, budget) {
        heap.push(root);
    }
    while let Some(cell) = heap.pop() {
        if cell.bound <= floor(best) {
            // Best first: no cell left can pass.
            break;
        }
        if *budget == 0 || heap.len() > MAX_OPEN {
            *budget = 0;
            return false;
        }
        let lips = pr.lip(cell.c, cell.h);
        let spread = lips[0] * cell.h[0] + lips[1] * cell.h[1];
        if spread < 1e-9 {
            // Too small to split: its centre was noted when it was made.
            continue;
        }
        let axis = usize::from(lips[1] * cell.h[1] > lips[0] * cell.h[0]);
        let mut h = cell.h;
        let w = 0.5 * h.get(axis).copied().unwrap_or(0.0);
        if let Some(x) = h.get_mut(axis) {
            *x = w;
        }
        for sign in [-1.0, 1.0] {
            let mut c = cell.c;
            if let Some(x) = c.get_mut(axis) {
                *x += sign * w;
            }
            if let Some(child) = make(c, h, best, budget) {
                heap.push(child);
            }
        }
    }
    // A cell refused for a non-finite constant empties the budget.
    *budget > 0
}

/// Samples of a helix when it is fitted to a thread's screw.
const FIT_SAMPLES: u32 = 512;

/// A helix fitted to the thread's screw (module docs): the coaxial helix through the move's
/// tool positions, by their polar angle and height about the thread's axis, and how far the
/// tool's axis strays from it, or `None` where that passes `tol/4` (a post rounds an arc's
/// centre off the axis by up to about 0.003 mm; the stray is about 0.7 of that). The coaxial helix has the move's radius at the middle of the
/// stray, runs from the first position's polar angle to the last's, and rises from the first
/// height to the last in proportion; the stray is the largest radial plus axial difference at
/// [`FIT_SAMPLES`] samples, plus their change over half a step. The depth is 1-Lipschitz in the
/// tool's position, so it is at most the coaxial helix's plus the stray, which [`WallScrew`]
/// adds on the safe side.
fn screw_fit(h: &Helix, t: &ThreadSpec, tol: f64) -> Option<(Helix, f64)> {
    if h.sweep == 0.0 || !h.sweep.is_finite() {
        return None;
    }
    let (ax, ay) = (t.axis_point[0], t.axis_point[1]);
    let (ox, oy) = (h.cx - ax, h.cy - ay);
    let off = hypot(ox, oy);
    // A centre this close to the axis: the stray below decides.
    if off > tol || h.e <= 4.0 * off {
        return None;
    }
    let n = FIT_SAMPLES;
    let at = |u: f64| {
        let a = h.alpha0 + u * h.sweep;
        let (x, y) = (ox + h.e * m::cos(a), oy + h.e * m::sin(a));
        (hypot(x, y), m::atan2(y, x), h.z0 + h.k * u * h.sweep.abs())
    };
    let (_, th0, z0) = at(0.0);
    // The polar angle turns with the arc's own (the centre lies well inside the arc): unwrap
    // it from the start, the same way round.
    let mut prev = th0;
    let mut pts = Vec::with_capacity(n as usize + 1);
    for i in 0..=n {
        let (r, th, z) = at(f64::from(i) / f64::from(n));
        let mut a = th;
        while a - prev > std::f64::consts::PI {
            a -= TAU;
        }
        while a - prev < -std::f64::consts::PI {
            a += TAU;
        }
        prev = a;
        pts.push((r, a, z));
    }
    let (r_lo, r_hi) = pts
        .iter()
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), p| {
            (lo.min(p.0), hi.max(p.0))
        });
    let (_, th1, z1) = *pts.last()?;
    let dth = th1 - th0;
    if dth == 0.0 || dth.signum() != h.sweep.signum() {
        return None;
    }
    let e = 0.5 * (r_lo + r_hi);
    let k = (z1 - z0) / dth.abs();
    let axial = pts
        .iter()
        .map(|p| (p.2 - (z0 + k * (p.1 - th0).abs())).abs())
        .fold(0.0, f64::max);
    // Between samples: the radius moves at most `off` per radian of the arc; the height's
    // difference moves at `k_arc − k·dθ/dα`, and the polar angle turns at `dθ/dα` within
    // `off/(e_h − off)` of the arc's, so at most `|k_arc − k| + |k|·off/(e_h − off)`.
    let step = h.sweep.abs() / f64::from(n);
    let slack = 0.5 * step * (off + (h.k - k).abs() + k.abs() * off / (h.e - off));
    let stray = 0.5 * (r_hi - r_lo) + axial + slack;
    (stray <= 0.25 * tol).then_some((
        Helix {
            cx: ax,
            cy: ay,
            e,
            alpha0: th0,
            sweep: dth,
            z0,
            k,
        },
        stray,
    ))
}

/// A problem looked at for fresh gouge only (module docs): the depth `d(y, u)` counts where it
/// passes both the limit and, by [`FRESH`], the point's depth at the move's start,
/// `min(d(y, u), d(y, u) − d(y, 0) − FRESH + tol)`. It passes `tol` exactly where
/// `d(y, u) > tol` and `d(y, u) > d(y, 0) + FRESH`. Both terms are 1-Lipschitz in the point,
/// so its constant there doubles.
struct Fresh<'a> {
    inner: Box<dyn Problem + 'a>,
    tip: Tip,
    section: &'a Section,
    tol: f64,
}

impl Problem for Fresh<'_> {
    fn domain(&self) -> [[f64; 2]; 2] {
        self.inner.domain()
    }
    fn lip(&self, c: [f64; 2], h: [f64; 2]) -> [f64; 2] {
        self.inner.lip(c, h).map(|l| 2.0 * l)
    }
    fn lip_u(&self) -> f64 {
        self.inner.lip_u()
    }
    fn point(&self, c: [f64; 2]) -> [f64; 3] {
        self.inner.point(c)
    }
    fn depth(&self, p: [f64; 3], u: f64) -> f64 {
        let d = self.inner.depth(p, u);
        let d0 = depth_at(self.section, p, self.tip.at(0.0));
        d.min(d - d0 - FRESH + self.tol)
    }
    fn kept_u(&self, c: [f64; 2]) -> Option<[f64; 2]> {
        self.inner.kept_u(c)
    }
    fn cell_u(&self, c: [f64; 2], h: [f64; 2]) -> Option<[f64; 2]> {
        self.inner.cell_u(c, h)
    }
    fn world(&self, c: [f64; 2], u: f64) -> [f64; 3] {
        self.inner.world(c, u)
    }
    fn witness(&self, c: [f64; 2], d: f64, enough: f64) -> f64 {
        self.inner.witness(c, d, enough)
    }
    fn witness_bound(&self, c: [f64; 2], d: f64, enough: f64) -> f64 {
        self.inner.witness_bound(c, d, enough)
    }
    fn witness_lip(&self) -> f64 {
        self.inner.witness_lip()
    }
}

/// The problems of one move: each nearby thread's wall (on its screw where the move is a helix
/// about its axis, unless `plain`) and each nearby mesh triangle.
#[allow(clippy::too_many_arguments)]
fn problems<'a>(
    mv: &MillMove,
    section: &'a Section,
    reach: f64,
    threads: &'a [ThreadSpec],
    bvh: &'a Bvh,
    tol: f64,
    plain: bool,
) -> Vec<Box<dyn Problem + 'a>> {
    let tip = Tip { path: mv.path };
    let grow = tip.grow();
    // The box the tool can reach: the path's box grown by its widest radius, from the lowest
    // tip up (the shank has no end).
    let (lo, hi) = match mv.path {
        MillPath::Line(a, b) => (
            [a[0].min(b[0]), a[1].min(b[1]), a[2].min(b[2])],
            [a[0].max(b[0]), a[1].max(b[1]), a[2].max(b[2])],
        ),
        MillPath::Helix(h, _) => {
            let z1 = h.z0 + h.k * h.sweep.abs();
            (
                [h.cx - h.e, h.cy - h.e, h.z0.min(z1)],
                [h.cx + h.e, h.cy + h.e, h.z0.max(z1)],
            )
        }
    };
    let pad = reach + grow + tol;
    let (bmin, bmax) = (
        Vec3::new(lo[0] - pad, lo[1] - pad, lo[2] - tol),
        Vec3::new(hi[0] + pad, hi[1] + pad, f64::MAX),
    );
    let mut out: Vec<Box<dyn Problem + 'a>> = Vec::new();
    for t in threads {
        let r2 = 0.5 * t.major_d;
        let near = t.axis_point[0] + r2 >= bmin.x
            && t.axis_point[0] - r2 <= bmax.x
            && t.axis_point[1] + r2 >= bmin.y
            && t.axis_point[1] - r2 <= bmax.y
            && t.z_hi >= bmin.z;
        if !near {
            continue;
        }
        match mv.path {
            MillPath::Helix(h, _) if !plain && let Some((fit, off)) = screw_fit(&h, t, tol) => {
                let c = screw_rise(t);
                let k = fit.k * fit.sweep.abs() / fit.sweep;
                out.push(Box::new(WallScrew {
                    t,
                    h: fit,
                    section,
                    dk: k - c,
                    c,
                    off,
                }));
            }
            _ => out.push(Box::new(WallMove {
                t,
                tip,
                section,
                reach: reach + grow,
            })),
        }
    }
    bvh.for_each_overlapping(bmin, bmax, |tri| {
        out.push(Box::new(TriMove {
            tri: *tri,
            tip,
            section,
            threads,
            bvh,
            reach: reach + grow,
            skin: tol,
        }))
    });
    out
}

/// The deepest kept point of the problems past `tol`, or `Err(())` when the budget ran out.
fn deepest(
    problems: &[Box<dyn Problem + '_>],
    grow: f64,
    tol: f64,
    budget: &mut u64,
) -> Result<Option<(f64, [f64; 3])>, ()> {
    let mut best: Best = None;
    for pr in problems {
        if !search(pr.as_ref(), grow, tol, &mut best, budget) {
            return Err(());
        }
    }
    Ok(best.and_then(|(d, p, _)| (d > tol).then_some((d, p))))
}

/// The exact check of every move not in `skip` (module docs): the deepest kept surface point
/// inside the tool, per move whose depth passes `tol`; and which of those only continue the
/// gouge of the move before them.
#[allow(clippy::too_many_arguments)]
pub fn exact_gouges(
    mills: &BTreeMap<u32, MillShape>,
    moves: &[MillMove],
    skip: &BTreeSet<u32>,
    threads: &[ThreadSpec],
    bvh: &Bvh,
    tol: f64,
    cancel: &pathcraft_geom::Cancel,
) -> Result<ExactResult, pathcraft_geom::Cancelled> {
    let mut out = ExactResult::default();
    let sections: BTreeMap<u32, (Section, f64)> = mills
        .iter()
        .map(|(&n, s)| {
            let reach = s.crest_radius.max(s.shank_radius).max(s.neck.radius());
            (n, (Section::new(s), reach))
        })
        .collect();
    let over = |out: &mut ExactResult| {
        out.unsupported = Some(format!(
            "the exact thread check passed its budget on one move ({MOVE_EVALS} evaluations, \
             {MAX_OPEN} open cells)"
        ));
    };
    for (i, mv) in moves.iter().enumerate() {
        cancel.check()?;
        if skip.contains(&mv.tag) {
            continue;
        }
        let Some((section, reach)) = sections.get(&mv.tool) else {
            continue;
        };
        let grow = Tip { path: mv.path }.grow();
        let mut budget = MOVE_EVALS;
        let found = deepest(
            &problems(mv, section, *reach, threads, bvh, tol, false),
            grow,
            tol,
            &mut budget,
        );
        out.evals = out.evals.saturating_add(MOVE_EVALS - budget);
        let Ok(found) = found else {
            over(&mut out);
            return Ok(out);
        };
        let Some((d, p)) = found else {
            continue;
        };
        out.gouges.insert(mv.tag, (d, p));
        // A continuation: the move before it is the same tool's, ends where this one starts,
        // and gouged; and no point passes the limit deeper than it lay at the start.
        let prev = i.checked_sub(1).and_then(|j| moves.get(j));
        let joined = prev.is_some_and(|pm| {
            let (a, b) = (Tip { path: pm.path }.at(1.0), Tip { path: mv.path }.at(0.0));
            pm.tool == mv.tool
                && hypot(hypot(a[0] - b[0], a[1] - b[1]), a[2] - b[2]) <= 1e-9
                && (skip.contains(&pm.tag) || out.gouges.contains_key(&pm.tag))
        });
        if !joined {
            continue;
        }
        let tip = Tip { path: mv.path };
        let fresh: Vec<Box<dyn Problem + '_>> =
            problems(mv, section, *reach, threads, bvh, tol, true)
                .into_iter()
                .map(|inner| {
                    Box::new(Fresh {
                        inner,
                        tip,
                        section,
                        tol,
                    }) as Box<dyn Problem + '_>
                })
                .collect();
        let mut budget = MOVE_EVALS;
        let again = deepest(&fresh, grow, tol, &mut budget);
        out.evals = out.evals.saturating_add(MOVE_EVALS - budget);
        // Past its budget the move is reported: a duplicate line is cheaper than a hidden one.
        if let Ok(None) = again {
            out.continued.insert(mv.tag);
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests;
