//! Drop-cutter tests: each contact type against closed forms, random points on five meshes
//! against an independent dense-sampling reference, the index against the linear scan, hostile
//! input and determinism.

use super::*;
use crate::Mesh;
use pathcraft_geom::m;

const FLAT: Cutter = Cutter::Flat { d: 6.0 };
const BALL: Cutter = Cutter::Ball { d: 6.0 };
const BULL: Cutter = Cutter::Bull { d: 6.0, r: 1.0 };
const CUTTERS: [Cutter; 3] = [FLAT, BALL, BULL];
/// The cone cutters (M5.14): a sharp 60° V-bit, a 90° chamfer mill with a 1 mm tip flat and a
/// 30° engraver with a 0.2 mm one.
const VBIT: Cutter = Cutter::Vbit {
    d: 6.0,
    angle: 60.0,
    tip_d: 0.0,
};
const CHAMFER: Cutter = Cutter::Chamfer {
    d: 6.0,
    angle: 90.0,
    tip_d: 1.0,
};
const ENGRAVER: Cutter = Cutter::Engraver {
    d: 3.0,
    angle: 30.0,
    tip_flat: 0.2,
};
const CONES: [Cutter; 3] = [VBIT, CHAMFER, ENGRAVER];
/// A twist drill (D151): a 118° point from a sharp tip.
const DRILL: Cutter = Cutter::Drill {
    d: 6.0,
    point_angle: 118.0,
};
/// Every cutter the drop-cutter models.
const ALL: [Cutter; 7] = [FLAT, BALL, BULL, VBIT, CHAMFER, ENGRAVER, DRILL];

fn v(x: f64, y: f64, z: f64) -> Vec3 {
    Vec3::new(x, y, z)
}

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }

    fn range(&mut self, lo: f64, hi: f64) -> f64 {
        lo + (hi - lo) * self.next()
    }
}

/// The lower envelope, written out here independently of `Cutter::profile`.
fn prof(c: &Cutter, rho: f64) -> f64 {
    let big_r = c.diameter() / 2.0;
    let rho = rho.clamp(0.0, big_r);
    match *c {
        Cutter::Flat { .. } => 0.0,
        Cutter::Ball { .. } => big_r - (big_r * big_r - rho * rho).max(0.0).sqrt(),
        Cutter::Bull { r, .. } => {
            let t = rho - (big_r - r);
            if t <= 0.0 {
                0.0
            } else {
                r - (r * r - t * t).max(0.0).sqrt()
            }
        }
        // The tip flat of radius a, then the flank at the half angle up to the body's radius.
        Cutter::Drill { point_angle, .. } => cone_prof(rho, 0.0, point_angle),
        Cutter::Vbit { angle, tip_d, .. } | Cutter::Chamfer { angle, tip_d, .. } => {
            cone_prof(rho, tip_d / 2.0, angle)
        }
        Cutter::Engraver {
            angle, tip_flat, ..
        } => cone_prof(rho, tip_flat / 2.0, angle),
        // The drop-cutter refuses it; never dropped in these tests.
        Cutter::ThreadMill { .. } => f64::NAN,
    }
}

/// A cone's lower envelope: 0 up to the tip flat's radius `a`, then rising by 1 / tan of half
/// the included angle.
fn cone_prof(rho: f64, a: f64, angle: f64) -> f64 {
    (rho - a).max(0.0) / m::tan(m::deg_to_rad(angle / 2.0))
}

fn index(mesh: &Mesh) -> Bvh {
    Bvh::new(mesh).unwrap()
}

fn drop(bvh: &Bvh, c: &Cutter, x: f64, y: f64) -> Option<Contact> {
    DropCutter::new(bvh, c, UnitVec3::Z)
        .unwrap()
        .drop_at(v(x, y, 0.0))
        .unwrap()
}

/// A mesh from quads (corners counter-clockwise), two triangles each.
fn quads(qs: &[[Vec3; 4]]) -> Mesh {
    let mut vs = Vec::new();
    let mut ts = Vec::new();
    for q in qs {
        let b = vs.len() as u32;
        vs.extend_from_slice(q);
        ts.push([b, b + 1, b + 2]);
        ts.push([b, b + 2, b + 3]);
    }
    Mesh::new(vs, ts).unwrap()
}

/// A height field `z(x, y)` over a grid of `n × n` cells on `[x0, x1] × [y0, y1]`, with the
/// interior vertices jittered in XY so that the triangles are irregular.
fn field(n: u32, x0: f64, x1: f64, y0: f64, y1: f64, z: impl Fn(f64, f64) -> f64) -> Mesh {
    let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
    let (dx, dy) = ((x1 - x0) / f64::from(n), (y1 - y0) / f64::from(n));
    let mut vs = Vec::new();
    for j in 0..=n {
        for i in 0..=n {
            let inner = i > 0 && i < n && j > 0 && j < n;
            let jx = if inner {
                rng.range(-0.3, 0.3) * dx
            } else {
                0.0
            };
            let jy = if inner {
                rng.range(-0.3, 0.3) * dy
            } else {
                0.0
            };
            let (x, y) = (x0 + f64::from(i) * dx + jx, y0 + f64::from(j) * dy + jy);
            vs.push(v(x, y, z(x, y)));
        }
    }
    let id = |i: u32, j: u32| j * (n + 1) + i;
    let mut ts = Vec::new();
    for j in 0..n {
        for i in 0..n {
            if (i + j) % 2 == 0 {
                ts.push([id(i, j), id(i + 1, j), id(i + 1, j + 1)]);
                ts.push([id(i, j), id(i + 1, j + 1), id(i, j + 1)]);
            } else {
                ts.push([id(i, j), id(i + 1, j), id(i, j + 1)]);
                ts.push([id(i + 1, j), id(i + 1, j + 1), id(i, j + 1)]);
            }
        }
    }
    Mesh::new(vs, ts).unwrap()
}

fn flat_plane() -> Mesh {
    field(10, 0.0, 20.0, 0.0, 20.0, |_, _| 1.5)
}

fn tilted_plane() -> Mesh {
    field(10, 0.0, 20.0, 0.0, 20.0, |x, y| 2.0 + 1.2 * x - 0.5 * y)
}

/// A hemisphere of radius 10 (lat-long, 12 rings of 32) on a square base plate at z = 0.
fn hemisphere() -> Mesh {
    let (big_r, rings, segs) = (10.0, 12u32, 32u32);
    let mut vs = vec![v(0.0, 0.0, big_r)];
    for i in 1..=rings {
        let phi = std::f64::consts::FRAC_PI_2 * f64::from(i) / f64::from(rings);
        for j in 0..segs {
            let th = 2.0 * std::f64::consts::PI * f64::from(j) / f64::from(segs);
            let (s, c) = (m::sin(phi), m::cos(phi));
            vs.push(v(big_r * s * m::cos(th), big_r * s * m::sin(th), big_r * c));
        }
    }
    let ring = |i: u32, j: u32| 1 + (i - 1) * segs + j % segs;
    let mut ts = Vec::new();
    for j in 0..segs {
        ts.push([0, ring(1, j), ring(1, j + 1)]);
    }
    for i in 1..rings {
        for j in 0..segs {
            ts.push([ring(i, j), ring(i + 1, j), ring(i + 1, j + 1)]);
            ts.push([ring(i, j), ring(i + 1, j + 1), ring(i, j + 1)]);
        }
    }
    // The plate: the equator joined to the four corners of a 30 mm square.
    let corner0 = vs.len() as u32;
    for (x, y) in [(15.0, 15.0), (-15.0, 15.0), (-15.0, -15.0), (15.0, -15.0)] {
        vs.push(v(x, y, 0.0));
    }
    for j in 0..segs {
        // Equator vertex j lies at angle 2πj/segs; corner k covers the quadrant around it.
        let k = (j * 4 / segs) % 4;
        let k1 = ((j + 1) * 4 / segs) % 4;
        ts.push([ring(rings, j), corner0 + k, ring(rings, j + 1)]);
        if k1 != k {
            ts.push([ring(rings, j + 1), corner0 + k, corner0 + k1]);
        }
    }
    Mesh::new(vs, ts).unwrap()
}

