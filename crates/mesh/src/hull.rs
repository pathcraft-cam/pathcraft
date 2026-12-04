//! The convex hull of a mesh and the hull facets a part can rest on (M2g.7, *Lay flat*).
//!
//! Source: the hull is quickhull, C. B. Barber, D. P. Dobkin and H. Huhdanpaa, "The Quickhull
//! Algorithm for Convex Hulls", ACM Transactions on Mathematical Software 22(4), 1996, §3–4:
//! an initial simplex, the outside set of each facet, the furthest point of a set as the next
//! apex, the facets it sees and their horizon, and new facets from the horizon to the apex.
//! Near-coplanar facets are merged afterwards, §4's "merging facets" by an angle test (here a
//! flood fill over the hull's edges, which stays convex because the hull is). The volume
//! centroid of a closed mesh is the signed-tetrahedron sum (the divergence theorem for the
//! first moments, as in B. Mirtich, "Fast and Accurate Computation of Polyhedral Mass
//! Properties", Journal of Graphics Tools 1(2), 1996, reduced to the zeroth and first moments),
//! the area centroid of an open one the area-weighted mean of its triangles' centroids. A
//! facet's outline is the 2D convex hull of its corners by Andrew's monotone chain
//! (A. M. Andrew, "Another efficient algorithm for convex hulls in two dimensions", Information
//! Processing Letters 9(5), 1979). The resting test is the textbook statics one: a rigid body on
//! a plane is stable when its centre of mass projects inside the support polygon.
//!
//! **What is offered** ([`rest_facets`]): every merged facet of the hull whose outline holds the
//! part's centre of mass, projected along the facet's normal, at least [`RestOptions::margin`]
//! times the hull's bounding-box diagonal inside each edge, ranked by area, largest first. The
//! centre is the volume centroid when the mesh is closed (every edge, its corners welded by
//! exact coordinates, used once in each direction) and encloses a volume, else the area
//! centroid of its surface; [`MassCentre`] says which.
//!
//! **Tolerance.** A point is outside a facet when it lies more than `eps` above its plane, with
//! `eps` a few `f32` ulps of the coordinates' magnitudes ([`EPS_REL`]): scene meshes come in
//! `f32`, so coplanar points of a face of the part scatter by that much, and treating them as
//! on the plane keeps the hull from growing slivers. A facet is therefore exact to `eps`.
//!
//! **Hostile input** (AGENTS.md rule 3). Points that do not span a volume (all on a plane, a
//! line or one point) are [`HullError::Flat`]; a non-finite coordinate is
//! [`HullError::NotFinite`] (a [`Mesh`] already rejects them, the check guards the plain-point
//! entry [`convex_hull`]); more than [`MAX_POINTS`] distinct points or more than
//! [`MAX_FACETS_PER_POINT`] facets created per point are [`HullError::TooLarge`]; a hull whose
//! edges do not pair up, which rounding could cause in principle, is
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
/// The plane tolerance, relative to the sum of the coordinates' largest magnitudes: about three
/// `f32` ulps (see the module docs).
pub const EPS_REL: f64 = 4e-7;

/// Why there is no hull or no centre.
#[derive(Debug, Clone, PartialEq)]
pub enum HullError {
    /// No points (or no triangles).
    Empty,
    /// A point has a NaN or infinite coordinate.
    NotFinite { index: usize },
    /// The points span no volume: they lie on one plane, line or point (within the tolerance).
    Flat,
    /// The input is larger than the hull is built for.
    TooLarge,
    /// The hull's edges do not pair up (numerical trouble); no facet is offered.
    Inconsistent,
}

impl fmt::Display for HullError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            HullError::Empty => write!(f, "the part has no points"),
            HullError::NotFinite { index } => {
                write!(f, "point {index} has a NaN or infinite coordinate")
            }
            HullError::Flat => write!(f, "the part is flat: it spans no volume"),
            HullError::TooLarge => write!(f, "the part has too many points for its hull"),
            HullError::Inconsistent => {
                write!(f, "the part's convex hull could not be built consistently")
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
    /// The plane tolerance used, mm.
    pub eps: f64,
}

/// A facet of the hull after merging: a convex polygon.
#[derive(Debug, Clone, PartialEq)]
pub struct HullFacet {
    /// Unit outward normal (the area-weighted mean of its triangles').
    pub normal: Vec3,
    /// The supporting plane: `normal · p = offset` touches the hull, which lies below it.
    pub offset: f64,
    /// Its outline on that plane, counter-clockwise seen from outside.
    pub outline: Vec<Vec3>,
    /// The outline's area, mm².
    pub area: f64,
    /// The outline's area centroid.
    pub centroid: Vec3,
}

