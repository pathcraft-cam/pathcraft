//! The part as a solid: the closed-mesh check, a bounding-volume hierarchy over its triangles,
//! point-to-surface distance and the point-in-solid test (docs/oracle.md §1 and §2 step 3b).
//!
//! Source: closest point on a triangle, C. Ericson, "Real-Time Collision Detection" (2005),
//! §5.1.5; ray-triangle intersection, T. Möller and B. Trumbore, "Fast, minimum storage
//! ray-triangle intersection", J. Graphics Tools 2(1), 1997; point-in-solid by the parity of
//! ray crossings (Jordan–Brouwer), majority of three fixed skew rays; BVH with median splits on
//! the longest axis, Ericson §6.2.

use pathcraft_geom::Vec3;
use pathcraft_mesh::Mesh;

/// The first edge that keeps the mesh from being closed and edge-manifold.
#[derive(Debug, Clone, PartialEq)]
pub struct OpenEdge {
    /// Index of the first triangle (file order) that uses the edge.
    pub triangle: usize,
    pub a: Vec3,
    pub b: Vec3,
    /// How many triangles use the edge (2 in a closed manifold mesh).
    pub uses: usize,
}

/// Checks that every edge is shared by exactly two triangles, and that no triangle repeats a
/// vertex index. Returns the first bad edge in triangle order.
pub fn first_open_edge(mesh: &Mesh) -> Option<OpenEdge> {
    let verts = mesh.vertices();
    let point = |i: u32| verts.get(i as usize).copied().unwrap_or(Vec3::ZERO);
    let mut edges: Vec<(u32, u32, u32)> =
        Vec::with_capacity(mesh.triangle_count().saturating_mul(3));
    for (t, tri) in mesh.triangles().iter().enumerate() {
        let t32 = u32::try_from(t).unwrap_or(u32::MAX);
        let [a, b, c] = *tri;
        if a == b || b == c || c == a {
            let (p, q) = if a == b { (a, c) } else { (a, b) };
            return Some(OpenEdge {
                triangle: t,
                a: point(p),
                b: point(q),
                uses: 1,
            });
        }
        for (p, q) in [(a, b), (b, c), (c, a)] {
            edges.push((p.min(q), p.max(q), t32));
        }
    }
    edges.sort_unstable();
    // For every edge with a use count other than 2, remember its first triangle.
    let mut worst: Option<OpenEdge> = None;
    let mut i = 0;
    while i < edges.len() {
        let Some(&(p, q, t)) = edges.get(i) else {
            break;
        };
        let mut j = i;
        while edges.get(j).is_some_and(|e| e.0 == p && e.1 == q) {
            j += 1;
        }
        let uses = j - i;
        if uses != 2 && worst.as_ref().is_none_or(|w| (t as usize) < w.triangle) {
            worst = Some(OpenEdge {
                triangle: t as usize,
                a: point(p),
                b: point(q),
                uses,
            });
        }
        i = j;
    }
    worst
}

#[derive(Debug, Clone, Copy)]
struct Node {
    min: Vec3,
    max: Vec3,
    /// Leaf: first triangle; inner node: index of the left child (the right one follows it).
    first: u32,
    /// Triangles in a leaf; 0 for an inner node.
    count: u32,
}

/// A bounding-volume hierarchy over a mesh's triangles.
#[derive(Debug, Clone)]
pub struct Bvh {
    nodes: Vec<Node>,
    tris: Vec<[Vec3; 3]>,
}

const LEAF: usize = 4;

fn tri_box(t: &[Vec3; 3]) -> (Vec3, Vec3) {
    (t[0].min(t[1]).min(t[2]), t[0].max(t[1]).max(t[2]))
}

fn box_dist2(min: Vec3, max: Vec3, p: Vec3) -> f64 {
    let d = |lo: f64, hi: f64, x: f64| {
        if x < lo {
            lo - x
        } else if x > hi {
            x - hi
        } else {
            0.0
        }
    };
    let (dx, dy, dz) = (
        d(min.x, max.x, p.x),
        d(min.y, max.y, p.y),
        d(min.z, max.z, p.z),
    );
    dx * dx + dy * dy + dz * dz
}

impl Bvh {
    pub fn new(mesh: &Mesh) -> Bvh {
        Bvh::from_triangles(mesh.iter_triangles().collect())
    }