/// A roof along y: a sharp ridge at x = 0, z = 6, slopes of 1.2 down to the ground at |x| = 5,
/// and flat ground out to |x| = 9.
fn ridge() -> Mesh {
    let (y0, y1) = (0.0, 20.0);
    quads(&[
        [
            v(-9.0, y0, 0.0),
            v(-5.0, y0, 0.0),
            v(-5.0, y1, 0.0),
            v(-9.0, y1, 0.0),
        ],
        [
            v(-5.0, y0, 0.0),
            v(0.0, y0, 6.0),
            v(0.0, y1, 6.0),
            v(-5.0, y1, 0.0),
        ],
        [
            v(0.0, y0, 6.0),
            v(5.0, y0, 0.0),
            v(5.0, y1, 0.0),
            v(0.0, y1, 6.0),
        ],
        [
            v(5.0, y0, 0.0),
            v(9.0, y0, 0.0),
            v(9.0, y1, 0.0),
            v(5.0, y1, 0.0),
        ],
    ])
}

/// The corner of a pocket: floor z = 0 on [0, 12]², vertical walls 5 high along x = 0 and
/// y = 0, and the top face z = 5 outside them.
fn pocket_corner() -> Mesh {
    let (h, a, b) = (5.0, 12.0, -6.0);
    quads(&[
        [
            v(0.0, 0.0, 0.0),
            v(a, 0.0, 0.0),
            v(a, a, 0.0),
            v(0.0, a, 0.0),
        ],
        [
            v(0.0, 0.0, 0.0),
            v(0.0, a, 0.0),
            v(0.0, a, h),
            v(0.0, 0.0, h),
        ],
        [
            v(0.0, 0.0, 0.0),
            v(0.0, 0.0, h),
            v(a, 0.0, h),
            v(a, 0.0, 0.0),
        ],
        [v(b, 0.0, h), v(0.0, 0.0, h), v(0.0, a, h), v(b, a, h)],
        [v(b, b, h), v(a, b, h), v(a, 0.0, h), v(b, 0.0, h)],
    ])
}

fn meshes() -> Vec<(&'static str, Mesh)> {
    vec![
        ("flat plane", flat_plane()),
        ("tilted plane", tilted_plane()),
        ("hemisphere", hemisphere()),
        ("ridge", ridge()),
        ("pocket corner", pocket_corner()),
    ]
}

// ---- the dense-sampling reference -------------------------------------------------------------

/// `g` at a mesh point: its height minus the profile, `None` outside the cutter's disc.
fn g_at(c: &Cutter, cx: f64, cy: f64, p: Vec3) -> Option<f64> {
    let rho = ((p.x - cx) * (p.x - cx) + (p.y - cy) * (p.y - cy)).sqrt();
    (rho <= c.diameter() / 2.0).then(|| p.z - prof(c, rho))
}

/// Horizontal distance from (cx, cy) to the triangle's XY projection.
fn xy_distance(t: &[Vec3; 3], cx: f64, cy: f64) -> f64 {
    let q = Vec2::new(cx, cy);
    let p: Vec<Vec2> = t.iter().map(|p| Vec2::new(p.x, p.y)).collect();
    let area = (p[1] - p[0]).cross(p[2] - p[0]);
    if area != 0.0 {
        let s0 = (p[1] - q).cross(p[2] - q) / area;
        let s1 = (p[2] - q).cross(p[0] - q) / area;
        let s2 = (p[0] - q).cross(p[1] - q) / area;
        if s0 >= 0.0 && s1 >= 0.0 && s2 >= 0.0 {
            return 0.0;
        }
    }
    (0..3)
        .map(|k| {
            let (a, b) = (p[k], p[(k + 1) % 3]);
            let e = b - a;
            let l2 = e.dot(e);
            let t = if l2 == 0.0 {
                0.0
            } else {
                ((q - a).dot(e) / l2).clamp(0.0, 1.0)
            };
            (a + e * t - q).length()
        })
        .fold(f64::INFINITY, f64::min)
}

