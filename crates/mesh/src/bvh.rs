//! A bounding volume hierarchy over a mesh's triangles, for range queries in the plane normal to
//! the tool axis (XY in v1) and for the drop-cutter's branch-and-bound search
//! ([`crate::dropcutter`]).
//!
//! Source: C. Ericson, "Real-Time Collision Detection" (2005), ch. 6.2, top-down construction:
//! each node splits its triangles at the median of their centroids along the axis of the largest
//! centroid spread, down to leaves of at most [`LEAF_SIZE`] triangles; ch. 6.3, traversal with an
//! explicit stack; ch. 4.2, axis-aligned bounding boxes. Ray queries ([`Bvh::ray_hit`], the 3D
//! view's picking): the slab test of a ray against a box (T. L. Kay and J. T. Kajiya, "Ray
//! tracing complex scenes", SIGGRAPH 1986; Ericson ch. 5.3.3) and the ray–triangle test of
//! T. Möller and B. Trumbore, "Fast, minimum storage ray-triangle intersection", Journal of
//! Graphics Tools 2(1), 1997.
//!
//! The build is a pure function of the mesh: the median split orders triangles by (centroid
//! coordinate, triangle index), a total order, so equal centroids cannot make two builds differ,
//! and every leaf lists its triangles in index order. A median split halves the triangle count
//! at every level, so the depth is at most ⌈log₂(n / LEAF_SIZE)⌉ + 1 (24 for the 20 million
//! triangles [`BvhLimits::default`] allows); [`MAX_DEPTH`] is checked all the same.

use crate::Mesh;
use pathcraft_geom::Aabb3;
use pathcraft_geom::Vec2;
use pathcraft_geom::Vec3;
use std::fmt;

/// Most triangles in one leaf.
pub const LEAF_SIZE: usize = 4;

/// Deepest node the build creates; a median split never comes near it.
pub const MAX_DEPTH: usize = 64;

/// Largest coordinate magnitude (mm) the index accepts, for the mesh and for queries: 1000 km.
/// Within it, every square and product the drop-cutter forms stays far from overflow.
pub const MAX_COORD: f64 = 1e9;

/// Caps on input-sized work (AGENTS.md rule 3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BvhLimits {
    pub max_triangles: usize,
}

impl Default for BvhLimits {
    /// The STL import's triangle limit.
    fn default() -> Self {
        BvhLimits {
            max_triangles: crate::stl::Limits::default().max_triangles,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum BvhError {
    TooManyTriangles {
        count: usize,
        limit: usize,
    },
    /// A corner of this triangle lies farther than [`MAX_COORD`] from the origin on some axis.
    CoordinateTooLarge {
        triangle: usize,
    },
    /// The build went deeper than [`MAX_DEPTH`] (a bug: a median split cannot).
    TooDeep,
}

impl BvhError {
    /// The diagnostic code (architecture §13).
    pub fn code(&self) -> &'static str {
        match self {
            BvhError::TooManyTriangles { .. } | BvhError::CoordinateTooLarge { .. } => "too_large",
            BvhError::TooDeep => "internal",
        }
    }
}

impl fmt::Display for BvhError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            BvhError::TooManyTriangles { count, limit } => write!(
                f,
                "the mesh has {count} triangles; the spatial index takes at most {limit}"
            ),
            BvhError::CoordinateTooLarge { triangle } => write!(
                f,
                "triangle {triangle} has a coordinate beyond ±{MAX_COORD} mm"
            ),
            BvhError::TooDeep => write!(
                f,
                "the spatial index grew deeper than {MAX_DEPTH} levels (internal error)"
            ),
        }
    }
}

impl std::error::Error for BvhError {}

/// A node: a leaf holds `count > 0` triangles from slot `first`; an inner node has
/// `count == 0` and its children at `first` and `first + 1`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Node {
    pub(crate) bbox: Aabb3,
    pub(crate) first: usize,
    pub(crate) count: usize,
}

