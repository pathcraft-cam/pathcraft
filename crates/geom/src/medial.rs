//! The medial axis of a region with holes whose boundaries are lines and arcs: the points
//! inside the region that have two or more nearest boundary points, as a graph of sampled
//! curves that carry the clearance radius (the distance to the boundary) and the boundary
//! points that realise it. V-carving cuts along it at a depth that follows the radius.
//!
//! Source: the skeleton as the limit of the Voronoi diagram of boundary samples, J. W. Brandt
//! and V. R. Algazi, "Continuous skeleton computation by Voronoi diagram", CVGIP: Image
//! Understanding 55(3), 1992: the Voronoi vertices of samples of the boundary that lie inside
//! the shape (the circumcentres of the Delaunay triangles inside it) and the Voronoi edges
//! between them (the duals of the Delaunay edges inside it) converge to the skeleton. The
//! triangulation is `medial::delaunay` (Bowyer–Watson with exact predicates); the nearest
//! boundary element is found with `medial::tree`. The structure
//! of the axis of a boundary of lines and arcs (branches are bisectors of two boundary
//! elements: lines, parabolas, hyperbolas and ellipses; they meet where three elements are
//! equally near; they end in the convex corners and in the centres of convex arcs) is from
//! D. T. Lee, "Medial axis transformation of a planar shape", IEEE PAMI 4(4), 1982, and
//! M. Held, "On the Computational Geometry of Pocket Machining", LNCS 500, Springer 1991,
//! ch. 6–7. Polyline simplification is D. Douglas and T. Peucker, "Algorithms for the
//! reduction of the number of points required to represent a digitized line or its
//! caricature", Cartographica 10(2), 1973, here on points (x, y, radius).
//!
//! # How the samples become an exact axis
//!
//! The samples decide only which boundary elements meet where; no output point is a
//! circumcentre.
//!
//! 1. Every boundary element (a line or an arc of the region) is sampled, every vertex
//!    included, and the samples are triangulated. Sampling is refined until every pair of
//!    neighbouring samples is a Delaunay edge (the triangulation then contains the boundary
//!    and the triangles left of it are the inside ones) and until every corner has its own
//!    triangle (below).
//! 2. A triangle inside the region stands for a point of the axis: the point equally far from
//!    the elements its three samples lie on, found by Newton's iteration from the
//!    circumcentre on the distances to the elements themselves (closed lines and arcs, so the
//!    parabolas around reflex vertices need no case of their own). A sample at a vertex stands
//!    for the vertex and the halves of the two elements that meet there, with the smaller of
//!    their distances: the halves, not the elements, because the far end of an arc of a
//!    semicircle or more is as near to the points between its centre and its chord as the
//!    vertex is, and the two vertices of a boundary of two arcs would stand for the same
//!    points. A triangle whose samples all lie on one convex arc stands for the arc's centre.
//! 3. Two inside triangles sharing an edge are joined by a piece of the bisector of the
//!    elements of that edge's two samples. The piece is sampled: a point of the chord is
//!    moved along the chord's normal onto the bisector, and the piece is split there until
//!    the chord's midpoint and quarter points are within half the tolerance of the bisector,
//!    in position and in radius.
//! 4. **Every point of steps 2 and 3 is checked against the whole boundary**: no element may
//!    be nearer than the point's radius (within `1e-9 · scale` mm, `scale` being the largest
//!    of 1, the region's size and its largest coordinate), its two elements must touch its
//!    circle at different points, and it must lie inside the region. The points of two
//!    neighbouring triangles must also follow each other along the axis the way the triangles
//!    do, so that no edge runs back over itself. A point that fails means the samples were
//!    too coarse there; its nearest boundary points become samples (or the spans around its
//!    triangle are halved) and the round repeats. Sampling never goes below [`MIN_SPACING`]; a
//!    place that still fails then is [`MedialAxisError::Unresolved`] with its location, never
//!    a guessed axis. Its [`UnresolvedCause`] says what the boundary does there: the elements
//!    are compared pair by pair for a place where it touches or crosses itself and the holes
//!    for one outside the outer boundary or inside another; when neither is found the limit
//!    was the sampling (a feature finer than the spacing, or an axis that turns too tightly
//!    for it), and the message says so instead of blaming the boundary.
//! 5. Nodes closer than `1e-9 · scale` mm are merged (the four triangles at a square's
//!    centre are one node), chains of nodes become edges, and each edge's points are thinned
//!    with the other half of the tolerance.
//!
//! # What the tolerance bounds
//!
//! The listed points lie on the axis and their radii are the clearance, to the check's
//! `1e-9 · scale` mm. Between two listed points of an edge, the straight segment with
//! the radius interpolated linearly stays within [`MedialOptions::tolerance`] of the axis, in
//! position and in radius (half from the sampling of step 3, half from the thinning of step
//! 5). A straight branch between two lines is exact with its two end points.
//!
//! # Corners
//!
//! The full axis is kept, including the branch into every convex corner, down to the corner
//! itself (radius 0, a [`MedialNodeKind::Corner`] node carrying the corner's turn): V-carving
//! needs them to cut sharp corners. A vertex is a corner when the boundary turns towards the
//! region there by at least [`MedialOptions::min_corner_turn`]. At a vertex that turns less (a
//! tangent join of a line and an arc with rounding in its coordinates, a nearly straight
//! polyline vertex) the boundary counts as smooth: the branch into it is dropped, from the
//! vertex back to the junction where it leaves the rest of the axis. For a turn ε that branch
//! only separates a strip at most r·ε²/8 wide from the circle of radius r at its junction
//! (1.25e-7·r for the default 1e-3 rad), so nothing measurable is lost. A caller that wants
//! fewer branches (a polyline standing for a curve has one per vertex) removes edges by the
//! turn of their corner node.
//!
//! The other ends of the axis are the centres of convex arcs whose circle fits in the region
//! ([`MedialNodeKind::ArcCentre`], radius = the arc's): a slot's axis runs between the centres
//! of its ends, a disc's axis is the one node at its centre.
//!
//! # Bounds
//!
//! Samples are capped by [`MedialLimits::max_samples`] and output points by
//! [`MedialLimits::max_points`] ([`GeomError::TooComplex`]); refinement by `MAX_ROUNDS`
//! rounds, subdivision by `MAX_DEPTH` levels, Newton by `NEWTON_ITERS` steps, the search
//! for the cause of an unresolved place by `CONTACT_TESTS` comparisons.
//! [`medial_axis_cancellable`] checks a command's cancellation token every `PER_CHECK`
//! samples, triangles and edges; a check only reads the token, so the axis is the same with
//! or without it. There is no randomness and no hash-map iteration, and transcendentals go
//! through `geom::m`: the same region gives the same bits on every platform.

mod delaunay;
#[cfg(test)]
mod tests;
mod tree;

use std::fmt;

use self::delaunay::Delaunay;
use self::delaunay::InsertError;
use self::delaunay::NONE;
use self::delaunay::SUPER;
use self::tree::Tree;
use crate::Aabb2;
use crate::Cancel;
use crate::Cancelled;
use crate::GeomError;
use crate::Region;
use crate::Vec2;
use crate::isect::POINT_EPS;
use crate::isect::Seg;
use crate::m;

/// Samples of the boundary are never closer than this (mm); features finer than it are not
/// resolved ([`MedialAxisError::Unresolved`]).
pub const MIN_SPACING: f64 = POINT_EPS;

/// Coordinates beyond this (mm) are rejected: the exact predicates' products must not
/// overflow.
const MAX_COORD: f64 = 1e9;
/// Refinement rounds; each halves the spacing where it must, so 2⁻⁶⁰ of the size is far
/// below [`MIN_SPACING`] before they run out.
const MAX_ROUNDS: usize = 200;
const NEWTON_ITERS: usize = 60;
/// Levels of chord subdivision of one bisector piece.
const MAX_DEPTH: u32 = 24;
/// Two boundary points touch a circle at different places when the unit vectors towards them
/// differ by more than this.
const DIR_EPS: f64 = 1e-7;
/// Items between two checks of the cancellation token.
const PER_CHECK: usize = 64;
/// Pairs of boundary elements (and holes against loops' elements) compared to say why a place
/// is unresolved.
const CONTACT_TESTS: usize = 1_000_000;