/// The reference cutter location: the largest `g` over dense samples of every triangle that
/// could matter: the corners; each edge where it lies inside the disc, at 0.05 mm; the face on a
/// 0.25 mm barycentric grid; then, for each edge and the face, a local search from the best
/// sample (resample a window around it, follow it while it moves, shrink the window when it
/// stays). Every sample is a point of the mesh, so the result never exceeds the exact answer.
/// It knows nothing of contact types or closed forms. `near`: skip triangles that cannot come
/// within `slack` of this height.
fn reference(mesh: &Mesh, c: &Cutter, cx: f64, cy: f64, near: Option<f64>) -> Option<f64> {
    let big_r = c.diameter() / 2.0;
    let slack = 0.02;
    let mut best: Option<f64> = None;
    let mut take = |z: Option<f64>| {
        if let Some(z) = z {
            best = Some(best.map_or(z, |b: f64| b.max(z)));
        }
    };
    for t in mesh.iter_triangles() {
        let dist = xy_distance(&t, cx, cy);
        if dist > big_r {
            continue;
        }
        let top = t[0].z.max(t[1].z).max(t[2].z);
        if near.is_some_and(|h| top - prof(c, dist) < h - slack) {
            continue;
        }
        let g = |p: Vec3| g_at(c, cx, cy, p);
        for p in t {
            take(g(p));
        }
        // Seeds for the face's local search, in barycentric (u, w): the corners and the best
        // point of each edge, so that a face whose part inside the disc is a sliver the grid
        // misses is still searched.
        let mut seeds: Vec<(f64, f64)> = vec![(0.0, 0.0), (1.0, 0.0), (0.0, 1.0)];
        for k in 0..3 {
            let (a, b) = (t[k], t[(k + 1) % 3]);
            // The edge's parameter range inside the disc, from the quadratic.
            let (ex, ey) = (b.x - a.x, b.y - a.y);
            let (wx, wy) = (a.x - cx, a.y - cy);
            let qa = ex * ex + ey * ey;
            let (lo, hi) = if qa == 0.0 {
                (0.0, 1.0)
            } else {
                let qb = 2.0 * (ex * wx + ey * wy);
                let qc = wx * wx + wy * wy - big_r * big_r;
                let disc = qb * qb - 4.0 * qa * qc;
                if disc < 0.0 {
                    continue;
                }
                let s = disc.sqrt();
                (
                    ((-qb - s) / (2.0 * qa)).max(0.0),
                    ((-qb + s) / (2.0 * qa)).min(1.0),
                )
            };
            if lo > hi {
                continue;
            }
            let len = (b - a).length() * (hi - lo);
            let n = ((len / 0.05).ceil() as usize).clamp(2, 4000);
            let mut bt = lo;
            let mut bz = f64::NEG_INFINITY;
            for i in 0..=n {
                let t = lo + (hi - lo) * i as f64 / n as f64;
                if let Some(z) = g(a + (b - a) * t) {
                    take(Some(z));
                    if z > bz {
                        (bt, bz) = (t, z);
                    }
                }
            }
            // Local search: resample a window around the best point, follow it while it moves,
            // shrink it when it stays.
            let mut half = (hi - lo) / n as f64;
            for _ in 0..400 {
                if half < 1e-9 {
                    break;
                }
                let centre = bt;
                for i in 0..=16 {
                    let t = (centre - half + 2.0 * half * f64::from(i) / 16.0).clamp(lo, hi);
                    if let Some(z) = g(a + (b - a) * t) {
                        take(Some(z));
                        if z > bz {
                            (bt, bz) = (t, z);
                        }
                    }
                }
                if (bt - centre).abs() < 0.5 * half {
                    half /= 4.0;
                }
            }
            seeds.push(match k {
                0 => (bt, 0.0),
                1 => (1.0 - bt, bt),
                _ => (0.0, 1.0 - bt),
            });
        }
        // The cutter's rim over the face (where a flat end mill's maximum lies when it is inside
        // the face): 360 directions, then a local search in the angle.
        let rim = |th: f64| -> Option<f64> {
            // Just inside the rim, so that rounding cannot put the sample outside the disc.
            let rr = big_r * (1.0 - 1e-12);
            let (x, y) = (cx + rr * m::cos(th), cy + rr * m::sin(th));
            let p: Vec<Vec2> = t.iter().map(|p| Vec2::new(p.x, p.y)).collect();
            let q = Vec2::new(x, y);
            let area = (p[1] - p[0]).cross(p[2] - p[0]);
            if area == 0.0 {
                return None;
            }
            let l0 = (p[1] - q).cross(p[2] - q) / area;
            let l1 = (p[2] - q).cross(p[0] - q) / area;
            let l2 = (p[0] - q).cross(p[1] - q) / area;
            if l0 < 0.0 || l1 < 0.0 || l2 < 0.0 {
                return None;
            }
            g(t[0] * l0 + t[1] * l1 + t[2] * l2)
        };
        let tau = 2.0 * std::f64::consts::PI;
        let mut best_th = None;
        let mut bz = f64::NEG_INFINITY;
        for i in 0..360 {
            let th = tau * f64::from(i) / 360.0;
            if let Some(z) = rim(th) {
                take(Some(z));
                if z > bz {
                    (best_th, bz) = (Some(th), z);
                }
            }
        }
        if let Some(mut bt) = best_th {
            let mut half = tau / 360.0;
            for _ in 0..400 {
                if half < 1e-9 {
                    break;
                }
                let centre = bt;
                for i in 0..=16 {
                    let th = centre - half + 2.0 * half * f64::from(i) / 16.0;
                    if let Some(z) = rim(th) {
                        take(Some(z));
                        if z > bz {
                            (bt, bz) = (th, z);
                        }
                    }
                }
                if (bt - centre).abs() < 0.5 * half {
                    half /= 4.0;
                }
            }
        }
        // The face, in barycentric (u, w): p = t0 + u (t1 − t0) + w (t2 − t0).
        let longest = (t[1] - t[0])
            .length()
            .max((t[2] - t[1]).length())
            .max((t[0] - t[2]).length());
        let n = ((longest / 0.25).ceil() as usize).clamp(1, 400);
        let at = |u: f64, w: f64| t[0] + (t[1] - t[0]) * u + (t[2] - t[0]) * w;
        let mut bu = None;
        let mut bz = f64::NEG_INFINITY;
        for i in 0..=n {
            for j in 0..=(n - i) {
                let (u, w) = (i as f64 / n as f64, j as f64 / n as f64);
                if let Some(z) = g(at(u, w)) {
                    take(Some(z));
                    if z > bz {
                        (bu, bz) = (Some((u, w)), z);
                    }
                }
            }
        }
        seeds.extend(bu);
        // The two best seeds (a feasible one first).
        let key = |s: &(f64, f64)| g(at(s.0, s.1)).unwrap_or(f64::NEG_INFINITY);
        seeds.sort_by(|a, b| key(b).total_cmp(&key(a)));
        seeds.truncate(2);
        for (mut u0, mut w0) in seeds {
            let Some(mut bz) = g(at(u0, w0)) else {
                continue;
            };
            let mut half = 1.0 / n as f64;
            for _ in 0..400 {
                if half < 1e-8 {
                    break;
                }
                let (cu, cw) = (u0, w0);
                let k = 4;
                for i in 0..=k {
                    for j in 0..=k {
                        let u = cu - half + 2.0 * half * f64::from(i) / f64::from(k);
                        let w = cw - half + 2.0 * half * f64::from(j) / f64::from(k);
                        if u < 0.0 || w < 0.0 || u + w > 1.0 {
                            continue;
                        }
                        if let Some(z) = g(at(u, w)) {
                            take(Some(z));
                            if z > bz {
                                (u0, w0, bz) = (u, w, z);
                            }
                        }
                    }
                }
                if (u0 - cu).abs().max((w0 - cw).abs()) < 0.5 * half {
                    half /= 3.0;
                }
            }
        }
    }
    best
}

/// The contact is a real point of the reported triangle, within the cutter's reach, and the
/// tip holds the cutter exactly on it: `point.z = tip.z + profile(ρ)`, the tip above that by at
/// most the edge solve's tolerance.
fn check_certificate(mesh: &Mesh, c: &Cutter, k: &Contact, what: &str) {
    let t = mesh.triangle(k.triangle).unwrap();
    let p = k.point;
    let scale = 1e-9 * (1.0 + p.x.abs() + p.y.abs() + p.z.abs());
    match k.kind {
        ContactKind::Vertex(i) => assert_eq!(p, t[usize::from(i)], "{what}"),
        ContactKind::Edge(i) => {
            let (a, b) = (t[usize::from(i)], t[(usize::from(i) + 1) % 3]);
            let e = b - a;
            let s = (p - a).dot(e) / e.dot(e);
            assert!((-1e-12..=1.0 + 1e-12).contains(&s), "{what}: {s}");
            assert!(((a + e * s) - p).length() <= scale, "{what}");
        }
        ContactKind::Facet => {
            let n = (t[1] - t[0]).cross(t[2] - t[0]);
            let n = n * (1.0 / n.length());
            assert!((p - t[0]).dot(n).abs() <= scale, "{what}");
            assert!(xy_distance(&t, p.x, p.y) <= scale, "{what}");
        }
    }
    let big_r = c.diameter() / 2.0;
    let rho = Vec2::new(p.x - k.tip.x, p.y - k.tip.y).length();
    assert!(rho <= big_r + 1e-9, "{what}: rho {rho}");
    let gap = k.tip.z - (p.z - prof(c, rho));
    assert!(
        (-1e-6..=EDGE_SOLVE_TOL + 1e-6).contains(&gap),
        "{what}: the tip is {gap} off its contact"
    );
}