    /// The tree over `tris`, which need not form a closed surface (for distance queries; the
    /// inside test needs a closed one).
    pub fn from_triangles(mut tris: Vec<[Vec3; 3]>) -> Bvh {
        let mut nodes = vec![Node {
            min: Vec3::ZERO,
            max: Vec3::ZERO,
            first: 0,
            count: 0,
        }];
        // (node, start, end); median splits keep the depth logarithmic.
        let mut stack = vec![(0usize, 0usize, tris.len())];
        while let Some((n, s, e)) = stack.pop() {
            let range = tris.get(s..e).unwrap_or(&[]);
            let mut min = Vec3::new(f64::INFINITY, f64::INFINITY, f64::INFINITY);
            let mut max = -min;
            for t in range {
                let (a, b) = tri_box(t);
                min = min.min(a);
                max = max.max(b);
            }
            let leaf = e - s <= LEAF;
            if let Some(node) = nodes.get_mut(n) {
                node.min = min;
                node.max = max;
                if leaf {
                    node.first = u32::try_from(s).unwrap_or(u32::MAX);
                    node.count = u32::try_from(e - s).unwrap_or(u32::MAX);
                }
            }
            if leaf {
                continue;
            }
            let size = max - min;
            let key = |t: &[Vec3; 3]| {
                let c = t[0] + t[1] + t[2];
                if size.x >= size.y && size.x >= size.z {
                    c.x
                } else if size.y >= size.z {
                    c.y
                } else {
                    c.z
                }
            };
            if let Some(r) = tris.get_mut(s..e) {
                r.sort_by(|a, b| key(a).total_cmp(&key(b)));
            }
            let mid = s + (e - s) / 2;
            let left = nodes.len();
            let blank = Node {
                min: Vec3::ZERO,
                max: Vec3::ZERO,
                first: 0,
                count: 0,
            };
            nodes.push(blank);
            nodes.push(blank);
            if let Some(node) = nodes.get_mut(n) {
                node.first = u32::try_from(left).unwrap_or(u32::MAX);
                node.count = 0;
            }
            stack.push((left + 1, mid, e));
            stack.push((left, s, mid));
        }
        Bvh { nodes, tris }
    }

    fn leaf(&self, n: &Node) -> &[[Vec3; 3]] {
        let s = n.first as usize;
        self.tris.get(s..s + n.count as usize).unwrap_or(&[])
    }

    /// Calls `f` for every triangle whose box overlaps the box `[min, max]`.
    pub fn for_each_overlapping(&self, min: Vec3, max: Vec3, mut f: impl FnMut(&[Vec3; 3])) {
        let overlap = |a: Vec3, b: Vec3| {
            a.x <= max.x
                && b.x >= min.x
                && a.y <= max.y
                && b.y >= min.y
                && a.z <= max.z
                && b.z >= min.z
        };
        let mut stack = vec![0usize];
        while let Some(i) = stack.pop() {
            let Some(n) = self.nodes.get(i) else { continue };
            if !overlap(n.min, n.max) {
                continue;
            }
            if n.count > 0 {
                for t in self.leaf(n) {
                    let (a, b) = tri_box(t);
                    if overlap(a, b) {
                        f(t);
                    }
                }
            } else {
                stack.push(n.first as usize + 1);
                stack.push(n.first as usize);
            }
        }
    }

    /// Distance from `p` to the nearest triangle.
    pub fn distance(&self, p: Vec3) -> f64 {
        self.distance_within(p, f64::INFINITY)
    }

    /// `min(distance(p), limit)`: the search skips every node at least `limit` away.
    pub fn distance_within(&self, p: Vec3, limit: f64) -> f64 {
        let mut best2 = limit * limit;
        let mut stack = vec![0usize];
        while let Some(i) = stack.pop() {
            let Some(n) = self.nodes.get(i) else { continue };
            if box_dist2(n.min, n.max, p) >= best2 {
                continue;
            }
            if n.count > 0 {
                for t in self.leaf(n) {
                    let q = closest_on_triangle(p, t);
                    best2 = best2.min((q - p).dot(q - p));
                }
            } else {
                stack.push(n.first as usize + 1);
                stack.push(n.first as usize);
            }
        }
        best2.sqrt()
    }

    /// An upper bound of the distance to the surface over the segment `a b`: the smallest, over
    /// the triangles, of the larger of its distances from `a` and from `b`. The distance to one
    /// triangle is convex along a segment, so its largest value there is at an end; the distance
    /// to the surface is the smallest of them, so its largest value over the segment is at most
    /// this. Over one triangle parallel to the segment it is exact (review of #604, B2); a search
    /// that splits the segment reaches that on every face.
    pub fn segment_bound(&self, a: Vec3, b: Vec3) -> f64 {
        let mut best2 = f64::INFINITY;
        let mut stack = vec![0usize];
        while let Some(i) = stack.pop() {
            let Some(n) = self.nodes.get(i) else { continue };
            // Every triangle in the box is at least this far from one of the ends.
            if box_dist2(n.min, n.max, a).max(box_dist2(n.min, n.max, b)) >= best2 {
                continue;
            }
            if n.count > 0 {
                for t in self.leaf(n) {
                    let (qa, qb) = (closest_on_triangle(a, t), closest_on_triangle(b, t));
                    let d2 = (qa - a).dot(qa - a).max((qb - b).dot(qb - b));
                    best2 = best2.min(d2);
                }
            } else {
                stack.push(n.first as usize + 1);
                stack.push(n.first as usize);
            }
        }
        best2.sqrt()
    }