/// The index: the mesh's triangles copied into leaf order ("slots"), each with its index in
/// the mesh, and the node tree over them (root at node 0).
#[derive(Debug, Clone, PartialEq)]
pub struct Bvh {
    pub(crate) nodes: Vec<Node>,
    pub(crate) tris: Vec<[Vec3; 3]>,
    pub(crate) ids: Vec<usize>,
}

fn tri_box(t: &[Vec3; 3]) -> Aabb3 {
    Aabb3 {
        min: t[0].min(t[1]).min(t[2]),
        max: t[0].max(t[1]).max(t[2]),
    }
}

/// Where a ray first meets a mesh ([`Bvh::ray_hit`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RayHit {
    /// The distance along the ray in lengths of its direction: the point is `origin + dir · t`.
    pub t: f64,
    /// The triangle's index in the mesh.
    pub triangle: usize,
    pub point: Vec3,
}

/// The ray parameter where `origin + t · dir` (`t ≥ 0`) enters the box (0 when it starts
/// inside), `None` when it misses. The interval is widened by a relative 10⁻⁹, so a ray that
/// grazes a face is not lost to rounding while the triangle test decides.
fn slab(b: &Aabb3, origin: Vec3, dir: Vec3) -> Option<f64> {
    let (mut lo, mut hi) = (0.0f64, f64::INFINITY);
    for k in 0..3 {
        let (o, d) = (axis(origin, k), axis(dir, k));
        let (min, max) = (axis(b.min, k), axis(b.max, k));
        let pad = 1e-9 * (1.0 + min.abs().max(max.abs()));
        if d == 0.0 {
            if o < min - pad || o > max + pad {
                return None;
            }
            continue;
        }
        let (t1, t2) = ((min - pad - o) / d, (max + pad - o) / d);
        let (t1, t2) = if t1 <= t2 { (t1, t2) } else { (t2, t1) };
        lo = lo.max(t1);
        hi = hi.min(t2);
        if lo > hi {
            return None;
        }
    }
    Some(lo)
}

/// Möller–Trumbore: the `t ≥ 0` where the ray meets the closed triangle, from either side;
/// `None` when it misses, runs parallel to the plane, or the triangle has no area.
fn ray_triangle(origin: Vec3, dir: Vec3, t: &[Vec3; 3]) -> Option<f64> {
    let e1 = t[1] - t[0];
    let e2 = t[2] - t[0];
    let p = dir.cross(e2);
    let det = e1.dot(p);
    // Zero for a ray in the plane and for a triangle without area, up to rounding.
    let scale = dir.length() * e1.length() * e2.length();
    if det.is_nan() || det.abs() <= 1e-12 * scale {
        return None;
    }
    let inv = 1.0 / det;
    let s = origin - t[0];
    let u = s.dot(p) * inv;
    if !(0.0..=1.0).contains(&u) {
        return None;
    }
    let q = s.cross(e1);
    let v = dir.dot(q) * inv;
    if v < 0.0 || u + v > 1.0 || v.is_nan() {
        return None;
    }
    let along = e2.dot(q) * inv;
    (along >= 0.0 && along.is_finite()).then_some(along)
}

fn union(a: Aabb3, b: Aabb3) -> Aabb3 {
    Aabb3 {
        min: a.min.min(b.min),
        max: a.max.max(b.max),
    }
}

fn axis(v: Vec3, k: usize) -> f64 {
    match k {
        0 => v.x,
        1 => v.y,
        _ => v.z,
    }
}

impl Bvh {
    /// Builds the index with the default limits.
    pub fn new(mesh: &Mesh) -> Result<Bvh, BvhError> {
        Bvh::with_limits(mesh, BvhLimits::default())
    }