// ---- contact types against closed forms -----------------------------------------------------

#[test]
fn facet_contact_on_tilted_planes() {
    for (gx, gy) in [(0.0, 0.0), (0.3, 0.0), (0.4, -0.7), (-2.0, 1.5), (5.0, 3.0)] {
        let z = |x: f64, y: f64| 3.0 + gx * x + gy * y;
        let s = 100.0;
        let mesh = quads(&[[
            v(-s, -s, z(-s, -s)),
            v(s, -s, z(s, -s)),
            v(s, s, z(s, s)),
            v(-s, s, z(-s, s)),
        ]]);
        let bvh = index(&mesh);
        let gr = (gx * gx + gy * gy).sqrt();
        let lift = (1.0 + gr * gr).sqrt() - 1.0;
        for c in CUTTERS {
            let (big_r, r) = (c.diameter() / 2.0, c.corner_radius().unwrap());
            let expect = (big_r - r) * gr + r * lift;
            for (x, y) in [(10.0, 20.0), (-30.0, 5.0), (40.0, -40.0)] {
                let k = drop(&bvh, &c, x, y).unwrap();
                let want = z(x, y) + expect;
                assert!(
                    (k.tip.z - want).abs() <= 1e-9 * (1.0 + want.abs()),
                    "{c:?} slope ({gx}, {gy}) at ({x}, {y}): {} vs {want}",
                    k.tip.z
                );
                assert_eq!(k.tip.x, x);
                assert_eq!(k.tip.y, y);
                if (x - y).abs() > 2.0 * big_r {
                    // Away from the diagonal the contact is inside one facet.
                    assert_eq!(k.kind, ContactKind::Facet, "{c:?} ({gx}, {gy}) ({x}, {y})");
                }
                check_certificate(&mesh, &c, &k, "tilted");
            }
        }
    }
}

#[test]
fn vertex_contact_is_the_profile_below_a_spike() {
    // A needle: one corner high above two close ones, so the top corner holds the cutter.
    let mesh = Mesh::new(
        vec![v(0.0, 0.0, 10.0), v(0.001, 0.0, 0.0), v(0.0, 0.001, 0.0)],
        vec![[0, 1, 2]],
    )
    .unwrap();
    let bvh = index(&mesh);
    for c in CUTTERS {
        for rho in [0.0, 0.5, 1.5, 2.0, 2.5, 2.9, 3.0] {
            for (dx, dy) in [(-0.6, -0.8), (-1.0, 0.0), (0.0, -1.0)] {
                let k = drop(&bvh, &c, dx * rho, dy * rho).unwrap();
                let want = 10.0 - c.profile(rho.min(3.0)).unwrap();
                let err = k.tip.z - want;
                if c == BULL && k.kind != ContactKind::Vertex(0) {
                    // The bull-nose edge solve's bound may top the corner by its tolerance; the
                    // contact then lies at the corner, on an edge from it.
                    assert!((0.0..=EDGE_SOLVE_TOL).contains(&err), "rho {rho}: {err}");
                    assert!(matches!(k.kind, ContactKind::Edge(0 | 2)), "{:?}", k.kind);
                    assert!((k.point - v(0.0, 0.0, 10.0)).length() <= 1e-6, "rho {rho}");
                } else {
                    assert!(err.abs() <= 1e-9, "{c:?} rho {rho}: {}", k.tip.z);
                    assert_eq!(k.kind, ContactKind::Vertex(0), "{c:?} rho {rho}");
                    assert_eq!(k.point, v(0.0, 0.0, 10.0));
                }
            }
        }
        // Beyond the radius nothing is touched.
        assert_eq!(drop(&bvh, &c, -3.01, 0.0), None, "{c:?}");
    }
}

#[test]
fn edge_contact_on_a_level_ridge() {
    let mesh = ridge();
    let bvh = index(&mesh);
    // The ridge holds the cutter while the facet contact would lie beyond it: up to R·s for a
    // ball, (R − r) + r·s for a bull-nose and R for a flat end mill (s = 1.2 / √2.44).
    for d in [0.0, 0.5, 1.0, 1.9, 2.2] {
        for c in CUTTERS {
            let k = drop(&bvh, &c, d, 7.3).unwrap();
            let want = 6.0 - prof(&c, d);
            let err = k.tip.z - want;
            assert!(
                (-1e-9..=EDGE_SOLVE_TOL + 1e-9).contains(&err),
                "{c:?} d {d}: {}",
                k.tip.z
            );
            assert!(
                matches!(k.kind, ContactKind::Edge(_) | ContactKind::Vertex(_))
                    || (d == 0.0 && k.point.x == 0.0),
                "{c:?} d {d}: {:?}",
                k.kind
            );
            check_certificate(&mesh, &c, &k, "ridge");
        }
    }
    // Farther out, the facet: a ball at d = 2.6 touches the slope R·s = 2.305 towards the ridge.
    let k = drop(&bvh, &BALL, 2.6, 7.3).unwrap();
    assert_eq!(k.kind, ContactKind::Facet);
    let want = 6.0 - 1.2 * 2.6 + 3.0 * ((1.0f64 + 1.44).sqrt() - 1.0);
    assert!((k.tip.z - want).abs() <= 1e-9, "{} vs {want}", k.tip.z);
}

/// A rising ridge along y (z = 6 + 0.3 y at x = 0) with steep sides.
fn rising_ridge() -> Mesh {
    let z = |x: f64, y: f64| 6.0 + 0.3 * y - 4.0 * x.abs();
    let q = |x0: f64, x1: f64| {
        [
            v(x0, -20.0, z(x0, -20.0)),
            v(x1, -20.0, z(x1, -20.0)),
            v(x1, 20.0, z(x1, 20.0)),
            v(x0, 20.0, z(x0, 20.0)),
        ]
    };
    quads(&[q(-2.0, 0.0), q(0.0, 2.0)])
}

#[test]
fn edge_contact_on_a_rising_ridge() {
    let mesh = rising_ridge();
    let bvh = index(&mesh);
    let m_slope: f64 = 0.3;
    for d in [0.0, 0.4, 1.1, 2.0, 2.5] {
        let (x, y) = (d, 1.7);
        // Flat: the rim crosses the ridge uphill at y + √(R² − d²).
        let k = drop(&bvh, &FLAT, x, y).unwrap();
        let want = 6.0 + m_slope * (y + (9.0 - d * d).sqrt());
        assert!(
            (k.tip.z - want).abs() <= 1e-9,
            "flat d {d}: {} vs {want}",
            k.tip.z
        );
        assert!(matches!(k.kind, ContactKind::Edge(_)), "flat d {d}");
        // Ball: the sphere's cross-section of radius √(R² − d²) on the line of slope m.
        let k = drop(&bvh, &BALL, x, y).unwrap();
        let want =
            6.0 + m_slope * y + (9.0 - d * d).sqrt() * (1.0 + m_slope * m_slope).sqrt() - 3.0;
        assert!(
            (k.tip.z - want).abs() <= 1e-9,
            "ball d {d}: {} vs {want}",
            k.tip.z
        );
        assert!(
            matches!(k.kind, ContactKind::Edge(_)),
            "ball d {d}: {:?}",
            k.kind
        );
        check_certificate(&mesh, &BALL, &k, "ball");
    }
}