/// Work limits of [`medial_axis`]; exceeding one is [`GeomError::TooComplex`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MedialLimits {
    /// Boundary samples.
    pub max_samples: usize,
    /// Points of the axis before thinning.
    pub max_points: usize,
}

impl Default for MedialLimits {
    fn default() -> Self {
        MedialLimits {
            max_samples: 400_000,
            max_points: 4_000_000,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MedialOptions {
    /// How far (mm) the straight segments between an edge's points may be from the axis, in
    /// position and in radius. At least `1e-7 · scale`, the scale being the largest of 1, the
    /// region's size and its largest coordinate.
    pub tolerance: f64,
    /// The turn (radians) from which a convex vertex is a corner with its own branch; between
    /// 1e-5 and π.
    pub min_corner_turn: f64,
    pub limits: MedialLimits,
}

impl Default for MedialOptions {
    fn default() -> Self {
        MedialOptions {
            tolerance: 1e-3,
            min_corner_turn: 1e-3,
            limits: MedialLimits::default(),
        }
    }
}

/// Why [`medial_axis`] returned no axis.
#[derive(Debug, Clone, PartialEq)]
pub enum MedialAxisError {
    /// A bad tolerance or corner turn ([`GeomError::BadTolerance`]) or a limit exceeded
    /// ([`GeomError::TooComplex`]).
    Geom(GeomError),
    /// The cancellation token was set.
    Cancelled,
    /// A coordinate is beyond ±1e9 mm.
    OutOfRange,
    /// The axis could not be established near this point, for the reason `cause` gives.
    Unresolved { at: Vec2, cause: UnresolvedCause },
}

/// Why the axis could not be established at a place: what the boundary was found to do there
/// once the refinement had given up.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnresolvedCause {
    /// Two boundary elements meet at the place, other than neighbours at their vertex: the
    /// boundary touches or crosses itself. Elements meet as `isect` finds it, so also where
    /// an end of one is within [`MIN_SPACING`] of the other.
    SelfContact,
    /// The hole with a vertex at the place lies outside the outer boundary or inside another
    /// hole.
    MisplacedHole,
    /// No elements were found to meet and every hole is in its place, so the boundary may be
    /// a valid one: sampling down to [`MIN_SPACING`] did not separate the axis there. A
    /// feature is that fine, parts of the boundary are that close together, or the axis
    /// turns too tightly for the samples (it does around the centre of an arc that ends in a
    /// shallow convex corner, where the bisector of the arc and the corner's other side is a
    /// parabola with the centre as its focus).
    Resolution,
    /// More than `CONTACT_TESTS` pairs of elements would have had to be compared to tell.
    Unchecked,
}

impl fmt::Display for MedialAxisError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            MedialAxisError::Geom(e) => e.fmt(f),
            MedialAxisError::Cancelled => write!(f, "cancelled"),
            MedialAxisError::OutOfRange => write!(f, "a coordinate is beyond 1e9 mm"),
            MedialAxisError::Unresolved { at, cause } => {
                write!(f, "the medial axis is not resolved near {at}: ")?;
                match cause {
                    UnresolvedCause::SelfContact => {
                        write!(f, "the boundary touches or crosses itself there")
                    }
                    UnresolvedCause::MisplacedHole => write!(
                        f,
                        "the hole there lies outside the outer boundary or inside another hole"
                    ),
                    UnresolvedCause::Resolution => write!(
                        f,
                        "the boundary does not touch or cross itself there, but sampling it \
                         down to {MIN_SPACING} mm did not separate the axis (a feature that \
                         fine, parts of the boundary that close together, or an arc that ends \
                         in a shallow corner)"
                    ),
                    UnresolvedCause::Unchecked => write!(
                        f,
                        "the boundary touches or crosses itself, or a feature is finer than \
                         {MIN_SPACING} mm (the boundary has too many overlapping elements to \
                         tell which)"
                    ),
                }
            }
        }
    }
}

impl std::error::Error for MedialAxisError {}

impl From<GeomError> for MedialAxisError {
    fn from(e: GeomError) -> Self {
        MedialAxisError::Geom(e)
    }
}

impl From<Cancelled> for MedialAxisError {
    fn from(_: Cancelled) -> Self {
        MedialAxisError::Cancelled
    }
}

/// A point of the axis.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MedialPoint {
    pub p: Vec2,
    /// The clearance radius: the distance from `p` to the boundary.
    pub r: f64,
    /// A boundary point at distance `r`, on the left of the edge's direction (from its node
    /// `a` to its node `b`).
    pub left: Vec2,
    /// A boundary point at distance `r` on the right. `left` and `right` differ except at a
    /// corner (both are the corner) and possibly at an arc's centre.
    pub right: Vec2,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum MedialNodeKind {
    /// A convex corner of the boundary, where a branch ends with radius 0. `turn` is the angle
    /// (radians, in (0, π]) by which the boundary turns there: π minus the interior angle.
    Corner { turn: f64 },
    /// The centre of a convex boundary arc whose circle lies in the region; the radius is the
    /// arc's.
    ArcCentre,
    /// Any other node: a junction of three or more edges, the one node of a loop without
    /// junctions, or where an edge is left after a branch into a smooth vertex was dropped.
    Inner,
}

/// A node of the axis: where edges meet or end.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MedialNode {
    pub p: Vec2,
    pub r: f64,
    pub kind: MedialNodeKind,
}

/// An edge of the axis between two nodes (the same node twice for a loop without junctions):
/// its points from node `a` to node `b`, both included, at least two.
#[derive(Debug, Clone, PartialEq)]
pub struct MedialEdge {
    pub a: u32,
    pub b: u32,
    pub points: Vec<MedialPoint>,
}

/// The medial axis as a graph. It is connected, with one independent loop per hole; a disc's
/// is a single node without edges.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct MedialAxis {
    pub nodes: Vec<MedialNode>,
    pub edges: Vec<MedialEdge>,
}

/// The medial axis of `region`. See the module's source for what is guaranteed.
pub fn medial_axis(region: &Region, opts: &MedialOptions) -> Result<MedialAxis, MedialAxisError> {
    medial_axis_cancellable(region, opts, &Cancel::never())
}

/// [`medial_axis`] checking `cancel` as it goes; [`MedialAxisError::Cancelled`] once it is
/// set.
pub fn medial_axis_cancellable(
    region: &Region,
    opts: &MedialOptions,
    cancel: &Cancel,
) -> Result<MedialAxis, MedialAxisError> {
    let mut w = Work::new(region, opts)?;
    match w.run(cancel) {
        Err(MedialAxisError::Unresolved { at, .. }) => {
            let (at, cause) = w.diagnose(region, at);
            Err(MedialAxisError::Unresolved { at, cause })
        }
        other => other,
    }
}

/// An unresolved place whose cause [`Work::diagnose`] has still to find.
fn unresolved(at: Vec2) -> MedialAxisError {
    MedialAxisError::Unresolved {
        at,
        cause: UnresolvedCause::Unchecked,
    }
}

/// The set of boundary points a sample stands for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Site {
    /// A whole element.
    El(u32),
    /// The vertex at the start of this element, with the halves of the two elements that meet
    /// there: the second half of the one that ends in it and the first half of the one that
    /// starts. Halves, because a whole element reaches the vertex at its other end: for an arc
    /// of a semicircle or more that end is as near as the vertex itself (the points between an
    /// arc's centre and its chord are nearer to its ends than to the rest of it), and two
    /// vertices joined by two elements would be one site.
    Vertex(u32),
}

/// The part of an element a site holds.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Part {
    Whole,
    /// From the start to the middle.
    First,
    /// From the middle to the end.
    Second,
}

/// A boundary element: a line or an arc of the region, the region on its left.
struct El {
    seg: Seg,
    bbox: Aabb2,
    /// Unit tangents at the start and the end.
    tan: (Vec2, Vec2),
    /// The point at half its parameter.
    mid: Vec2,
    prev: u32,
    next: u32,
    /// The sample at its start vertex.
    first: u32,
    /// The boundary's turn at its start vertex, positive towards the region.
    turn: f64,
}

struct Sample {
    p: Vec2,
    /// The element from this sample to the next.
    el: u32,
    /// Its parameter on that element; 0 at the element's start vertex.
    t: f64,
    next: u32,
    prev: u32,
}

/// The nearest point of a site.
#[derive(Clone, Copy)]
struct Eval {
    d: f64,
    foot: Vec2,
    /// The unit vector from the foot to the point (zero at distance 0).
    n: Vec2,
    el: u32,
}