/// The part's centre of mass, and which one it is.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum MassCentre {
    /// The volume centroid of a closed mesh (uniform density).
    Volume(Vec3),
    /// The area centroid of the surface, for a mesh that is not closed.
    Area(Vec3),
}

impl MassCentre {
    pub fn point(self) -> Vec3 {
        match self {
            MassCentre::Volume(p) | MassCentre::Area(p) => p,
        }
    }
}

/// How facets are merged and offered.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RestOptions {
    /// Adjacent hull triangles whose normals are within this angle of the facet's first (its
    /// largest) triangle join that facet, degrees.
    pub merge_angle_deg: f64,
    /// The centre must project at least this far inside every edge of a facet's outline, as a
    /// fraction of the hull's bounding-box diagonal.
    pub margin: f64,
}

impl Default for RestOptions {
    /// 2° and 2 %: a faceted cylinder's flats (64 segments, 5.6° apart) stay apart and are too
    /// narrow to rest on, its end faces are offered.
    fn default() -> Self {
        RestOptions {
            merge_angle_deg: 2.0,
            margin: 0.02,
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
    /// How many facets the hull has after merging.
    pub hull_facets: usize,
    /// The facets offered, largest first.
    pub offered: Vec<RestFacet>,
}

fn unit(v: Vec3) -> Option<Vec3> {
    let l = v.length();
    (l.is_finite() && l > 0.0).then(|| v * (1.0 / l))
}

fn cmp_vec(a: &Vec3, b: &Vec3) -> std::cmp::Ordering {
    a.x.total_cmp(&b.x)
        .then(a.y.total_cmp(&b.y))
        .then(a.z.total_cmp(&b.z))
}

/// The distinct points, sorted; an error for none, a non-finite one or too many.
fn distinct(points: impl Iterator<Item = Vec3>) -> Result<Vec<Vec3>, HullError> {
    let mut p = Vec::new();
    for (index, v) in points.enumerate() {
        if !v.is_finite() {
            return Err(HullError::NotFinite { index });
        }
        if p.len() >= MAX_POINTS.saturating_mul(8) {
            return Err(HullError::TooLarge);
        }
        p.push(v);
    }
    p.sort_by(cmp_vec);
    p.dedup();
    if p.is_empty() {
        return Err(HullError::Empty);
    }
    if p.len() > MAX_POINTS {
        return Err(HullError::TooLarge);
    }
    Ok(p)
}

struct Face {
    v: [usize; 3],
    n: Vec3,
    d: f64,
    outside: Vec<usize>,
    alive: bool,
}

impl Face {
    fn dist(&self, p: Vec3) -> f64 {
        self.n.dot(p) - self.d
    }
}

struct Builder<'a> {
    pts: &'a [Vec3],
    eps: f64,
    faces: Vec<Face>,
    /// Directed edge → the live face that has it.
    edges: BTreeMap<(usize, usize), usize>,
    cap: usize,
}

impl Builder<'_> {
    fn pt(&self, i: usize) -> Result<Vec3, HullError> {
        self.pts.get(i).copied().ok_or(HullError::Inconsistent)
    }

    fn add_face(&mut self, v: [usize; 3]) -> Result<usize, HullError> {
        if self.faces.len() >= self.cap {
            return Err(HullError::TooLarge);
        }
        let [a, b, c] = [self.pt(v[0])?, self.pt(v[1])?, self.pt(v[2])?];
        let n = unit((b - a).cross(c - a)).ok_or(HullError::Inconsistent)?;
        let id = self.faces.len();
        for e in [(v[0], v[1]), (v[1], v[2]), (v[2], v[0])] {
            if self.edges.insert(e, id).is_some() {
                return Err(HullError::Inconsistent);
            }
        }
        self.faces.push(Face {
            v,
            n,
            d: n.dot(a),
            outside: Vec::new(),
            alive: true,
        });
        Ok(id)
    }

    fn face(&self, i: usize) -> Result<&Face, HullError> {
        self.faces.get(i).ok_or(HullError::Inconsistent)
    }