/// The maximum of `g` along a segment: 20 000 samples, then local resampling around the best
/// one down to 1e-13 of the segment.
fn segment_max(c: &Cutter, cx: f64, cy: f64, a: Vec3, b: Vec3) -> Option<f64> {
    let g = |t: f64| g_at(c, cx, cy, a + (b - a) * t);
    let mut best: Option<(f64, f64)> = None;
    let n = 20_000;
    for i in 0..=n {
        let t = i as f64 / n as f64;
        if let Some(z) = g(t)
            && best.is_none_or(|(_, bz)| z > bz)
        {
            best = Some((t, z));
        }
    }
    let (mut bt, mut bz) = best?;
    let mut half = 1.0 / n as f64;
    while half > 1e-13 {
        for i in 0..=40 {
            let t = (bt - half + 2.0 * half * f64::from(i) / 40.0).clamp(0.0, 1.0);
            if let Some(z) = g(t)
                && z > bz
            {
                (bt, bz) = (t, z);
            }
        }
        half /= 10.0;
    }
    Some(bz)
}

#[test]
fn bull_nose_edge_solve_meets_its_tolerance() {
    // Random segments (as degenerate triangles, so only the edges and ends count) of every
    // slope, passing the axis at every distance, for a range of bull-nose shapes.
    let mut rng = Rng(0x1234_5678_9abc_def1);
    let mut worst: f64 = 0.0;
    let mut edges = 0;
    for _ in 0..1500 {
        let d = rng.range(2.0, 16.0);
        let r = rng.range(0.05, 0.49) * d;
        let c = Cutter::Bull { d, r };
        let big_r = d / 2.0;
        let a = v(
            rng.range(-1.5, 1.5) * big_r,
            rng.range(-1.5, 1.5) * big_r,
            rng.range(-5.0, 5.0),
        );
        let b = v(
            rng.range(-1.5, 1.5) * big_r,
            rng.range(-1.5, 1.5) * big_r,
            rng.range(-5.0, 5.0),
        );
        let mesh = Mesh::new(vec![a, b], vec![[0, 1, 1]]).unwrap();
        let bvh = index(&mesh);
        let got = drop(&bvh, &c, 0.0, 0.0);
        let want = segment_max(&c, 0.0, 0.0, a, b);
        match (got, want) {
            (None, None) => {}
            (Some(k), Some(w)) => {
                let err = k.tip.z - w;
                assert!(
                    (-1e-9..=EDGE_SOLVE_TOL + 1e-9).contains(&err),
                    "{c:?} {a} {b}: {} vs {w} ({err})",
                    k.tip.z
                );
                worst = worst.max(err.abs());
                if matches!(k.kind, ContactKind::Edge(_)) {
                    edges += 1;
                }
            }
            (got, want) => panic!("{c:?} {a} {b}: {got:?} vs {want:?}"),
        }
    }
    assert!(edges > 500, "only {edges} edge contacts");
    assert!(worst <= EDGE_SOLVE_TOL + 1e-9, "worst {worst}");
}

#[test]
fn concave_maximiser_bounds_its_answer() {
    type Case<'a> = (&'a dyn Fn(f64) -> f64, f64, f64, f64);
    let cases: [Case; 5] = [
        (&|t| -(t - 0.3) * (t - 0.3), 0.0, 1.0, 0.0),
        (&|t| 2.0 * t, 0.0, 1.0, 2.0),
        (&|t| -3.0 * t, 0.25, 1.0, -0.75),
        // A rim, infinitely steep at t = 1: the maximum √2 − 1 lies at t = 1/√2.
        (
            &|t| t - (1.0 - (1.0 - t * t).max(0.0).sqrt()),
            0.0,
            1.0,
            2f64.sqrt() - 1.0,
        ),
        (&|_| 4.0, 0.0, 1.0, 4.0),
    ];
    for (f, lo, hi, max) in cases {
        let (t, upper) = max_concave(lo, hi, |t| Ok(f(t))).unwrap();
        assert!((lo..=hi).contains(&t));
        assert!(f(t) <= max + 1e-15);
        assert!(upper >= max - 1e-15, "{upper} < {max}");
        assert!(upper <= max + EDGE_SOLVE_TOL, "{upper} vs {max}");
    }
    // A single point.
    assert_eq!(max_concave(0.5, 0.5, Ok).unwrap(), (0.5, 0.5));
}

// ---- random points on five meshes against the reference -------------------------------------

/// 2000 random points over mesh `mi` of `meshes()` (its box grown by 2 mm), each with the
/// three cutters: the drop-cutter never lies below a sample of the mesh (no gouge), lies within
/// 0.005 mm of the reference (the roadmap's M3 exit criterion, 10⁴ points over the five
/// meshes), and its contact is a real point of the mesh that holds the cutter there.
fn random_points_on(mi: usize) {
    let (name, mesh) = meshes().swap_remove(mi);
    let bvh = index(&mesh);
    let bb = mesh.bbox();
    let mut rng = Rng(0xdead_beef_0bad_f00d ^ (mi as u64 + 1));
    let pts: Vec<Vec3> = (0..2000)
        .map(|_| {
            v(
                rng.range(bb.min.x - 2.0, bb.max.x + 2.0),
                rng.range(bb.min.y - 2.0, bb.max.y + 2.0),
                0.0,
            )
        })
        .collect();
    let mut worst = [0.0f64; ALL.len()];
    for (ci, c) in ALL.iter().enumerate() {
        let dc = DropCutter::new(&bvh, c, UnitVec3::Z).unwrap();
        let got = dc.drop_many(&pts).unwrap();
        for (p, k) in pts.iter().zip(&got) {
            let want = reference(&mesh, c, p.x, p.y, k.map(|k| k.tip.z));
            match (k, want) {
                (None, None) => {}
                (Some(k), Some(w)) => {
                    let what = format!("{name}, {c:?} at ({}, {})", p.x, p.y);
                    assert!(k.tip.z >= w - 1e-9, "{what}: {} below {w}", k.tip.z);
                    // The reference samples the mesh, so it lies at or below the exact answer
                    // by its sampling error, which grows with the profile's slope: a cone's
                    // flank (up to 3.7 per mm for the 30° engraver) needs the looser bound. The
                    // certificate below shows the answer is a real contact, so it is never
                    // above the exact one.
                    let tol = if c.included_angle().is_some() || matches!(c, Cutter::Drill { .. }) {
                        0.02
                    } else {
                        0.005
                    };
                    assert!(k.tip.z - w <= tol, "{what}: {} vs {w}", k.tip.z);
                    check_certificate(&mesh, c, k, &what);
                    worst[ci] = worst[ci].max(k.tip.z - w);
                }
                (k, w) => panic!("{name}, {c:?} at {p}: {k:?} vs {w:?}"),
            }
        }
    }
    eprintln!(
        "{name}: largest CL - reference (flat, ball, bull, V-bit, chamfer, engraver, drill): \
         {worst:?}"
    );
}

#[test]
fn random_points_on_a_flat_plane() {
    random_points_on(0);
}

#[test]
fn random_points_on_a_tilted_plane() {
    random_points_on(1);
}