    /// Whether the ray from `o` along `d` crosses an odd number of triangles.
    fn parity(&self, o: Vec3, d: Vec3) -> bool {
        let mut odd = false;
        let inv = Vec3::new(1.0 / d.x, 1.0 / d.y, 1.0 / d.z);
        let mut stack = vec![0usize];
        while let Some(i) = stack.pop() {
            let Some(n) = self.nodes.get(i) else { continue };
            if !ray_hits_box(o, inv, n.min, n.max) {
                continue;
            }
            if n.count > 0 {
                for t in self.leaf(n) {
                    if ray_hits_triangle(o, d, t) {
                        odd = !odd;
                    }
                }
            } else {
                stack.push(n.first as usize + 1);
                stack.push(n.first as usize);
            }
        }
        odd
    }

    /// Whether `p` lies inside the closed mesh: the majority of three ray-parity tests along
    /// fixed skew directions (a ray through an edge or vertex is a measure-zero accident, and
    /// two of three rays decide).
    pub fn inside(&self, p: Vec3) -> bool {
        const DIRS: [Vec3; 3] = [
            Vec3::new(0.613, 0.427, 0.665),
            Vec3::new(-0.352, 0.741, -0.571),
            Vec3::new(0.258, -0.861, 0.437),
        ];
        DIRS.iter().filter(|&&d| self.parity(p, d)).count() >= 2
    }

    /// The part's material along the vertical line through `(x, y)` within `[z0, z1]`: the
    /// stretches between consecutive heights where the line meets a triangle, each kept when
    /// its midpoint lies [`Bvh::inside`]. The midpoint test is what decides, so a line through an
    /// edge or a vertex (a doubled or missed crossing) cannot invert a stretch.
    pub fn column_material(&self, x: f64, y: f64, z0: f64, z1: f64) -> Vec<(f64, f64)> {
        let mut zs = vec![z0, z1];
        self.for_each_overlapping(
            Vec3::new(x, y, f64::NEG_INFINITY),
            Vec3::new(x, y, f64::INFINITY),
            |t| {
                // Barycentric coordinates of (x, y) in the triangle's XY projection.
                let (a, b, c) = (t[0], t[1], t[2]);
                let det = (b.x - a.x) * (c.y - a.y) - (c.x - a.x) * (b.y - a.y);
                if det == 0.0 || !det.is_finite() {
                    return;
                }
                let l1 = ((x - a.x) * (c.y - a.y) - (c.x - a.x) * (y - a.y)) / det;
                let l2 = ((b.x - a.x) * (y - a.y) - (x - a.x) * (b.y - a.y)) / det;
                let l0 = 1.0 - l1 - l2;
                let eps = 1e-12;
                if l0 >= -eps && l1 >= -eps && l2 >= -eps {
                    let z = l0 * a.z + l1 * b.z + l2 * c.z;
                    if z > z0 && z < z1 {
                        zs.push(z);
                    }
                }
            },
        );
        zs.sort_by(f64::total_cmp);
        zs.dedup();
        let mut out: Vec<(f64, f64)> = Vec::new();
        for w in zs.windows(2) {
            if let [lo, hi] = *w
                && hi > lo
                && self.inside(Vec3::new(x, y, 0.5 * (lo + hi)))
            {
                match out.last_mut() {
                    Some(last) if last.1 == lo => last.1 = hi,
                    _ => out.push((lo, hi)),
                }
            }
        }
        out
    }