/// A check that failed: where, and what to sample finer.
struct Fail {
    at: Vec2,
    /// Boundary points to add as samples.
    feet: Vec<(u32, Vec2)>,
    /// Samples whose neighbouring spans are halved when no foot can be added.
    verts: Vec<u32>,
}

struct RawNode {
    p: Vec2,
    r: f64,
    kind: MedialNodeKind,
    /// The triangle of a vertex that is no corner: a branch ending here is dropped.
    stub: bool,
}

struct RawEdge {
    a: u32,
    b: u32,
    left: Site,
    right: Site,
    mid: Vec<MedialPoint>,
}

struct Raw {
    nodes: Vec<RawNode>,
    edges: Vec<RawEdge>,
}

struct Work {
    els: Vec<El>,
    samples: Vec<Sample>,
    dt: Delaunay,
    tree: Tree,
    bb: Aabb2,
    opts: MedialOptions,
    /// Distances are equal within this.
    eq: f64,
    /// A point's radius is the clearance within this.
    ver: f64,
    /// Nodes this close are one.
    merge: f64,
    /// Neighbouring elements found to meet this close to their vertex meet in it: the
    /// meeting point of a tangent line and arc is computed with the square root of the
    /// rounding, tenths of a micrometre for a part of some millimetres.
    join: f64,
}

fn unit(v: Vec2) -> Vec2 {
    let l = v.length();
    if l > 0.0 { v * (1.0 / l) } else { Vec2::ZERO }
}

impl Work {
    fn new(region: &Region, opts: &MedialOptions) -> Result<Work, MedialAxisError> {
        let bb = region
            .holes()
            .iter()
            .fold(region.outer().bbox(), |b, h| b.union(h.bbox()));
        let far = |p: Vec2| !(p.x.abs() <= MAX_COORD && p.y.abs() <= MAX_COORD);
        if far(bb.min) || far(bb.max) {
            return Err(MedialAxisError::OutOfRange);
        }
        // Rounding grows with the coordinates, not only with the region's size.
        let reach = bb
            .min
            .x
            .abs()
            .max(bb.min.y.abs())
            .max(bb.max.x.abs())
            .max(bb.max.y.abs());
        let scale = bb.size().length().max(reach).max(1.0);
        let turn_ok = opts.min_corner_turn >= 1e-5 && opts.min_corner_turn <= m::PI;
        if !(opts.tolerance.is_finite() && opts.tolerance >= 1e-7 * scale && turn_ok) {
            return Err(GeomError::BadTolerance.into());
        }
        let mut els: Vec<El> = Vec::new();
        for pl in std::iter::once(region.outer()).chain(region.holes()) {
            let base = els.len();
            let count = pl.segments().count();
            if base.saturating_add(count) > opts.limits.max_samples {
                return Err(GeomError::TooComplex {
                    limit: opts.limits.max_samples,
                }
                .into());
            }
            for (i, s) in pl.segments().enumerate() {
                let seg = Seg::new(s);
                els.push(El {
                    seg,
                    bbox: seg.bbox(),
                    tan: seg.tangents(),
                    mid: seg.at(0.5),
                    prev: (base + (i + count - 1) % count) as u32,
                    next: (base + (i + 1) % count) as u32,
                    first: NONE,
                    turn: 0.0,
                });
            }
        }
        for i in 0..els.len() {
            let Some(e) = els.get(i) else { continue };
            let Some(p) = els.get(e.prev as usize) else {
                continue;
            };
            let (tin, tout) = (p.tan.1, e.tan.0);
            let (cross, dot) = (tin.cross(tout), tin.dot(tout));
            let turn = if dot < 0.0 && cross.abs() < 1e-9 {
                // A cusp: which way it opens shows a little away from the vertex.
                let before = p.seg.at(1.0 - 1.0 / 1024.0);
                let after = e.seg.at(1.0 / 1024.0);
                if (e.seg.a - before).cross(after - e.seg.a) >= 0.0 {
                    m::PI
                } else {
                    -m::PI
                }
            } else {
                m::atan2(cross, dot)
            };
            if let Some(e) = els.get_mut(i) {
                e.turn = turn;
            }
        }
        let boxes: Vec<Aabb2> = els.iter().map(|e| e.bbox).collect();
        let tree = Tree::new(&boxes);
        Ok(Work {
            els,
            samples: Vec::new(),
            dt: Delaunay::new(bb),
            tree,
            bb,
            opts: *opts,
            eq: 1e-12 * scale,
            ver: 1e-9 * scale,
            merge: 1e-9 * scale,
            join: crate::isect::END_SNAP * scale,
        })
    }

    fn run(&mut self, cancel: &Cancel) -> Result<MedialAxis, MedialAxisError> {
        self.sample(cancel)?;
        let raw = self.refine(cancel)?;
        self.assemble(raw, cancel)
    }

    /// Why the refinement gave up near `at`: where the boundary meets itself (the place
    /// nearest to `at`) or a hole is misplaced, if either is the case.
    fn diagnose(&self, region: &Region, at: Vec2) -> (Vec2, UnresolvedCause) {
        let mut budget = CONTACT_TESTS;
        let mut found: Option<(f64, Vec2)> = None;
        for (i, a) in self.els.iter().enumerate() {
            let i = i as u32;
            let mut spent = false;
            // `isect` lets elements meet that are up to `POINT_EPS` apart.
            let grow = Vec2::new(POINT_EPS, POINT_EPS);
            let near = Aabb2 {
                min: a.bbox.min - grow,
                max: a.bbox.max + grow,
            };
            self.tree.meeting(&near, |j| {
                let Some(b) = self.el(j).filter(|b| j > i && tree::meet(&b.bbox, &near)) else {
                    return true;
                };
                if budget == 0 {
                    spent = true;
                    return false;
                }
                budget -= 1;
                for (p, _, _) in crate::isect::intersections(&a.seg, &b.seg) {
                    // Neighbours share their vertex (both, in a loop of two elements).
                    let shared = (a.next == j && (p - b.seg.a).length() <= self.join)
                        || (b.next == i && (p - a.seg.a).length() <= self.join);
                    let d = (p - at).length();
                    if !shared && p.is_finite() && found.is_none_or(|(best, _)| d < best) {
                        found = Some((d, p));
                    }
                }
                true
            });
            if spent {
                return (at, UnresolvedCause::Unchecked);
            }
        }
        if let Some((_, p)) = found {
            return (p, UnresolvedCause::SelfContact);
        }
        // Loops that do not meet lie wholly inside or outside each other: one vertex tells.
        let holes = region.holes();
        for (k, h) in holes.iter().enumerate() {
            let Some(p) = h.vertices().first().map(|v| v.p) else {
                continue;
            };
            let others = holes.iter().enumerate().filter(|&(o, _)| o != k);
            let cost = others
                .clone()
                .fold(region.outer().vertices().len(), |n, (_, o)| {
                    n.saturating_add(o.vertices().len())
                });
            if cost > budget {
                return (at, UnresolvedCause::Unchecked);
            }
            budget -= cost;
            if !region.outer().contains(p) || others.clone().any(|(_, o)| o.contains(p)) {
                return (p, UnresolvedCause::MisplacedHole);
            }
        }
        (at, UnresolvedCause::Resolution)
    }

    fn el(&self, e: u32) -> Option<&El> {
        self.els.get(e as usize)
    }

    fn smp(&self, s: u32) -> Option<&Sample> {
        self.samples.get(s as usize)
    }

    fn pos(&self, s: u32) -> Vec2 {
        self.smp(s).map(|s| s.p).unwrap_or_default()
    }

    fn next(&self, s: u32) -> u32 {
        self.smp(s).map_or(NONE, |s| s.next)
    }

    fn prev(&self, s: u32) -> u32 {
        self.smp(s).map_or(NONE, |s| s.prev)
    }

    /// The element from `s` to its next sample.
    fn el_of(&self, s: u32) -> u32 {
        self.smp(s).map_or(NONE, |s| s.el)
    }

    /// What a sample stands for: its element, or the vertex it is.
    fn site(&self, s: u32) -> Site {
        let (a, b) = (self.el_of(self.prev(s)), self.el_of(s));
        if a == b { Site::El(b) } else { Site::Vertex(b) }
    }