#[test]
fn random_points_on_a_hemisphere() {
    random_points_on(2);
}

#[test]
fn random_points_on_a_ridge() {
    random_points_on(3);
}

#[test]
fn random_points_in_a_pocket_corner() {
    random_points_on(4);
}

#[test]
fn the_index_and_the_linear_scan_agree_exactly() {
    for (mi, (name, mesh)) in meshes().iter().enumerate() {
        let bvh = index(mesh);
        let bb = mesh.bbox();
        let mut rng = Rng(0x0123_4567_89ab_cdef ^ (mi as u64 + 7));
        for c in ALL {
            let dc = DropCutter::new(&bvh, &c, UnitVec3::Z).unwrap();
            for _ in 0..1000 {
                let p = v(
                    rng.range(bb.min.x - 4.0, bb.max.x + 4.0),
                    rng.range(bb.min.y - 4.0, bb.max.y + 4.0),
                    0.0,
                );
                assert_eq!(
                    dc.drop_at(p).unwrap(),
                    dc.drop_at_linear(p).unwrap(),
                    "{name} {c:?} {p}"
                );
            }
            // Vertices, where many triangles tie.
            for &p in mesh.vertices().iter().step_by(3) {
                assert_eq!(
                    dc.drop_at(p).unwrap(),
                    dc.drop_at_linear(p).unwrap(),
                    "{name} {c:?} {p}"
                );
            }
        }
    }
}

// ---- hostile input --------------------------------------------------------------------------

/// Every unit axis builds a drop-cutter (M7.9, `axis_tests`); feeding it along a segment is
/// +Z only, and any other axis is `unsupported_axis_mode` there, never treated as +Z.
#[test]
fn other_tool_axes_are_unsupported_along_a_segment() {
    let mesh = flat_plane();
    let bvh = index(&mesh);
    for axis in [
        UnitVec3::X,
        -UnitVec3::Z,
        UnitVec3::new(v(0.0, 0.1, 1.0)).unwrap(),
        UnitVec3::new(v(1e-12, 0.0, 1.0)).unwrap(),
    ] {
        let dc = DropCutter::new(&bvh, &BALL, axis).unwrap();
        let e = dc
            .above_along(Vec2::new(0.0, 0.0), Vec2::new(1.0, 0.0), 0.0)
            .unwrap_err();
        assert_eq!(e.code(), "unsupported_axis_mode", "{axis:?}");
        assert!(e.to_string().contains("+Z"));
    }
}

#[test]
fn invalid_cutters_are_errors() {
    let mesh = flat_plane();
    let bvh = index(&mesh);
    for c in [
        Cutter::Flat { d: 0.0 },
        Cutter::Flat { d: -6.0 },
        Cutter::Flat { d: f64::NAN },
        Cutter::Ball { d: f64::INFINITY },
        Cutter::Ball { d: 3e9 },
        Cutter::Bull { d: 6.0, r: 0.0 },
        Cutter::Bull { d: 6.0, r: 3.0 },
        Cutter::Bull { d: 6.0, r: -1.0 },
        Cutter::Bull {
            d: 6.0,
            r: f64::NAN,
        },
        Cutter::Bull {
            d: f64::NAN,
            r: 1.0,
        },
    ] {
        let e = DropCutter::new(&bvh, &c, UnitVec3::Z).unwrap_err();
        assert!(matches!(e, DropError::InvalidCutter { .. }), "{c:?}");
        assert_eq!(e.code(), "invalid_value");
    }
    // A cone that is none: an angle of 0 or 180°, a tip flat as wide as the body.
    for c in [
        Cutter::Vbit {
            d: 6.0,
            angle: 0.0,
            tip_d: 0.0,
        },
        Cutter::Vbit {
            d: 6.0,
            angle: 180.0,
            tip_d: 0.0,
        },
        Cutter::Chamfer {
            d: 6.0,
            angle: 90.0,
            tip_d: 6.0,
        },
        Cutter::Engraver {
            d: 3.0,
            angle: f64::NAN,
            tip_flat: 0.2,
        },
        Cutter::Engraver {
            d: 3.0,
            angle: 30.0,
            tip_flat: -0.2,
        },
    ] {
        let e = DropCutter::new(&bvh, &c, UnitVec3::Z).unwrap_err();
        assert!(matches!(e, DropError::InvalidCutter { .. }), "{c:?}: {e:?}");
        assert_eq!(e.code(), "invalid_value");
    }
    // The cone kinds are modelled (M5.14), never dropped as a flat.
    for c in CONES {
        DropCutter::new(&bvh, &c, UnitVec3::Z).unwrap();
    }
    // A thread mill's neck is narrower than its teeth (M5.43): no drop models it.
    let mill = Cutter::ThreadMill {
        d: 4.8,
        form_angle: 60.0,
        crest_flat: Some(0.125),
        crest_r: None,
        teeth: 1,
        pitch: None,
        neck_d: 3.4,
        neck_len: 12.0,
    };
    let e = DropCutter::new(&bvh, &mill, UnitVec3::Z).unwrap_err();
    assert_eq!(
        e,
        DropError::UnsupportedCutter {
            kind: "thread mill"
        }
    );
    assert_eq!(e.code(), "unsupported");
}

#[test]
fn bad_query_points_are_errors() {
    let mesh = flat_plane();
    let bvh = index(&mesh);
    let dc = DropCutter::new(&bvh, &FLAT, UnitVec3::Z).unwrap();
    for p in [
        v(f64::NAN, 0.0, 0.0),
        v(0.0, f64::INFINITY, 0.0),
        v(0.0, 0.0, f64::NAN),
        v(2e9, 0.0, 0.0),
        v(0.0, -f64::MAX, 0.0),
    ] {
        assert_eq!(dc.drop_at(p), Err(DropError::BadPoint { index: 0 }), "{p}");
    }
    let e = dc
        .drop_many(&[v(1.0, 1.0, 0.0), v(2.0, 2.0, 0.0), v(f64::NAN, 2.0, 0.0)])
        .unwrap_err();
    assert_eq!(e, DropError::BadPoint { index: 2 });
    assert_eq!(e.code(), "invalid_value");
    assert!(e.to_string().contains("point 2"));
    // Far away but within range: no contact.
    assert_eq!(dc.drop_at(v(1e8, -1e8, 0.0)), Ok(None));
    assert_eq!(dc.drop_many(&[]), Ok(vec![]));
}

