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
//!   - the mesh's triangles, except in a thread's ring within its Z range ([`in_ring`]). There
//!     the wall is the part's surface and the mesh's (an internal thread's plain bore, an
//!     external one's major cylinder) is not.
//!
//!   Every kept point is part material (its closure), so a kept point `d` inside the tool means
//!   the tool holds a ball of radius `d` about a point of the part. The thread's end faces
//!   are left to the region's rays: they are planes normal to the Z rays. An end face is the
//!   annulus at `z_lo` and `z_hi` over the ring and the skin band on its air side
//!   ([`end_face`]): where a drilled bore leaves a skin, the part's top over the skin is the
//!   thread's end as much as the ring's is, and the groove opens through it. Only horizontal
//!   triangles at exactly those heights count; a floor or a step anywhere else is judged by
//!   its depth. This leaves less to the exact check than judging every face would, and what it
//!   leaves cannot hide a gouge the exact check alone would see. Over a skin thinner than
//!   `tol.gouge` every removed point under the top lies within the skin of the bore, under
//!   `tol.gouge` by the rays' measure. Over a thicker one the bore is no skin triangle and
//!   counts its depth, and at one height a point's depth in the tool never falls toward the
//!   tool's axis (the section is the region under `ρ_U(h)`: shifting the nearest point outside
//!   it outward keeps it outside, at the same distance). So with the tool's axis inside the
//!   bore, the bore's top edge on the segment from a band point toward that axis lies at least
//!   as deep as the band point, and is judged. With the axis outside the bore the argument
//!   does not hold, and the band is the Z rays' alone, as the ring's end face is (and was on
//!   main). An upward ledge at `z_lo`
//!   (material below, outside the Z range) is the same plane and the same argument. No G-code plunge can cut the band alone, so its limit is tested on the rays
//!   with a synthetic removal (`a_removal_under_the_thread_end_over_the_skin_band_is_judged_by_the_rays`).
//! * **The witness** (issues #494, #512). A drilled bore a little inside an internal thread's
//!   minor diameter (outside an external one's major) leaves a skin of material the groove
//!   cuts through. A bore point's depth in the tool then overstates the gouge, which by the
//!   rays' measure is no deeper than the skin. So a point of a *skin triangle* ([`Skin`]: its
//!   inward normal at least half radial into the thread's material) that lies in the skin,
//!   within `tol.gouge` of the ring and in the Z range, has the value `min(d, w)`, `w` its
//!   witness ([`witness`]): the deepest removed point on the horizontal line from it along the
//!   normal's horizontal part, for as long as the line is inside the tool. The tool's section
//!   at one height is a disc, so that is one chord, every point of which the tool holds at
//!   that instant: a reported value is a removed point that deep in the part by the rays' own
//!   definition. Every other mesh point (a floor, a top face, a box's edge, a bore outside
//!   the skin) has its depth as its value, as without a thread.
//!   - **The prune.** A skin cell's values are at most `max(s, tol.gouge)`, `s` the skin's
//!     thickness over `cos β` ([`skin_cap`]), when the move holds the *certificate*
//!     ([`certified`]): no point of the offset wall `r = U(s)` ([`offset_radius`], on or
//!     inside the wall's offset `tol.gouge` into its material) lies inside the tool anywhere
//!     on the move. Proof, for a skin point `y` and a sample `x` on
//!     its line (internal thread; the external one is the mirror, with the radius falling):
//!     1. The line is horizontal and its direction has a radial component `cos β ≥ 1/2` at
//!        `y`, so along it `r(t)² = r_y² + 2 r_y t cos β + t² ≥ (r_y + t cos β)²`: the radius
//!        grows, at least `cos β` per mm, and the height stays the thread's.
//!     2. A sample short of the minor radius is mesh material, and its measure is at most its
//!        mesh distance, at most `|x − y| = t ≤ (r₁ − r_y)/cos β = s`.
//!     3. A sample at `r ≥ r₁` in the Z range has the measure at most its distance to the wall
//!        in its axial half-plane (`gouge_distance`'s wall term there, in the ring and beyond
//!        the major radius alike). It passes `tol.gouge` only where that distance does, so
//!        where `r ≥ U(s_x)`: on or past the offset wall.
//!     4. Along the line `g(t) = r(t) − U(s(t))` is continuous (`U` is, and the phase is along
//!        a line clear of the axis), negative at `y` (`r_y < r₁ ≤ W ≤ U`), and at least 0 at
//!        such a sample: so the line crosses the offset wall between them, at a point of the
//!        chord, inside the tool. The certificate says no such point exists.
//!
//!     So with the certificate every sample is under `max(s, tol.gouge)`, and so is
//!     `min(d, w)`. Without it a skin cell is bounded by its depth alone. The offset, not a
//!     radial shift, is what a correct helix needs: its flanks overlap the wall by up to the
//!     lead angle's 0.007 mm, twice that radially on a 30° flank. The certificate is a
//!     wall search over the offset wall (on the thread's screw for a coaxial helix, as the
//!     wall's own), decided against `−2·DIST_EPS`: it rests on no assumption about the move
//!     or the tool. A line that turns about the axis is searched first on the helix fitted
//!     through it ([`chord_fit`]), its stray added to every depth; a certificate found there
//!     holds for the line, and the plain search decides where none is found ([`certified`]). Samples are `5e-4` mm apart along the chord, so a sampled witness falls
//!     short of the line's deepest point by at most that times the measure's Lipschitz
//!     constant (1 for the mesh's distance, `√(1 + (P/2πr)²)`, 1.0021 for M6×1 at its minor
//!     radius, for a thread's axial distance): under 0.0006 mm. A value is noted at the move's
//!     deepest instant for its point (the inner search's maximum of the depth).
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
//!   - **Centred bounds** (#31). The plain wall search (`shift` 0) bounds a cell and an
//!     interval of `u` also by a centred form ([`centred_cell`], [`centred_bound`],
//!     [`WallMove::enclosures`]), and keeps the smaller of the two bounds. Near contact the
//!     tool's flank lies almost parallel to the thread's, so the depth barely changes along
//!     the wall, and the Lipschitz bound needs cells about 1e-4 mm wide over the whole patch
//!     where the deepest point lies just under the limit. The centred form uses the
//!     derivatives instead, so its excess shrinks with the square of the cell's width. The
//!     depth is at most `max(0, d_e)` for any element `e` of the section (inside it is the
//!     least of them, outside it is negative), and for a segment `d_e ≤ |ℓ| + x`, linear in
//!     `(ρ, h)` (`ℓ` and the foot `τ`); by the mean value theorem (Clarke's, at the profile's
//!     breaks) each lies within its centre value plus its derivative's enclosure times the
//!     half-widths. The enclosure is used only where the centre lies in the tool (outside,
//!     `|ℓ|` overstates the depth by more than any split removes); the inner search over `u`
//!     is then best-first over intervals with the same two bounds, and the cell is split
//!     along the parameter whose share of the bound is largest. That search stops at a cap,
//!     short of the inner search's precision, so a cell too small to split ([`MIN_SPREAD`]),
//!     which is dropped once made, is searched by the inner search alone, as without centred
//!     bounds. A section element that is not a segment (a round crest) has no centred bound,
//!     and its cells are bounded as before.
//!   - **Deciding.** Below the limit, a cell whose bound does not pass `tol.gouge + DIST_EPS`
//!     is dropped, so a gouge deeper than that is never missed. Once a kept point passes
//!     `tol.gouge` the move is a gouge and its search stops: the reported depth is a true
//!     depth past the limit, at most the deepest (a helix's radius drift is added on the safe
//!     side, as the region grows its pieces).
//!   - The verifier reports these gouges for the moves the rays did not blame. A move that
//!     starts where the one before it ended, inside that move's gouge, holds the same points
//!     as deep, and is reported again only where it reaches deeper.
//! * **Several cores.** A move's search is a function of the move alone, with its own budget,
//!   so the moves run on [`crate::par::map`]; what depends on the moves before (the first
//!   move past its budget, a continued gouge) is decided afterwards in program order.
//! * **Bounds.** A move past its evaluation budget or its open cells is `unsupported`, never a
//!   shortened answer. The check goes on with the moves after it, so their gouges are named
//!   too (#31); the first move past its budget locates the finding. A tool wholly inside the part meets no surface point; the region's rays
//!   find that.
//!
//! Source: branch and bound with Lipschitz bounds (R. Horst and H. Tuy, "Global Optimization:
//! Deterministic Approaches", 3rd ed., 1996, ch. XI; S. A. Piyavskii, "An algorithm for finding
//! the absolute extremum of a function", USSR Comput. Math. 12(4), 1972); the centred (mean
//! value) form of an interval enclosure (R. E. Moore, R. B. Kearfott and M. J. Cloud,
//! "Introduction to Interval Analysis", SIAM, 2009), with Lebourg's mean value theorem for
//! Lipschitz functions (F. H. Clarke, "Optimization and Nonsmooth Analysis", 1983, §2.3); the
//! distance from a point to a segment and to a circular arc (elementary geometry); the ISO 68-1
//! basic profile as [`crate::thread::ThreadSpec`] gives it.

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

    /// The element of the boundary nearest `(ρ, h)`. Whatever the element, the depth is at
    /// most `max(0, its distance)`: inside, the depth is the least distance of all elements;
    /// outside, it is negative ([`centred_bound`]).
    fn nearest(&self, rho: f64, h: f64) -> Option<Elem> {
        self.elems
            .iter()
            .map(|e| (e.dist((rho, h)), *e))
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, e)| e)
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
    /// Set when a move passed its budget (the moves after it are still checked).
    pub unsupported: Option<String>,
    /// The tag of the first move that passed its budget, for the finding's location.
    pub unsupported_tag: Option<u32>,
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

    /// The tip's velocity in `u` at `u`, and a bound of how fast its XY part turns: `|v_xy(u)
    /// − v_xy(u′)| ≤ turn·|u − u′|` (0 on a line, `e·sweep²` on a helix).
    fn velocity(&self, u: f64) -> ([f64; 3], f64) {
        match self.path {
            MillPath::Line(a, b) => ([b[0] - a[0], b[1] - a[1], b[2] - a[2]], 0.0),
            MillPath::Helix(h, _) => {
                let a = h.alpha0 + u * h.sweep;
                let w = h.e * h.sweep;
                (
                    [-w * m::sin(a), w * m::cos(a), h.k * h.sweep.abs()],
                    h.e * h.sweep * h.sweep,
                )
            }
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

/// The wall point of `t` at angle `th` and height `z`, or with `shift > 0` the point of the
/// offset wall ([`offset_radius`]) there.
fn wall_point(t: &ThreadSpec, th: f64, z: f64, shift: f64) -> [f64; 3] {
    let s = t.phase(th, z);
    let r = if shift > 0.0 {
        offset_radius(t, s, shift)
    } else {
        t.wall_radius(s)
    };
    [
        t.axis_point[0] + r * m::cos(th),
        t.axis_point[1] + r * m::sin(th),
        z,
    ]
}

/// The wall's Lipschitz constants in `θ` and `z`, the wall moved `shift` into the material:
/// `W` changes by `(r₂ − r₁)/(5P/16)` per mm of phase, and the phase by `P/2π` per radian and
/// 1 per mm of `z`; the radius is at most the ring's outer radius plus `shift`.
fn wall_lip(t: &ThreadSpec, shift: f64) -> (f64, f64) {
    let (r1, r2) = (0.5 * t.minor_d(), 0.5 * t.major_d);
    let slope = (r2 - r1) / (5.0 * t.pitch / 16.0);
    let r_max = t.ring_radii().1;
    (
        r_max + shift.abs() + slope * t.pitch / TAU,
        hypot(1.0, slope),
    )
}

/// The samples of [`offset_radius`] across `[−shift, shift]`.
const OFFSET_SAMPLES: i32 = 8;

/// The radius at phase `s` of a surface on or inside the wall's offset `shift` into the
/// material in the axial half-plane (module docs, "The witness"). For an internal thread the
/// material is `r ≥ W(s)`, so the points at least `shift` from the wall are those above every
/// circle of radius `shift` about a wall point: `r ≥ max_{|δ| ≤ shift} W(s + δ) +
/// √(shift² − δ²)`. The maximum over `2·OFFSET_SAMPLES + 1` values of `δ` is at most that,
/// so every point `shift` deep or more lies on or beyond the surface returned. Mirrored (the
/// minimum, less the root) for an external thread. Each term changes with `s` as `W` does, so
/// the wall's Lipschitz constants hold.
fn offset_radius(t: &ThreadSpec, s: f64, shift: f64) -> f64 {
    let k = into_material(t);
    let mut best = k * f64::NEG_INFINITY;
    for i in -OFFSET_SAMPLES..=OFFSET_SAMPLES {
        let d = shift * f64::from(i) / f64::from(OFFSET_SAMPLES);
        let r = t.wall_radius(s + d) + k * (shift * shift - d * d).max(0.0).sqrt();
        best = if k > 0.0 { best.max(r) } else { best.min(r) };
    }
    best
}

/// The radial direction into a thread's material: `+1` (outward) for an internal thread,
/// `−1` for an external one.
fn into_material(t: &ThreadSpec) -> f64 {
    match t.kind {
        crate::thread::ThreadKind::Internal => 1.0,
        crate::thread::ThreadKind::External => -1.0,
    }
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
    /// [`Problem::kept_u`] and [`Problem::cell_u`] for a caller that holds `p`, the surface
    /// point [`Problem::point`] gives at `c`: the same answers, without working the point out
    /// again (an offset wall's costs 17 wall radii).
    fn kept_u_at(&self, c: [f64; 2], _p: [f64; 3]) -> Option<[f64; 2]> {
        self.kept_u(c)
    }
    fn cell_u_at(&self, c: [f64; 2], h: [f64; 2], _p: [f64; 3]) -> Option<[f64; 2]> {
        self.cell_u(c, h)
    }
    /// Where the point at `c` lies in the workpiece when the move is at `u`.
    fn world(&self, c: [f64; 2], u: f64) -> [f64; 3];
    /// The value of the point at `c` held `d` deep in the tool with the move at `u`: `d`, or
    /// where the point has a witness (module docs, "The witness"), at most the deepest removed
    /// point on its witness line. Its samples count against `budget`.
    fn value(&self, _c: [f64; 2], d: f64, _u: f64, _budget: &mut u64) -> f64 {
        d
    }
    /// A certified upper bound of every value in the cell `c ± h` that holds without its
    /// depth (module docs, "The witness", the prune), or `None`.
    fn value_cap(&self, _c: [f64; 2], _h: [f64; 2]) -> Option<f64> {
        None
    }
    /// Whether the problem bounds its cells by [`Problem::centred`] (module docs, "Centred
    /// bounds").
    fn has_centred(&self) -> bool {
        false
    }
    /// An upper bound of the depth over the cell `c ± h` and the move over `u` by the centred
    /// form ([`centred_bound`]), or `None` where it does not apply.
    fn centred(&self, _c: [f64; 2], _h: [f64; 2], _u: [f64; 2]) -> Option<Centred> {
        None
    }
}

/// A centred bound ([`centred_bound`]): the bound, and what each of `θ`/`s`, `z`/`t` and `u`
/// adds to it (where a split helps most).
#[derive(Debug, Clone, Copy)]
struct Centred {
    bound: f64,
    parts: [f64; 3],
}

/// A closed interval, for the derivatives' enclosures of [`centred_bound`].
#[derive(Debug, Clone, Copy)]
struct Iv(f64, f64);

impl Iv {
    fn around(c: f64, r: f64) -> Iv {
        Iv(c - r, c + r)
    }
    fn add(self, o: Iv) -> Iv {
        Iv(self.0 + o.0, self.1 + o.1)
    }
    fn mul(self, o: Iv) -> Iv {
        let p = [self.0 * o.0, self.0 * o.1, self.1 * o.0, self.1 * o.1];
        Iv(
            p.iter().copied().fold(f64::INFINITY, f64::min),
            p.iter().copied().fold(f64::NEG_INFINITY, f64::max),
        )
    }
    fn scale(self, k: f64) -> Iv {
        if k >= 0.0 {
            Iv(k * self.0, k * self.1)
        } else {
            Iv(k * self.1, k * self.0)
        }
    }
    fn clip_unit(self) -> Iv {
        Iv(self.0.max(-1.0), self.1.min(1.0))
    }
    /// The largest magnitude in the interval.
    fn mag(self) -> f64 {
        self.0.abs().max(self.1.abs())
    }
}

/// The centred bound of the depth near one element of the tool's section (module docs,
/// "Centred bounds"). `seg` is the element nearest the meridian point `(ρ, h)` at the box's
/// centre; `drho` and `dh` enclose the derivatives of `ρ` and `h` in each of the box's three
/// variables over the whole box, and `half` holds its half-widths. The depth is at most
/// `max(0, dist(seg))`, and the distance to a segment is at most `|ℓ| + x`, `ℓ` the signed
/// distance to its line and `x` how far the foot of the point lies past the segment's ends;
/// `ℓ` and the foot's position `τ` are linear in `(ρ, h)`, so by the mean value theorem each
/// lies within its centre value plus the sum of its derivative's largest magnitude times the
/// half-width. `None` for an element that is not a segment.
fn centred_bound(
    seg: Elem,
    rho: f64,
    h: f64,
    drho: [Iv; 3],
    dh: [Iv; 3],
    half: [f64; 3],
) -> Option<Centred> {
    let Elem::Seg(a, b) = seg else {
        return None;
    };
    let (ex, ey) = (b.0 - a.0, b.1 - a.1);
    let len = hypot(ex, ey);
    if len.is_nan() || len <= 0.0 {
        return None;
    }
    let t = (ex / len, ey / len);
    let n = (-t.1, t.0);
    let lin = |k: (f64, f64)| -> (f64, [f64; 3]) {
        let c = k.0 * (rho - a.0) + k.1 * (h - a.1);
        let mut parts = [0.0; 3];
        for (i, part) in parts.iter_mut().enumerate() {
            let (dr, dz, w) = match (drho.get(i), dh.get(i), half.get(i)) {
                (Some(&dr), Some(&dz), Some(&w)) => (dr, dz, w),
                _ => return (c, [f64::INFINITY; 3]),
            };
            *part = dr.scale(k.0).add(dz.scale(k.1)).mag() * w;
        }
        (c, parts)
    };
    let (l, lp) = lin(n);
    let (tau, tp) = lin(t);
    let (ls, ts) = (lp.iter().sum::<f64>(), tp.iter().sum::<f64>());
    let past = (-(tau - ts)).max(tau + ts - len).max(0.0);
    let mut parts = lp;
    if past > 0.0 {
        for (p, q) in parts.iter_mut().zip(tp) {
            *p += q;
        }
    }
    let bound = l.abs() + ls + past;
    bound.is_finite().then_some(Centred { bound, parts })
}

/// The wall radius `W` and its slope `dW/ds` over the phases `[s0, s1]`, as enclosures: the
/// profile ([`ThreadSpec::profile_radius`]) is `clamp(r₁ + (|s′| − P/8)·σ, lo, hi)`, `s′` the
/// phase folded into `[−P/2, P/2)` and `σ` the flank's slope, so it is linear between the
/// breaks `kP + {0, P/2, ±a_lo, ±a_hi}` (`a_lo`, `a_hi` where the line meets the clamps):
/// the radius's extremes lie at the ends and the breaks, and the slope on each piece is its
/// value at the piece's middle.
fn wall_ranges(t: &ThreadSpec, s0: f64, s1: f64) -> (Iv, Iv) {
    let p = t.pitch;
    let (r1, r2) = (0.5 * t.minor_d(), 0.5 * t.major_d);
    let sigma = (r2 - r1) / (5.0 * p / 16.0);
    let (lo, hi) = t.wall_radii();
    let full = (Iv(lo, hi), Iv(-sigma, sigma));
    let fits = s0 <= s1 && s1 - s0 <= p && sigma.is_finite() && sigma > 0.0;
    if !fits {
        return full;
    }
    let (a_lo, a_hi) = (p / 8.0 + (lo - r1) / sigma, p / 8.0 + (hi - r1) / sigma);
    let mut pts = vec![s0, s1];
    let k0 = (s0 / p).floor() - 1.0;
    for i in 0..4 {
        let k = (k0 + f64::from(i)) * p;
        for o in [0.0, 0.5 * p, -0.5 * p, a_lo, -a_lo, a_hi, -a_hi] {
            let b = k + o;
            if b > s0 && b < s1 {
                pts.push(b);
            }
        }
    }
    pts.sort_by(f64::total_cmp);
    let mut w = Iv(f64::INFINITY, f64::NEG_INFINITY);
    for &q in &pts {
        let r = t.wall_radius(q);
        w = Iv(w.0.min(r), w.1.max(r));
    }
    let mut d = Iv(f64::INFINITY, f64::NEG_INFINITY);
    for pair in pts.windows(2) {
        if let [x, y] = pair {
            let mid = 0.5 * (x + y);
            let sp = (mid + 0.5 * p).rem_euclid(p) - 0.5 * p;
            let v = r1 + (sp.abs() - p / 8.0) * sigma;
            let slope = if v < lo || v > hi {
                0.0
            } else {
                sigma * sp.signum()
            };
            d = Iv(d.0.min(slope), d.1.max(slope));
        }
    }
    if d.0 > d.1 { full } else { (w, d) }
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
    let (root, w0) = (fm + l * 0.5 * (u1 - u0), 0.5 * (u1 - u0));
    // The whole range is decided at once, as the loop below would decide it at its first
    // step: most cells of a short move end here, and need no heap.
    if root <= best.0 + eta || root <= stop || *budget == 0 || w0 < 1e-12 {
        return (best.0, best.1, root.max(best.0));
    }
    // Intervals by their bound: (bound, centre, half-width).
    let mut heap: BinaryHeap<(Key, u64)> = BinaryHeap::new();
    let mut seq = 0u64;
    heap.push((Key(root, mid, w0), seq));
    let mut upper = root;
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
/// With `shift > 0` it is the wall moved that far into the material, the surface of the
/// witness's certificate ([`certified`]).
struct WallMove<'a> {
    t: &'a ThreadSpec,
    tip: Tip,
    section: &'a Section,
    /// The tool's widest radius, grown by the drift.
    reach: f64,
    shift: f64,
}

impl Problem for WallMove<'_> {
    fn domain(&self) -> [[f64; 2]; 2] {
        [[0.0, TAU], [self.t.z_lo, self.t.z_hi]]
    }
    fn lip(&self, _: [f64; 2], _: [f64; 2]) -> [f64; 2] {
        let (lt, lz) = wall_lip(self.t, self.shift);
        [lt, lz]
    }
    fn lip_u(&self) -> f64 {
        self.tip.speed()
    }
    fn point(&self, c: [f64; 2]) -> [f64; 3] {
        wall_point(self.t, c[0], c[1], self.shift)
    }
    fn depth(&self, p: [f64; 3], u: f64) -> f64 {
        depth_at(self.section, p, self.tip.at(u))
    }
    fn kept_u(&self, c: [f64; 2]) -> Option<[f64; 2]> {
        self.kept_u_at(c, self.point(c))
    }
    fn cell_u(&self, c: [f64; 2], h: [f64; 2]) -> Option<[f64; 2]> {
        self.cell_u_at(c, h, self.point(c))
    }
    fn kept_u_at(&self, _: [f64; 2], p: [f64; 3]) -> Option<[f64; 2]> {
        reach_window(&self.tip.path, p, self.reach)
    }
    fn cell_u_at(&self, c: [f64; 2], h: [f64; 2], p: [f64; 3]) -> Option<[f64; 2]> {
        let l = self.lip(c, h);
        let rad = l[0] * h[0] + l[1] * h[1];
        reach_window(&self.tip.path, p, self.reach + rad)
    }
    fn world(&self, c: [f64; 2], _: f64) -> [f64; 3] {
        self.point(c)
    }
    fn has_centred(&self) -> bool {
        self.shift == 0.0
    }
    /// The centred bound over the cell and `u` (module docs, "Centred bounds"). With `P(θ, z)
    /// = A + W(s)·r̂(θ) + z ẑ`, `s` the phase, and `D = P_xy − T_xy(u)`, the meridian point is
    /// `ρ = |D|`, `h = z − T_z(u)`, and `∂ρ = ê·∂D` with `ê = D/ρ`: `∂ρ/∂θ = W′ s_θ (ê·r̂) + W
    /// (ê·t̂)`, `∂ρ/∂z = W′ (ê·r̂)`, `∂ρ/∂u = −ê·T′_xy`. Over the box `D` moves at most `δ`
    /// from its centre value, so `ê` moves at most `2δ/ρ` (`|â − b̂| ≤ 2|a − b|/|a|`) and `r̂`,
    /// `t̂` at most the half-width in `θ`; the dot products are enclosed by that. Where `2δ`
    /// is not below `ρ` (the tool's axis may pass the point) there is no bound.
    fn centred(&self, c: [f64; 2], h: [f64; 2], u: [f64; 2]) -> Option<Centred> {
        let (rho, hh, drho, dh) = self.enclosures(c, h, u)?;
        let seg = self.section.nearest(rho, hh)?;
        centred_bound(seg, rho, hh, drho, dh, [h[0], h[1], 0.5 * (u[1] - u[0])])
    }
}

impl WallMove<'_> {
    /// The meridian point `(ρ, h)` at the box's centre and the enclosures of the derivatives
    /// of `ρ` and `h` in `θ`, `z` and `u` over the box, for [`Problem::centred`] (whose docs
    /// give the derivation); `None` on the offset wall or where the tool's axis may pass the
    /// point.
    fn enclosures(
        &self,
        c: [f64; 2],
        h: [f64; 2],
        [u0, u1]: [f64; 2],
    ) -> Option<(f64, f64, [Iv; 3], [Iv; 3])> {
        if self.shift != 0.0 {
            return None;
        }
        let t = self.t;
        let (um, w) = (0.5 * (u0 + u1), 0.5 * (u1 - u0));
        let p = self.point(c);
        let q = self.tip.at(um);
        let (dx, dy) = (p[0] - q[0], p[1] - q[1]);
        let rho = hypot(dx, dy);
        let hh = p[2] - q[2];
        let s_th = -screw_rise(t);
        let s_c = t.phase(c[0], c[1]);
        let s_h = s_th.abs() * h[0] + h[1];
        let (wr, wd) = wall_ranges(t, s_c - s_h, s_c + s_h);
        let wc = t.wall_radius(s_c);
        let (v, turn) = self.tip.velocity(um);
        let speed_xy = hypot(v[0], v[1]);
        let delta = (wr.1 - wr.0) + wc * h[0] + speed_xy * w;
        let e = 2.0 * delta / rho;
        if e.is_nan() || e >= 1.0 {
            return None;
        }
        let (ct, st) = (m::cos(c[0]), m::sin(c[0]));
        let er = Iv::around((dx * ct + dy * st) / rho, e + h[0]).clip_unit();
        let et = Iv::around((-dx * st + dy * ct) / rho, e + h[0]).clip_unit();
        let g = Iv::around((dx * v[0] + dy * v[1]) / rho, speed_xy * e + turn * w);
        let drho = [
            wd.scale(s_th).mul(er).add(wr.mul(et)),
            wd.mul(er),
            g.scale(-1.0),
        ];
        let dh = [Iv(0.0, 0.0), Iv(1.0, 1.0), Iv(-v[2], -v[2])];
        Some((rho, hh, drho, dh))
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
    /// As [`WallMove`]'s.
    shift: f64,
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
        let (lt, lz) = wall_lip(self.t, self.shift);
        [lt, lz]
    }
    fn lip_u(&self) -> f64 {
        (self.dk * self.h.sweep).abs()
    }
    fn point(&self, c: [f64; 2]) -> [f64; 3] {
        wall_point(self.t, c[0], c[1], self.shift)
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
        wall_point(self.t, c[0] + psi, c[1] + self.c * psi, self.shift)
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
    /// The thread whose skin the triangle faces, where it has a witness ([`Skin::of`]).
    skin: Option<Skin<'a>>,
    /// The height and skin band of a horizontal triangle at some thread's end, where it lies
    /// at one ([`end_face`]).
    end: Option<(f64, f64)>,
}

/// The height `z` and skin band `band` of a horizontal triangle (its vertices at one height)
/// at the `z_lo` or `z_hi` of some thread, whose end face it may be part of (module docs, "The
/// surface"); which thread's, if any, depends on the point ([`end_threads`]): two threads may
/// end at one height (#538).
fn end_face(tri: &[Vec3; 3], threads: &[ThreadSpec], band: f64) -> Option<(f64, f64)> {
    let [a, b, c] = *tri;
    if a.z != b.z || b.z != c.z {
        return None;
    }
    end_threads(threads, a.z).next().map(|_| (a.z, band))
}

/// The threads with an end at height `z`.
fn end_threads(threads: &[ThreadSpec], z: f64) -> impl Iterator<Item = &ThreadSpec> {
    threads
        .iter()
        .filter(move |t| (z - t.z_lo).abs() <= RING_SLACK || (z - t.z_hi).abs() <= RING_SLACK)
}

/// The radii of a thread's end face: its ring and the skin band on its air side.
fn end_radii(t: &ThreadSpec, band: f64) -> (f64, f64) {
    let (lo, hi) = ring(t);
    match t.kind {
        crate::thread::ThreadKind::Internal => (lo - band, hi),
        crate::thread::ThreadKind::External => (lo, hi + band),
    }
}

/// A triangle of the mesh facing a thread's air side across a skin (module docs, "The
/// witness"): its inward unit normal's component along the radial direction into the thread's
/// material is at least [`SKIN_COS`] at its centroid (so not a floor, a top or a step face).
#[derive(Clone, Copy)]
struct Skin<'a> {
    t: &'a ThreadSpec,
    /// The triangle's inward unit normal (into the part).
    inward: Vec3,
    /// The witness line's direction: the inward normal's horizontal part, made a unit vector.
    dir: (f64, f64),
    /// The skin's thickness limit, `tol.gouge`: points within it of the thread's ring.
    band: f64,
    /// Whether the move's certificate holds for this thread ([`certified`]).
    certified: bool,
}