    /// The elements a site has points of: the same twice, or the two that meet at a vertex.
    fn els_of(&self, site: Site) -> [u32; 2] {
        match site {
            Site::El(e) => [e, e],
            Site::Vertex(e) => [self.el(e).map_or(e, |el| el.prev), e],
        }
    }

    fn too_many(&self) -> MedialAxisError {
        GeomError::TooComplex {
            limit: self.opts.limits.max_samples,
        }
        .into()
    }

    /// Adds a sample after `after` and triangulates it.
    fn add_sample(&mut self, after: u32, el: u32, t: f64, p: Vec2) -> Result<(), MedialAxisError> {
        if self.samples.len() >= self.opts.limits.max_samples {
            return Err(self.too_many());
        }
        let id = self.samples.len() as u32;
        let next = self.next(after);
        self.samples.push(Sample {
            p,
            el,
            t,
            next,
            prev: after,
        });
        if let Some(s) = self.samples.get_mut(after as usize) {
            s.next = id;
        }
        if let Some(s) = self.samples.get_mut(next as usize) {
            s.prev = id;
        }
        self.triangulate(p)
    }

    fn triangulate(&mut self, p: Vec2) -> Result<(), MedialAxisError> {
        match self.dt.insert(p) {
            Ok(_) => Ok(()),
            Err(InsertError::Duplicate | InsertError::Failed) => Err(unresolved(p)),
        }
    }

    /// The first samples: every vertex, and the elements cut into spans of about 1/64 of the
    /// size, arcs also by angle and by sagitta.
    fn sample(&mut self, cancel: &Cancel) -> Result<(), MedialAxisError> {
        let size = self.bb.size().length().max(MIN_SPACING);
        let h = size / 64.0;
        for e in 0..self.els.len() {
            if e % PER_CHECK == 0 {
                cancel.check()?;
            }
            let Some(el) = self.els.get(e) else { continue };
            let seg = el.seg;
            let pieces = match seg.arc {
                None => ((seg.b - seg.a).length() / h).ceil(),
                Some((_, r, _, sweep)) => {
                    // A sagitta of 1/2000 of the size at most, and at most 22.5° a span.
                    let step = (8.0 * (size / 2000.0) / r).sqrt().min(m::PI / 8.0);
                    (sweep.abs() / step)
                        .ceil()
                        .max((sweep.abs() * r / h).ceil())
                        .max(2.0)
                }
            };
            if !(pieces >= 1.0 && pieces <= self.opts.limits.max_samples as f64) {
                return Err(self.too_many());
            }
            let pieces = pieces as usize;
            let first = self.samples.len() as u32;
            if let Some(el) = self.els.get_mut(e) {
                el.first = first;
            }
            if self.samples.len().saturating_add(pieces) > self.opts.limits.max_samples {
                return Err(self.too_many());
            }
            let mut last = seg.a;
            for k in 0..pieces {
                let t = k as f64 / pieces as f64;
                let p = if k == 0 { seg.a } else { seg.at(t) };
                // A span below the spacing is left out (never the vertex).
                if k > 0
                    && ((p - last).length() < MIN_SPACING || (p - seg.b).length() < MIN_SPACING)
                {
                    continue;
                }
                last = p;
                self.samples.push(Sample {
                    p,
                    el: e as u32,
                    t,
                    next: NONE,
                    prev: NONE,
                });
            }
        }
        // Link each loop: the samples of an element follow each other, then the next element's.
        let n = self.samples.len();
        for i in 0..n {
            let e = self.el_of(i as u32);
            let last_of_el = self.samples.get(i + 1).is_none_or(|s| s.el != e);
            let next = if last_of_el {
                self.el(e)
                    .and_then(|el| self.el(el.next))
                    .map_or(NONE, |nx| nx.first)
            } else {
                (i + 1) as u32
            };
            if let Some(s) = self.samples.get_mut(i) {
                s.next = next;
            }
            if let Some(s) = self.samples.get_mut(next as usize) {
                s.prev = i as u32;
            }
        }
        for i in 0..n {
            if i % PER_CHECK == 0 {
                cancel.check()?;
            }
            self.triangulate(self.pos(i as u32))?;
        }
        Ok(())
    }

    /// Halves the span from `s` to its next sample; false when it is too short.
    fn split(&mut self, s: u32) -> Result<bool, MedialAxisError> {
        let (Some(a), Some(b)) = (self.smp(s), self.smp(self.next(s))) else {
            return Ok(false);
        };
        let e = a.el;
        let t1 = if b.el == e && b.t > a.t { b.t } else { 1.0 };
        let t = 0.5 * (a.t + t1);
        let Some(el) = self.el(e) else {
            return Ok(false);
        };
        let p = el.seg.at(t);
        if (p - a.p).length() < MIN_SPACING || (p - b.p).length() < MIN_SPACING {
            return Ok(false);
        }
        self.add_sample(s, e, t, p)?;
        Ok(true)
    }

    /// Adds the boundary point `f` of element `e` as a sample; false when one is there.
    fn add_foot(&mut self, e: u32, f: Vec2) -> Result<bool, MedialAxisError> {
        let Some(el) = self.el(e) else {
            return Ok(false);
        };
        let seg = el.seg;
        let t = match seg.arc {
            None => {
                let d = seg.b - seg.a;
                ((f - seg.a).dot(d) / d.dot(d)).clamp(0.0, 1.0)
            }
            Some((c, _, start, sweep)) => {
                let ang = m::atan2(f.y - c.y, f.x - c.x);
                let along = if sweep > 0.0 {
                    ang - start
                } else {
                    start - ang
                };
                let along = along.rem_euclid(2.0 * m::PI);
                if along <= sweep.abs() {
                    along / sweep.abs()
                } else if 2.0 * m::PI - along < along - sweep.abs() {
                    0.0
                } else {
                    1.0
                }
            }
        };
        if !(t > 0.0 && t < 1.0) {
            return Ok(false);
        }
        let mut s = el.first;
        for _ in 0..self.samples.len() {
            let nx = self.next(s);
            match self.smp(nx) {
                Some(b) if b.el == e && b.t > 0.0 && b.t <= t => s = nx,
                _ => break,
            }
        }
        let p = seg.at(t);
        if (p - self.pos(s)).length() < MIN_SPACING
            || (p - self.pos(self.next(s))).length() < MIN_SPACING
        {
            return Ok(false);
        }
        self.add_sample(s, e, t, p)?;
        Ok(true)
    }

    /// The nearest point of element `e` to `x`; an end point is returned as it is stored.
    fn foot(&self, e: u32, x: Vec2) -> Vec2 {
        self.foot_of(e, Part::Whole, x)
    }

    /// The nearest point of a part of element `e` to `x`; an end of the part is returned as
    /// it is stored.
    fn foot_of(&self, e: u32, part: Part, x: Vec2) -> Vec2 {
        let Some(el) = self.el(e) else {
            return x;
        };
        let (a, b) = match part {
            Part::Whole => (el.seg.a, el.seg.b),
            Part::First => (el.seg.a, el.mid),
            Part::Second => (el.mid, el.seg.b),
        };
        match el.seg.arc {
            None => {
                let d = b - a;
                let t = (x - a).dot(d) / d.dot(d);
                if t <= 0.0 {
                    a
                } else if t >= 1.0 {
                    b
                } else {
                    a + d * t
                }
            }
            Some((c, r, _, sweep)) => {
                let rp = x - c;
                let len = rp.length();
                if len > 0.0 {
                    let q = c + rp * (r / len);
                    // A counter-clockwise arc is the part of its circle right of its chord.
                    let s = (b - a).cross(q - a);
                    if (sweep > 0.0 && s <= 0.0) || (sweep < 0.0 && s >= 0.0) {
                        return q;
                    }
                }
                if (x - a).length() <= (x - b).length() {
                    a
                } else {
                    b
                }
            }
        }
    }

    fn eval(&self, site: Site, x: Vec2) -> Eval {
        let one = |e: u32, part: Part| {
            let foot = self.foot_of(e, part, x);
            let d = (x - foot).length();
            Eval {
                d,
                foot,
                n: unit(x - foot),
                el: e,
            }
        };
        match site {
            Site::El(e) => one(e, Part::Whole),
            Site::Vertex(e) => {
                let [before, _] = self.els_of(site);
                let (ea, eb) = (one(before, Part::Second), one(e, Part::First));
                if eb.d < ea.d { eb } else { ea }
            }
        }
    }