#[test]
fn degenerate_and_vertical_triangles_are_handled() {
    // Repeated corners, collinear corners, a vertical wall and a vertical sliver: no facet
    // contact exists, the edges and corners carry every contact.
    let mesh = Mesh::new(
        vec![
            v(0.0, 0.0, 1.0),
            v(4.0, 0.0, 3.0),
            v(8.0, 0.0, 2.0),
            v(0.0, 5.0, 0.0),
            v(6.0, 5.0, 0.0),
            v(6.0, 5.0, 4.0),
            v(3.0, -4.0, 7.0),
        ],
        vec![
            [0, 0, 0],
            [0, 1, 2],
            [3, 4, 5],
            [6, 6, 1],
            [3, 3, 4],
            [4, 5, 5],
        ],
    )
    .unwrap();
    assert!(mesh.degenerate_count() >= 4);
    let bvh = index(&mesh);
    let mut rng = Rng(77);
    for c in ALL {
        let dc = DropCutter::new(&bvh, &c, UnitVec3::Z).unwrap();
        for _ in 0..2000 {
            let p = v(rng.range(-4.0, 12.0), rng.range(-8.0, 9.0), 0.0);
            let got = dc.drop_at(p).unwrap();
            let want = reference(&mesh, &c, p.x, p.y, None);
            match (got, want) {
                (None, None) => {}
                (Some(k), Some(w)) => {
                    assert!(k.tip.z.is_finite());
                    assert!(k.kind != ContactKind::Facet, "{c:?} {p}");
                    // The reference's edge samples undersample a cone's steep flank more
                    // (`random_points_on`); the certificate bounds the answer from above.
                    let tol = if c.included_angle().is_some() || matches!(c, Cutter::Drill { .. }) {
                        0.02
                    } else {
                        0.005
                    };
                    assert!(
                        k.tip.z >= w - 1e-9 && k.tip.z - w <= tol,
                        "{c:?} {p}: {} vs {w}",
                        k.tip.z
                    );
                    check_certificate(&mesh, &c, &k, "degenerate");
                }
                (k, w) => panic!("{c:?} {p}: {k:?} vs {w:?}"),
            }
        }
    }
}

#[test]
fn coordinates_near_the_cap_stay_finite() {
    // A large flat triangle far from the origin, and a big cutter: no overflow.
    let big = 9e8;
    let mesh = Mesh::new(
        vec![v(big, big, -big), v(-big, big, big), v(big, -big, big)],
        vec![[0, 1, 2]],
    )
    .unwrap();
    let bvh = index(&mesh);
    for c in [
        Cutter::Flat { d: 1e9 },
        Cutter::Ball { d: 1e9 },
        Cutter::Bull { d: 1e9, r: 1e8 },
        BALL,
    ] {
        let dc = DropCutter::new(&bvh, &c, UnitVec3::Z).unwrap();
        for p in [v(big, big, 0.0), v(0.0, 0.0, 0.0), v(-big, -big, 0.0)] {
            if let Some(k) = dc.drop_at(p).unwrap() {
                assert!(k.tip.is_finite() && k.point.is_finite(), "{c:?} {p}");
            }
        }
    }
}

// ---- determinism ----------------------------------------------------------------------------

#[test]
fn results_are_deterministic_and_independent_of_triangle_order() {
    let mesh = hemisphere();
    // The same triangles in reverse order.
    let mut ts = mesh.triangles().to_vec();
    ts.reverse();
    let reversed = Mesh::new(mesh.vertices().to_vec(), ts).unwrap();
    let (a, b) = (index(&mesh), index(&reversed));
    let mut rng = Rng(5);
    let pts: Vec<Vec3> = (0..2000)
        .map(|_| v(rng.range(-16.0, 16.0), rng.range(-16.0, 16.0), 0.0))
        .collect();
    for c in CUTTERS {
        let first = DropCutter::new(&a, &c, UnitVec3::Z)
            .unwrap()
            .drop_many(&pts)
            .unwrap();
        let again = DropCutter::new(&index(&mesh), &c, UnitVec3::Z)
            .unwrap()
            .drop_many(&pts)
            .unwrap();
        assert_eq!(first, again);
        let other = DropCutter::new(&b, &c, UnitVec3::Z)
            .unwrap()
            .drop_many(&pts)
            .unwrap();
        for (x, y) in first.iter().zip(&other) {
            let bits = |k: &Option<Contact>| k.map(|k| k.tip.z.to_bits());
            assert_eq!(bits(x), bits(y), "{c:?}");
        }
    }
}

// ---- cone cutters (M5.14) -------------------------------------------------------------------

/// On a plane rising `m` per mm, a cone touches at its tip flat's edge while the plane is no
/// steeper than its flank (m ≤ 1 / tan θ), else at its rim: the tip lies `m a` below the plane
/// under the axis, or `m R − (R − a) / tan θ`; the two are equal at m = 1 / tan θ, so the
/// height is continuous as the slope passes the flank's.
#[test]
fn a_cone_on_a_plane_touches_at_its_tip_flat_or_its_rim() {
    for c in CONES {
        let (a, angle) = match c {
            Cutter::Vbit { angle, tip_d, .. } | Cutter::Chamfer { angle, tip_d, .. } => {
                (tip_d / 2.0, angle)
            }
            Cutter::Engraver {
                angle, tip_flat, ..
            } => (tip_flat / 2.0, angle),
            _ => continue,
        };
        let big_r = c.diameter() / 2.0;
        let rise = 1.0 / m::tan(m::deg_to_rad(angle / 2.0));
        let mut last: Option<f64> = None;
        // Slopes across the flank's, finely around it.
        let slopes: Vec<f64> = (0..=400).map(|k| rise * (0.5 + k as f64 / 400.0)).collect();
        for gx in slopes {
            let z = |x: f64| 3.0 + gx * x;
            let s = 100.0;
            let mesh = quads(&[[
                v(-s, -s, z(-s)),
                v(s, -s, z(s)),
                v(s, s, z(s)),
                v(-s, s, z(-s)),
            ]]);
            let bvh = index(&mesh);
            let k = drop(&bvh, &c, 10.0, 20.0).unwrap();
            let want = if gx <= rise {
                z(10.0) + gx * a
            } else {
                z(10.0) + gx * big_r - (big_r - a) * rise
            };
            assert!(
                (k.tip.z - want).abs() <= 1e-9 * (1.0 + want.abs()),
                "{c:?} slope {gx}: {} vs {want}",
                k.tip.z
            );
            check_certificate(&mesh, &c, &k, "cone on a plane");
            // Continuous in the slope: the tip's height above the plane under the axis moves
            // by at most the slope step times the rim radius.
            let above = k.tip.z - z(10.0);
            if let Some(l) = last {
                assert!(
                    (above - l).abs() <= rise / 400.0 * big_r + 1e-9,
                    "{c:?} {gx}"
                );
            }
            last = Some(above);
        }
    }
}

/// Below a spike, a cone's tip lies at the spike's height while the spike is within the tip
/// flat, then lower by the flank: continuous where the tip flat ends (ρ = a), and nowhere
/// steeper than the flank.
#[test]
fn a_cone_below_a_spike_is_continuous_where_its_tip_flat_ends() {
    let mesh = Mesh::new(
        vec![v(0.0, 0.0, 5.0), v(-20.0, -20.0, 0.0), v(20.0, -20.0, 0.0)],
        vec![[0, 1, 2]],
    )
    .unwrap();
    let bvh = index(&mesh);
    for c in CONES {
        let big_r = c.diameter() / 2.0;
        let mut last: Option<f64> = None;
        for k in 0..=2000 {
            // Along +Y, away from the triangle (it lies at y ≤ 0): the spike is the contact.
            let y = big_r * 0.999 * k as f64 / 2000.0;
            let got = drop(&bvh, &c, 0.0, y).unwrap();
            let want = 5.0 - prof(&c, y);
            // The spike's edges are solved by golden-section search, within its tolerance
            // above the exact height.
            assert!(
                (got.tip.z - want).abs() <= EDGE_SOLVE_TOL + 1e-9,
                "{c:?} at {y}: {} vs {want}",
                got.tip.z
            );
            if let Some(l) = last {
                let step = big_r * 0.999 / 2000.0;
                let rise = prof(&c, big_r) / big_r;
                assert!(l - got.tip.z <= step * rise * 2.0 + 1e-9, "{c:?} at {y}");
            }
            last = Some(got.tip.z);
        }
    }
}