    pub fn with_limits(mesh: &Mesh, limits: BvhLimits) -> Result<Bvh, BvhError> {
        let n = mesh.triangle_count();
        if n > limits.max_triangles {
            return Err(BvhError::TooManyTriangles {
                count: n,
                limit: limits.max_triangles,
            });
        }
        let mut tris = Vec::with_capacity(n);
        for (i, t) in mesh.iter_triangles().enumerate() {
            let small = |v: &Vec3| v.x.abs() <= MAX_COORD && v.y.abs() <= MAX_COORD;
            if !t.iter().all(|v| small(v) && v.z.abs() <= MAX_COORD) {
                return Err(BvhError::CoordinateTooLarge { triangle: i });
            }
            tris.push(t);
        }
        let boxes: Vec<Aabb3> = tris.iter().map(tri_box).collect();
        let cents: Vec<Vec3> = boxes.iter().map(|b| (b.min + b.max) * 0.5).collect();
        let mut order: Vec<usize> = (0..tris.len()).collect();
        let mut nodes: Vec<Node> = Vec::new();
        if !order.is_empty() {
            nodes.reserve(2 * order.len().div_ceil(LEAF_SIZE));
            nodes.push(Node {
                bbox: Aabb3 {
                    min: Vec3::ZERO,
                    max: Vec3::ZERO,
                },
                first: 0,
                count: 0,
            });
        }
        // (node, start, end, depth): the node covers slots start..end.
        let mut stack = vec![(0usize, 0usize, order.len(), 0usize)];
        while let Some((node, start, end, depth)) = stack.pop() {
            if start >= end {
                continue;
            }
            if depth > MAX_DEPTH {
                return Err(BvhError::TooDeep);
            }
            let range = order.get_mut(start..end).ok_or(BvhError::TooDeep)?;
            let mut bbox: Option<Aabb3> = None;
            let mut cmin = Vec3::new(f64::INFINITY, f64::INFINITY, f64::INFINITY);
            let mut cmax = -cmin;
            for &i in range.iter() {
                if let (Some(b), Some(c)) = (boxes.get(i), cents.get(i)) {
                    bbox = Some(bbox.map_or(*b, |a| union(a, *b)));
                    cmin = cmin.min(*c);
                    cmax = cmax.max(*c);
                }
            }
            let bbox = bbox.ok_or(BvhError::TooDeep)?;
            let count = end - start;
            if count <= LEAF_SIZE {
                range.sort_unstable();
                if let Some(nd) = nodes.get_mut(node) {
                    *nd = Node {
                        bbox,
                        first: start,
                        count,
                    };
                }
                continue;
            }
            // The axis of the largest centroid spread; ties go to x, then y.
            let spread = cmax - cmin;
            let k = if spread.x >= spread.y && spread.x >= spread.z {
                0
            } else if spread.y >= spread.z {
                1
            } else {
                2
            };
            let key = |i: usize| cents.get(i).map_or(0.0, |c| axis(*c, k));
            let mid = count / 2;
            range.select_nth_unstable_by(mid, |&a, &b| key(a).total_cmp(&key(b)).then(a.cmp(&b)));
            let left = nodes.len();
            let empty = Node {
                bbox,
                first: 0,
                count: 0,
            };
            nodes.push(empty);
            nodes.push(empty);
            if let Some(nd) = nodes.get_mut(node) {
                *nd = Node {
                    bbox,
                    first: left,
                    count: 0,
                };
            }
            stack.push((left + 1, start + mid, end, depth + 1));
            stack.push((left, start, start + mid, depth + 1));
        }
        let slot_tris = order.iter().filter_map(|&i| tris.get(i).copied()).collect();
        Ok(Bvh {
            nodes,
            tris: slot_tris,
            ids: order,
        })
    }

    pub fn triangle_count(&self) -> usize {
        self.tris.len()
    }

    /// The deepest level of the tree (the root is level 0; an empty index has depth 0).
    pub fn depth(&self) -> usize {
        let mut deepest = 0;
        let mut stack = vec![(0usize, 0usize)];
        while let Some((i, d)) = stack.pop() {
            let Some(n) = self.nodes.get(i) else {
                continue;
            };
            deepest = deepest.max(d);
            if n.count == 0 {
                stack.push((n.first, d + 1));
                stack.push((n.first + 1, d + 1));
            }
        }
        deepest
    }