    /// The nearest boundary point within `bound` of `x`: its distance, element and position.
    fn nearest(&self, x: Vec2, bound: f64) -> Option<(f64, u32, Vec2)> {
        let (e, d) = self
            .tree
            .nearest(x, bound, |e| (x - self.foot(e, x)).length())?;
        Some((d, e, self.foot(e, x)))
    }

    /// Whether `x`, whose nearest boundary point `foot` is on element `e`, lies on the region's
    /// side of the boundary there.
    fn inner_side(&self, e: u32, foot: Vec2, x: Vec2) -> bool {
        let Some(el) = self.el(e) else {
            return false;
        };
        let w = x - foot;
        let at_vertex = |tin: Vec2, tout: Vec2| {
            let (l1, l2) = (tin.cross(w) > 0.0, tout.cross(w) > 0.0);
            if tin.cross(tout) < 0.0 {
                l1 || l2
            } else {
                l1 && l2
            }
        };
        if foot == el.seg.a {
            let tin = self.el(el.prev).map_or(el.tan.0, |p| p.tan.1);
            at_vertex(tin, el.tan.0)
        } else if foot == el.seg.b {
            let tout = self.el(el.next).map_or(el.tan.1, |n| n.tan.0);
            at_vertex(el.tan.1, tout)
        } else {
            let t = match el.seg.arc {
                None => el.tan.0,
                Some((c, _, _, sweep)) => (foot - c).perp() * sweep.signum(),
            };
            t.cross(w) > 0.0
        }
    }

    fn is_boundary(&self, u: u32, w: u32) -> bool {
        self.next(u) == w || self.next(w) == u
    }

    /// Which triangles lie in the region: those left of a boundary span, and all reached from
    /// them without crossing one. `Err` is where the boundary's sides contradict each other.
    fn classify(&self) -> Result<Vec<bool>, Vec2> {
        let mut inside = vec![false; self.dt.triangle_slots()];
        let mut stack: Vec<u32> = Vec::new();
        for s in 0..self.samples.len() as u32 {
            let Some((t, _)) = self.dt.find_edge(s + SUPER, self.next(s) + SUPER) else {
                return Err(self.pos(s));
            };
            if let Some(f) = inside.get_mut(t as usize)
                && !*f
            {
                *f = true;
                stack.push(t);
            }
        }
        while let Some(t) = stack.pop() {
            let Some(tv) = self.dt.triangle(t) else {
                continue;
            };
            if tv.iter().any(|&v| v < SUPER) {
                let at = tv.iter().find(|&&v| v >= SUPER).copied().unwrap_or(SUPER);
                return Err(self.dt.point(at));
            }
            for i in 0..3 {
                let (Some(&u), Some(&w)) = (tv.get((i + 1) % 3), tv.get((i + 2) % 3)) else {
                    continue;
                };
                if self.is_boundary(u - SUPER, w - SUPER) {
                    continue;
                }
                let nb = self.dt.neighbour(t, i);
                if let Some(f) = inside.get_mut(nb as usize)
                    && !*f
                {
                    *f = true;
                    stack.push(nb);
                }
            }
        }
        for s in 0..self.samples.len() as u32 {
            let right = self.dt.find_edge(self.next(s) + SUPER, s + SUPER);
            if right.is_none_or(|(t, _)| inside.get(t as usize).copied().unwrap_or(true)) {
                return Err(self.pos(s));
            }
        }
        Ok(inside)
    }

    /// The point near `x0` equally far from all `sites` (two or three).
    fn equidistant(&self, sites: &[Site], x0: Vec2) -> Option<Vec2> {
        let (Some(&s0), Some(&s1)) = (sites.first(), sites.get(1)) else {
            return None;
        };
        let reach = self.bb.size().length().max(1.0);
        let mut x = x0;
        for _ in 0..NEWTON_ITERS {
            let e0 = self.eval(s0, x);
            let e1 = self.eval(s1, x);
            let (g1, a1) = (e0.d - e1.d, e0.n - e1.n);
            let (g2, a2) = match sites.get(2) {
                Some(&s2) => {
                    let e2 = self.eval(s2, x);
                    (e0.d - e2.d, e0.n - e2.n)
                }
                None => (0.0, Vec2::ZERO),
            };
            if g1.abs() <= self.eq && g2.abs() <= self.eq {
                return Some(x);
            }
            let det = a1.cross(a2);
            let step = if det.abs() > 1e-10 {
                Vec2::new(
                    (-g1 * a2.y + g2 * a1.y) / det,
                    (-a1.x * g2 + a2.x * g1) / det,
                )
            } else {
                // One condition (or two that agree): the shortest step that meets the
                // stronger one.
                let (g, a) = if a1.dot(a1) >= a2.dot(a2) {
                    (g1, a1)
                } else {
                    (g2, a2)
                };
                let aa = a.dot(a);
                if aa < 1e-20 {
                    return None;
                }
                a * (-g / aa)
            };
            x = x + step;
            let off = (x - self.bb.min).min(self.bb.max - x);
            if !x.is_finite() || off.x < -reach || off.y < -reach {
                return None;
            }
        }
        None
    }

    /// The axis point a triangle of samples stands for.
    fn node(&self, tv: [u32; 3]) -> Result<RawNode, Fail> {
        let fail = |at: Vec2, feet: Vec<(u32, Vec2)>| Fail {
            at,
            feet,
            verts: tv.to_vec(),
        };
        let [p0, p1, p2] = tv.map(|s| self.pos(s));
        let centroid = (p0 + p1 + p2) * (1.0 / 3.0);
        let mut sites: Vec<Site> = Vec::with_capacity(3);
        let mut add = |s: Site| {
            if !sites.contains(&s) {
                sites.push(s);
            }
        };
        let mut ear: Option<u32> = None;
        for k in 0..3 {
            let (Some(&s), Some(&nx), Some(&pv)) =
                (tv.get(k), tv.get((k + 1) % 3), tv.get((k + 2) % 3))
            else {
                continue;
            };
            let out = self.next(s) == nx;
            let inn = self.next(pv) == s;
            if out {
                let e = self.el_of(s);
                add(Site::El(e));
            }
            if inn {
                let e = self.el_of(pv);
                add(Site::El(e));
            }
            if out && inn {
                ear = Some(s);
            }
            if !out && !inn {
                add(self.site(s));
            }
        }
        // A vertex that is no corner: a branch must not end in its triangle.
        let stub = ear.is_some_and(|s| {
            let (e_in, e_out) = (self.el_of(self.prev(s)), self.el_of(s));
            e_in != e_out
                && self
                    .el(e_out)
                    .is_none_or(|e| e.turn < self.opts.min_corner_turn)
        });
        // The circumcentre (rounded: it only starts the iteration).
        let (b, c) = (p1 - p0, p2 - p0);
        let den = 2.0 * b.cross(c);
        let x0 = if den.abs() > 0.0 {
            let (bb, cc) = (b.dot(b), c.dot(c));
            let o = Vec2::new(c.y * bb - b.y * cc, b.x * cc - c.x * bb) * (1.0 / den);
            if o.is_finite() { p0 + o } else { centroid }
        } else {
            centroid
        };
        // The centre of a convex arc among the sites, when it is equally far from all.
        let centre = |x: Vec2, within: f64| {
            sites.iter().flat_map(|&s| self.els_of(s)).find_map(|e| {
                let (c, r, _, sweep) = self.el(e)?.seg.arc?;
                let near = sweep > 0.0 && (x - c).length() <= within * r.max(1.0);
                let equal = sites
                    .iter()
                    .all(|&s| (self.eval(s, c).d - r).abs() <= self.eq);
                (near && equal).then_some((c, r))
            })
        };
        let common = sites.first().and_then(|&f| {
            self.els_of(f)
                .into_iter()
                .find(|e| sites.iter().all(|&s| self.els_of(s).contains(e)))
        });
        // From the circumcentre, and when that fails from the centroid: the circumcentre of a
        // thin triangle (a sharp corner's) can lie far outside the region, where the nearest
        // points of the elements are their ends.
        let attempt = |x0: Vec2| -> Result<RawNode, Fail> {
            let arc_centre = match common {
                Some(e) => match self.el(e).and_then(|el| el.seg.arc) {
                    Some((c, r, _, sweep)) if sweep > 0.0 => Some((c, r)),
                    _ => return Err(fail(centroid, Vec::new())),
                },
                None => centre(x0, 1e-6),
            };
            let (x, r, kind, evals) = if let Some((c, r)) = arc_centre {
                (c, r, MedialNodeKind::ArcCentre, Vec::new())
            } else {
                let Some(x) = self.equidistant(&sites, x0) else {
                    return Err(fail(centroid, Vec::new()));
                };
                let evals: Vec<Eval> = sites.iter().map(|&s| self.eval(s, x)).collect();
                let r = evals.first().map_or(0.0, |e| e.d);
                match centre(x, 1e-9) {
                    Some((c, r)) => (c, r, MedialNodeKind::ArcCentre, Vec::new()),
                    None => (x, r, MedialNodeKind::Inner, evals),
                }
            };
            let feet: Vec<(u32, Vec2)> = evals.iter().map(|e| (e.el, e.foot)).collect();
            if kind == MedialNodeKind::Inner {
                let distinct = evals
                    .iter()
                    .any(|a| evals.iter().any(|b| (a.n - b.n).length() > DIR_EPS));
                let inner = evals
                    .first()
                    .is_some_and(|e| self.inner_side(e.el, e.foot, x));
                if !distinct || !inner {
                    return Err(fail(x, Vec::new()));
                }
            }
            if let Some((d, e, f)) = self.nearest(x, r)
                && d < r - self.ver
            {
                let mut feet = feet;
                feet.push((e, f));
                return Err(fail(x, feet));
            }
            Ok(RawNode {
                p: x,
                r,
                kind,
                stub: stub && kind == MedialNodeKind::Inner,
            })
        };
        attempt(x0).or_else(|first| {
            attempt(centroid).map_err(|second| if first.feet.is_empty() { second } else { first })
        })
    }