/// The least radial component of a witness triangle's inward normal (`cos β`, β ≤ 60°).
const SKIN_COS: f64 = 0.5;

impl<'a> Skin<'a> {
    /// The thread among `threads` whose skin the triangle faces, if any. Its certificate is
    /// not yet known.
    fn of(tri: &[Vec3; 3], threads: &'a [ThreadSpec], band: f64) -> Option<Self> {
        let [a, b, c] = *tri;
        let n = (b - a).cross(c - a);
        let len = n.length();
        if !(len > 0.0 && len.is_finite()) {
            return None;
        }
        let inward = n * (-1.0 / len);
        let flat = hypot(inward.x, inward.y);
        if flat.is_nan() || flat <= 0.0 {
            return None;
        }
        let dir = (inward.x / flat, inward.y / flat);
        let g = (a + b + c) * (1.0 / 3.0);
        threads.iter().find_map(|t| {
            let sk = Skin {
                t,
                inward,
                dir,
                band,
                certified: false,
            };
            let near = [a, b, c].iter().any(|v| {
                let (r, _, z) = t.cylindrical([v.x, v.y, v.z]);
                let (lo, hi) = sk.radii();
                (t.z_lo..=t.z_hi).contains(&z) && r >= lo - band && r <= hi + band
            });
            (near && sk.face_cos([g.x, g.y, g.z]) >= SKIN_COS).then_some(sk)
        })
    }
    /// The skin's radii: `[r₁ − band, r₁)` inside an internal thread's minor radius, `(r₂,
    /// r₂ + band]` outside an external one's major radius, short of the ring by
    /// [`RING_SLACK`].
    fn radii(&self) -> (f64, f64) {
        let (r1, r2) = (0.5 * self.t.minor_d(), 0.5 * self.t.major_d);
        match self.t.kind {
            crate::thread::ThreadKind::Internal => (r1 - self.band, r1 - RING_SLACK),
            crate::thread::ThreadKind::External => (r2 + RING_SLACK, r2 + self.band),
        }
    }
    /// The unit radial direction into the thread's material at `p`, or `None` on the axis.
    fn radial(&self, p: [f64; 3]) -> Option<(f64, f64)> {
        let (dx, dy) = (p[0] - self.t.axis_point[0], p[1] - self.t.axis_point[1]);
        let r = hypot(dx, dy);
        let k = into_material(self.t) / r;
        (r > 0.0).then_some((dx * k, dy * k))
    }
    /// The inward normal's component along the radial direction into the material at `p`.
    fn face_cos(&self, p: [f64; 3]) -> f64 {
        self.radial(p)
            .map_or(0.0, |(x, y)| self.inward.x * x + self.inward.y * y)
    }
    /// `cos β` at `p`: the witness line's component along the radial direction into the
    /// material there. It is at least [`Self::face_cos`] (the line is the normal's horizontal
    /// part, scaled up to a unit vector).
    fn cos_at(&self, p: [f64; 3]) -> f64 {
        self.radial(p)
            .map_or(0.0, |(x, y)| self.dir.0 * x + self.dir.1 * y)
    }
    /// Whether `p` lies in the skin: within its radii and the thread's Z range, with the
    /// normal at least [`SKIN_COS`] radial there.
    fn holds(&self, p: [f64; 3]) -> bool {
        let (r, _, z) = self.t.cylindrical(p);
        let (lo, hi) = self.radii();
        (self.t.z_lo..=self.t.z_hi).contains(&z)
            && (lo..=hi).contains(&r)
            && self.face_cos(p) >= SKIN_COS
    }
}

