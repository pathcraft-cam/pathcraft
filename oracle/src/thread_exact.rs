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
//!   - its two end faces, the annulus between the minor and major radius at `z_lo` and `z_hi`,
//!     where the thread says material or the mesh does just beyond the end;
//!   - the mesh's triangles, except where a thread decides the point and calls it air (an
//!     internal thread's plain bore between the flats, an external one's major cylinder).
//!
//!   Every kept point is part material (its closure), so a kept point `d` inside the tool means
//!   the tool holds a ball of radius `d` about a point of the part.
//! * **The search.** Per move and surface piece, a best-first branch and bound over (position
//!   along the move, two surface parameters) maximises the depth. A cell's bound is the depth
//!   at its centre plus each parameter's Lipschitz constant times its half-width: the tool
//!   point's speed along the move, the surface point's speed in each parameter. A cell whose
//!   bound does not pass `max(best, tol.gouge)` by more than `ε` is dropped, as is a cell
//!   certified to hold no kept point. `ε` is `DIST_EPS` near the limit and grows by 1 % of
//!   how far the best already passed it, as in the region's searches. So a gouge deeper than
//!   `tol.gouge + DIST_EPS` is never missed, and a reported depth is a true depth at a kept
//!   point (a helix's radius drift is added on the safe side, as the region grows its pieces).
//! * **Bounds.** A move past its evaluation budget is `unsupported`, never a shortened answer.
//!   A tool wholly inside the part meets no surface point; the region's rays find that.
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
use std::collections::BinaryHeap;
use std::f64::consts::TAU;

/// Slack of the certified searches (mm), the region's (oracle.md §3, D95).
pub const DIST_EPS: f64 = 1e-4;

/// Most depth evaluations one move may spend; past it the check is `unsupported`.
pub const MOVE_EVALS: u64 = 40_000_000;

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
                (b1 > b0).then_some(Elem::Arc { c, r, a0: b0, a1: b1 })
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
            for w in tooth.bot.get(1..nb.saturating_sub(skip_last)).unwrap_or(&[]).windows(2) {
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
            let top_part: Vec<(f64, f64)> =
                tooth.top.get(1..top_end).unwrap_or(&[]).iter().rev().copied().collect();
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
        self.elems.iter().filter_map(|e| e.rho_at(h)).reduce(f64::max)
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

/// One search problem over a box of three parameters (module docs).
trait Problem {
    /// The box as `[lo, hi]` per parameter.
    fn domain(&self) -> [[f64; 2]; 3];
    /// The depth's Lipschitz constant in each parameter.
    fn lip(&self) -> [f64; 3];
    /// The depth at `c`, the world point it belongs to and whether that point is kept.
    fn eval(&self, c: [f64; 3]) -> (f64, [f64; 3], bool);
    /// Whether the cell is certain to hold no kept point.
    fn surely_not_kept(&self, c: [f64; 3], h: [f64; 3]) -> bool;
}

/// A thread's wall against a move that is not on the thread's screw: `(u, θ, z)`.
struct WallMove<'a> {
    t: &'a ThreadSpec,
    tip: Tip,
    section: &'a Section,
}

impl Problem for WallMove<'_> {
    fn domain(&self) -> [[f64; 2]; 3] {
        [[0.0, 1.0], [0.0, TAU], [self.t.z_lo, self.t.z_hi]]
    }
    fn lip(&self) -> [f64; 3] {
        let (lt, lz) = wall_lip(self.t);
        [self.tip.speed(), lt, lz]
    }
    fn eval(&self, c: [f64; 3]) -> (f64, [f64; 3], bool) {
        let p = wall_point(self.t, c[1], c[2]);
        (depth_at(self.section, p, self.tip.at(c[0])), p, true)
    }
    fn surely_not_kept(&self, _: [f64; 3], _: [f64; 3]) -> bool {
        false
    }
}

