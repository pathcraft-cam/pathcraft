//! The convex hull of a mesh and the hull facets a part can rest on (M2g.7, *Lay flat*).
//!
//! Source: the hull is quickhull, C. B. Barber, D. P. Dobkin and H. Huhdanpaa, "The Quickhull
//! Algorithm for Convex Hulls", ACM Transactions on Mathematical Software 22(4), 1996, §3: an
//! initial simplex, the outside set of each facet, the furthest point of a set as the next apex,
//! the facets it sees and their horizon, and new facets from the horizon to the apex. Where the
//! paper keeps the hull convex under rounding by merging facets while it builds (§4), this
//! module decides every above/below test exactly instead: the points are put on an integer grid
//! of 2⁻⁴⁰ of their extent, and the orientation determinant of four grid points is evaluated in
//! `i128` without rounding (the exact-predicate approach of J. R. Shewchuk, "Adaptive Precision
//! Floating-Point Arithmetic and Fast Robust Geometric Predicates", Discrete & Computational
//! Geometry 18, 1997, §1, here with integers small enough to need no expansions). The hull is
//! therefore exactly convex for the grid points, which lie within 2⁻⁴¹ of the extent of the
//! input points; after building, every edge is checked to be convex, exactly.
//!
//! The facets offered are found afterwards, not by the paper: hull triangles whose normals are
//! within an angle of the largest one's are grouped by a flood fill over the hull's edges; the
//! group's area-weighted normal gives a supporting plane through the hull vertex furthest along
//! it (found by climbing the hull's vertex graph, which reaches the maximum of a linear function
//! on a convex polytope, the simplex method's argument), and the hull vertices within the
//! contact tolerance of that plane are what the part stands on. The support polygon is their 2D
//! convex hull by Andrew's monotone chain (A. M. Andrew, "Another efficient algorithm for convex
//! hulls in two dimensions", Information Processing Letters 9(5), 1979). The resting test is the
//! textbook statics one: a rigid body on a plane is stable when its centre of mass lies above
//! the plane and projects inside the support polygon. The volume centroid of a closed mesh is
//! the signed-tetrahedron sum (the divergence theorem for the first moments, as in B. Mirtich,
//! "Fast and Accurate Computation of Polyhedral Mass Properties", Journal of Graphics Tools 1(2),
//! 1996, reduced to the zeroth and first moments), the area centroid of an open one the
//! area-weighted mean of its triangles' centroids. Whether a shell lies inside another is the
//! parity of a ray's crossings with it, each by the Möller–Trumbore ray–triangle test (Journal of
//! Graphics Tools 2(1), 1997).
//!
//! **What is offered** ([`rest_facets`]): every support polygon whose plane has the part's
//! centre of mass below it and that holds the centre, projected along the normal, at least
//! [`RestOptions::margin`] times the bounding-box diagonal inside each edge, ranked by area,
//! largest first. Groups that stand on the same contact vertices are offered once. A group whose
//! triangles tilt against each other (a shallow ridge) stands on the ridge alone and is not
//! offered: the part would rock. The centre is the volume centroid when the mesh is closed
//! (every edge, its corners welded by exact coordinates, used once in each direction), encloses
//! a volume and its shells are wound alike (a shell wound against the largest must lie inside
//! the material of one wound with it, a cavity: a ray from a point of it crosses that shell an
//! odd number of times); else the area centroid of its surface, an approximation, and
//! [`MassCentre::Area`] says why. A volume centroid outside the hull (which only a mesh wound
//! wrongly can give) is replaced by the area centroid the same way.
//!
//! **Tolerances.** The hull is exact for its grid points. [`EPS_REL`] (a few `f32` ulps of the
//! coordinates' magnitudes) is the contact tolerance: the scene's meshes come in `f32`, so the
//! points of one flat face of the part scatter by about that much, and all of them stand on the
//! table together. It also decides flatness: points within it of one plane are [`HullError::Flat`].
//!
//! **Hostile input** (AGENTS.md rule 3). Points that do not span a volume (on a plane, a line
//! or one point) are [`HullError::Flat`]; a non-finite coordinate is [`HullError::NotFinite`]
//! (a [`crate::Mesh`] already rejects them, the check guards the plain-point entry
//! [`convex_hull`]); more than [`MAX_POINTS`] distinct points, more than
//! [`MAX_FACETS_PER_POINT`] facets created per point, or a hull of more vertices than the
//! caller's budget ([`RestOptions::max_hull_vertices`]) are [`HullError::TooLarge`]; more
//! points than [`RestOptions::max_points`] are [`HullError::TooManyPoints`]; a hull
//! that fails the final convexity check (which exact tests should make impossible) is
//! [`HullError::Inconsistent`]. Nothing here panics or indexes unchecked.
//!
//! Rule 7: nothing here knows a table or a tool axis; a facet's normal is a direction in the
//! mesh's frame, and the caller turns it down.

use pathcraft_geom::Vec3;
use pathcraft_geom::m;
use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::fmt;

/// Most distinct points a hull is built from.
pub const MAX_POINTS: usize = 4_000_000;
/// Most facets created over the whole build, per point (quickhull creates and deletes facets
/// as it goes; a well-behaved input needs a handful per point).
pub const MAX_FACETS_PER_POINT: usize = 64;
/// The contact and flatness tolerance, relative to the sum of the coordinates' largest
/// magnitudes: about three `f32` ulps (see the module docs).
pub const EPS_REL: f64 = 4e-7;
/// The grid: coordinates relative to the points' middle become integers of at most this
/// magnitude, so an orientation determinant fits `i128` (3 · 2¹²⁴ < 2¹²⁷).
const GRID: f64 = 1_099_511_627_776.0; // 2^40

/// Why there is no hull or no centre.
#[derive(Debug, Clone, PartialEq)]
pub enum HullError {
    /// No points (or no triangles).
    Empty,
    /// A point has a NaN or infinite coordinate.
    NotFinite { index: usize },
    /// The points span no volume: they lie on one plane, line or point (within the tolerance).
    Flat,
    /// The input is larger than the hull is built for, or its hull has more vertices than
    /// `limit`.
    TooLarge { limit: usize },
    /// The hull failed its convexity check; no facet is offered.
    Inconsistent,
    /// The part has more distinct points than `limit`.
    TooManyPoints { limit: usize },
}

impl fmt::Display for HullError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            HullError::Empty => write!(f, "the part has no points"),
            HullError::NotFinite { index } => {
                write!(f, "point {index} has a NaN or infinite coordinate")
            }
            HullError::Flat => write!(f, "the part is flat: it spans no volume"),
            HullError::TooLarge { limit } => write!(
                f,
                "the part's convex hull has more than {limit} corners, too many to work out here"
            ),
            HullError::TooManyPoints { limit } => write!(
                f,
                "the part has more than {limit} points, too many to work out here"
            ),
            HullError::Inconsistent => {
                write!(f, "the part's convex hull failed its convexity check")
            }
        }
    }
}

impl std::error::Error for HullError {}

/// A triangle of the hull: corners counter-clockwise seen from outside, by index into the
/// points the hull was built from ([`Hull::points`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HullTriangle {
    pub corners: [usize; 3],
    /// Unit outward normal.
    pub normal: Vec3,
}

/// The convex hull of a point set, as triangles.
#[derive(Debug, Clone, PartialEq)]
pub struct Hull {
    /// The distinct input points, sorted (the triangles index into these).
    pub points: Vec<Vec3>,
    pub triangles: Vec<HullTriangle>,
    /// The contact tolerance, mm ([`EPS_REL`]).
    pub eps: f64,
}

/// A facet of the hull after merging: the convex polygon the part stands on.
#[derive(Debug, Clone, PartialEq)]
pub struct HullFacet {
    /// Unit outward normal (the area-weighted mean of its group's triangles').
    pub normal: Vec3,
    /// The supporting plane: `normal · p = offset` touches the hull, which lies below it.
    pub offset: f64,
    /// The support polygon on that plane (the hull vertices within the contact tolerance of
    /// it), counter-clockwise seen from outside.
    pub outline: Vec<Vec3>,
    /// The outline's area, mm².
    pub area: f64,
    /// The outline's area centroid.
    pub centroid: Vec3,
}

/// Why the centre of mass is the surface's area centroid, an approximation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AreaWhy {
    /// The mesh is not closed (an edge is not used once in each direction).
    Open,
    /// The mesh is closed but encloses no volume.
    NoVolume,
    /// Separate shells of the mesh are wound against each other, and one is not a cavity.
    MixedWinding,
    /// The volume centroid falls outside the convex hull (volumes that nearly cancel).
    OutsideHull,
}

impl fmt::Display for AreaWhy {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            AreaWhy::Open => "the mesh is not closed",
            AreaWhy::NoVolume => "the mesh encloses no volume",
            AreaWhy::MixedWinding => "shells of the mesh are wound against each other",
            AreaWhy::OutsideHull => "its volume centroid falls outside the part",
        })
    }
}

/// The part's centre of mass, and which one it is.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum MassCentre {
    /// The volume centroid of a closed mesh (uniform density).
    Volume(Vec3),
    /// The area centroid of the surface, and why the volume centroid could not be used.
    Area(Vec3, AreaWhy),
}

impl MassCentre {
    pub fn point(self) -> Vec3 {
        match self {
            MassCentre::Volume(p) | MassCentre::Area(p, _) => p,
        }
    }
}