    /// Calls `f` with the mesh index and corners of every triangle whose bounding box overlaps
    /// the XY rectangle `min..=max`, in the index's (deterministic) leaf order. A triangle that
    /// only touches the rectangle's border counts.
    pub fn for_each_in_xy(&self, min: Vec2, max: Vec2, mut f: impl FnMut(usize, &[Vec3; 3])) {
        let overlaps = |b: &Aabb3| {
            b.min.x <= max.x && b.max.x >= min.x && b.min.y <= max.y && b.max.y >= min.y
        };
        self.visit(overlaps, |slot, t| {
            if overlaps(&tri_box(t)) {
                f(slot, t);
            }
        });
    }

    /// The mesh indices of the triangles [`Bvh::for_each_in_xy`] visits, in its order.
    pub fn triangles_in_xy(&self, min: Vec2, max: Vec2) -> Vec<usize> {
        let mut out = Vec::new();
        self.for_each_in_xy(min, max, |i, _| out.push(i));
        out
    }

    /// The first triangle the ray `origin + t · dir` (`t ≥ 0`) meets, from either side: the
    /// smallest `t`, ties broken by the lowest triangle index, so the answer is a linear scan's
    /// over every triangle in index order. Edges and corners belong to their triangles;
    /// zero-area triangles are never met. A ray with a coordinate of its origin beyond
    /// [`MAX_COORD`], a non-finite or zero direction, or one longer than [`MAX_COORD`] meets
    /// nothing.
    pub fn ray_hit(&self, origin: Vec3, dir: Vec3) -> Option<RayHit> {
        let within = |v: Vec3, max: f64| [v.x, v.y, v.z].iter().all(|c| c.abs() <= max);
        if !within(origin, MAX_COORD) || !within(dir, MAX_COORD) || dir.length() == 0.0 {
            return None;
        }
        let mut best: Option<RayHit> = None;
        let mut stack = vec![0usize];
        while let Some(i) = stack.pop() {
            let Some(n) = self.nodes.get(i) else {
                continue;
            };
            let Some(enter) = slab(&n.bbox, origin, dir) else {
                continue;
            };
            if best.is_some_and(|b| enter > b.t) {
                continue;
            }
            if n.count == 0 {
                stack.push(n.first + 1);
                stack.push(n.first);
                continue;
            }
            for s in n.first..n.first.saturating_add(n.count) {
                let (Some(tri), Some(&id)) = (self.tris.get(s), self.ids.get(s)) else {
                    continue;
                };
                let Some(t) = ray_triangle(origin, dir, tri) else {
                    continue;
                };
                let better = match best {
                    None => true,
                    Some(b) => t < b.t || (t == b.t && id < b.triangle),
                };
                if better {
                    best = Some(RayHit {
                        t,
                        triangle: id,
                        point: origin + dir * t,
                    });
                }
            }
        }
        best
    }

