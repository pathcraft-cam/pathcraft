//! The M3 exit criterion "drop-cutter vs oracle opening": the generator's drop-cutter
//! (`pathcraft_mesh::DropCutter`, M3.6) against the oracle's own opening
//! (`pathcraft_oracle::exact::ExactPart::opening`, #80), computed independently (the oracle may
//! not call the drop-cutter: its `deny_calls` name it). 10⁴ random points over five meshes, each
//! with a flat, a ball and a bull-nose cutter: max |CL-z − opening-z| ≤ 0.005 mm. The meshes are
//! the ones `crates/mesh`'s own tests use against a dense-sampling reference.

use pathcraft_geom::UnitVec3;
use pathcraft_geom::Vec3;
use pathcraft_geom::m;
use pathcraft_mesh::Bvh;
use pathcraft_mesh::DropCutter;
use pathcraft_mesh::Mesh;
use pathcraft_oracle::exact::ExactPart;
use pathcraft_oracle::profile::CutterShape;
use pathcraft_tool::Cutter;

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

/// The oracle's model of `c`: flutes and shank long enough not to matter (the opening ignores
/// them).
fn shape(c: &Cutter) -> CutterShape {
    let radius = c.diameter() / 2.0;
    let (flute_length, shank_radius) = (100.0, radius);
    match *c {
        Cutter::Flat { .. } => CutterShape::Flat {
            radius,
            flute_length,
            shank_radius,
        },
        Cutter::Ball { .. } => CutterShape::Ball {
            radius,
            flute_length,
            shank_radius,
        },
        Cutter::Bull { r, .. } => CutterShape::Bull {
            radius,
            corner: r,
            flute_length,
            shank_radius,
        },
        Cutter::ThreadMill { .. } => panic!("the drop-cutter refuses a thread mill"),
        Cutter::Drill { .. } => panic!("no operation takes a drill yet (roadmap M2l.23)"),
        // A cone (M5.14): its tip flat and its flank at the half angle, from the tool crate's
        // own fields, never its profile.
        Cutter::Vbit { .. } | Cutter::Chamfer { .. } | Cutter::Engraver { .. } => {
            let (Some(angle), Some(tip)) = (c.included_angle(), c.tip_diameter()) else {
                return CutterShape::Flat {
                    radius,
                    flute_length,
                    shank_radius,
                };
            };
            CutterShape::Cone {
                radius,
                tip: tip / 2.0,
                tan: pathcraft_geom::m::tan(pathcraft_geom::m::deg_to_rad(angle / 2.0)),
                flute_length,
                shank_radius,
            }
        }
    }
}

#[test]
fn the_drop_cutter_matches_the_oracle_opening_on_ten_thousand_points() {
    let cutters = [
        Cutter::Flat { d: 6.0 },
        Cutter::Ball { d: 6.0 },
        Cutter::Bull { d: 6.0, r: 1.0 },
        // The cone kinds (M5.14), against the oracle's own cone.
        Cutter::Vbit {
            d: 6.0,
            angle: 60.0,
            tip_d: 0.0,
        },
        Cutter::Chamfer {
            d: 6.0,
            angle: 90.0,
            tip_d: 1.0,
        },
        Cutter::Engraver {
            d: 3.0,
            angle: 30.0,
            tip_flat: 0.2,
        },
    ];
    let mut worst = 0.0f64;
    let mut points = 0;
    for (mi, (name, mesh)) in meshes().into_iter().enumerate() {
        let bvh = Bvh::new(&mesh).unwrap();
        let oracle = ExactPart::new(&mesh);
        let bb = mesh.bbox();
        let mut rng = Rng(0x5eed_0f0a_c1e0_0001 ^ (mi as u64 + 1));
        let pts: Vec<Vec3> = (0..2000)
            .map(|_| {
                v(
                    rng.range(bb.min.x - 2.0, bb.max.x + 2.0),
                    rng.range(bb.min.y - 2.0, bb.max.y + 2.0),
                    0.0,
                )
            })
            .collect();
        points += pts.len();
        for c in &cutters {
            let dc = DropCutter::new(&bvh, c, UnitVec3::Z).unwrap();
            let got = dc.drop_many(&pts).unwrap();
            let s = shape(c);
            for (p, k) in pts.iter().zip(&got) {
                let want = oracle.opening(&s, p.x, p.y).unwrap();
                match (k, want) {
                    (None, None) => {}
                    (Some(k), Some(w)) => {
                        let d = (k.tip.z - w).abs();
                        assert!(
                            d <= 0.005,
                            "{name}, {c:?} at ({}, {}): {} vs {w}",
                            p.x,
                            p.y,
                            k.tip.z
                        );
                        worst = worst.max(d);
                    }
                    (k, w) => panic!("{name}, {c:?} at {p}: {k:?} vs {w:?}"),
                }
            }
        }
    }
    assert_eq!(points, 10_000);
    eprintln!("largest |CL-z − opening-z| over 10⁴ points × 6 cutters: {worst:e} mm");
}