/// How facets are merged and offered.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RestOptions {
    /// Adjacent hull triangles whose normals are within this angle of the group's first (its
    /// largest) triangle join that group, degrees.
    pub merge_angle_deg: f64,
    /// The centre must project at least this far inside every edge of a facet's outline, as a
    /// fraction of the hull's bounding-box diagonal.
    pub margin: f64,
    /// Most hull vertices worked out; a larger hull is [`HullError::TooLarge`].
    pub max_hull_vertices: usize,
    /// Most distinct points the hull is built from; more is [`HullError::TooManyPoints`].
    pub max_points: usize,
}

impl Default for RestOptions {
    /// 2° and 2 %: a faceted cylinder's flats (64 segments, 5.6° apart) stay apart and are too
    /// narrow to rest on, its end faces are offered. No limit but [`MAX_POINTS`].
    fn default() -> Self {
        RestOptions {
            merge_angle_deg: 2.0,
            margin: 0.02,
            max_hull_vertices: MAX_POINTS,
            max_points: MAX_POINTS,
        }
    }
}

/// A facet the part rests on.
#[derive(Debug, Clone, PartialEq)]
pub struct RestFacet {
    pub facet: HullFacet,
    /// How far inside the outline's nearest edge the centre projects, mm.
    pub clearance: f64,
}

/// The facets a part rests on ([`rest_facets`]).
#[derive(Debug, Clone, PartialEq)]
pub struct Rests {
    pub centre: MassCentre,
    /// The margin applied, mm.
    pub margin: f64,
    /// How many distinct support polygons the hull has after merging.
    pub hull_facets: usize,
    /// The facets offered, largest first.
    pub offered: Vec<RestFacet>,
}

pub(crate) fn unit(v: Vec3) -> Option<Vec3> {
    let l = v.length();
    (l.is_finite() && l > 0.0).then(|| v * (1.0 / l))
}

pub(crate) fn cmp_vec(a: &Vec3, b: &Vec3) -> std::cmp::Ordering {
    a.x.total_cmp(&b.x)
        .then(a.y.total_cmp(&b.y))
        .then(a.z.total_cmp(&b.z))
}

type G = [i64; 3];

fn gsub(a: G, b: G) -> [i128; 3] {
    let d = |x: i64, y: i64| i128::from(x) - i128::from(y);
    [d(a[0], b[0]), d(a[1], b[1]), d(a[2], b[2])]
}

fn gcross(a: [i128; 3], b: [i128; 3]) -> [i128; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn gdot(a: [i128; 3], b: [i128; 3]) -> i128 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// The exact orientation of grid point `p` against the plane of `a`, `b`, `c` (counter-clockwise
/// seen from the positive side): positive above, zero on it, negative below.
fn orient(a: G, b: G, c: G, p: G) -> i128 {
    gdot(gcross(gsub(b, a), gsub(c, a)), gsub(p, a))
}

struct Face {
    v: [usize; 3],
    /// The face across edge `k` (from corner `k` to corner `k + 1`).
    adj: [usize; 3],
    /// Unit normal (of the grid triangle), for distances only.
    n: Vec3,
    outside: Vec<usize>,
    alive: bool,
}

struct Builder<'a> {
    pts: &'a [Vec3],
    grid: &'a [G],
    faces: Vec<Face>,
    /// Dead faces' slots, used again.
    free: Vec<usize>,
    created: usize,
    cap: usize,
    vertices: usize,
    budget: usize,
}

const NONE: usize = usize::MAX;

impl Builder<'_> {
    fn g(&self, i: usize) -> Result<G, HullError> {
        self.grid.get(i).copied().ok_or(HullError::Inconsistent)
    }

    fn face(&self, i: usize) -> Result<&Face, HullError> {
        self.faces.get(i).ok_or(HullError::Inconsistent)
    }

    fn face_mut(&mut self, i: usize) -> Result<&mut Face, HullError> {
        self.faces.get_mut(i).ok_or(HullError::Inconsistent)
    }

    fn above(&self, f: usize, p: usize) -> Result<i128, HullError> {
        let v = self.face(f)?.v;
        Ok(orient(
            self.g(v[0])?,
            self.g(v[1])?,
            self.g(v[2])?,
            self.g(p)?,
        ))
    }

    fn dist(&self, f: usize, p: usize) -> Result<f64, HullError> {
        let face = self.face(f)?;
        let a = self.pts.get(face.v[0]).ok_or(HullError::Inconsistent)?;
        let q = self.pts.get(p).ok_or(HullError::Inconsistent)?;
        Ok(face.n.dot(*q - *a))
    }

    fn add_face(&mut self, v: [usize; 3]) -> Result<usize, HullError> {
        self.created += 1;
        if self.created > self.cap {
            return Err(HullError::TooLarge { limit: self.budget });
        }
        let [a, b, c] = [self.g(v[0])?, self.g(v[1])?, self.g(v[2])?];
        let cr = gcross(gsub(b, a), gsub(c, a));
        // Exact and non-zero for a face of non-zero area; as `f64` it keeps its direction.
        let n = unit(Vec3::new(cr[0] as f64, cr[1] as f64, cr[2] as f64))
            .ok_or(HullError::Inconsistent)?;
        let face = Face {
            v,
            adj: [NONE; 3],
            n,
            outside: Vec::new(),
            alive: true,
        };
        if let Some(id) = self.free.pop() {
            *self.face_mut(id)? = face;
            Ok(id)
        } else {
            self.faces.push(face);
            Ok(self.faces.len() - 1)
        }
    }

    /// Joins `f`'s edge from `a` to `b` with `g`'s edge from `b` to `a`.
    fn join(&mut self, f: usize, g: usize) -> Result<(), HullError> {
        let edges = |v: [usize; 3]| [(v[0], v[1]), (v[1], v[2]), (v[2], v[0])];
        let (ef, eg) = (edges(self.face(f)?.v), edges(self.face(g)?.v));
        let mut done = false;
        for (k, &(a, b)) in ef.iter().enumerate() {
            for (j, &(c, d)) in eg.iter().enumerate() {
                if c == b && d == a {
                    if let Some(x) = self.face_mut(f)?.adj.get_mut(k) {
                        *x = g;
                    }
                    if let Some(x) = self.face_mut(g)?.adj.get_mut(j) {
                        *x = f;
                    }
                    done = true;
                }
            }
        }
        if done {
            Ok(())
        } else {
            Err(HullError::Inconsistent)
        }
    }

    /// Puts each point in the outside set of the first of `faces` it lies strictly above; the
    /// rest are inside the hull so far and dropped.
    fn assign(&mut self, points: &[usize], faces: &[usize]) -> Result<(), HullError> {
        for &p in points {
            for &f in faces {
                if self.above(f, p)? > 0 {
                    self.face_mut(f)?.outside.push(p);
                    break;
                }
            }
        }
        Ok(())
    }

    /// One step: the furthest point of face `f`'s outside set becomes a vertex of the hull.
    fn step(&mut self, f: usize) -> Result<Vec<usize>, HullError> {
        let face = self.face(f)?;
        if !face.alive || face.outside.is_empty() {
            return Ok(Vec::new());
        }
        let mut eye = NONE;
        let mut far = f64::NEG_INFINITY;
        for &p in &face.outside {
            let d = self.dist(f, p)?;
            if d > far {
                far = d;
                eye = p;
            }
        }
        self.vertices += 1;
        if self.vertices > self.budget {
            return Err(HullError::TooLarge { limit: self.budget });
        }
        // The faces the eye sees (exactly), connected to `f`, and the horizon: the edges from
        // a visible face to one that is not, with that face.
        let mut visible = BTreeSet::from([f]);
        let mut todo = vec![f];
        while let Some(g) = todo.pop() {
            for h in self.face(g)?.adj {
                if !visible.contains(&h) && self.above(h, eye)? > 0 {
                    visible.insert(h);
                    todo.push(h);
                }
            }
        }
        let mut horizon = Vec::new();
        for &g in &visible {
            let face = self.face(g)?;
            for k in 0..3 {
                let h = *face.adj.get(k).ok_or(HullError::Inconsistent)?;
                if !visible.contains(&h) {
                    let a = *face.v.get(k).ok_or(HullError::Inconsistent)?;
                    let b = *face.v.get((k + 1) % 3).ok_or(HullError::Inconsistent)?;
                    horizon.push((a, b, h));
                }
            }
        }
        let mut orphans = Vec::new();
        for &g in &visible {
            let face = self.face_mut(g)?;
            face.alive = false;
            orphans.append(&mut face.outside);
            self.free.push(g);
        }
        orphans.retain(|&p| p != eye);
        let mut new = Vec::with_capacity(horizon.len());
        let mut starts = BTreeMap::new();
        for &(a, b, h) in &horizon {
            let id = self.add_face([a, b, eye])?;
            self.join(id, h)?;
            if starts.insert(a, id).is_some() {
                return Err(HullError::Inconsistent);
            }
            new.push(id);
        }
        // Face (a, b, eye)'s edge from b to the eye meets the face that starts at b.
        for &id in &new {
            let b = *self.face(id)?.v.get(1).ok_or(HullError::Inconsistent)?;
            let &g = starts.get(&b).ok_or(HullError::Inconsistent)?;
            self.join(id, g)?;
        }
        self.assign(&orphans, &new)?;
        Ok(new)
    }
}