/// A thread's wall against a helix about the thread's axis (oracle.md §2c item 4, "Why this
/// is exact"). With `ψ = u·sweep` the angle turned, the tool at `u` is the tool at 0 moved by
/// the thread's screw through `ψ` and then along the axis by `δ = (k′ − c)·ψ`, `k′` the
/// helix's rise per radian turned counter-clockwise and `c` the screw's. The screw leaves the
/// wall in place, so the wall point `(θ′, z′)` taken back by it has the depth
/// `depth((θ′, z′) − tip(0) − δ ẑ)`, and it is a point of the thread where `z′ + c ψ` lies in
/// its Z range. Parameters `(u, θ′, z′)`; the depth's constant in `u` is `|k′ − c|·|sweep|`,
/// 0 on the thread's own lead, so the search is two-dimensional there.
struct WallScrew<'a> {
    t: &'a ThreadSpec,
    h: Helix,
    section: &'a Section,
    /// `k′ − c` and `c`.
    dk: f64,
    c: f64,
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
}

impl Problem for WallScrew<'_> {
    fn domain(&self) -> [[f64; 2]; 3] {
        let (a, b) = (self.c * self.psi(0.0), self.c * self.psi(1.0));
        [
            [0.0, 1.0],
            [0.0, TAU],
            [self.t.z_lo - a.max(b), self.t.z_hi - a.min(b)],
        ]
    }
    fn lip(&self) -> [f64; 3] {
        let (lt, lz) = wall_lip(self.t);
        [(self.dk * self.h.sweep).abs(), lt, lz]
    }
    fn eval(&self, c: [f64; 3]) -> (f64, [f64; 3], bool) {
        let p = wall_point(self.t, c[1], c[2]);
        let psi = self.psi(c[0]);
        let mut q = self.tip0();
        q[2] += self.dk * psi;
        let d = depth_at(self.section, p, q);
        let z = c[2] + self.c * psi;
        // The point where it lies at u: the screw through ψ.
        let world = wall_point(self.t, c[1] + psi, z);
        (d, world, (self.t.z_lo..=self.t.z_hi).contains(&z))
    }
    fn surely_not_kept(&self, c: [f64; 3], h: [f64; 3]) -> bool {
        let (a, b) = (self.c * self.psi(c[0] - h[0]), self.c * self.psi(c[0] + h[0]));
        let (lo, hi) = (c[2] - h[2] + a.min(b), c[2] + h[2] + a.max(b));
        hi < self.t.z_lo || lo > self.t.z_hi
    }
}

/// A mesh triangle against a move: `(u, s, t)`, the point `A + s (B − A) + s t (C − B)`. A
/// point a thread decides is not kept: there the wall is the part's surface.
struct TriMove<'a> {
    tri: [Vec3; 3],
    tip: Tip,
    section: &'a Section,
    threads: &'a [ThreadSpec],
}

impl TriMove<'_> {
    fn point(&self, s: f64, t: f64) -> [f64; 3] {
        let [a, b, c] = self.tri;
        let q = a + (b - a) * s + (c - b) * (s * t);
        [q.x, q.y, q.z]
    }
    fn geo_lip(&self) -> (f64, f64) {
        let [a, b, c] = self.tri;
        let (ab, bc) = ((b - a).length(), (c - b).length());
        (ab + bc, bc)
    }
}