    fn point(&self, left: Site, right: Site, p: Vec2, r: f64) -> MedialPoint {
        MedialPoint {
            p,
            r,
            left: self.foot_at(left, p, r),
            right: self.foot_at(right, p, r),
        }
    }

    /// The point of `site` at the distance `r` of the axis point `p`. A triangle's point is
    /// found with the whole element of each of its boundary spans, so its nearest point of
    /// an element can lie just past the element's middle, outside the half that the vertex
    /// site of a piece ending in it holds; the half's nearest point is then its end, farther
    /// than `r`, and the nearest point of the site's whole elements is the one meant.
    fn foot_at(&self, site: Site, p: Vec2, r: f64) -> Vec2 {
        let half = self.eval(site, p);
        if half.d <= r + self.ver {
            return half.foot;
        }
        let [a, b] = self.els_of(site);
        let (fa, fb) = (self.foot(a, p), self.foot(b, p));
        if (p - fb).length() < (p - fa).length() {
            fb
        } else {
            fa
        }
    }

    /// The point of the bisector of `left` and `right` on the normal of the chord `a b` at
    /// `frac` of it, and how far it is from the chord in position and radius.
    fn project(
        &self,
        left: Site,
        right: Site,
        a: (Vec2, f64),
        b: (Vec2, f64),
        frac: f64,
    ) -> Result<(MedialPoint, f64), Fail> {
        let chord = b.0 - a.0;
        let len = chord.length();
        let base = a.0 + chord * frac;
        let n = unit(chord.perp());
        let fail = |at: Vec2, feet: Vec<(u32, Vec2)>| Fail {
            at,
            feet,
            verts: Vec::new(),
        };
        let mut s = 0.0;
        for _ in 0..NEWTON_ITERS {
            let x = base + n * s;
            let (el, er) = (self.eval(left, x), self.eval(right, x));
            let g = el.d - er.d;
            if g.abs() <= self.eq {
                if (el.n - er.n).length() <= DIR_EPS {
                    return Err(fail(x, Vec::new()));
                }
                let feet = vec![(el.el, el.foot), (er.el, er.foot)];
                if let Some((d, e, f)) = self.nearest(x, el.d)
                    && d < el.d - self.ver
                {
                    let mut feet = feet;
                    feet.push((e, f));
                    return Err(fail(x, feet));
                }
                let lerp = a.1 + (b.1 - a.1) * frac;
                let dev = s.abs().max((el.d - lerp).abs());
                let pt = MedialPoint {
                    p: x,
                    r: el.d,
                    left: el.foot,
                    right: er.foot,
                };
                return Ok((pt, dev));
            }
            let der = (el.n - er.n).dot(n);
            if der.abs() < 1e-12 {
                break;
            }
            s -= g / der;
            if s.is_nan() || s.abs() > len {
                break;
            }
        }
        Err(fail(base, Vec::new()))
    }

    /// The points of the bisector between its ends `a` and `b` that the tolerance asks for.
    #[allow(clippy::too_many_arguments)]
    fn subdivide(
        &self,
        left: Site,
        right: Site,
        a: (Vec2, f64),
        b: (Vec2, f64),
        depth: u32,
        out: &mut Vec<MedialPoint>,
        budget: &mut usize,
    ) -> Result<(), Result<Fail, GeomError>> {
        if (b.0 - a.0).length() <= self.merge {
            return Ok(());
        }
        let tol = 0.5 * self.opts.tolerance;
        let (mid, dev) = self.project(left, right, a, b, 0.5).map_err(Ok)?;
        if dev <= tol {
            let q1 = self.project(left, right, a, b, 0.25).map_err(Ok)?;
            let q3 = self.project(left, right, a, b, 0.75).map_err(Ok)?;
            if q1.1 <= tol && q3.1 <= tol {
                return Ok(());
            }
        }
        if depth >= MAX_DEPTH {
            return Err(Ok(Fail {
                at: mid.p,
                feet: Vec::new(),
                verts: Vec::new(),
            }));
        }
        if *budget == 0 {
            return Err(Err(GeomError::TooComplex {
                limit: self.opts.limits.max_points,
            }));
        }
        *budget -= 1;
        self.subdivide(left, right, a, (mid.p, mid.r), depth + 1, out, budget)?;
        out.push(mid);
        self.subdivide(left, right, (mid.p, mid.r), b, depth + 1, out, budget)
    }

    /// Refines the samples until every check passes, and returns the axis's raw pieces.
    fn refine(&mut self, cancel: &Cancel) -> Result<Raw, MedialAxisError> {
        let mut at = self.bb.min;
        for _ in 0..MAX_ROUNDS {
            cancel.check()?;
            let mut splits: Vec<u32> = Vec::new();
            let mut fails: Vec<Fail> = Vec::new();
            let n = self.samples.len() as u32;
            // Every span must be an edge of the triangulation.
            for s in 0..n {
                if (s as usize).is_multiple_of(PER_CHECK) {
                    cancel.check()?;
                }
                if self.dt.find_edge(s + SUPER, self.next(s) + SUPER).is_none() {
                    splits.push(s);
                }
            }
            if splits.is_empty() {
                match self.classify() {
                    Err(p) => {
                        // A chord of an arc may cut off what lies between it and the arc.
                        at = p;
                        for s in 0..n {
                            let chord = (self.pos(self.next(s)) - self.pos(s)).length();
                            let arc = self.el(self.el_of(s)).and_then(|e| e.seg.arc);
                            if arc.is_some_and(|(_, r, _, _)| chord * chord > 8.0 * r * MIN_SPACING)
                            {
                                splits.push(s);
                            }
                        }
                        if splits.is_empty() {
                            return Err(unresolved(at));
                        }
                    }
                    Ok(inside) => {
                        // Every corner must have its own triangle.
                        for e in &self.els {
                            if e.turn < self.opts.min_corner_turn {
                                continue;
                            }
                            let (v, pv) = (e.first, self.prev(e.first));
                            let ear = self
                                .dt
                                .find_edge(pv + SUPER, v + SUPER)
                                .and_then(|(t, k)| self.dt.triangle(t)?.get((k + 2) % 3).copied());
                            if ear != Some(self.next(v) + SUPER) {
                                splits.push(pv);
                                splits.push(v);
                            }
                        }
                        if splits.is_empty() {
                            match self.pieces(&inside, cancel)? {
                                Ok(raw) => return Ok(raw),
                                Err(f) => fails = f,
                            }
                        }
                    }
                }
            }
            if let Some(&s) = splits.first() {
                at = self.pos(s);
            } else if let Some(f) = fails.first() {
                at = f.at;
            }
            let mut added = 0usize;
            for (i, &s) in splits.iter().enumerate() {
                if i % PER_CHECK == 0 {
                    cancel.check()?;
                }
                added += usize::from(self.split(s)?);
            }
            for (i, f) in fails.iter().enumerate() {
                if i % PER_CHECK == 0 {
                    cancel.check()?;
                }
                let mut any = false;
                for &(e, p) in &f.feet {
                    any |= self.add_foot(e, p)?;
                }
                if !any {
                    for &s in &f.verts {
                        any |= self.split(self.prev(s))?;
                        any |= self.split(s)?;
                    }
                }
                added += usize::from(any);
            }
            if added == 0 {
                return Err(unresolved(at));
            }
        }
        Err(unresolved(at))
    }