    /// Puts each point in the outside set of the first of `faces` it lies above; the rest are
    /// inside the hull so far and dropped.
    fn assign(&mut self, points: &[usize], faces: &[usize]) -> Result<(), HullError> {
        for &p in points {
            let q = self.pt(p)?;
            for &f in faces {
                let face = self.faces.get_mut(f).ok_or(HullError::Inconsistent)?;
                if face.dist(q) > self.eps {
                    face.outside.push(p);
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
        let mut eye = None;
        let mut far = f64::NEG_INFINITY;
        for &p in &face.outside {
            let d = face.dist(self.pt(p)?);
            if d > far {
                far = d;
                eye = Some(p);
            }
        }
        let eye = eye.ok_or(HullError::Inconsistent)?;
        let e = self.pt(eye)?;
        // The faces the eye sees, connected to `f`.
        let mut visible = BTreeSet::from([f]);
        let mut todo = vec![f];
        let mut horizon = Vec::new();
        while let Some(g) = todo.pop() {
            let v = self.face(g)?.v;
            for (a, b) in [(v[0], v[1]), (v[1], v[2]), (v[2], v[0])] {
                let &h = self.edges.get(&(b, a)).ok_or(HullError::Inconsistent)?;
                if visible.contains(&h) {
                    continue;
                }
                if self.face(h)?.dist(e) > self.eps {
                    visible.insert(h);
                    todo.push(h);
                } else {
                    horizon.push((a, b));
                }
            }
        }
        // A horizon edge found before its face turned out visible is not one.
        let mut keep = Vec::with_capacity(horizon.len());
        for (a, b) in horizon {
            let &h = self.edges.get(&(b, a)).ok_or(HullError::Inconsistent)?;
            if !visible.contains(&h) {
                keep.push((a, b));
            }
        }
        let mut orphans = Vec::new();
        for &g in &visible {
            let face = self.faces.get_mut(g).ok_or(HullError::Inconsistent)?;
            face.alive = false;
            let v = face.v;
            orphans.append(&mut face.outside);
            for k in [(v[0], v[1]), (v[1], v[2]), (v[2], v[0])] {
                self.edges.remove(&k);
            }
        }
        orphans.retain(|&p| p != eye);
        let mut new = Vec::with_capacity(keep.len());
        for (a, b) in keep {
            new.push(self.add_face([a, b, eye])?);
        }
        self.assign(&orphans, &new)?;
        Ok(new)
    }
}

/// The convex hull of `points` (quickhull, see the module docs).
pub fn convex_hull(points: impl IntoIterator<Item = Vec3>) -> Result<Hull, HullError> {
    let pts = distinct(points.into_iter())?;
    let mag = |f: fn(&Vec3) -> f64| pts.iter().map(|p| f(p).abs()).fold(0.0, f64::max);
    let scale = mag(|p| p.x) + mag(|p| p.y) + mag(|p| p.z);
    let eps = EPS_REL * scale + f64::MIN_POSITIVE;
    let get = |i: usize| pts.get(i).copied().ok_or(HullError::Empty);
    // The initial simplex: the two extreme points furthest apart, the point furthest from
    // their line, the point furthest from their plane.
    let coord = |p: &Vec3, k: usize| match k {
        0 => p.x,
        1 => p.y,
        _ => p.z,
    };
    let mut ext = [0usize; 6];
    for k in 0..3 {
        let (mut lo, mut hi) = (0usize, 0usize);
        let (mut lv, mut hv) = (f64::INFINITY, f64::NEG_INFINITY);
        for (i, p) in pts.iter().enumerate() {
            let c = coord(p, k);
            if c < lv {
                (lo, lv) = (i, c);
            }
            if c > hv {
                (hi, hv) = (i, c);
            }
        }
        if let Some(x) = ext.get_mut(2 * k) {
            *x = lo;
        }
        if let Some(x) = ext.get_mut(2 * k + 1) {
            *x = hi;
        }
    }
    let mut best = (0.0, 0, 0);
    for &a in &ext {
        for &b in &ext {
            let d = (get(b)? - get(a)?).length();
            if d > best.0 {
                best = (d, a, b);
            }
        }
    }
    let (span, i0, i1) = best;
    if span <= eps {
        return Err(HullError::Flat);
    }
    let (p0, p1) = (get(i0)?, get(i1)?);
    let dir = (p1 - p0) * (1.0 / span);
    let mut best = (0.0, 0);
    for (i, &p) in pts.iter().enumerate() {
        let d = (p - p0).cross(dir).length();
        if d > best.0 {
            best = (d, i);
        }
    }
    if best.0 <= eps {
        return Err(HullError::Flat);
    }
    let i2 = best.1;
    let n = unit((p1 - p0).cross(get(i2)? - p0)).ok_or(HullError::Flat)?;
    let mut best = (0.0, 0);
    for (i, &p) in pts.iter().enumerate() {
        let d = n.dot(p - p0);
        if d.abs() > best.0 {
            best = (d.abs(), i);
        }
    }
    if best.0 <= eps {
        return Err(HullError::Flat);
    }
    let i3 = best.1;
    let mut b = Builder {
        pts: &pts,
        eps,
        faces: Vec::new(),
        edges: BTreeMap::new(),
        cap: pts
            .len()
            .saturating_mul(MAX_FACETS_PER_POINT)
            .saturating_add(64),
    };
    // Wound so that each face's normal points away from the fourth corner.
    let above = n.dot(get(i3)? - p0) > 0.0;
    let tet = if above {
        [[i0, i2, i1], [i0, i1, i3], [i1, i2, i3], [i2, i0, i3]]
    } else {
        [[i0, i1, i2], [i0, i3, i1], [i1, i3, i2], [i2, i3, i0]]
    };
    let mut first = Vec::new();
    for v in tet {
        first.push(b.add_face(v)?);
    }
    let rest: Vec<usize> = (0..pts.len())
        .filter(|i| ![i0, i1, i2, i3].contains(i))
        .collect();
    b.assign(&rest, &first)?;
    let mut todo = first;
    let mut steps = 0usize;
    while let Some(f) = todo.pop() {
        steps += 1;
        if steps > b.cap {
            return Err(HullError::TooLarge);
        }
        let new = b.step(f)?;
        todo.extend(new);
    }
    // Every live edge has its twin: a closed, consistent surface.
    for &(a, c) in b.edges.keys() {
        if !b.edges.contains_key(&(c, a)) {
            return Err(HullError::Inconsistent);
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

/// The hull's triangles merged into facets: adjacent triangles whose normals are within
/// `merge_angle_deg` of the facet's largest triangle's, which seeds it (the largest first).
pub fn merge_facets(hull: &Hull, merge_angle_deg: f64) -> Vec<HullFacet> {
    let cos_tol = m::cos(m::deg_to_rad(merge_angle_deg.clamp(0.0, 90.0)));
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
    for (i, t) in tris.iter().enumerate() {
        let [a, b, c] = t.corners;
        for e in [(a, b), (b, c), (c, a)] {
            edge.insert(e, i);
        }
    }
    let mut order: Vec<(f64, usize)> = tris.iter().enumerate().map(|(i, t)| (area(t), i)).collect();
    order.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
    let mut group = vec![usize::MAX; tris.len()];
    let mut facets = Vec::new();
    for &(_, seed) in &order {
        if group.get(seed).is_none_or(|&g| g != usize::MAX) {
            continue;
        }
        let Some(s) = tris.get(seed) else { continue };
        let id = facets.len();
        if let Some(g) = group.get_mut(seed) {
            *g = id;
        }
        let mut members = vec![seed];
        let mut todo = vec![seed];
        while let Some(i) = todo.pop() {
            let Some(t) = tris.get(i) else { continue };
            let [a, b, c] = t.corners;
            for (p, q) in [(a, b), (b, c), (c, a)] {
                let Some(&j) = edge.get(&(q, p)) else {
                    continue;
                };
                let free = group.get(j).is_some_and(|&g| g == usize::MAX);
                let near = tris
                    .get(j)
                    .is_some_and(|u| u.normal.dot(s.normal) >= cos_tol);
                if free && near {
                    if let Some(g) = group.get_mut(j) {
                        *g = id;
                    }
                    members.push(j);
                    todo.push(j);
                }
            }
        }
        let mut sum = Vec3::ZERO;
        let mut corners = BTreeSet::new();
        for &i in &members {
            if let Some(t) = tris.get(i) {
                sum = sum + t.normal * area(t);
                corners.extend(t.corners);
            }
        }
        let Some(n) = unit(sum) else { continue };
        let pts: Vec<Vec3> = corners
            .iter()
            .filter_map(|&i| hull.points.get(i).copied())
            .collect();
        let offset = pts
            .iter()
            .map(|p| n.dot(*p))
            .fold(f64::NEG_INFINITY, f64::max);
        let (u, w) = plane_basis(n);
        let outline2 = hull2(pts.iter().map(|p| [u.dot(*p), w.dot(*p)]).collect());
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

/// The part's centre of mass: the volume centroid when the mesh is closed and encloses a
/// volume, else its surface's area centroid. [`HullError::Flat`] for a surface of no area.
pub fn centre_of_mass(mesh: &crate::Mesh) -> Result<MassCentre, HullError> {
    let b = mesh.bbox();
    let o = (b.min + b.max) * 0.5;
    let diag = (b.max - b.min).length();
    // Corners welded by exact coordinates.
    let mut sorted: Vec<(Vec3, u32)> = mesh
        .vertices()
        .iter()
        .enumerate()
        .filter_map(|(i, v)| Some((*v, u32::try_from(i).ok()?)))
        .collect();
    sorted.sort_by(|a, b| cmp_vec(&a.0, &b.0).then(a.1.cmp(&b.1)));
    let mut weld = vec![0u32; mesh.vertices().len()];
    let mut canon = 0u32;
    for k in 0..sorted.len() {
        let (Some(cur), prev) = (sorted.get(k), k.checked_sub(1).and_then(|j| sorted.get(j)))
        else {
            continue;
        };
        if prev.is_none_or(|p| p.0 != cur.0) {
            canon = cur.1;
        }
        if let Some(w) = weld.get_mut(cur.1 as usize) {
            *w = canon;
        }
    }
    let mut edges = Vec::with_capacity(mesh.triangle_count().saturating_mul(3));
    let (mut vol6, mut first) = (0.0, Vec3::ZERO);
    let (mut area2, mut moment) = (0.0, Vec3::ZERO);
    for (t, corners) in mesh.triangles().iter().zip(mesh.iter_triangles()) {
        let w = t.map(|i| weld.get(i as usize).copied().unwrap_or(i));
        let [a, b, c] = corners.map(|p| p - o);
        let s = (b - a).cross(c - a).length();
        area2 += s;
        moment = moment + (a + b + c) * (s / 3.0);
        if w[0] == w[1] || w[1] == w[2] || w[2] == w[0] {
            continue;
        }
        edges.extend([(w[0], w[1]), (w[1], w[2]), (w[2], w[0])]);
        let v = a.dot(b.cross(c));
        vol6 += v;
        first = first + (a + b + c) * (v / 4.0);
    }
    edges.sort_unstable();
    let unique = edges.windows(2).all(|p| p.first() != p.get(1));
    let paired = edges
        .iter()
        .all(|&(a, b)| edges.binary_search(&(b, a)).is_ok());
    let closed = !edges.is_empty() && unique && paired;
    if closed && vol6.abs() > 1e-12 * diag * diag * diag && vol6.is_finite() {
        return Ok(MassCentre::Volume(o + first * (1.0 / vol6)));
    }
    if area2 > 0.0 && area2.is_finite() {
        return Ok(MassCentre::Area(o + moment * (1.0 / area2)));
    }
    Err(HullError::Flat)
}

/// The facets of `mesh`'s convex hull it rests on stably (see the module docs), largest first.
pub fn rest_facets(mesh: &crate::Mesh, opts: &RestOptions) -> Result<Rests, HullError> {
    let used = mesh
        .triangles()
        .iter()
        .flatten()
        .filter_map(|&i| mesh.vertices().get(i as usize).copied());
    let hull = convex_hull(used)?;
    let centre = centre_of_mass(mesh)?;
    let c = centre.point();
    let b = mesh.bbox();
    let margin = opts.margin.max(0.0) * (b.max - b.min).length();
    let facets = merge_facets(&hull, opts.merge_angle_deg);
    let hull_facets = facets.len();
    let mut offered: Vec<RestFacet> = facets
        .into_iter()
        .filter_map(|facet| {
            let n = facet.normal;
            let len = facet.outline.len();
            let mut clearance = f64::INFINITY;
            for k in 0..len {
                let (p, q) = (facet.outline.get(k)?, facet.outline.get((k + 1) % len)?);
                let e = *q - *p;
                // Inward is n × e for a counter-clockwise outline seen from outside.
                let inward = unit(n.cross(e))?;
                clearance = clearance.min(inward.dot(c - *p));
            }
            (clearance.is_finite() && clearance >= margin).then_some(RestFacet { facet, clearance })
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
        };
        assert!(rest_facets(&cube(1.0), &odd).is_ok());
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
            Ok(MassCentre::Area(v(5.0, 5.0, 4.0)))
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
}