impl Problem for TriMove<'_> {
    fn domain(&self) -> [[f64; 2]; 3] {
        [[0.0, 1.0], [0.0, 1.0], [0.0, 1.0]]
    }
    fn lip(&self) -> [f64; 3] {
        let (ls, lt) = self.geo_lip();
        [self.tip.speed(), ls, lt]
    }
    fn eval(&self, c: [f64; 3]) -> (f64, [f64; 3], bool) {
        let p = self.point(c[1], c[2]);
        let kept = !self.threads.iter().any(|t| decides_with_slack(t, p));
        (depth_at(self.section, p, self.tip.at(c[0])), p, kept)
    }
    fn surely_not_kept(&self, c: [f64; 3], h: [f64; 3]) -> bool {
        // The cell's image is a bilinear patch, inside the convex hull of its four corners:
        // its heights lie between theirs, its distance from an axis at most their largest and
        // at least the hull's (the distance from the axis to the projected corners' hull).
        let corners = [(-1.0, -1.0), (-1.0, 1.0), (1.0, -1.0), (1.0, 1.0)]
            .map(|(i, j)| self.point(c[1] + i * h[1], c[2] + j * h[2]));
        let zlo = corners.iter().map(|p| p[2]).fold(f64::INFINITY, f64::min);
        let zhi = corners.iter().map(|p| p[2]).fold(f64::NEG_INFINITY, f64::max);
        self.threads.iter().any(|t| {
            let (ax, ay) = (t.axis_point[0], t.axis_point[1]);
            let xy = corners.map(|p| (p[0] - ax, p[1] - ay));
            let rmax = xy.iter().map(|q| hypot(q.0, q.1)).fold(0.0, f64::max);
            let rmin = hull_distance(&xy);
            zlo >= t.z_lo - RING_SLACK
                && zhi <= t.z_hi + RING_SLACK
                && rmin >= 0.5 * t.minor_d() - RING_SLACK
                && rmax <= 0.5 * t.major_d + RING_SLACK
        })
    }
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

/// Whether `t` decides `p`, its ring and range widened by [`RING_SLACK`].
fn decides_with_slack(t: &ThreadSpec, p: [f64; 3]) -> bool {
    let (r, _, z) = t.cylindrical(p);
    (t.z_lo - RING_SLACK..=t.z_hi + RING_SLACK).contains(&z)
        && (0.5 * t.minor_d() - RING_SLACK..=0.5 * t.major_d + RING_SLACK).contains(&r)
}

/// A cell of the search: centre, half-widths, its centre's depth and bound.
#[derive(Debug, Clone, Copy)]
struct Cell3 {
    c: [f64; 3],
    h: [f64; 3],
    depth: f64,
    bound: f64,
}

impl PartialEq for Cell3 {
    fn eq(&self, o: &Self) -> bool {
        self.cmp(o) == Ordering::Equal
    }
}
impl Eq for Cell3 {}
impl PartialOrd for Cell3 {
    fn partial_cmp(&self, o: &Self) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}
impl Ord for Cell3 {
    fn cmp(&self, o: &Self) -> Ordering {
        self.bound
            .total_cmp(&o.bound)
            .then_with(|| o.c[0].total_cmp(&self.c[0]))
            .then_with(|| o.c[1].total_cmp(&self.c[1]))
            .then_with(|| o.c[2].total_cmp(&self.c[2]))
    }
}