    /// The nodes and bisector pieces of the inside triangles, or the checks that failed.
    fn pieces(
        &self,
        inside: &[bool],
        cancel: &Cancel,
    ) -> Result<Result<Raw, Vec<Fail>>, MedialAxisError> {
        let slots = self.dt.triangle_slots();
        let mut node_of = vec![NONE; slots];
        let mut nodes: Vec<RawNode> = Vec::new();
        let mut fails: Vec<Fail> = Vec::new();
        let samples_of = |t: u32| -> Option<[u32; 3]> {
            let tv = self.dt.triangle(t)?;
            tv.iter()
                .all(|&v| v >= SUPER)
                .then(|| tv.map(|v| v - SUPER))
        };
        for t in 0..slots {
            if t % PER_CHECK == 0 {
                cancel.check()?;
            }
            if !inside.get(t).copied().unwrap_or(false) {
                continue;
            }
            let Some(tv) = samples_of(t as u32) else {
                continue;
            };
            match self.node(tv) {
                Ok(nd) => {
                    if let Some(slot) = node_of.get_mut(t) {
                        *slot = nodes.len() as u32;
                    }
                    nodes.push(nd);
                }
                Err(f) => fails.push(f),
            }
        }
        if !fails.is_empty() {
            return Ok(Err(fails));
        }
        let mut edges: Vec<RawEdge> = Vec::new();
        let mut budget = self.opts.limits.max_points;
        let mut piece = |a: u32,
                         b: u32,
                         left: Site,
                         right: Site,
                         ordered: bool,
                         nodes: &[RawNode],
                         verts: &[u32],
                         edges: &mut Vec<RawEdge>,
                         fails: &mut Vec<Fail>|
         -> Result<(), MedialAxisError> {
            let (Some(na), Some(nb)) = (nodes.get(a as usize), nodes.get(b as usize)) else {
                return Ok(());
            };
            // The nodes of two neighbouring triangles must follow each other along the axis
            // the way the triangles do (the site on the left stays on the left): Newton's
            // iteration from the circumcentres of long thin triangles can land them the other
            // way round, and the axis would run back over itself.
            let chord = nb.p - na.p;
            if ordered && chord.length() > self.merge {
                let mut feet = Vec::new();
                let mut back = false;
                for nd in [na, nb] {
                    let (l, r) = (self.eval(left, nd.p), self.eval(right, nd.p));
                    let across = l.foot - r.foot;
                    if nd.kind == MedialNodeKind::Inner && across.length() > DIR_EPS * nd.r {
                        back |= across.cross(chord) >= 0.0;
                        feet.extend([(l.el, l.foot), (r.el, r.foot)]);
                    }
                }
                if back {
                    fails.push(Fail {
                        at: na.p,
                        feet,
                        verts: verts.to_vec(),
                    });
                    return Ok(());
                }
            }
            let mut mid = Vec::new();
            match self.subdivide(
                left,
                right,
                (na.p, na.r),
                (nb.p, nb.r),
                0,
                &mut mid,
                &mut budget,
            ) {
                Ok(()) => edges.push(RawEdge {
                    a,
                    b,
                    left,
                    right,
                    mid,
                }),
                Err(Ok(mut f)) => {
                    f.verts = verts.to_vec();
                    fails.push(f);
                }
                Err(Err(e)) => return Err(e.into()),
            }
            Ok(())
        };
        for t in 0..slots {
            if t % PER_CHECK == 0 {
                cancel.check()?;
            }
            let a = node_of.get(t).copied().unwrap_or(NONE);
            let Some(tv) = samples_of(t as u32).filter(|_| a != NONE) else {
                continue;
            };
            for i in 0..3 {
                let (Some(&v), Some(&u), Some(&w)) =
                    (tv.get(i), tv.get((i + 1) % 3), tv.get((i + 2) % 3))
                else {
                    continue;
                };
                // A corner's triangle: the branch from its node down to the corner.
                if self.next(w) == v && self.next(v) == u {
                    let (e_in, e_out) = (self.el_of(w), self.el_of(v));
                    let turn = self.el(e_out).map_or(0.0, |e| e.turn);
                    if e_in != e_out && turn >= self.opts.min_corner_turn {
                        let b = nodes.len() as u32;
                        nodes.push(RawNode {
                            p: self.pos(v),
                            r: 0.0,
                            kind: MedialNodeKind::Corner { turn },
                            stub: false,
                        });
                        let (l, r) = (Site::El(e_out), Site::El(e_in));
                        piece(a, b, l, r, false, &nodes, &tv, &mut edges, &mut fails)?;
                    }
                }
                let nb = self.dt.neighbour(t as u32, i);
                let b = node_of.get(nb as usize).copied().unwrap_or(NONE);
                if b == NONE || nb as usize <= t || self.is_boundary(u, w) {
                    continue;
                }
                let mut verts = tv.to_vec();
                verts.extend(samples_of(nb).into_iter().flatten());
                let (l, r) = (self.site(w), self.site(u));
                // Going from this triangle to its neighbour, `w` is on the left.
                piece(a, b, l, r, true, &nodes, &verts, &mut edges, &mut fails)?;
            }
        }
        if !fails.is_empty() {
            return Ok(Err(fails));
        }
        Ok(Ok(Raw { nodes, edges }))
    }