/// The convex hull of `points` (quickhull with exact tests, see the module docs).
pub fn convex_hull(points: impl IntoIterator<Item = Vec3>) -> Result<Hull, HullError> {
    convex_hull_within(points, MAX_POINTS)
}

/// [`convex_hull`], with at most `budget` hull vertices ([`HullError::TooLarge`] beyond).
pub fn convex_hull_within(
    points: impl IntoIterator<Item = Vec3>,
    budget: usize,
) -> Result<Hull, HullError> {
    let mut pts = Vec::new();
    for (index, v) in points.into_iter().enumerate() {
        if !v.is_finite() {
            return Err(HullError::NotFinite { index });
        }
        if pts.len() >= MAX_POINTS.saturating_mul(4) {
            return Err(HullError::TooLarge { limit: MAX_POINTS });
        }
        pts.push(v);
    }
    pts.sort_by(cmp_vec);
    pts.dedup();
    if pts.is_empty() {
        return Err(HullError::Empty);
    }
    if pts.len() > MAX_POINTS {
        return Err(HullError::TooLarge { limit: MAX_POINTS });
    }
    let first = pts.first().copied().unwrap_or(Vec3::ZERO);
    let (mut lo, mut hi) = (first, first);
    for p in &pts {
        lo = lo.min(*p);
        hi = hi.max(*p);
    }
    let mag = |f: fn(&Vec3) -> f64| pts.iter().map(|p| f(p).abs()).fold(0.0, f64::max);
    // Scaled before the sum, which would overflow near the end of `f64`.
    let eps = EPS_REL * mag(|p| p.x)
        + EPS_REL * mag(|p| p.y)
        + EPS_REL * mag(|p| p.z)
        + f64::MIN_POSITIVE;
    let mid = lo * 0.5 + hi * 0.5;
    let half = hi - mid;
    let reach = half.x.max(half.y).max(half.z);
    if reach.is_nan() || reach <= 0.0 {
        return Err(HullError::Flat);
    }
    let q = reach / GRID;
    if !q.is_normal() {
        return Err(HullError::Flat);
    }
    // Rounded to the grid; |x| ≤ 2^40 (+1 for rounding).
    let grid: Vec<G> = pts
        .iter()
        .map(|p| {
            let r = (*p - mid) * (1.0 / q);
            [r.x, r.y, r.z].map(|c| c.round().clamp(-GRID, GRID) as i64)
        })
        .collect();
    let gp = |i: usize| grid.get(i).copied().ok_or(HullError::Empty);
    // The initial simplex: the two extreme points furthest apart, the point furthest from
    // their line, the point furthest from their plane (chosen in `f64`, decided exactly).
    let mut ext = Vec::with_capacity(6);
    for k in 0..3 {
        let key = |i: &usize| grid.get(*i).and_then(|g| g.get(k)).copied().unwrap_or(0);
        ext.extend((0..grid.len()).min_by_key(key));
        ext.extend((0..grid.len()).max_by_key(key));
    }
    let mut best = (0i128, 0, 0);
    for &a in &ext {
        for &b in &ext {
            let d = gsub(gp(b)?, gp(a)?);
            let d2 = gdot(d, d);
            if d2 > best.0 {
                best = (d2, a, b);
            }
        }
    }
    let (span, i0, i1) = best;
    if span == 0 {
        return Err(HullError::Flat);
    }
    let (g0, g1) = (gp(i0)?, gp(i1)?);
    let line = gsub(g1, g0);
    let mut best = (0.0, NONE);
    for (i, &g) in grid.iter().enumerate() {
        let c = gcross(line, gsub(g, g0));
        let [x, y, z] = c.map(|e| e as f64);
        let d = x * x + y * y + z * z;
        if d > best.0 {
            best = (d, i);
        }
    }
    let i2 = best.1;
    if i2 == NONE {
        return Err(HullError::Flat);
    }
    let g2 = gp(i2)?;
    let mut best = (0i128, NONE);
    for (i, &g) in grid.iter().enumerate() {
        let o = orient(g0, g1, g2, g).abs();
        if o > best.0 {
            best = (o, i);
        }
    }
    let i3 = best.1;
    if i3 == NONE {
        return Err(HullError::Flat);
    }
    // Within the tolerance of one plane is flat as well.
    // Measured on the grid, which cannot overflow: the fourth point's height over the plane
    // of the first three, in grid steps, times the step.
    let cr = gcross(gsub(g1, g0), gsub(g2, g0)).map(|c| c as f64);
    let len = (cr[0] * cr[0] + cr[1] * cr[1] + cr[2] * cr[2]).sqrt();
    let height = orient(g0, g1, g2, gp(i3)?).abs() as f64 / len * q;
    if !(len > 0.0 && height > eps) {
        return Err(HullError::Flat);
    }
    let mut b = Builder {
        pts: &pts,
        grid: &grid,
        faces: Vec::new(),
        free: Vec::new(),
        created: 0,
        cap: pts
            .len()
            .saturating_mul(MAX_FACETS_PER_POINT)
            .saturating_add(64),
        vertices: 0,
        budget: budget.max(4),
    };
    let up = orient(g0, g1, g2, gp(i3)?) > 0;
    let tet = if up {
        [[i0, i2, i1], [i0, i1, i3], [i1, i2, i3], [i2, i0, i3]]
    } else {
        [[i0, i1, i2], [i0, i3, i1], [i1, i3, i2], [i2, i3, i0]]
    };
    let mut first = Vec::new();
    for v in tet {
        first.push(b.add_face(v)?);
    }
    for (k, &f) in first.iter().enumerate() {
        for &g in first.iter().skip(k + 1) {
            b.join(f, g)?;
        }
    }
    let rest: Vec<usize> = (0..pts.len())
        .filter(|i| ![i0, i1, i2, i3].contains(i))
        .collect();
    b.assign(&rest, &first)?;
    let mut todo = first;
    while let Some(f) = todo.pop() {
        let new = b.step(f)?;
        todo.extend(new);
    }
    // Every live face is joined to live faces that join it back, and each edge is convex:
    // the far corner of the face across it is not above this face, exactly.
    for (i, f) in b.faces.iter().enumerate().filter(|(_, f)| f.alive) {
        for (k, &h) in f.adj.iter().enumerate() {
            let g = b.faces.get(h).filter(|g| g.alive && g.adj.contains(&i));
            let Some(g) = g else {
                return Err(HullError::Inconsistent);
            };
            let far = g.v.iter().find(|&&c| !f.v.contains(&c));
            let Some(&far) = far else {
                return Err(HullError::Inconsistent);
            };
            if b.above(i, far)? > 0 || f.v.get(k).is_none() {
                return Err(HullError::Inconsistent);
            }
        }
    }
    let triangles = b
        .faces
        .iter()
        .filter(|f| f.alive)
        .map(|f| HullTriangle {
            corners: f.v,
            normal: f.n,
        })
        .collect();
    Ok(Hull {
        points: pts,
        triangles,
        eps,
    })
}

/// 2D cross product of `o→a` and `o→b`.
fn cross2(o: [f64; 2], a: [f64; 2], b: [f64; 2]) -> f64 {
    (a[0] - o[0]) * (b[1] - o[1]) - (a[1] - o[1]) * (b[0] - o[0])
}

/// The convex hull of 2D points, counter-clockwise, without collinear points (monotone chain).
fn hull2(mut p: Vec<[f64; 2]>) -> Vec<[f64; 2]> {
    p.sort_by(|a, b| a[0].total_cmp(&b[0]).then(a[1].total_cmp(&b[1])));
    p.dedup();
    if p.len() < 3 {
        return p;
    }
    let mut lower: Vec<[f64; 2]> = Vec::new();
    for &q in &p {
        while let [.., a, b] = lower.as_slice() {
            if cross2(*a, *b, q) <= 0.0 {
                lower.pop();
            } else {
                break;
            }
        }
        lower.push(q);
    }
    let mut upper: Vec<[f64; 2]> = Vec::new();
    for &q in p.iter().rev() {
        while let [.., a, b] = upper.as_slice() {
            if cross2(*a, *b, q) <= 0.0 {
                upper.pop();
            } else {
                break;
            }
        }
        upper.push(q);
    }
    lower.pop();
    upper.pop();
    lower.extend(upper);
    lower
}

/// Two unit vectors `u`, `w` with `u × w = n` for a unit `n`.
fn plane_basis(n: Vec3) -> (Vec3, Vec3) {
    let a = if n.x.abs() <= n.y.abs() && n.x.abs() <= n.z.abs() {
        Vec3::new(1.0, 0.0, 0.0)
    } else if n.y.abs() <= n.z.abs() {
        Vec3::new(0.0, 1.0, 0.0)
    } else {
        Vec3::new(0.0, 0.0, 1.0)
    };
    let u = unit(a.cross(n)).unwrap_or(Vec3::new(1.0, 0.0, 0.0));
    let w = n.cross(u);
    (u, w)
}