impl TriMove<'_> {
    fn at(&self, s: f64, t: f64) -> [f64; 3] {
        let [a, b, c] = self.tri;
        let q = a + (b - a) * s + (c - b) * (s * t);
        [q.x, q.y, q.z]
    }
}

impl Problem for TriMove<'_> {
    fn value(&self, c: [f64; 2], d: f64, u: f64, budget: &mut u64) -> f64 {
        let p = self.point(c);
        match self.skin {
            Some(sk) if d > 0.0 && sk.holds(p) => {
                d.min(witness(&sk, self, p, d, self.tip.at(u), budget))
            }
            _ => d,
        }
    }
    fn value_cap(&self, c: [f64; 2], h: [f64; 2]) -> Option<f64> {
        let sk = self.skin.filter(|sk| sk.certified)?;
        skin_cap(&sk, self, c, h)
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
        self.kept_u_at(c, self.point(c))
    }
    fn cell_u(&self, c: [f64; 2], h: [f64; 2]) -> Option<[f64; 2]> {
        self.cell_u_at(c, h, self.point(c))
    }
    fn kept_u_at(&self, _: [f64; 2], p: [f64; 3]) -> Option<[f64; 2]> {
        if self.threads.iter().any(|t| in_ring(t, p)) {
            return None;
        }
        if let Some((z, band)) = self.end
            && end_threads(self.threads, z).any(|t| {
                let (r, _, _) = t.cylindrical(p);
                let (lo, hi) = end_radii(t, band);
                (lo..=hi).contains(&r)
            })
        {
            return None;
        }
        reach_window(&self.tip.path, p, self.reach)
    }
    fn cell_u_at(&self, c: [f64; 2], h: [f64; 2], p: [f64; 3]) -> Option<[f64; 2]> {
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
            let (r_in, r_out) = ring(t);
            zlo >= t.z_lo - RING_SLACK
                && zhi <= t.z_hi + RING_SLACK
                && rmin >= r_in
                && rmax <= r_out
        });
        let end = self.end.is_some_and(|(z, band)| {
            end_threads(self.threads, z).any(|t| {
                let (ax, ay) = (t.axis_point[0], t.axis_point[1]);
                let xy = corners.map(|p| (p[0] - ax, p[1] - ay));
                let rmax = xy.iter().map(|q| hypot(q.0, q.1)).fold(0.0, f64::max);
                let (lo, hi) = end_radii(t, band);
                hull_distance(&xy) >= lo && rmax <= hi
            })
        });
        if decided || end {
            return None;
        }
        let l = self.lip(c, h);
        reach_window(&self.tip.path, p, self.reach + l[0] * h[0] + l[1] * h[1])
    }
    fn world(&self, c: [f64; 2], _: f64) -> [f64; 3] {
        self.point(c)
    }
}