    /// Merges coinciding nodes, drops the branches into smooth vertices, joins chains into
    /// edges and thins their points.
    fn assemble(&self, raw: Raw, cancel: &Cancel) -> Result<MedialAxis, MedialAxisError> {
        let Raw { mut nodes, edges } = raw;
        let n = nodes.len();
        // Union–find; the smallest id of a set stands for it.
        let mut parent: Vec<u32> = (0..n as u32).collect();
        let find = |parent: &mut Vec<u32>, mut i: u32| {
            for _ in 0..parent.len() {
                let p = parent.get(i as usize).copied().unwrap_or(i);
                if p == i {
                    break;
                }
                let g = parent.get(p as usize).copied().unwrap_or(p);
                if let Some(slot) = parent.get_mut(i as usize) {
                    *slot = g;
                }
                i = g;
            }
            i
        };
        let rank = |k: MedialNodeKind| match k {
            MedialNodeKind::Corner { .. } => 2,
            MedialNodeKind::ArcCentre => 1,
            MedialNodeKind::Inner => 0,
        };
        for e in &edges {
            let (Some(a), Some(b)) = (nodes.get(e.a as usize), nodes.get(e.b as usize)) else {
                continue;
            };
            if !e.mid.is_empty() || (a.p - b.p).length() > self.merge {
                continue;
            }
            let (ra, rb) = (find(&mut parent, e.a), find(&mut parent, e.b));
            if ra == rb {
                continue;
            }
            let (keep, gone) = (ra.min(rb), ra.max(rb));
            if let Some(slot) = parent.get_mut(gone as usize) {
                *slot = keep;
            }
            let Some(g) = nodes.get(gone as usize) else {
                continue;
            };
            let (gp, gr, gk, gs) = (g.p, g.r, g.kind, g.stub);
            if let Some(k) = nodes.get_mut(keep as usize) {
                if rank(gk) > rank(k.kind) {
                    (k.p, k.r, k.kind) = (gp, gr, gk);
                }
                k.stub |= gs;
            }
        }
        // The edges that remain, between representatives.
        struct Link {
            a: u32,
            b: u32,
            raw: usize,
        }
        let mut links: Vec<Link> = Vec::new();
        for (i, e) in edges.iter().enumerate() {
            let (a, b) = (find(&mut parent, e.a), find(&mut parent, e.b));
            if a == b && e.mid.is_empty() {
                continue;
            }
            links.push(Link { a, b, raw: i });
        }
        let mut adj: Vec<Vec<u32>> = vec![Vec::new(); n];
        for (i, l) in links.iter().enumerate() {
            for v in [l.a, l.b] {
                if let Some(list) = adj.get_mut(v as usize) {
                    list.push(i as u32);
                }
            }
        }
        let degree0: Vec<usize> = adj.iter().map(Vec::len).collect();
        let other = |l: &Link, v: u32| if l.a == v { l.b } else { l.a };
        // Drop each branch that ends in the triangle of a smooth vertex, back to its junction.
        let mut gone_link = vec![false; links.len()];
        let mut gone_node = vec![false; n];
        for start in 0..n as u32 {
            let Some(nd) = nodes.get(start as usize) else {
                continue;
            };
            let leaf = degree0.get(start as usize) == Some(&1);
            if !(leaf && nd.stub && nd.kind == MedialNodeKind::Inner) {
                continue;
            }
            let mut chain: Vec<u32> = Vec::new();
            let mut passed: Vec<u32> = vec![start];
            let mut cur = start;
            let mut junction = false;
            for _ in 0..links.len() {
                let via = adj
                    .get(cur as usize)
                    .and_then(|list| list.iter().copied().find(|l| chain.last() != Some(l)));
                let Some(l) = via.and_then(|l| links.get(l as usize).map(|k| (l, k))) else {
                    break;
                };
                chain.push(l.0);
                cur = other(l.1, cur);
                let deg = degree0.get(cur as usize).copied().unwrap_or(0);
                if deg != 2 {
                    junction = deg >= 3;
                    break;
                }
                passed.push(cur);
            }
            if junction {
                for l in chain {
                    if let Some(g) = gone_link.get_mut(l as usize) {
                        *g = true;
                    }
                }
                for v in passed {
                    if let Some(g) = gone_node.get_mut(v as usize) {
                        *g = true;
                    }
                }
            }
        }
        let live = |adj: &[Vec<u32>], v: u32| -> Vec<u32> {
            adj.get(v as usize)
                .map(|list| {
                    list.iter()
                        .copied()
                        .filter(|&l| !gone_link.get(l as usize).copied().unwrap_or(true))
                        .collect()
                })
                .unwrap_or_default()
        };
        let is_rep = |parent: &[u32], v: u32| parent.get(v as usize) == Some(&v);
        let mut ends = vec![false; n];
        for v in 0..n as u32 {
            let Some(nd) = nodes.get(v as usize) else {
                continue;
            };
            let alive = is_rep(&parent, v) && !gone_node.get(v as usize).copied().unwrap_or(true);
            let end = alive && (nd.kind != MedialNodeKind::Inner || live(&adj, v).len() != 2);
            if let Some(slot) = ends.get_mut(v as usize) {
                *slot = end;
            }
        }
        // Walk the chains between end nodes; what is left afterwards are loops.
        let mut used = vec![false; links.len()];
        let mut chains: Vec<(u32, u32, Vec<MedialPoint>)> = Vec::new();
        let mut walk = |from: u32, first: u32, ends: &[bool], used: &mut Vec<bool>| {
            let mut pts: Vec<MedialPoint> = Vec::new();
            let mut cur = from;
            let mut link = first;
            for _ in 0..links.len().saturating_add(1) {
                let Some(l) = links.get(link as usize) else {
                    break;
                };
                if let Some(u) = used.get_mut(link as usize) {
                    *u = true;
                }
                let Some(e) = edges.get(l.raw) else { break };
                // A loop on one node is walked forwards.
                let forward = l.a == cur;
                let far = if forward { l.b } else { l.a };
                let (Some(na), Some(nb)) = (nodes.get(cur as usize), nodes.get(far as usize))
                else {
                    break;
                };
                let (left, right) = if forward {
                    (e.left, e.right)
                } else {
                    (e.right, e.left)
                };
                if pts.is_empty() {
                    pts.push(self.point(left, right, na.p, na.r));
                }
                if forward {
                    pts.extend(e.mid.iter().copied());
                } else {
                    pts.extend(e.mid.iter().rev().map(|q| MedialPoint {
                        left: q.right,
                        right: q.left,
                        ..*q
                    }));
                }
                pts.push(self.point(left, right, nb.p, nb.r));
                cur = far;
                if ends.get(cur as usize).copied().unwrap_or(true) {
                    break;
                }
                let onward = live(&adj, cur)
                    .into_iter()
                    .find(|&k| !used.get(k as usize).copied().unwrap_or(true));
                match onward {
                    Some(k) => link = k,
                    None => break,
                }
            }
            chains.push((from, cur, pts));
        };
        for v in 0..n as u32 {
            if (v as usize).is_multiple_of(PER_CHECK) {
                cancel.check()?;
            }
            if !ends.get(v as usize).copied().unwrap_or(false) {
                continue;
            }
            for l in live(&adj, v) {
                if !used.get(l as usize).copied().unwrap_or(true) {
                    walk(v, l, &ends, &mut used);
                }
            }
        }
        for l in 0..links.len() as u32 {
            let skip = used.get(l as usize).copied().unwrap_or(true)
                || gone_link.get(l as usize).copied().unwrap_or(true);
            let Some(anchor) = links.get(l as usize).map(|k| k.a).filter(|_| !skip) else {
                continue;
            };
            if let Some(slot) = ends.get_mut(anchor as usize) {
                *slot = true;
            }
            walk(anchor, l, &ends, &mut used);
        }
        // A region whose whole axis is one point.
        let mut out = MedialAxis::default();
        let mut index = vec![NONE; n];
        for v in 0..n {
            if !ends.get(v).copied().unwrap_or(false) {
                continue;
            }
            let Some(nd) = nodes.get_mut(v) else { continue };
            if matches!(nd.kind, MedialNodeKind::Corner { .. }) {
                nd.r = 0.0;
            }
            if let Some(slot) = index.get_mut(v) {
                *slot = out.nodes.len() as u32;
            }
            out.nodes.push(MedialNode {
                p: nd.p,
                r: nd.r,
                kind: nd.kind,
            });
        }
        for (i, (a, b, pts)) in chains.into_iter().enumerate() {
            if i % PER_CHECK == 0 {
                cancel.check()?;
            }
            let (Some(&a), Some(&b)) = (index.get(a as usize), index.get(b as usize)) else {
                continue;
            };
            out.edges.push(MedialEdge {
                a,
                b,
                points: thin(pts, 0.5 * self.opts.tolerance),
            });
        }
        Ok(out)
    }
}

/// Douglas–Peucker on (x, y, radius): the kept points' polyline passes within `tol` of every
/// dropped one.
fn thin(pts: Vec<MedialPoint>, tol: f64) -> Vec<MedialPoint> {
    let n = pts.len();
    if n <= 2 {
        return pts;
    }
    let xyz = |q: &MedialPoint| [q.p.x, q.p.y, q.r];
    let dist = |q: &MedialPoint, a: &MedialPoint, b: &MedialPoint| {
        let (q, a, b) = (xyz(q), xyz(a), xyz(b));
        let ab = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
        let aq = [q[0] - a[0], q[1] - a[1], q[2] - a[2]];
        let dot = |u: [f64; 3], v: [f64; 3]| u[0] * v[0] + u[1] * v[1] + u[2] * v[2];
        let len2 = dot(ab, ab);
        let t = if len2 > 0.0 {
            (dot(aq, ab) / len2).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let d = [aq[0] - ab[0] * t, aq[1] - ab[1] * t, aq[2] - ab[2] * t];
        dot(d, d).sqrt()
    };
    let mut keep = vec![false; n];
    if let Some(k) = keep.first_mut() {
        *k = true;
    }
    if let Some(k) = keep.last_mut() {
        *k = true;
    }
    let mut stack = vec![(0usize, n - 1)];
    while let Some((i, j)) = stack.pop() {
        let (Some(a), Some(b)) = (pts.get(i), pts.get(j)) else {
            continue;
        };
        let mut worst = (0.0, i);
        for k in i + 1..j {
            let Some(q) = pts.get(k) else { continue };
            let d = dist(q, a, b);
            if d > worst.0 {
                worst = (d, k);
            }
        }
        if worst.0 > tol {
            if let Some(k) = keep.get_mut(worst.1) {
                *k = true;
            }
            stack.push((i, worst.1));
            stack.push((worst.1, j));
        }
    }
    pts.into_iter()
        .zip(keep)
        .filter_map(|(q, k)| k.then_some(q))
        .collect()
}