/// The hull's triangles merged into facets (see the module docs): adjacent triangles whose
/// normals are within `merge_angle_deg` of the group's largest triangle's form a group, whose
/// facet is the support polygon of the plane along the group's normal. Groups that stand on the
/// same hull vertices give one facet.
pub fn merge_facets(hull: &Hull, merge_angle_deg: f64) -> Vec<HullFacet> {
    let angle = if merge_angle_deg.is_finite() {
        merge_angle_deg.clamp(0.0, 90.0)
    } else {
        0.0
    };
    let cos_tol = m::cos(m::deg_to_rad(angle));
    let tris = &hull.triangles;
    let corner = |t: &HullTriangle, k: usize| {
        t.corners
            .get(k)
            .and_then(|&i| hull.points.get(i))
            .copied()
            .unwrap_or(Vec3::ZERO)
    };
    let area = |t: &HullTriangle| {
        (corner(t, 1) - corner(t, 0))
            .cross(corner(t, 2) - corner(t, 0))
            .length()
            / 2.0
    };
    let mut edge = BTreeMap::new();
    // The hull's vertex graph.
    let mut nbrs: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for (i, t) in tris.iter().enumerate() {
        let [a, b, c] = t.corners;
        for (p, q) in [(a, b), (b, c), (c, a)] {
            edge.insert((p, q), i);
            nbrs.entry(p).or_default().push(q);
        }
    }
    let mut vtris: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for (i, t) in tris.iter().enumerate() {
        for c in t.corners {
            vtris.entry(c).or_default().push(i);
        }
    }
    let height = |n: Vec3, i: usize| hull.points.get(i).map_or(f64::NEG_INFINITY, |p| n.dot(*p));
    let tol = 2.0 * hull.eps;
    // The plane along n through the furthest hull vertex (climbing the vertex graph, which
    // reaches it on a convex hull) and the vertices within the tolerance of it.
    let support = |n: Vec3, start: usize| {
        let mut top = start;
        let mut h = height(n, top);
        loop {
            let up = nbrs
                .get(&top)
                .into_iter()
                .flatten()
                .copied()
                .map(|j| (height(n, j), j))
                .filter(|&(hj, _)| hj > h)
                .max_by(|a, b| a.0.total_cmp(&b.0).then(b.1.cmp(&a.1)));
            match up {
                Some((hj, j)) => (top, h) = (j, hj),
                None => break,
            }
        }
        let mut contact = BTreeSet::from([top]);
        let mut todo = vec![top];
        while let Some(i) = todo.pop() {
            for &j in nbrs.get(&i).into_iter().flatten() {
                if height(n, j) >= h - tol && contact.insert(j) {
                    todo.push(j);
                }
            }
        }
        (h, contact)
    };
    let mut order: Vec<(f64, usize)> = tris.iter().enumerate().map(|(i, t)| (area(t), i)).collect();
    order.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
    let mut grouped = vec![false; tris.len()];
    let mut kept: Vec<Vec3> = Vec::new();
    let mut by_vertex: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    let mut facets = Vec::new();
    for &(_, seed) in &order {
        if grouped.get(seed).is_none_or(|&g| g) {
            continue;
        }
        let Some(s) = tris.get(seed) else { continue };
        if let Some(g) = grouped.get_mut(seed) {
            *g = true;
        }
        let mut sum = Vec3::ZERO;
        let mut todo = vec![seed];
        while let Some(i) = todo.pop() {
            let Some(t) = tris.get(i) else { continue };
            sum = sum + t.normal * area(t);
            let [a, b, c] = t.corners;
            for (p, q) in [(a, b), (b, c), (c, a)] {
                let Some(&j) = edge.get(&(q, p)) else {
                    continue;
                };
                let free = grouped.get(j).is_some_and(|&g| !g);
                let near = tris
                    .get(j)
                    .is_some_and(|u| u.normal.dot(s.normal) >= cos_tol);
                if free && near {
                    if let Some(g) = grouped.get_mut(j) {
                        *g = true;
                    }
                    todo.push(j);
                }
            }
        }
        // A seed whose corners all stand on a facet kept already lies on that face (a sliver
        // of a noisy face, its normal tilted): nothing new.
        let on_kept = by_vertex.get(&s.corners[0]).is_some_and(|ks| {
            ks.iter().any(|k| {
                s.corners
                    .iter()
                    .skip(1)
                    .all(|c| by_vertex.get(c).is_some_and(|kc| kc.contains(k)))
            })
        });
        if on_kept {
            continue;
        }
        // The seed's own plane first (the largest triangle's normal is the most accurate);
        // the group's mean only when it has none.
        let Some(mut n) = unit(s.normal).or_else(|| unit(sum)) else {
            continue;
        };
        // The support plane along n and the hull vertices on it; then n again from the hull
        // triangles among those vertices (the face as it is, whichever group found it), until
        // the vertices stay the same.
        // Refined from the hull triangles on those vertices that lie along n within the merge
        // angle (not the slivers between them), while that keeps at least as many vertices.
        let mut contact = support(n, s.corners[0]).1;
        for _ in 0..8 {
            let mut sum = Vec3::ZERO;
            for &i in &contact {
                for &t in vtris.get(&i).into_iter().flatten() {
                    let Some(tri) = tris.get(t) else { continue };
                    // Each triangle once: from its smallest corner.
                    let first = tri.corners.iter().min().copied();
                    if first == Some(i)
                        && tri.normal.dot(n) >= cos_tol
                        && tri.corners.iter().all(|k| contact.contains(k))
                    {
                        sum = sum + tri.normal * area(tri);
                    }
                }
            }
            let Some(m) = unit(sum) else { break };
            let (_, c) = support(m, s.corners[0]);
            if c.len() < contact.len() || c == contact {
                break;
            }
            (n, contact) = (m, c);
        }
        let (offset, contact) = support(n, s.corners[0]);
        // The same face found again (a noisy face falls into several groups): a facet already
        // kept along nearly the same normal on more than half of these vertices.
        let mut shared: BTreeMap<usize, usize> = BTreeMap::new();
        for i in &contact {
            for &k in by_vertex.get(i).into_iter().flatten() {
                *shared.entry(k).or_default() += 1;
            }
        }
        let again = shared.iter().any(|(&k, &count)| {
            2 * count > contact.len() && kept.get(k).is_some_and(|m: &Vec3| m.dot(n) >= cos_tol)
        });
        if again {
            continue;
        }
        for &i in &contact {
            by_vertex.entry(i).or_default().push(kept.len());
        }
        kept.push(n);
        let (u, w) = plane_basis(n);
        let outline2 = hull2(
            contact
                .iter()
                .filter_map(|&i| hull.points.get(i))
                .map(|p| [u.dot(*p), w.dot(*p)])
                .collect(),
        );
        if outline2.len() < 3 {
            continue;
        }
        // Shoelace area and centroid.
        let (mut a2, mut cx, mut cy) = (0.0, 0.0, 0.0);
        for k in 0..outline2.len() {
            let (Some(p), Some(q)) = (outline2.get(k), outline2.get((k + 1) % outline2.len()))
            else {
                continue;
            };
            let c = p[0] * q[1] - q[0] * p[1];
            a2 += c;
            cx += (p[0] + q[0]) * c;
            cy += (p[1] + q[1]) * c;
        }
        if a2.partial_cmp(&0.0) != Some(std::cmp::Ordering::Greater) {
            continue;
        }
        let lift = |x: f64, y: f64| u * x + w * y + n * offset;
        facets.push(HullFacet {
            normal: n,
            offset,
            outline: outline2.iter().map(|p| lift(p[0], p[1])).collect(),
            area: a2 / 2.0,
            centroid: lift(cx / (3.0 * a2), cy / (3.0 * a2)),
        });
    }
    facets
}

/// A shell of a closed mesh: its signed volume (times 6), first moment and triangles, relative
/// to the mesh's middle.
#[derive(Default)]
struct Shell {
    vol6: f64,
    first: Vec3,
    tris: Vec<[Vec3; 3]>,
}

/// The ray's direction for the parity test: no axis or diagonal, so it rarely runs along an
/// edge or a face of a machined part.
const RAY: Vec3 = Vec3::new(0.430_165_448_6, 0.562_098_191_3, 0.706_398_257_6);

impl Shell {
    /// A point of the shell: the centroid of its largest triangle.
    fn sample(&self) -> Option<Vec3> {
        let area = |t: &[Vec3; 3]| (t[1] - t[0]).cross(t[2] - t[0]).length();
        let t = self
            .tris
            .iter()
            .max_by(|a, b| area(a).total_cmp(&area(b)))?;
        Some((t[0] + t[1] + t[2]) * (1.0 / 3.0))
    }

    /// Whether `p` lies inside the shell: the ray from it crosses the shell's triangles an odd
    /// number of times (Möller and Trumbore, "Fast, Minimum Storage Ray/Triangle
    /// Intersection", Journal of Graphics Tools 2(1), 1997).
    fn holds(&self, p: Vec3) -> bool {
        let mut crossings = 0usize;
        for t in &self.tris {
            let (e1, e2) = (t[1] - t[0], t[2] - t[0]);
            let h = RAY.cross(e2);
            let det = e1.dot(h);
            if det.abs() < 1e-300 {
                continue;
            }
            let inv = 1.0 / det;
            let s = p - t[0];
            let u = s.dot(h) * inv;
            if !(0.0..=1.0).contains(&u) {
                continue;
            }
            let q = s.cross(e1);
            let v = RAY.dot(q) * inv;
            if v < 0.0 || u + v > 1.0 {
                continue;
            }
            if e2.dot(q) * inv > 0.0 {
                crossings += 1;
            }
        }
        crossings % 2 == 1
    }
}

/// Finds the representative of `i` (union–find with path halving).
fn find(parent: &mut [usize], mut i: usize) -> usize {
    for _ in 0..parent.len() {
        let Some(&p) = parent.get(i) else { return i };
        if p == i {
            return i;
        }
        let gp = parent.get(p).copied().unwrap_or(p);
        if let Some(x) = parent.get_mut(i) {
            *x = gp;
        }
        i = gp;
    }
    i
}