/// The witness's sampling step along its line (mm).
const WITNESS_STEP: f64 = 5e-4;

/// The witness of a skin point `p` held `d > 0` deep in the tool with the tip at `q` (module
/// docs, "The witness"): the deepest the part reaches, by the rays' measure
/// (`thread_region::gouge_distance`, 0 off the part), at the points `p + t·dir` along the
/// horizontal witness line, `t = k·`[`WITNESS_STEP`], `k = 1, 2, …`, for as long as each is
/// inside the tool. The tool's section at one height is a disc about its axis, so the line
/// meets the tool in one chord, which begins at `p` (`d > 0`): every sample up to the first
/// outside is one the tool holds at this instant, and where it is part material the tool
/// removed it. A witness past `tol.gouge` is a removed point that deep in the part by the
/// rays' own definition. For an external thread the line also stops where it comes nearest
/// the axis, so that along it the radius only falls. The sampling stops early once a sample
/// reaches `d`, where the value `min(d, witness)` is `d` exactly. The chord is at most the
/// tool's width; each sample counts against `budget`.
fn witness(sk: &Skin, tm: &TriMove, p: [f64; 3], d: f64, q: [f64; 3], budget: &mut u64) -> f64 {
    let i = Vec3::new(sk.dir.0, sk.dir.1, 0.0);
    let cos = sk.cos_at(p).max(SKIN_COS);
    let (r0, _, _) = sk.t.cylindrical(p);
    let turn = match sk.t.kind {
        crate::thread::ThreadKind::Internal => f64::INFINITY,
        crate::thread::ThreadKind::External => r0 * cos,
    };
    let chord = (2.0 * tm.reach).min(turn);
    let count = (chord / WITNESS_STEP).ceil();
    let count = if count.is_finite() { count as u64 } else { 0 };
    let mut deepest = 0.0_f64;
    for k in 1..=count {
        if *budget == 0 {
            return d;
        }
        *budget -= 1;
        let t = WITNESS_STEP * k as f64;
        let x = [p[0] + i.x * t, p[1] + i.y * t, p[2] + i.z * t];
        if depth_at(tm.section, x, q) <= 0.0 {
            break;
        }
        let material = match tm.threads.iter().find(|th| th.decides(x)) {
            Some(th) => th.is_material(x),
            None => tm.bvh.inside(Vec3::new(x[0], x[1], x[2])),
        };
        if material {
            deepest = deepest.max(crate::thread_region::gouge_distance(tm.threads, tm.bvh, x));
            if deepest >= d {
                return d;
            }
        }
    }
    deepest
}