    /// The part's material along the horizontal line along X (`axis` 0) or Y (`axis` 1) through
    /// `p` (its coordinate along the line ignored), within `[lo, hi]` along it: as
    /// [`Bvh::column_material`], crossings in the projection normal to the line, each stretch
    /// decided by its midpoint.
    pub fn line_material(&self, axis: usize, p: [f64; 3], lo: f64, hi: f64) -> Vec<(f64, f64)> {
        // (along, across, up): the line runs along `along` at fixed `across` and `up = z`.
        let along = |v: Vec3| if axis == 0 { v.x } else { v.y };
        let across = |v: Vec3| if axis == 0 { v.y } else { v.x };
        let (q, zq) = (if axis == 0 { p[1] } else { p[0] }, p[2]);
        let point = |t: f64| {
            if axis == 0 {
                Vec3::new(t, q, zq)
            } else {
                Vec3::new(q, t, zq)
            }
        };
        let mut ts = vec![lo, hi];
        self.for_each_overlapping(point(f64::NEG_INFINITY), point(f64::INFINITY), |t| {
            let (a, b, c) = (t[0], t[1], t[2]);
            let (ax, ay, bx, by, cx, cy) = (across(a), a.z, across(b), b.z, across(c), c.z);
            let det = (bx - ax) * (cy - ay) - (cx - ax) * (by - ay);
            if det == 0.0 || !det.is_finite() {
                return;
            }
            let l1 = ((q - ax) * (cy - ay) - (cx - ax) * (zq - ay)) / det;
            let l2 = ((bx - ax) * (zq - ay) - (q - ax) * (by - ay)) / det;
            let l0 = 1.0 - l1 - l2;
            let eps = 1e-12;
            if l0 >= -eps && l1 >= -eps && l2 >= -eps {
                let v = l0 * along(a) + l1 * along(b) + l2 * along(c);
                if v > lo && v < hi {
                    ts.push(v);
                }
            }
        });
        ts.sort_by(f64::total_cmp);
        ts.dedup();
        let mut out: Vec<(f64, f64)> = Vec::new();
        for w in ts.windows(2) {
            if let [a, b] = *w
                && b > a
                && self.inside(point(0.5 * (a + b)))
            {
                match out.last_mut() {
                    Some(last) if last.1 == a => last.1 = b,
                    _ => out.push((a, b)),
                }
            }
        }
        out
    }

    pub fn triangle_count(&self) -> usize {
        self.tris.len()
    }
}

fn ray_hits_box(o: Vec3, inv: Vec3, min: Vec3, max: Vec3) -> bool {
    let slab = |o: f64, inv: f64, lo: f64, hi: f64| {
        let (a, b) = ((lo - o) * inv, (hi - o) * inv);
        (a.min(b), a.max(b))
    };
    let (x0, x1) = slab(o.x, inv.x, min.x, max.x);
    let (y0, y1) = slab(o.y, inv.y, min.y, max.y);
    let (z0, z1) = slab(o.z, inv.z, min.z, max.z);
    let t0 = x0.max(y0).max(z0).max(0.0);
    let t1 = x1.min(y1).min(z1);
    t0 <= t1
}

/// Möller–Trumbore, counting hits with `t > 0`.
fn ray_hits_triangle(o: Vec3, d: Vec3, t: &[Vec3; 3]) -> bool {
    let e1 = t[1] - t[0];
    let e2 = t[2] - t[0];
    let p = d.cross(e2);
    let det = e1.dot(p);
    if det == 0.0 || !det.is_finite() {
        return false;
    }
    let inv = 1.0 / det;
    let s = o - t[0];
    let u = s.dot(p) * inv;
    if !(0.0..=1.0).contains(&u) {
        return false;
    }
    let q = s.cross(e1);
    let v = d.dot(q) * inv;
    if v < 0.0 || u + v > 1.0 {
        return false;
    }
    e2.dot(q) * inv > 0.0
}

/// The point of triangle `t` closest to `p` (Ericson §5.1.5).
pub fn closest_on_triangle(p: Vec3, t: &[Vec3; 3]) -> Vec3 {
    let (a, b, c) = (t[0], t[1], t[2]);
    let ab = b - a;
    let ac = c - a;
    let ap = p - a;
    let d1 = ab.dot(ap);
    let d2 = ac.dot(ap);
    if d1 <= 0.0 && d2 <= 0.0 {
        return a;
    }
    let bp = p - b;
    let d3 = ab.dot(bp);
    let d4 = ac.dot(bp);
    if d3 >= 0.0 && d4 <= d3 {
        return b;
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        let den = d1 - d3;
        return if den > 0.0 { a + ab * (d1 / den) } else { a };
    }
    let cp = p - c;
    let d5 = ab.dot(cp);
    let d6 = ac.dot(cp);
    if d6 >= 0.0 && d5 <= d6 {
        return c;
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        let den = d2 - d6;
        return if den > 0.0 { a + ac * (d2 / den) } else { a };
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        let den = (d4 - d3) + (d5 - d6);
        return if den > 0.0 {
            b + (c - b) * ((d4 - d3) / den)
        } else {
            b
        };
    }
    let sum = va + vb + vc;
    if sum == 0.0 || !sum.is_finite() {
        // Degenerate (zero-area) triangle: nearest of its three edges.
        let seg = |a: Vec3, b: Vec3| {
            let ab = b - a;
            let l = ab.dot(ab);
            let s = if l > 0.0 {
                ((p - a).dot(ab) / l).clamp(0.0, 1.0)
            } else {
                0.0
            };
            a + ab * s
        };
        let cands = [seg(a, b), seg(b, c), seg(c, a)];
        let mut best = a;
        let mut bd = f64::INFINITY;
        for q in cands {
            let d = (q - p).dot(q - p);
            if d < bd {
                bd = d;
                best = q;
            }
        }
        return best;
    }
    let v = vb / sum;
    let w = vc / sum;
    a + ab * v + ac * w
}