/// The part's centre of mass: the volume centroid when the mesh is closed, encloses a volume
/// and its shells are wound alike (see the module docs), else its surface's area centroid and
/// why. [`HullError::Flat`] for a surface of no area.
pub fn centre_of_mass(mesh: &crate::Mesh) -> Result<MassCentre, HullError> {
    let b = mesh.bbox();
    let o = (b.min + b.max) * 0.5;
    let diag = (b.max - b.min).length();
    // Corners welded by exact coordinates.
    let mut sorted: Vec<(Vec3, usize)> = mesh.vertices().iter().copied().zip(0..).collect();
    sorted.sort_by(|a, b| cmp_vec(&a.0, &b.0).then(a.1.cmp(&b.1)));
    let mut weld: Vec<usize> = (0..mesh.vertices().len()).collect();
    let mut canon = 0usize;
    let mut prev: Option<Vec3> = None;
    for &(p, i) in &sorted {
        if prev != Some(p) {
            canon = i;
            prev = Some(p);
        }
        if let Some(w) = weld.get_mut(i) {
            *w = canon;
        }
    }
    let mut parent: Vec<usize> = (0..mesh.vertices().len()).collect();
    let mut edges = Vec::with_capacity(mesh.triangle_count().saturating_mul(3));
    let (mut area2, mut moment) = (0.0, Vec3::ZERO);
    let mut tets = Vec::with_capacity(mesh.triangle_count());
    for (t, corners) in mesh.triangles().iter().zip(mesh.iter_triangles()) {
        let w = t.map(|i| weld.get(i as usize).copied().unwrap_or(i as usize));
        let [a, b, c] = corners.map(|p| p - o);
        let s = (b - a).cross(c - a).length();
        area2 += s;
        moment = moment + (a + b + c) * (s / 3.0);
        if w[0] == w[1] || w[1] == w[2] || w[2] == w[0] {
            continue;
        }
        edges.extend([(w[0], w[1]), (w[1], w[2]), (w[2], w[0])]);
        for wk in [w[1], w[2]] {
            let (x, y) = (find(&mut parent, w[0]), find(&mut parent, wk));
            if let Some(p) = parent.get_mut(x) {
                *p = y;
            }
        }
        let v = a.dot(b.cross(c));
        tets.push((w[0], v, (a + b + c) * (v / 4.0), [a, b, c]));
    }
    let area = |why| {
        if area2 > 0.0 && area2.is_finite() {
            Ok(MassCentre::Area(o + moment * (1.0 / area2), why))
        } else {
            Err(HullError::Flat)
        }
    };
    edges.sort_unstable();
    let unique = edges.windows(2).all(|p| p.first() != p.get(1));
    let paired = edges
        .iter()
        .all(|&(a, b)| edges.binary_search(&(b, a)).is_ok());
    if edges.is_empty() || !unique || !paired {
        return area(AreaWhy::Open);
    }
    // The shells: their volumes, first moments and triangles.
    let mut shells: BTreeMap<usize, Shell> = BTreeMap::new();
    for (corner, v, first, ps) in tets {
        let root = find(&mut parent, corner);
        let e = shells.entry(root).or_default();
        e.vol6 += v;
        e.first = e.first + first;
        e.tris.push(ps);
    }
    // A shell wound against the largest one must be a cavity: inside the material of a shell
    // wound with it (a ray from a point of it crosses that shell an odd number of times).
    let lead = shells
        .values()
        .map(|s| s.vol6)
        .max_by(|a, b| a.abs().total_cmp(&b.abs()))
        .unwrap_or(0.0);
    let mixed = shells.values().any(|s| {
        s.vol6 * lead < 0.0
            && !shells
                .values()
                .any(|t| t.vol6 * lead > 0.0 && s.sample().is_some_and(|p| t.holds(p)))
    });
    if mixed {
        return area(AreaWhy::MixedWinding);
    }
    let (vol6, first) = shells
        .values()
        .fold((0.0, Vec3::ZERO), |(v, f), s| (v + s.vol6, f + s.first));
    if !(vol6.is_finite() && vol6.abs() > 1e-12 * diag * diag * diag) {
        return area(AreaWhy::NoVolume);
    }
    Ok(MassCentre::Volume(o + first * (1.0 / vol6)))
}

/// The area centroid of the mesh's surface; `None` for a surface of no area.
fn area_centroid(mesh: &crate::Mesh) -> Option<Vec3> {
    let b = mesh.bbox();
    let o = b.min * 0.5 + b.max * 0.5;
    let (mut area2, mut moment) = (0.0, Vec3::ZERO);
    for t in mesh.iter_triangles() {
        let [a, b, c] = t.map(|p| p - o);
        let s = (b - a).cross(c - a).length();
        area2 += s;
        moment = moment + (a + b + c) * (s / 3.0);
    }
    (area2 > 0.0 && area2.is_finite()).then(|| o + moment * (1.0 / area2))
}

/// The hull of `mesh`, the centre of mass it rests on (the area centroid when the volume
/// centroid falls outside the hull) and the margin in mm: what [`rest_facets`] and
/// [`crate::lay::lay_faces`] judge facets by.
pub(crate) fn rest_frame(
    mesh: &crate::Mesh,
    opts: &RestOptions,
) -> Result<(Hull, MassCentre, f64), HullError> {
    // The distinct vertices the triangles use, once each.
    let mut used = vec![false; mesh.vertices().len()];
    for &i in mesh.triangles().iter().flatten() {
        if let Some(u) = used.get_mut(i as usize) {
            *u = true;
        }
    }
    let count = used.iter().filter(|u| **u).count();
    if count > opts.max_points {
        return Err(HullError::TooManyPoints {
            limit: opts.max_points,
        });
    }
    let points = mesh
        .vertices()
        .iter()
        .zip(&used)
        .filter(|(_, u)| **u)
        .map(|(p, _)| *p);
    let hull = convex_hull_within(points, opts.max_hull_vertices)?;
    let mut centre = centre_of_mass(mesh)?;
    // A centre outside the hull (volumes that nearly cancel) cannot be what the part rests on:
    // the surface's area centroid, which is inside, instead.
    let outside = hull.triangles.iter().any(|t| {
        let p0 = t.corners.first().and_then(|&i| hull.points.get(i)).copied();
        p0.is_none_or(|p0| t.normal.dot(centre.point() - p0) >= 0.0)
    });
    if outside && matches!(centre, MassCentre::Volume(_)) {
        centre = match area_centroid(mesh) {
            Some(p) => MassCentre::Area(p, AreaWhy::OutsideHull),
            None => return Err(HullError::Flat),
        };
    }
    let b = mesh.bbox();
    let margin = if opts.margin.is_finite() {
        opts.margin.max(0.0)
    } else {
        0.0
    } * (b.max - b.min).length();
    Ok((hull, centre, margin))
}

/// How far inside the nearest edge of `facet`'s outline the centre `c` projects, mm; `None`
/// when the centre is not below the facet's plane by more than the contact tolerance `eps`
/// (the part cannot stand on it) or the outline is degenerate.
pub(crate) fn clearance(facet: &HullFacet, c: Vec3, eps: f64) -> Option<f64> {
    let n = facet.normal;
    // The centre below the plane, by more than the contact tolerance.
    if n.dot(c) >= facet.offset - 2.0 * eps {
        return None;
    }
    let len = facet.outline.len();
    let mut clearance = f64::INFINITY;
    for k in 0..len {
        let (p, q) = (facet.outline.get(k)?, facet.outline.get((k + 1) % len)?);
        let e = *q - *p;
        // Inward is n × e for a counter-clockwise outline seen from outside.
        let inward = unit(n.cross(e))?;
        clearance = clearance.min(inward.dot(c - *p));
    }
    clearance.is_finite().then_some(clearance)
}