/// The best-first branch and bound of one problem (module docs). `best` carries the move's
/// deepest kept depth (with `grow` added) and where; `budget` counts evaluations down.
/// Returns false when the budget ran out.
fn search(
    pr: &dyn Problem,
    grow: f64,
    tol: f64,
    best: &mut Option<(f64, [f64; 3])>,
    budget: &mut u64,
) -> bool {
    let dom = pr.domain();
    let lips = pr.lip();
    if lips.iter().any(|l| !l.is_finite())
        || dom.iter().any(|[a, b]| !(a.is_finite() && b.is_finite() && a <= b))
    {
        *budget = 0;
        return false;
    }
    let mk = |c: [f64; 3], h: [f64; 3], budget: &mut u64| -> (Cell3, [f64; 3], bool) {
        *budget = budget.saturating_sub(1);
        let (d, p, kept) = pr.eval(c);
        let d = d + grow;
        let spread = lips[0] * h[0] + lips[1] * h[1] + lips[2] * h[2];
        (
            Cell3 {
                c,
                h,
                depth: d,
                bound: d + spread,
            },
            p,
            kept,
        )
    };
    let centre = dom.map(|[a, b]| 0.5 * (a + b));
    let half = dom.map(|[a, b]| 0.5 * (b - a));
    let mut heap = BinaryHeap::new();
    let (root, p, kept) = mk(centre, half, budget);
    let note = |cell: &Cell3, p: [f64; 3], kept: bool, best: &mut Option<(f64, [f64; 3])>| {
        if kept && best.is_none_or(|b| cell.depth > b.0) {
            *best = Some((cell.depth, p));
        }
    };
    note(&root, p, kept, best);
    heap.push(root);
    while let Some(cell) = heap.pop() {
        let floor = best.map_or(tol, |b| b.0.max(tol));
        let eps = DIST_EPS + 0.01 * (floor - tol);
        if cell.bound <= floor + eps {
            // Best first: no cell left can pass.
            break;
        }
        if *budget == 0 || heap.len() > MAX_OPEN {
            *budget = 0;
            return false;
        }
        if pr.surely_not_kept(cell.c, cell.h) {
            continue;
        }
        let spread = cell.bound - cell.depth;
        if spread < 1e-9 {
            // Too small to split: its centre was noted when it was made.
            continue;
        }
        let axis = (0..3)
            .max_by(|&i, &j| {
                (lips[i] * cell.h[i])
                    .total_cmp(&(lips[j] * cell.h[j]))
                    .then(j.cmp(&i))
            })
            .unwrap_or(0);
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
            let (child, p, kept) = mk(c, h, budget);
            note(&child, p, kept, best);
            heap.push(child);
        }
    }
    true
}

/// Whether a helix runs on the thread's screw axis (its centre on the axis to 1e-9 mm), and
/// its rise per radian turned counter-clockwise.
fn coaxial(h: &Helix, t: &ThreadSpec) -> Option<f64> {
    let on_axis =
        hypot(h.cx - t.axis_point[0], h.cy - t.axis_point[1]) <= 1e-9 && h.sweep != 0.0;
    on_axis.then(|| h.k * h.sweep.abs() / h.sweep)
}

/// The exact check of every move (module docs): the deepest kept surface point inside the
/// tool, per move whose depth passes `tol`.
pub fn exact_gouges(
    mills: &BTreeMap<u32, MillShape>,
    moves: &[MillMove],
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
    for mv in moves {
        cancel.check()?;
        let Some((section, reach)) = sections.get(&mv.tool) else {
            continue;
        };
        let tip = Tip { path: mv.path };
        let grow = tip.grow();
        // The box the tool can reach: the path's box grown by its widest radius, from the
        // lowest tip up (the shank has no end).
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
        let mut problems: Vec<Box<dyn Problem + '_>> = Vec::new();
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
                MillPath::Helix(h, _) if let Some(k) = coaxial(&h, t) => {
                    let c = screw_rise(t);
                    problems.push(Box::new(WallScrew {
                        t,
                        h,
                        section,
                        dk: k - c,
                        c,
                    }));
                }
                _ => problems.push(Box::new(WallMove { t, tip, section })),
            }
        }
        bvh.for_each_overlapping(bmin, bmax, |tri| {
            problems.push(Box::new(TriMove {
                tri: *tri,
                tip,
                section,
                threads,
            }))
        });
        let mut best: Option<(f64, [f64; 3])> = None;
        let mut budget = MOVE_EVALS;
        for pr in &problems {
            let ok = search(pr.as_ref(), grow, tol, &mut best, &mut budget);
            if !ok {
                out.unsupported = Some(format!(
                    "the exact thread check passed its budget on one move ({MOVE_EVALS} evaluations, \
                     {MAX_OPEN} open cells)"
                ));
                break;
            }
        }
        out.evals = out.evals.saturating_add(MOVE_EVALS - budget);
        if out.unsupported.is_some() {
            return Ok(out);
        }
        if let Some((d, p)) = best
            && d > tol
        {
            out.gouges.insert(mv.tag, (d, p));
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests;