/// The brute-force cone location over one triangle: the largest `g = p.z − profile(ρ)` over
/// the triangle's points within the disc, found without contact cases. Along each ray from the
/// axis the plane's height is linear and the profile piecewise linear (flat to the tip flat's
/// radius a, then the flank), so on the triangle g is largest at the axis, on the circle ρ = a,
/// on the rim ρ = R or on the triangle's edges: those are sampled densely (200 000 points on
/// each circle, 200 000 on each edge, and the corners). Every sample is a point of the
/// triangle, so the answer is never above the exact one.
fn brute_cone(t: &[Vec3; 3], c: &Cutter, cx: f64, cy: f64) -> Option<f64> {
    let a = c.tip_diameter().unwrap() / 2.0;
    let big_r = c.diameter() / 2.0;
    let (p0, p1, p2) = (
        Vec2::new(t[0].x, t[0].y),
        Vec2::new(t[1].x, t[1].y),
        Vec2::new(t[2].x, t[2].y),
    );
    let area = (p1 - p0).cross(p2 - p0);
    // The triangle's point above `q`, if `q` lies inside its projection (none for a vertical
    // triangle, whose edges hold every contact).
    let above = |q: Vec2| -> Option<Vec3> {
        if area.abs() < 1e-12 {
            return None;
        }
        let l0 = (p1 - q).cross(p2 - q) / area;
        let l1 = (p2 - q).cross(p0 - q) / area;
        let l2 = (p0 - q).cross(p1 - q) / area;
        (l0 >= 0.0 && l1 >= 0.0 && l2 >= 0.0).then(|| {
            Vec3::new(
                q.x,
                q.y,
                (l0 * t[0].z + l1 * t[1].z + l2 * t[2].z) / (l0 + l1 + l2),
            )
        })
    };
    let mut best: Option<f64> = None;
    let mut take = |p: Option<Vec3>| {
        if let Some(z) = p.and_then(|p| g_at(c, cx, cy, p)) {
            best = Some(best.map_or(z, |b: f64| b.max(z)));
        }
    };
    let centre = Vec2::new(cx, cy);
    take(above(centre));
    let n = 200_000;
    for radius in [a, big_r] {
        if radius <= 0.0 {
            continue;
        }
        for k in 0..n {
            let phi = 2.0 * m::PI * k as f64 / n as f64;
            take(above(centre + Vec2::new(m::cos(phi), m::sin(phi)) * radius));
        }
    }
    for k in 0..3 {
        let (s, e) = (t[k], t[(k + 1) % 3]);
        for i in 0..=n {
            take(Some(s + (e - s) * (i as f64 / n as f64)));
        }
    }
    best
}

/// Property test (M5.14): on random triangles, of every slope from level to vertical, slivers
/// and vertical ones among them,
/// with the cone cutters at random places within reach, the drop-cutter's location equals the
/// brute-force maximum within 1e-5 mm, never below it (no penetration), and its contact is a
/// real point of the triangle at the profile's height ([`check_certificate`]).
#[test]
fn cones_on_random_triangles_match_a_brute_force_search() {
    let mut rng = Rng(0x5eed_c0de_0000_0014);
    let mut worst = 0.0_f64;
    let mut cases = 0;
    while cases < 450 {
        let p0 = v(
            rng.range(-4.0, 4.0),
            rng.range(-4.0, 4.0),
            rng.range(-3.0, 3.0),
        );
        let p1 = v(
            rng.range(-4.0, 4.0),
            rng.range(-4.0, 4.0),
            rng.range(-3.0, 3.0),
        );
        let e = Vec2::new(p1.x - p0.x, p1.y - p0.y);
        if e.length() < 0.5 {
            continue;
        }
        // A general triangle, a sliver (its third corner within 1e-4 mm of the line through
        // the first two in the plane) or a vertical one (all three over that line).
        let along = rng.range(-0.5, 1.5);
        let off = match cases % 3 {
            0 => rng.range(-4.0, 4.0),
            1 => rng.range(-1e-4, 1e-4),
            _ => 0.0,
        };
        let n = Vec2::new(-e.y, e.x) * (1.0 / e.length());
        let q = Vec2::new(p0.x, p0.y) + e * along + n * off;
        let t = [p0, p1, v(q.x, q.y, rng.range(-3.0, 3.0))];
        let mesh = Mesh::new(t.to_vec(), vec![[0, 1, 2]]).unwrap();
        let bvh = index(&mesh);
        let c = CONES[(cases / 3) % 3];

        let (cx, cy) = (rng.range(-5.0, 5.0), rng.range(-5.0, 5.0));
        let got = drop(&bvh, &c, cx, cy);
        let want = brute_cone(&t, &c, cx, cy);
        match (got, want) {
            (None, None) => {}
            (Some(k), Some(w)) => {
                let what = format!("{c:?} at ({cx}, {cy}) over {t:?}");
                assert!(k.tip.z >= w - 1e-9, "{what}: {} below {w}", k.tip.z);
                assert!(k.tip.z - w <= 1e-5, "{what}: {} above {w}", k.tip.z);
                check_certificate(&mesh, &c, &k, &what);
                worst = worst.max(k.tip.z - w);
            }
            // The brute force misses a contact only where the triangle grazes the disc by
            // less than its edge sampling.
            (Some(k), None) => {
                let rho = Vec2::new(k.point.x - cx, k.point.y - cy).length();
                assert!(rho > c.diameter() / 2.0 - 1e-3, "{c:?}: {k:?}");
            }
            (None, Some(w)) => panic!("{c:?} at ({cx}, {cy}) over {t:?}: none vs {w}"),
        }
        cases += 1;
    }
    eprintln!("cones on random triangles: largest CL - brute force {worst}");
}

mod axis;

/// A drill drops by its point, as the V-bit of its angle does, never as a flat end mill: on a
/// flat floor the tip touches it, and over a narrow slot the point goes in as far as the cone
/// fits.
#[test]
fn a_drill_drops_by_its_point() {
    let same_vbit = Cutter::Vbit {
        d: 6.0,
        angle: 118.0,
        tip_d: 0.0,
    };
    let mut rng = Rng(11);
    let mesh = field(12, 0.0, 20.0, 0.0, 20.0, |x, y| {
        0.05 * (x - 10.0) * (x - 10.0) + 0.1 * y
    });
    let bvh = Bvh::new(&mesh).unwrap();
    let drill = DropCutter::new(&bvh, &DRILL, UnitVec3::Z).unwrap();
    let vbit = DropCutter::new(&bvh, &same_vbit, UnitVec3::Z).unwrap();
    for _ in 0..200 {
        let at = v(rng.range(-5.0, 25.0), rng.range(-5.0, 25.0), 0.0);
        let a = drill.drop_at(at).unwrap().map(|c| c.tip.z);
        let b = vbit.drop_at(at).unwrap().map(|c| c.tip.z);
        assert_eq!(a, b, "{at:?}");
    }
}