    /// Depth-first walk: descends into a node when `enter` accepts its box and calls `leaf` with
    /// the mesh index and corners of each triangle of an accepted leaf.
    fn visit(&self, enter: impl Fn(&Aabb3) -> bool, mut leaf: impl FnMut(usize, &[Vec3; 3])) {
        let mut stack = vec![0usize];
        while let Some(i) = stack.pop() {
            let Some(n) = self.nodes.get(i) else {
                continue;
            };
            if !enter(&n.bbox) {
                continue;
            }
            if n.count == 0 {
                stack.push(n.first + 1);
                stack.push(n.first);
                continue;
            }
            for s in n.first..n.first.saturating_add(n.count) {
                if let (Some(t), Some(&id)) = (self.tris.get(s), self.ids.get(s)) {
                    leaf(id, t);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(x: f64, y: f64, z: f64) -> Vec3 {
        Vec3::new(x, y, z)
    }

    /// A grid of `n × n` unit squares, two triangles each, with a bump in z.
    fn grid(n: u32) -> Mesh {
        let mut vs = Vec::new();
        for j in 0..=n {
            for i in 0..=n {
                let (x, y) = (f64::from(i), f64::from(j));
                vs.push(v(x, y, 0.1 * ((i * 7 + j * 3) % 5) as f64));
            }
        }
        let id = |i: u32, j: u32| j * (n + 1) + i;
        let mut ts = Vec::new();
        for j in 0..n {
            for i in 0..n {
                ts.push([id(i, j), id(i + 1, j), id(i + 1, j + 1)]);
                ts.push([id(i, j), id(i + 1, j + 1), id(i, j + 1)]);
            }
        }
        Mesh::new(vs, ts).unwrap()
    }

    fn linear(mesh: &Mesh, min: Vec2, max: Vec2) -> Vec<usize> {
        mesh.iter_triangles()
            .enumerate()
            .filter(|(_, t)| {
                let b = tri_box(t);
                b.min.x <= max.x && b.max.x >= min.x && b.min.y <= max.y && b.max.y >= min.y
            })
            .map(|(i, _)| i)
            .collect()
    }

    #[test]
    fn xy_queries_match_a_linear_scan() {
        let mesh = grid(30);
        let bvh = Bvh::new(&mesh).unwrap();
        assert_eq!(bvh.triangle_count(), 1800);
        // Every triangle is in exactly one leaf.
        let mut all = bvh.ids.clone();
        all.sort_unstable();
        assert_eq!(all, (0..1800).collect::<Vec<_>>());
        let mut seed = 0x2545_f491_4f6c_dd1du64;
        let mut rnd = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed >> 11) as f64 / (1u64 << 53) as f64
        };
        for _ in 0..500 {
            let (x, y) = (rnd() * 34.0 - 2.0, rnd() * 34.0 - 2.0);
            let (w, h) = (rnd() * 6.0, rnd() * 6.0);
            let (min, max) = (Vec2::new(x, y), Vec2::new(x + w, y + h));
            let mut got = bvh.triangles_in_xy(min, max);
            got.sort_unstable();
            assert_eq!(got, linear(&mesh, min, max), "{min:?} {max:?}");
        }
        // Border contact counts; a rectangle beside the mesh finds nothing.
        assert!(
            !bvh.triangles_in_xy(Vec2::new(30.0, 0.0), Vec2::new(31.0, 1.0))
                .is_empty()
        );
        assert!(
            bvh.triangles_in_xy(Vec2::new(30.5, 0.0), Vec2::new(31.0, 1.0))
                .is_empty()
        );
    }

    #[test]
    fn the_build_is_deterministic_and_shallow() {
        let mesh = grid(40);
        let a = Bvh::new(&mesh).unwrap();
        let b = Bvh::new(&mesh).unwrap();
        assert_eq!(a, b);
        // 3200 triangles: ⌈log₂(3200 / 4)⌉ = 10 levels below the root at most.
        assert!(a.depth() <= 10, "depth {}", a.depth());
        // Leaves list their triangles in index order, and the leaf order is the query order.
        for n in a.nodes.iter().filter(|n| n.count > 0) {
            let ids = &a.ids[n.first..n.first + n.count];
            assert!(ids.windows(2).all(|w| w[0] < w[1]));
        }
        let q = a.triangles_in_xy(Vec2::new(3.0, 3.0), Vec2::new(9.0, 7.0));
        assert_eq!(
            q,
            b.triangles_in_xy(Vec2::new(3.0, 3.0), Vec2::new(9.0, 7.0))
        );
    }

    #[test]
    fn identical_triangles_still_split_into_small_leaves() {
        // 100 000 copies of one triangle: equal centroids, split by index.
        let mesh = Mesh::new(
            vec![v(0.0, 0.0, 0.0), v(1.0, 0.0, 0.0), v(0.0, 1.0, 1.0)],
            vec![[0, 1, 2]; 100_000],
        )
        .unwrap();
        let bvh = Bvh::new(&mesh).unwrap();
        assert!(bvh.depth() <= 15, "depth {}", bvh.depth());
        assert!(bvh.nodes.iter().all(|n| n.count <= LEAF_SIZE));
        assert_eq!(
            bvh.triangles_in_xy(Vec2::new(0.2, 0.2), Vec2::new(0.3, 0.3))
                .len(),
            100_000
        );
    }

    #[test]
    fn hostile_meshes_are_errors() {
        let mesh = grid(3);
        assert_eq!(
            Bvh::with_limits(&mesh, BvhLimits { max_triangles: 17 }),
            Err(BvhError::TooManyTriangles {
                count: 18,
                limit: 17
            })
        );
        assert!(Bvh::with_limits(&mesh, BvhLimits { max_triangles: 18 }).is_ok());
        for bad in [1e300, -2e9, f64::MAX] {
            let m = Mesh::new(
                vec![
                    v(0.0, 0.0, 0.0),
                    v(1.0, 0.0, 0.0),
                    v(0.0, 1.0, 0.0),
                    v(0.0, bad, 0.0),
                ],
                vec![[0, 1, 2], [0, 1, 3]],
            )
            .unwrap();
            let e = Bvh::new(&m).unwrap_err();
            assert_eq!(e, BvhError::CoordinateTooLarge { triangle: 1 });
            assert_eq!(e.code(), "too_large");
            assert!(e.to_string().contains("triangle 1"));
        }
        // Degenerate triangles are indexed like any other.
        let m = Mesh::new(
            vec![v(0.0, 0.0, 0.0), v(1.0, 0.0, 0.0), v(2.0, 0.0, 0.0)],
            vec![[0, 1, 2], [0, 0, 0], [1, 1, 2]],
        )
        .unwrap();
        let bvh = Bvh::new(&m).unwrap();
        let mut q = bvh.triangles_in_xy(Vec2::new(-1.0, -1.0), Vec2::new(0.5, 1.0));
        q.sort_unstable();
        assert_eq!(q, vec![0, 1]);
    }

    /// A linear scan in index order, the reference for `ray_hit`.
    fn linear_ray(mesh: &Mesh, origin: Vec3, dir: Vec3) -> Option<(usize, f64)> {
        let mut best: Option<(usize, f64)> = None;
        for (i, t) in mesh.iter_triangles().enumerate() {
            if let Some(d) = ray_triangle(origin, dir, &t)
                && best.is_none_or(|(_, b)| d < b)
            {
                best = Some((i, d));
            }
        }
        best
    }

    #[test]
    fn ray_hits_match_a_linear_scan_and_take_the_nearest() {
        let mesh = grid(30);
        let bvh = Bvh::new(&mesh).unwrap();
        let mut seed = 0x9e37_79b9_7f4a_7c15u64;
        let mut rnd = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed >> 11) as f64 / (1u64 << 53) as f64
        };
        let mut hits = 0;
        for _ in 0..2000 {
            let origin = v(rnd() * 40.0 - 5.0, rnd() * 40.0 - 5.0, rnd() * 20.0 - 5.0);
            let dir = v(rnd() * 2.0 - 1.0, rnd() * 2.0 - 1.0, rnd() * 2.0 - 1.0);
            let got = bvh.ray_hit(origin, dir).map(|h| (h.triangle, h.t));
            assert_eq!(got, linear_ray(&mesh, origin, dir), "{origin:?} {dir:?}");
            if let Some(h) = bvh.ray_hit(origin, dir) {
                hits += 1;
                assert!((h.point - (origin + dir * h.t)).length() < 1e-12);
            }
        }
        assert!(hits > 300, "{hits}");
        // Straight down onto the grid from above: the triangle under the point, at its height.
        let h = bvh.ray_hit(v(3.25, 7.75, 10.0), v(0.0, 0.0, -2.0)).unwrap();
        let t = mesh.triangle(h.triangle).unwrap();
        assert!(
            t.iter()
                .all(|p| (3.0..=4.0).contains(&p.x) && (7.0..=8.0).contains(&p.y))
        );
        assert!(
            h.point.z >= 0.0 && h.point.z <= 0.4 && (h.t - (10.0 - h.point.z) / 2.0).abs() < 1e-12
        );
        // Nearest of two stacked sheets, from either side.
        let sheet = |z: f64| [v(0.0, 0.0, z), v(10.0, 0.0, z), v(0.0, 10.0, z)];
        let [a, b, c] = sheet(1.0);
        let [d, e, f] = sheet(5.0);
        let two = Mesh::new(vec![a, b, c, d, e, f], vec![[3, 4, 5], [0, 1, 2]]).unwrap();
        let bvh2 = Bvh::new(&two).unwrap();
        let up = bvh2.ray_hit(v(1.0, 1.0, -3.0), v(0.0, 0.0, 1.0)).unwrap();
        assert_eq!((up.triangle, up.t), (1, 4.0));
        let down = bvh2.ray_hit(v(1.0, 1.0, 9.0), v(0.0, 0.0, -1.0)).unwrap();
        assert_eq!((down.triangle, down.t), (0, 4.0));
        // Starting between them, only what lies ahead counts.
        let mid = bvh2.ray_hit(v(1.0, 1.0, 3.0), v(0.0, 0.0, 1.0)).unwrap();
        assert_eq!((mid.triangle, mid.t), (0, 2.0));
    }