/// The facets of `mesh`'s convex hull it rests on stably (see the module docs), largest first.
pub fn rest_facets(mesh: &crate::Mesh, opts: &RestOptions) -> Result<Rests, HullError> {
    let (hull, centre, margin) = rest_frame(mesh, opts)?;
    let c = centre.point();
    let facets = merge_facets(&hull, opts.merge_angle_deg);
    let hull_facets = facets.len();
    let mut offered: Vec<RestFacet> = facets
        .into_iter()
        .filter_map(|facet| {
            let clearance = clearance(&facet, c, hull.eps)?;
            (clearance >= margin).then_some(RestFacet { facet, clearance })
        })
        .collect();
    offered.sort_by(|a, b| {
        b.facet
            .area
            .total_cmp(&a.facet.area)
            .then(cmp_vec(&a.facet.normal, &b.facet.normal))
    });
    Ok(Rests {
        centre,
        margin,
        hull_facets,
        offered,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Mesh;

    fn v(x: f64, y: f64, z: f64) -> Vec3 {
        Vec3::new(x, y, z)
    }

    /// A closed prism: the counter-clockwise polygon `poly` (seen from +Z) from z = 0 to `h`,
    /// each cap a fan from corner `fan` (the polygon must be star-shaped from it).
    fn prism(poly: &[[f64; 2]], h: f64, fan: usize) -> Mesh {
        let n = poly.len() as u32;
        let mut vs: Vec<Vec3> = poly.iter().map(|p| v(p[0], p[1], 0.0)).collect();
        vs.extend(poly.iter().map(|p| v(p[0], p[1], h)));
        let mut ts = Vec::new();
        for i in 0..n {
            let j = (i + 1) % n;
            ts.push([i, j, n + j]);
            ts.push([i, n + j, n + i]);
        }
        let f = fan as u32;
        for k in 1..n - 1 {
            let (a, b) = ((f + k) % n, (f + k + 1) % n);
            ts.push([f, b, a]);
            ts.push([n + f, n + a, n + b]);
        }
        Mesh::new(vs, ts).unwrap()
    }

    fn cube(s: f64) -> Mesh {
        prism(&[[0.0, 0.0], [s, 0.0], [s, s], [0.0, s]], s, 0)
    }

    fn cylinder(r: f64, h: f64, segments: usize) -> Mesh {
        let poly: Vec<[f64; 2]> = (0..segments)
            .map(|k| {
                let a = 2.0 * m::PI * k as f64 / segments as f64;
                [r * m::cos(a), r * m::sin(a)]
            })
            .collect();
        prism(&poly, h, 0)
    }

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9 * (1.0 + a.abs().max(b.abs()))
    }

    fn close_v(a: Vec3, b: Vec3) -> bool {
        close(a.x, b.x) && close(a.y, b.y) && close(a.z, b.z)
    }

    /// Every point on or below every triangle's plane, and V − E + F = 2.
    fn check_hull(h: &Hull) {
        for t in &h.triangles {
            let p0 = h.points[t.corners[0]];
            for p in &h.points {
                assert!(t.normal.dot(*p - p0) <= h.eps * 4.0, "{p:?} above {t:?}");
            }
        }
        let verts: BTreeSet<usize> = h.triangles.iter().flat_map(|t| t.corners).collect();
        let f = h.triangles.len();
        assert_eq!(f % 2, 0);
        assert_eq!(verts.len() as i64 - (3 * f / 2) as i64 + f as i64, 2);
    }

    #[test]
    fn a_cube_rests_on_each_of_its_six_faces() {
        let mesh = cube(10.0);
        let r = rest_facets(&mesh, &RestOptions::default()).unwrap();
        assert_eq!(r.centre, MassCentre::Volume(v(5.0, 5.0, 5.0)));
        assert_eq!(r.hull_facets, 6);
        assert_eq!(r.offered.len(), 6);
        let mut normals: Vec<Vec3> = r.offered.iter().map(|f| f.facet.normal).collect();
        normals.sort_by(cmp_vec);
        let axes = [
            v(-1.0, 0.0, 0.0),
            v(0.0, -1.0, 0.0),
            v(0.0, 0.0, -1.0),
            v(0.0, 0.0, 1.0),
            v(0.0, 1.0, 0.0),
            v(1.0, 0.0, 0.0),
        ];
        let mut axes = axes.to_vec();
        axes.sort_by(cmp_vec);
        assert_eq!(normals, axes);
        for f in &r.offered {
            assert!(close(f.facet.area, 100.0), "{f:?}");
            assert!(close(f.clearance, 5.0), "{f:?}");
            assert_eq!(f.facet.outline.len(), 4);
            // The plane touches the cube: the offset is 10 on the + faces, 0 on the − ones.
            let d = f.facet.normal.x + f.facet.normal.y + f.facet.normal.z;
            assert!(close(f.facet.offset, if d > 0.0 { 10.0 } else { 0.0 }));
            // The centroid is the face's middle.
            assert!(close_v(
                f.facet.centroid,
                v(5.0, 5.0, 5.0) + f.facet.normal * 5.0
            ));
        }
    }

    /// A 64-sided cylinder: its two ends are offered; its 64 flats, 5.6° apart, stay apart and
    /// are each too narrow to rest on (it would roll).
    #[test]
    fn a_cylinder_rests_on_its_ends_only() {
        let mesh = cylinder(10.0, 20.0, 64);
        let r = rest_facets(&mesh, &RestOptions::default()).unwrap();
        assert!(matches!(r.centre, MassCentre::Volume(_)));
        assert!(
            close_v(r.centre.point(), v(0.0, 0.0, 10.0)),
            "{:?}",
            r.centre
        );
        assert_eq!(r.hull_facets, 66);
        assert_eq!(r.offered.len(), 2);
        let end = 0.5 * 64.0 * 100.0 * m::sin(2.0 * m::PI / 64.0);
        for f in &r.offered {
            assert!(close(f.facet.normal.z.abs(), 1.0), "{f:?}");
            assert!(close(f.facet.area, end), "{} {end}", f.facet.area);
        }
        // A coarse one (8 flats, 45° apart) rests on its flats as well.
        let r = rest_facets(&cylinder(10.0, 20.0, 8), &RestOptions::default()).unwrap();
        assert_eq!(r.offered.len(), 10);
        // A larger merge angle (6°) merges the fine one's flats into wider ones.
        let wide = RestOptions {
            merge_angle_deg: 6.0,
            ..RestOptions::default()
        };
        let r = rest_facets(&mesh, &wide).unwrap();
        assert!(r.hull_facets < 66, "{}", r.hull_facets);
    }

    /// A wedge (a right triangle 30 × 10 in XZ, 20 deep in Y): five facets, all offered, the
    /// slope first.
    #[test]
    fn a_wedge_is_ranked_by_area() {
        // The triangle in XZ, extruded along Y: build it in XY and swap Y and Z.
        let m0 = prism(&[[0.0, 0.0], [30.0, 0.0], [0.0, 10.0]], 20.0, 0);
        let vs: Vec<Vec3> = m0.vertices().iter().map(|p| v(p.x, p.z, p.y)).collect();
        // Swapping two axes mirrors: turn every triangle round to keep it outward.
        let ts: Vec<[u32; 3]> = m0.triangles().iter().map(|t| [t[0], t[2], t[1]]).collect();
        let mesh = Mesh::new(vs, ts).unwrap();
        let r = rest_facets(&mesh, &RestOptions::default()).unwrap();
        assert!(
            close_v(r.centre.point(), v(10.0, 10.0, 10.0 / 3.0)),
            "{:?}",
            r.centre
        );
        assert!(matches!(r.centre, MassCentre::Volume(_)));
        assert_eq!(r.hull_facets, 5);
        let areas: Vec<f64> = r.offered.iter().map(|f| f.facet.area).collect();
        let slope = 1000f64.sqrt() * 20.0;
        let want = [slope, 600.0, 200.0, 150.0, 150.0];
        assert_eq!(areas.len(), 5);
        for (a, w) in areas.iter().zip(want) {
            assert!(close(*a, w), "{areas:?}");
        }
        let n = r.offered[0].facet.normal;
        assert!(close_v(n, v(1.0, 0.0, 3.0) * (1.0 / 10f64.sqrt())), "{n:?}");
    }

    /// An L (a 60 × 10 leg and a 10 × 10 one on its end, 10 thick): the hull bridges the notch
    /// with a facet the part rests on; the short leg's end is not offered, the centre falls
    /// far beside it.
    #[test]
    fn an_l_rests_on_the_hull_across_its_notch() {
        let l = [
            [0.0, 0.0],
            [60.0, 0.0],
            [60.0, 10.0],
            [10.0, 10.0],
            [10.0, 20.0],
            [0.0, 20.0],
        ];
        let mesh = prism(&l, 10.0, 3);
        let r = rest_facets(&mesh, &RestOptions::default()).unwrap();
        assert!(
            close_v(r.centre.point(), v(185.0 / 7.0, 45.0 / 7.0, 5.0)),
            "{:?}",
            r.centre
        );
        assert_eq!(r.hull_facets, 7);
        let got: Vec<(f64, Vec3)> = r
            .offered
            .iter()
            .map(|f| (f.facet.area, f.facet.normal))
            .collect();
        let bridge = v(10.0, 50.0, 0.0) * (1.0 / 2600f64.sqrt());
        let want = [
            (950.0, v(0.0, 0.0, -1.0)),
            (950.0, v(0.0, 0.0, 1.0)),
            (600.0, v(0.0, -1.0, 0.0)),
            (2600f64.sqrt() * 10.0, bridge),
            (200.0, v(-1.0, 0.0, 0.0)),
            (100.0, v(1.0, 0.0, 0.0)),
        ];
        assert_eq!(got.len(), want.len(), "{got:?}");
        for ((a, n), (wa, wn)) in got.iter().zip(want) {
            assert!(close(*a, wa) && close_v(*n, wn), "{got:?}");
        }
        // The short leg's end (+Y) is on the hull but not offered.
        let all = merge_facets(&convex_hull(mesh.vertices().iter().copied()).unwrap(), 2.0);
        assert!(all.iter().any(|f| close_v(f.normal, v(0.0, 1.0, 0.0))));
    }

    /// A cube turned by an angle and rounded to `f32`, as the 3D view's scene holds it, made of
    /// a 5 × 5 grid of points per face: its faces still come out as six facets.
    #[test]
    fn rounding_noise_merges_into_the_faces() {
        let (s, c) = (m::sin(0.3), m::cos(0.3));
        let turn = |p: Vec3| {
            let q = v(c * p.x - s * p.y, s * p.x + c * p.y, p.z) + v(100.0, 50.0, 0.0);
            v(q.x as f32 as f64, q.y as f32 as f64, q.z as f32 as f64)
        };
        let mut pts = Vec::new();
        for i in 0..5 {
            for j in 0..5 {
                for k in 0..5 {
                    if [i, j, k].iter().any(|&x| x == 0 || x == 4) {
                        pts.push(turn(v(i as f64 * 2.5, j as f64 * 2.5, k as f64 * 2.5)));
                    }
                }
            }
        }
        let h = convex_hull(pts).unwrap();
        check_hull(&h);
        let f = merge_facets(&h, 2.0);
        assert_eq!(f.len(), 6, "{f:?}");
        for f in &f {
            assert!((f.area - 100.0).abs() < 1e-3, "{f:?}");
        }
    }

    /// Points on a sphere and inside it (a fixed pseudo-random cloud): a valid hull.
    #[test]
    fn a_point_cloud_gives_a_valid_hull() {
        let mut seed = 12345u64;
        let mut rnd = || {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (seed >> 11) as f64 / (1u64 << 53) as f64 * 2.0 - 1.0
        };
        let mut pts = Vec::new();
        for _ in 0..2000 {
            let p = v(rnd(), rnd(), rnd());
            pts.push(p * 20.0);
            if let Some(u) = unit(p) {
                pts.push(u * 25.0);
            }
        }
        let h = convex_hull(pts.clone()).unwrap();
        check_hull(&h);
        // The same points in another order give the same hull.
        pts.reverse();
        assert_eq!(convex_hull(pts).unwrap(), h);
    }

    #[test]
    fn flat_and_hostile_input_is_an_error() {
        assert_eq!(convex_hull(Vec::new()), Err(HullError::Empty));
        assert_eq!(convex_hull(vec![v(1.0, 2.0, 3.0); 5]), Err(HullError::Flat));
        let line = (0..10).map(|k| v(k as f64, 2.0 * k as f64, 0.0));
        assert_eq!(convex_hull(line), Err(HullError::Flat));
        let plane = (0..100).map(|k| v((k % 10) as f64, (k / 10) as f64, 3.0));
        assert_eq!(convex_hull(plane), Err(HullError::Flat));
        let nan = vec![v(0.0, 0.0, 0.0), v(f64::NAN, 0.0, 0.0), v(1.0, 1.0, 1.0)];
        assert_eq!(convex_hull(nan), Err(HullError::NotFinite { index: 1 }));
        let inf = vec![v(0.0, 0.0, f64::INFINITY)];
        assert_eq!(convex_hull(inf), Err(HullError::NotFinite { index: 0 }));
        // A flat mesh (a square plate of no thickness) has no hull, so nothing to rest on.
        let plate = Mesh::new(
            vec![
                v(0.0, 0.0, 0.0),
                v(1.0, 0.0, 0.0),
                v(1.0, 1.0, 0.0),
                v(0.0, 1.0, 0.0),
            ],
            vec![[0, 1, 2], [0, 2, 3]],
        )
        .unwrap();
        assert_eq!(
            rest_facets(&plate, &RestOptions::default()),
            Err(HullError::Flat)
        );
        // A mesh of zero-area triangles has no centre either.
        let sliver = Mesh::new(vec![v(0.0, 0.0, 0.0), v(1.0, 1.0, 1.0)], vec![[0, 1, 1]]).unwrap();
        assert_eq!(centre_of_mass(&sliver), Err(HullError::Flat));
        // Hostile options change no outcome to a panic.
        let odd = RestOptions {
            merge_angle_deg: f64::NAN,
            margin: f64::NAN,
            max_hull_vertices: 0,
            max_points: 0,
        };
        assert_eq!(
            rest_facets(&cube(1.0), &odd),
            Err(HullError::TooManyPoints { limit: 0 })
        );
        let odd = RestOptions {
            max_hull_vertices: 0,
            ..odd
        };
        let odd = RestOptions {
            max_points: 8,
            ..odd
        };
        assert!(rest_facets(&cube(1.0), &odd).is_ok());
        // Near the end of f64: the middle of the extremes does not overflow.
        let far = [v(1e308, 1e308, 1e308), v(1.5e308, 1e308, 1e308)];
        let mut big: Vec<Vec3> = cube(1.0).vertices().iter().map(|p| *p * 1e307).collect();
        big.extend(far);
        let h = convex_hull(big).unwrap();
        assert!(h.triangles.len() >= 4);
        // Subnormal extents are flat.
        let tiny = cube(1.0)
            .vertices()
            .iter()
            .map(|p| *p * 1e-310)
            .collect::<Vec<_>>();
        assert_eq!(convex_hull(tiny), Err(HullError::Flat));
    }

    /// A box without its lid is not closed: its centre is the area centroid, and it says so.
    #[test]
    fn an_open_mesh_uses_the_area_centroid() {
        let c = cube(10.0);
        // The prism's last triangle is the top cap's: drop the top cap (its two triangles).
        let ts: Vec<[u32; 3]> = c
            .triangles()
            .iter()
            .copied()
            .filter(|t| !t.iter().all(|&i| i >= 4))
            .collect();
        let open = Mesh::new(c.vertices().to_vec(), ts).unwrap();
        // Five 100 mm² faces: four at z = 5, one at z = 0.
        assert_eq!(
            centre_of_mass(&open),
            Ok(MassCentre::Area(v(5.0, 5.0, 4.0), AreaWhy::Open))
        );
        // Unwelded corners (every triangle its own three) are welded by their coordinates.
        let mut vs = Vec::new();
        let mut ts = Vec::new();
        for t in c.iter_triangles() {
            let k = vs.len() as u32;
            vs.extend(t);
            ts.push([k, k + 1, k + 2]);
        }
        let soup = Mesh::new(vs, ts).unwrap();
        assert_eq!(
            centre_of_mass(&soup),
            Ok(MassCentre::Volume(v(5.0, 5.0, 5.0)))
        );
    }

    /// Every offered facet supports the part (no vertex above its plane beyond a hair), the
    /// centre lies below it and projects inside its outline with the margin.
    fn check_rests(mesh: &Mesh, r: &Rests) {
        let b = mesh.bbox();
        let tol = 1e-6 * (b.max - b.min).length() + 1e-9;
        let c = r.centre.point();
        for f in &r.offered {
            let n = f.facet.normal;
            for p in mesh.vertices() {
                let above = n.dot(*p) - f.facet.offset;
                assert!(above <= tol, "a vertex {above} mm above {:?}", f.facet);
            }
            assert!(n.dot(c) < f.facet.offset, "the centre above {:?}", f.facet);
            assert!(f.clearance >= r.margin, "{f:?}");
        }
    }

    /// Turns about Z by `az`, then about X by `ax`, moves by `off`, rounds to `f32`.
    fn place(mesh: &Mesh, az: f64, ax: f64, off: Vec3) -> Mesh {
        let (sz, cz, sx, cx) = (m::sin(az), m::cos(az), m::sin(ax), m::cos(ax));
        let vs = mesh
            .vertices()
            .iter()
            .map(|p| {
                let q = v(cz * p.x - sz * p.y, sz * p.x + cz * p.y, p.z);
                let q = v(q.x, cx * q.y - sx * q.z, sx * q.y + cx * q.z) + off;
                v(q.x as f32 as f64, q.y as f32 as f64, q.z as f32 as f64)
            })
            .collect();
        Mesh::new(vs, mesh.triangles().to_vec()).unwrap()
    }

    /// A 60 × 40 rectangle with corners of radius 5, `seg` segments per corner.
    fn rounded_rect(seg: usize) -> Vec<[f64; 2]> {
        let mut poly = Vec::new();
        for (k, (cx, cy)) in [(55.0, 35.0), (5.0, 35.0), (5.0, 5.0), (55.0, 5.0)]
            .into_iter()
            .enumerate()
        {
            for j in 0..=seg {
                let a = m::PI / 2.0 * (k as f64 + j as f64 / seg as f64);
                poly.push([cx + 5.0 * m::cos(a), cy + 5.0 * m::sin(a)]);
            }
        }
        poly
    }

    /// The review's construction (a rounded prism turned twice and rounded to `f32`, which
    /// offered an inward facet and two with hull points above them): its six sides, each a
    /// support.
    #[test]
    fn a_turned_rounded_prism_offers_its_six_sides() {
        let mesh = place(
            &prism(&rounded_rect(254), 27.675, 0),
            1.7286407639029313,
            1.5009729383639718,
            v(-210.5309, -69.0875, -24.4560),
        );
        let r = rest_facets(&mesh, &RestOptions::default()).unwrap();
        check_rests(&mesh, &r);
        assert_eq!(r.offered.len(), 6, "{:?}", r.offered);
    }

    /// Rounded prisms and fine cylinders, turned and rounded to `f32`: every facet offered
    /// supports the part, and exactly the flat sides are offered. Before the exact tests, cases
    /// 29, 56 and 58 offered a facet with hull points above it or an inward one.
    #[test]
    fn turned_f32_prisms_and_cylinders_offer_supporting_facets() {
        let mut seed = 99u64;
        let mut rnd = || {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (seed >> 11) as f64 / (1u64 << 53) as f64
        };
        for k in 0..60 {
            let base = if k % 2 == 0 {
                prism(
                    &rounded_rect(20 + (rnd() * 240.0) as usize),
                    10.0 + rnd() * 30.0,
                    0,
                )
            } else {
                cylinder(
                    5.0 + rnd() * 20.0,
                    5.0 + rnd() * 40.0,
                    200 + (rnd() * 4800.0) as usize,
                )
            };
            let off = v(
                rnd() * 600.0 - 300.0,
                rnd() * 600.0 - 300.0,
                rnd() * 100.0 - 50.0,
            );
            let mesh = place(&base, rnd() * 6.3, rnd() * 6.3, off);
            let r = rest_facets(&mesh, &RestOptions::default()).unwrap();
            check_rests(&mesh, &r);
            let want = if k % 2 == 0 { 6 } else { 2 };
            assert_eq!(r.offered.len(), want, "case {k}");
        }
    }

    /// Random points on a cube's faces, turned and rounded to `f32`: the hull is convex and
    /// holds every point, and its six faces come out as six facets.
    #[test]
    fn f32_points_on_a_turned_cube_give_a_convex_hull() {
        let mut seed = 7u64;
        let mut rnd = || {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (seed >> 11) as f64 / (1u64 << 53) as f64
        };
        for case in 0..40 {
            let (az, ax) = (rnd() * 6.3, rnd() * 6.3);
            let off = v(rnd() * 400.0 - 200.0, rnd() * 400.0 - 200.0, rnd() * 100.0);
            let (sz, cz, sx, cx) = (m::sin(az), m::cos(az), m::sin(ax), m::cos(ax));
            let turn = |p: Vec3| {
                let q = v(cz * p.x - sz * p.y, sz * p.x + cz * p.y, p.z);
                let q = v(q.x, cx * q.y - sx * q.z, sx * q.y + cx * q.z) + off;
                v(q.x as f32 as f64, q.y as f32 as f64, q.z as f32 as f64)
            };
            let mut pts = Vec::new();
            for face in 0..6 {
                for _ in 0..300 {
                    let (a, b) = (rnd() * 20.0, rnd() * 20.0);
                    let side = if face % 2 == 0 { 0.0 } else { 20.0 };
                    let p = match face / 2 {
                        0 => v(side, a, b),
                        1 => v(a, side, b),
                        _ => v(a, b, side),
                    };
                    pts.push(turn(p));
                }
            }
            let h = convex_hull(pts.clone()).unwrap_or_else(|e| panic!("case {case}: {e}"));
            check_hull(&h);
            let facets = merge_facets(&h, 2.0);
            let big: Vec<&HullFacet> = facets.iter().filter(|f| f.area > 300.0).collect();
            assert_eq!(big.len(), 6, "case {case}: {facets:?}");
            for f in &facets {
                for p in &pts {
                    assert!(f.normal.dot(*p) - f.offset <= 1e-6, "case {case}: {f:?}");
                }
            }
        }
    }

    /// Shells: a cavity wound inward is subtracted; a separate body wound inward is an error of
    /// the mesh, and the centre falls back to the area centroid and says why; so does a closed
    /// mesh of no volume.
    #[test]
    fn shells_wound_against_each_other() {
        let shift = |m: &Mesh, d: Vec3, flip: bool| -> (Vec<Vec3>, Vec<[u32; 3]>) {
            let vs = m.vertices().iter().map(|p| *p + d).collect();
            let ts = m
                .triangles()
                .iter()
                .map(|t| if flip { [t[0], t[2], t[1]] } else { *t })
                .collect();
            (vs, ts)
        };
        let join = |a: (Vec<Vec3>, Vec<[u32; 3]>), b: (Vec<Vec3>, Vec<[u32; 3]>)| {
            let k = a.0.len() as u32;
            let mut vs = a.0;
            vs.extend(b.0);
            let mut ts = a.1;
            ts.extend(b.1.iter().map(|t| t.map(|i| i + k)));
            Mesh::new(vs, ts).unwrap()
        };
        let outer = shift(&cube(10.0), Vec3::ZERO, false);
        // A 3 mm cavity at (1, 1, 1), wound inward: 1000 − 27 mm³.
        let hollow = join(outer.clone(), shift(&cube(3.0), v(1.0, 1.0, 1.0), true));
        let c = (1000.0 * 5.0 - 27.0 * 2.5) / 973.0;
        match centre_of_mass(&hollow).unwrap() {
            MassCentre::Volume(p) => assert!(close_v(p, v(c, c, c)), "{p:?}"),
            other => panic!("{other:?}"),
        }
        // A second body beside it, wound inward: its volume would cancel the first's.
        let pair = join(outer, shift(&cube(10.0), v(20.0, 0.0, 0.0), true));
        assert_eq!(
            centre_of_mass(&pair),
            Ok(MassCentre::Area(v(15.0, 5.0, 5.0), AreaWhy::MixedWinding))
        );
        // Both sides of one triangle: closed, no volume.
        let leaf = Mesh::new(
            vec![v(0.0, 0.0, 0.0), v(3.0, 0.0, 0.0), v(0.0, 3.0, 0.0)],
            vec![[0, 1, 2], [0, 2, 1]],
        )
        .unwrap();
        assert_eq!(
            centre_of_mass(&leaf),
            Ok(MassCentre::Area(v(1.0, 1.0, 0.0), AreaWhy::NoVolume))
        );
    }

    /// A hull larger than the budget is an error naming the limit, not a long wait.
    #[test]
    fn a_hull_over_budget_is_an_error() {
        let mesh = cylinder(10.0, 10.0, 400);
        let opts = RestOptions {
            max_hull_vertices: 100,
            ..RestOptions::default()
        };
        assert_eq!(
            rest_facets(&mesh, &opts),
            Err(HullError::TooLarge { limit: 100 })
        );
        assert!(rest_facets(&mesh, &RestOptions::default()).is_ok());
    }

    /// A U (two legs on a base) with a box wound inward standing in its gap, outside the U's
    /// material but inside its bounding box: not a cavity, so the centre is the area centroid
    /// and says why.
    #[test]
    fn an_inverted_box_in_the_gap_of_a_u_is_not_a_cavity() {
        let poly = [
            [0.0, 0.0],
            [30.0, 0.0],
            [30.0, 30.0],
            [20.0, 30.0],
            [20.0, 10.0],
            [10.0, 10.0],
            [10.0, 30.0],
            [0.0, 30.0],
        ];
        let n = poly.len() as u32;
        let mut vs: Vec<Vec3> = poly.iter().map(|p| v(p[0], p[1], 0.0)).collect();
        vs.extend(poly.iter().map(|p| v(p[0], p[1], 10.0)));
        let mut ts = Vec::new();
        for i in 0..n {
            let j = (i + 1) % n;
            ts.push([i, j, n + j]);
            ts.push([i, n + j, n + i]);
        }
        // The cap as triangles of the base (0 1 4 5), the right leg (1 2 3 4) and the left leg
        // (0 5 6 7), counter-clockwise from above.
        let cap: [[u32; 3]; 6] = [
            [0, 1, 4],
            [0, 4, 5],
            [1, 2, 3],
            [1, 3, 4],
            [0, 5, 6],
            [0, 6, 7],
        ];
        for t in cap {
            ts.push([t[0], t[2], t[1]]);
            ts.push([n + t[0], n + t[1], n + t[2]]);
        }
        // The box in the gap, 12..18 × 15..25 × 2..8, wound inward.
        let k = vs.len() as u32;
        let bx = cube(1.0);
        vs.extend(
            bx.vertices()
                .iter()
                .map(|p| v(12.0 + 6.0 * p.x, 15.0 + 10.0 * p.y, 2.0 + 6.0 * p.z)),
        );
        ts.extend(
            bx.triangles()
                .iter()
                .map(|t| [t[0] + k, t[2] + k, t[1] + k]),
        );
        let mesh = Mesh::new(vs, ts).unwrap();
        match centre_of_mass(&mesh) {
            Ok(MassCentre::Area(_, AreaWhy::MixedWinding)) => {}
            other => panic!("{other:?}"),
        }
        let r = rest_facets(&mesh, &RestOptions::default()).unwrap();
        check_rests(&mesh, &r);
    }

    /// A box whose bottom is a shallow pyramid (four triangles 1° off level, its apex down):
    /// the part would rock on the apex, so no bottom facet is offered; its top and four sides
    /// are.
    #[test]
    fn a_shallow_ridge_is_not_offered() {
        let drop = 10.0 * m::tan(m::deg_to_rad(1.0));
        let mut vs: Vec<Vec3> = (0..8)
            .map(|k| {
                let b = |i: u32, s: f64| if k & (1 << i) != 0 { s } else { 0.0 };
                v(b(0, 20.0), b(1, 20.0), b(2, 10.0))
            })
            .collect();
        vs.push(v(10.0, 10.0, -drop));
        let ts = vec![
            // The bottom: four triangles to the apex 8, outward (down).
            [0, 8, 1],
            [1, 8, 3],
            [3, 8, 2],
            [2, 8, 0],
            [4, 5, 7],
            [4, 7, 6],
            [0, 1, 5],
            [0, 5, 4],
            [2, 6, 7],
            [2, 7, 3],
            [0, 4, 6],
            [0, 6, 2],
            [1, 3, 7],
            [1, 7, 5],
        ];
        let mesh = Mesh::new(vs, ts).unwrap();
        let r = rest_facets(&mesh, &RestOptions::default()).unwrap();
        check_rests(&mesh, &r);
        assert!(matches!(r.centre, MassCentre::Volume(_)), "{:?}", r.centre);
        assert_eq!(r.offered.len(), 5, "{:?}", r.offered);
        assert!(
            r.offered.iter().all(|f| f.facet.normal.z > -0.5),
            "{:?}",
            r.offered
        );
    }
}