/// The prune of a skin cell `c ± h` whose move holds the certificate (module docs, "The
/// witness"): every value in it is at most `max(s, band)`, `s` the skin's thickness over
/// `cos β` there, when every point of the cell lies in the thread's ring (not kept) or in the
/// skin with a witness ([`Skin::holds`]); else `None`, and the cell keeps its depth's bound. The cell's image lies
/// in the convex hull of its corners: its radii between the hull's distance from the axis and
/// the farthest corner, its heights between theirs.
fn skin_cap(sk: &Skin, tm: &TriMove, c: [f64; 2], h: [f64; 2]) -> Option<f64> {
    let corners = [(-1.0, -1.0), (-1.0, 1.0), (1.0, -1.0), (1.0, 1.0)]
        .map(|(i, j)| tm.at(c[0] + i * h[0], c[1] + j * h[1]));
    let t = sk.t;
    let (ax, ay) = (t.axis_point[0], t.axis_point[1]);
    let xy = corners.map(|p| (p[0] - ax, p[1] - ay));
    let rmax = xy.iter().map(|q| hypot(q.0, q.1)).fold(0.0, f64::max);
    let rmin = hull_distance(&xy);
    let zlo = corners.iter().map(|p| p[2]).fold(f64::INFINITY, f64::min);
    let zhi = corners
        .iter()
        .map(|p| p[2])
        .fold(f64::NEG_INFINITY, f64::max);
    // The cell may run into the thread's ring, whose points in the Z range are not kept
    // (#539: a boss at the major diameter, its facets touching the ring along their middles):
    // the cap need hold only for its points in the skin.
    let (lo, hi) = end_radii(t, sk.band);
    if !(rmin >= lo && rmax <= hi && zlo >= t.z_lo && zhi <= t.z_hi && rmin > 0.0) {
        return None;
    }
    let mid = tm.point(c);
    let spread = corners
        .iter()
        .map(|p| hypot(hypot(p[0] - mid[0], p[1] - mid[1]), p[2] - mid[2]))
        .fold(0.0, f64::max);
    // Every point of the cell must be one `holds` gives a witness (review of #512, S5): the
    // face's radial component, `inward·r̂`, changes by at most `|inward_xy|·spread/rmin` (the
    // radial direction turns by at most `spread/rmin`), so its least over the cell is at least
    // `face`. The line's component is the face's over `|inward_xy|`.
    let flat = hypot(sk.inward.x, sk.inward.y);
    let face = sk.face_cos(mid) - flat * spread / rmin;
    if face.is_nan() || face < SKIN_COS || flat.is_nan() || flat <= 0.0 {
        return None;
    }
    let cos = face / flat;
    let (r1, r2) = (0.5 * t.minor_d(), 0.5 * t.major_d);
    // The farthest a skin sample lies along the line. Inward from an internal thread's bore
    // the radius grows at least `cos β` per mm (`r(t)² = r² + 2rt·cos β + t² ≥ (r + t cos β)²`),
    // so a sample short of `r₁` lies within `(r₁ − r)/cos β`. Toward an external thread's axis
    // `r² − r(t)² = t(2r cos β − t)`, so `t ≤ (r − r(t))·2r/(2r cos β − t)`, which for `t` at
    // most `2·thick/cos β` gives `t ≤ (thick/cos β)/(1 − thick/(r₂ cos² β))`.
    let s = match t.kind {
        crate::thread::ThreadKind::Internal => (r1 - rmin) / cos,
        crate::thread::ThreadKind::External => {
            let thick = rmax - r2;
            let k = 1.0 - thick / (r2 * cos * cos);
            if k.is_nan() || k < 0.5 {
                return None;
            }
            thick / cos / k
        }
    };
    Some(s.max(sk.band))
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

/// The radii a thread's ring spans ([`ThreadSpec::ring_radii`]: from `D₁/2` to `D/2`, widened
/// to a root deeper than basic), each widened by [`RING_SLACK`].
fn ring(t: &ThreadSpec) -> (f64, f64) {
    let (r1, r2) = t.ring_radii();
    (r1 - RING_SLACK, r2 + RING_SLACK)
}

/// Whether `p` lies in `t`'s ring, within its Z range.
fn in_ring(t: &ThreadSpec, p: [f64; 3]) -> bool {
    let (r, _, z) = t.cylindrical(p);
    let (r_in, r_out) = ring(t);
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
    /// The parameter to split, where the cell's bound says which (a centred bound).
    axis: Option<usize>,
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
        let p = pr.point(c);
        let range = pr.cell_u_at(c, h, p)?;
        let lips = pr.lip(c, h);
        if !lips.iter().all(|l| l.is_finite()) {
            *budget = 0;
            return None;
        }
        let spread = lips[0] * h[0] + lips[1] * h[1];
        let stop = floor(best) - spread - grow;
        let own = pr.kept_u_at(c, p);
        // The bound needs the inner maximum only to a share of the cell's spread. Each value
        // found is a true depth, and as cells shrink it comes within BEST_ETA of the maximum.
        let loose = (0.25 * spread).max(BEST_ETA);
        // A kept point's value: its depth in the tool, at most its witness depth.
        // A kept point's value: its depth (grown), at most its witness where it has one. The
        // witness only lowers a value, so one whose depth cannot beat the best needs none.
        let note = |d: f64, u: f64, best: &mut Best, budget: &mut u64| {
            let d = d + grow;
            if best.is_some_and(|b| d <= b.0) {
                return;
            }
            let v = pr.value(c, d, u, budget);
            if best.is_none_or(|b| v > b.0) {
                *best = Some((v, pr.world(c, u), u));
            }
        };
        // A cell too small to split is dropped once made, so its centre must be searched to
        // within the inner search's own precision: the centred search may stop at its cap.
        if pr.has_centred() && spread >= MIN_SPREAD {
            let (up, axis) = centred_cell(
                pr,
                c,
                h,
                p,
                range,
                own,
                spread,
                lips,
                floor(best) - grow,
                budget,
                |d, u, budget| note(d, u, best, budget),
            );
            let b = up + grow;
            let bound = pr.value_cap(c, h).map_or(b, |cap| b.min(cap));
            return Some(Cell2 { c, h, bound, axis });
        }
        let up = if own == Some(range) {
            let (d, u, up) = inner(pr, p, range, stop, loose, budget);
            note(d, u, best, budget);
            up
        } else {
            if let Some(own) = own {
                let (d, u, _) = inner(pr, p, own, stop, loose, budget);
                note(d, u, best, budget);
            }
            inner(pr, p, range, stop, loose, budget).2
        };
        let b = up + grow + spread;
        // A certified skin cell's values are capped whatever their depth (module docs, "The
        // witness").
        let bound = pr.value_cap(c, h).map_or(b, |cap| b.min(cap));
        Some(Cell2 {
            c,
            h,
            bound,
            axis: None,
        })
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
        if spread < MIN_SPREAD {
            // Too small to split: its centre was noted when it was made, by the inner search
            // (never the centred one, which may stop at its cap).
            continue;
        }
        let axis = cell
            .axis
            .unwrap_or_else(|| usize::from(lips[1] * cell.h[1] > lips[0] * cell.h[0]));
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

/// The spread (mm) under which a cell is not split ([`search`]): its centre is noted once, by
/// the inner search.
const MIN_SPREAD: f64 = 1e-9;

/// Most splits of the move's `u` one cell's centred bound makes ([`centred_cell`]).
const CENTRED_SPLITS: u32 = 48;

/// An interval of the move's `u` in [`centred_cell`], by its bound.
#[derive(Debug, Clone, Copy)]
struct UCell {
    bound: f64,
    u: [f64; 2],
    parts: [f64; 3],
}

impl PartialEq for UCell {
    fn eq(&self, o: &Self) -> bool {
        self.cmp(o) == Ordering::Equal
    }
}
impl Eq for UCell {}
impl PartialOrd for UCell {
    fn partial_cmp(&self, o: &Self) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}
impl Ord for UCell {
    fn cmp(&self, o: &Self) -> Ordering {
        self.bound
            .total_cmp(&o.bound)
            .then_with(|| o.u[0].total_cmp(&self.u[0]))
    }
}

/// The bound of the depth over the cell `c ± h` (centre point `p`) and the move's `u` in
/// `range`, for a problem with centred bounds (module docs, "Centred bounds"): a best-first
/// search over `u`, each interval bounded by the smaller of the Lipschitz bound (its centre's
/// depth, plus the move's constant times its half-width, plus the cell's `spread`) and the
/// centred one. Each centre's depth is a true depth, noted by `note` where the point is kept.
/// It stops once the bound is at most `stop`, or when splitting `u` no longer helps (the
/// interval's own share is at most the cell's, or the bound lies within a quarter of the
/// cell's share, at least `BEST_ETA`, of the deepest centre seen), and returns the bound and the parameter whose
/// split lowers it most.
#[allow(clippy::too_many_arguments)]
fn centred_cell(
    pr: &dyn Problem,
    c: [f64; 2],
    h: [f64; 2],
    p: [f64; 3],
    range: [f64; 2],
    own: Option<[f64; 2]>,
    spread: f64,
    lips: [f64; 2],
    stop: f64,
    budget: &mut u64,
    mut note: impl FnMut(f64, f64, &mut u64),
) -> (f64, Option<usize>) {
    let l = pr.lip_u();
    let mut seen = f64::NEG_INFINITY;
    let mut eval = |u: [f64; 2], budget: &mut u64, seen: &mut f64| {
        let (um, w) = (0.5 * (u[0] + u[1]), 0.5 * (u[1] - u[0]));
        *budget = budget.saturating_sub(1);
        let d = pr.depth(p, um);
        *seen = seen.max(d);
        if own.is_some_and(|[a, b]| (a..=b).contains(&um)) {
            note(d, um, budget);
        }
        let plain = UCell {
            bound: d + l * w + spread,
            u,
            parts: [lips[0] * h[0], lips[1] * h[1], l * w],
        };
        // Outside the tool `|ℓ|` overstates the depth by more than a split removes: the
        // plain bound decides there.
        let centred = (d >= 0.0).then(|| {
            // The centred bound costs about one evaluation more.
            *budget = budget.saturating_sub(1);
            pr.centred(c, h, u)
        });
        match centred.flatten() {
            Some(cb) if cb.bound < plain.bound => UCell {
                bound: cb.bound,
                u,
                parts: cb.parts,
            },
            _ => plain,
        }
    };
    let mut heap = BinaryHeap::new();
    heap.push(eval(range, budget, &mut seen));
    let mut splits = 0u32;
    while let Some(top) = heap.peek().copied() {
        let [pt, pz, pu] = top.parts;
        let done = top.bound <= stop
            || *budget == 0
            || splits >= CENTRED_SPLITS
            || top.u[1] - top.u[0] < 1e-12
            || pu <= pt.max(pz)
            || top.bound <= seen + (0.25 * (pt + pz)).max(BEST_ETA);
        if done {
            let axis = usize::from(pz > pt);
            return (top.bound, Some(axis));
        }
        heap.pop();
        splits += 1;
        let mid = 0.5 * (top.u[0] + top.u[1]);
        heap.push(eval([top.u[0], mid], budget, &mut seen));
        heap.push(eval([mid, top.u[1]], budget, &mut seen));
    }
    (f64::NEG_INFINITY, None)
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

/// Rounding allowance (mm) of [`chord_fit`]'s stray, whose terms are closed forms of the
/// line's ends: far above their rounding at any coordinate a machine has, far below a depth
/// that matters.
const CHORD_ROUNDING: f64 = 1e-9;

/// A line move fitted to the thread's screw, for the witness's certificate ([`certified`];
/// #285: a controller without arcs gets a helix as short chords, and the plain search of
/// each is three-dimensional): the coaxial helix through the line's polar angles and
/// heights, and how far the tool's axis strays from it, or `None` where that passes `tol/4`
/// ([`screw_fit`]'s rule) or the line does not turn about the axis. As there, the depth is
/// 1-Lipschitz in the tool's position, so it is at most the helix's plus the stray.
///
/// With the axis at the origin, the line `A + u·(B − A)` in XY has the radius `r(u)`, least
/// at its foot `r_lo` and largest at an end `r_hi`. A line clear of the axis turns one way
/// about it, by less than a half turn: its polar angle `φ(u)`, from 0 to `Φ`, has `φ′ =
/// |A × B|/r²`. The helix has the radius `e = (r_lo + r_hi)/2`, the same angles, and rises
/// from the first height to the last in proportion to the angle. The tool position at `u`
/// and the helix's at the same polar angle differ by `|r(u) − e| ≤ (r_hi − r_lo)/2` radially
/// and by `|dz|·|u − φ(u)/Φ|` axially. `g(u) = u − φ(u)/Φ` is 0 at both ends, and `φ′/Φ`
/// lies between `r_lo²/r_hi²` and `r_hi²/r_lo²` (`Φ` is the mean of `φ′`), so `|g′| ≤ q =
/// r_hi²/r_lo² − 1` and `|g| ≤ q/2`. The stray is the sum of the two, plus
/// [`CHORD_ROUNDING`].
fn chord_fit(a: [f64; 3], b: [f64; 3], t: &ThreadSpec, tol: f64) -> Option<(Helix, f64)> {
    let (ax, ay) = (t.axis_point[0], t.axis_point[1]);
    let (px, py) = (a[0] - ax, a[1] - ay);
    let (qx, qy) = (b[0] - ax, b[1] - ay);
    let (dx, dy) = (qx - px, qy - py);
    let dd = dx * dx + dy * dy;
    if dd.is_nan() || dd <= 0.0 {
        return None;
    }
    let foot = (-(px * dx + py * dy) / dd).clamp(0.0, 1.0);
    let r_lo = hypot(px + foot * dx, py + foot * dy);
    let r_hi = hypot(px, py).max(hypot(qx, qy));
    // The signed angle from A to B about the axis: under a half turn for a line clear of it.
    let dth = m::atan2(px * qy - py * qx, px * qx + py * qy);
    if !(r_lo > 0.0 && r_hi.is_finite() && dth.is_finite()) || dth == 0.0 {
        return None;
    }
    let dz = b[2] - a[2];
    let q = (r_hi / r_lo) * (r_hi / r_lo) - 1.0;
    let stray = 0.5 * (r_hi - r_lo) + 0.5 * dz.abs() * q + CHORD_ROUNDING;
    (stray <= 0.25 * tol).then_some((
        Helix {
            cx: ax,
            cy: ay,
            e: 0.5 * (r_lo + r_hi),
            alpha0: m::atan2(py, px),
            sweep: dth,
            z0: a[2],
            k: dz / dth.abs(),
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
    fn kept_u_at(&self, c: [f64; 2], p: [f64; 3]) -> Option<[f64; 2]> {
        self.inner.kept_u_at(c, p)
    }
    fn cell_u_at(&self, c: [f64; 2], h: [f64; 2], p: [f64; 3]) -> Option<[f64; 2]> {
        self.inner.cell_u_at(c, h, p)
    }
    fn world(&self, c: [f64; 2], u: f64) -> [f64; 3] {
        self.inner.world(c, u)
    }
    fn value(&self, c: [f64; 2], d: f64, u: f64, budget: &mut u64) -> f64 {
        self.inner.value(c, d, u, budget)
    }
    fn value_cap(&self, c: [f64; 2], h: [f64; 2]) -> Option<f64> {
        self.inner.value_cap(c, h)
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
    budget: &mut u64,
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
        let r2 = t.ring_radii().1;
        let near = t.axis_point[0] + r2 >= bmin.x
            && t.axis_point[0] - r2 <= bmax.x
            && t.axis_point[1] + r2 >= bmin.y
            && t.axis_point[1] - r2 <= bmax.y
            && t.z_hi >= bmin.z;
        if !near {
            continue;
        }
        out.push(wall(mv, t, section, reach + grow, tol, plain, 0.0));
    }
    let mut tris = Vec::new();
    bvh.for_each_overlapping(bmin, bmax, |tri| tris.push(*tri));
    // The certificate, once per thread whose skin a nearby triangle faces.
    let mut certs: Vec<Option<bool>> = vec![None; threads.len()];
    let mut skins = Vec::with_capacity(tris.len());
    for tri in &tris {
        let mut sk = Skin::of(tri, threads, tol);
        if let Some(sk) = sk.as_mut() {
            let i = threads
                .iter()
                .position(|t| std::ptr::eq(t, sk.t))
                .unwrap_or(0);
            if let Some(slot) = certs.get_mut(i) {
                let ok = *slot.get_or_insert_with(|| {
                    certified(mv, sk.t, section, reach + grow, grow, tol, plain, budget)
                });
                sk.certified = ok;
            }
        }
        skins.push(sk);
    }
    for (tri, skin) in tris.into_iter().zip(skins) {
        out.push(Box::new(TriMove {
            tri,
            tip,
            section,
            threads,
            bvh,
            reach: reach + grow,
            skin,
            end: end_face(&tri, threads, tol),
        }));
    }
    out
}

/// A thread's wall against the move, on its screw where the move is a helix about the
/// thread's axis (unless `plain`), moved `shift` into the material.
fn wall<'a>(
    mv: &MillMove,
    t: &'a ThreadSpec,
    section: &'a Section,
    reach: f64,
    tol: f64,
    plain: bool,
    shift: f64,
) -> Box<dyn Problem + 'a> {
    let tip = Tip { path: mv.path };
    match mv.path {
        MillPath::Helix(h, _) if !plain && let Some((fit, off)) = screw_fit(&h, t, tol) => {
            Box::new(on_screw(t, fit, off, section, shift))
        }
        _ => Box::new(WallMove {
            t,
            tip,
            section,
            reach,
            shift,
        }),
    }
}

/// The wall of `t`, moved `shift` into the material, against the coaxial helix `fit` that a
/// move strays from by at most `off` ([`screw_fit`], [`chord_fit`]).
fn on_screw<'a>(
    t: &'a ThreadSpec,
    fit: Helix,
    off: f64,
    section: &'a Section,
    shift: f64,
) -> WallScrew<'a> {
    let c = screw_rise(t);
    let k = fit.k * fit.sweep.abs() / fit.sweep;
    WallScrew {
        t,
        h: fit,
        section,
        dk: k - c,
        c,
        off,
        shift,
    }
}

/// The witness's certificate for a move and a thread (module docs, "The witness"): no point
/// of the offset wall `tol` into the thread's material ([`offset_radius`]), over the thread's
/// Z range, lies inside the tool anywhere on the move. It holds when the wall search over that surface, with
/// `−2·DIST_EPS` as its limit, ends within the budget with no point past the limit: then
/// every point lies at most `−DIST_EPS` deep (the search's own guarantee), outside the tool.
/// For a line that search is made first on the helix fitted through it ([`chord_fit`]), with
/// depths at least the line's: the same guarantee where it ends so, and no answer where it
/// does not.
#[allow(clippy::too_many_arguments)]
fn certified(
    mv: &MillMove,
    t: &ThreadSpec,
    section: &Section,
    reach: f64,
    grow: f64,
    tol: f64,
    plain: bool,
    budget: &mut u64,
) -> bool {
    let limit = -2.0 * DIST_EPS;
    // A line that turns about the thread's axis: first on the helix fitted through it, where
    // the search is the screw's (two-dimensional on the thread's own lead). The line's stray
    // from the helix is added to every depth, so a certificate found there holds for the
    // line. Where it is not found the plain search below decides, as for any other move, with
    // the budget it would have had.
    if !plain
        && let MillPath::Line(a, b) = mv.path
        && let Some((fit, off)) = chord_fit(a, b, t, tol)
    {
        let pr = on_screw(t, fit, off, section, tol);
        let mut left = *budget;
        let mut best = None;
        if search(&pr, grow, limit, &mut best, &mut left) && best.is_none_or(|b| b.0 <= limit) {
            *budget = left;
            return true;
        }
    }
    let pr = wall(mv, t, section, reach, tol, plain, tol);
    let mut best = None;
    search(pr.as_ref(), grow, limit, &mut best, budget) && best.is_none_or(|b| b.0 <= limit)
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
    let over = |out: &mut ExactResult, tag: u32| {
        out.unsupported = Some(format!(
            "the exact thread check passed its budget on one move ({MOVE_EVALS} evaluations, \
             {MAX_OPEN} open cells)"
        ));
        out.unsupported_tag = Some(tag);
    };
    // A move's first search is a pure function of the move (its own budget, no state shared
    // with another move), so the moves of a chunk run on [`crate::par::map`]; what depends on
    // the moves before (the first move past its budget, a continued gouge) is decided below,
    // in program order. `None`: the move is skipped or its tool is no thread mill.
    type First = Option<(Result<Option<(f64, [f64; 3])>, ()>, u64)>;
    let first = |mv: &MillMove| -> First {
        if skip.contains(&mv.tag) {
            return None;
        }
        let (section, reach) = sections.get(&mv.tool)?;
        let grow = Tip { path: mv.path }.grow();
        let mut budget = MOVE_EVALS;
        let prs = problems(mv, section, *reach, threads, bvh, tol, false, &mut budget);
        let found = deepest(&prs, grow, tol, &mut budget);
        Some((found, MOVE_EVALS - budget))
    };
    // A chunk is a few moves per thread, so a cancel is seen as soon as without threads, give
    // or take a chunk. The token is checked once per move, before the chunk, on this thread:
    // the same checkpoints in the same order on any number of threads.
    let chunk = crate::par::threads().saturating_mul(4).max(1);
    let mut firsts: Vec<First> = Vec::new();
    let mut base = 0usize;
    for (i, mv) in moves.iter().enumerate() {
        if i >= base.saturating_add(firsts.len()) {
            let rest = moves.get(i..).unwrap_or(&[]);
            let batch = rest.get(..chunk.min(rest.len())).unwrap_or(rest);
            for _ in batch {
                cancel.check()?;
            }
            firsts = crate::par::map(batch.len(), 1, |k| batch.get(k).and_then(first));
            base = i;
        }
        let Some((found, evals)) = firsts.get(i.saturating_sub(base)).copied().flatten() else {
            continue;
        };
        let Some((section, reach)) = sections.get(&mv.tool) else {
            continue;
        };
        let grow = Tip { path: mv.path }.grow();
        out.evals = out.evals.saturating_add(evals);
        // Past its budget the move is `unsupported` (the first such move names the finding),
        // and the check goes on: a later move's gouge is still named (#31).
        let Ok(found) = found else {
            if out.unsupported.is_none() {
                over(&mut out, mv.tag);
            }
            continue;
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
        let mut budget = MOVE_EVALS;
        let fresh: Vec<Box<dyn Problem + '_>> =
            problems(mv, section, *reach, threads, bvh, tol, true, &mut budget)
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