    #[test]
    fn rays_that_miss_graze_or_are_hostile_find_the_right_thing() {
        let mesh = Mesh::new(
            vec![
                v(0.0, 0.0, 0.0),
                v(1.0, 0.0, 0.0),
                v(0.0, 1.0, 0.0),
                v(1.0, 1.0, 0.0),
            ],
            vec![[0, 1, 2], [1, 3, 2]],
        )
        .unwrap();
        let bvh = Bvh::new(&mesh).unwrap();
        let down = v(0.0, 0.0, -1.0);
        // Beside the mesh, pointing away from it, parallel to its plane: nothing.
        assert_eq!(bvh.ray_hit(v(2.0, 0.5, 1.0), down), None);
        assert_eq!(bvh.ray_hit(v(0.5, 0.5, 1.0), -down), None);
        assert_eq!(bvh.ray_hit(v(-1.0, 0.5, 0.0), v(1.0, 0.0, 0.0)), None);
        // On the shared edge both triangles are met at the same t: the lower index wins.
        let edge = bvh.ray_hit(v(0.5, 0.5, 1.0), down).unwrap();
        assert_eq!((edge.triangle, edge.t), (0, 1.0));
        // A corner belongs to its triangle.
        assert_eq!(bvh.ray_hit(v(1.0, 1.0, 1.0), down).unwrap().triangle, 1);
        // A ray that starts on the surface meets it at t = 0.
        assert_eq!(bvh.ray_hit(v(0.2, 0.2, 0.0), down).unwrap().t, 0.0);
        // Hostile rays meet nothing, never panic.
        for (o, d) in [
            (v(f64::NAN, 0.0, 1.0), down),
            (v(0.5, 0.5, 1.0), v(0.0, 0.0, 0.0)),
            (v(0.5, 0.5, 1.0), v(f64::INFINITY, 0.0, -1.0)),
            (v(0.5, 0.5, 1.0), v(0.0, f64::NAN, -1.0)),
            (v(0.5, 0.5, 2e9), down),
            (v(0.5, 0.5, 1.0), v(0.0, 0.0, -2e9)),
        ] {
            assert_eq!(bvh.ray_hit(o, d), None, "{o:?} {d:?}");
        }
        // Zero-area triangles are never met.
        let flat = Mesh::new(
            vec![v(0.0, 0.0, 0.0), v(1.0, 0.0, 0.0), v(2.0, 0.0, 0.0)],
            vec![[0, 1, 2], [0, 0, 0]],
        )
        .unwrap();
        let b = Bvh::new(&flat).unwrap();
        assert_eq!(b.ray_hit(v(0.5, 0.0, 1.0), down), None);
        assert_eq!(b.ray_hit(v(0.5, -1.0, 0.0), v(0.0, 1.0, 0.0)), None);
    }
}
