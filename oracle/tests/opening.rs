//! The opening at one XY (`ExactPart::opening`, oracle.md §2): closed forms on planes, edges
//! and ridges for flat, ball and bull-nose cutters, and, on a bumpy closed mesh, the defining
//! property checked with the exact depth of [`depth_shape`]: at the opening no triangle
//! enters the cutter, and 1e-4 mm lower one does.

mod common;
use common::*;
use pathcraft_geom::Vec3;
use pathcraft_geom::m;
use pathcraft_mesh::Mesh;
use pathcraft_oracle::code;
use pathcraft_oracle::exact::ExactPart;
use pathcraft_oracle::exact::depth_shape;
use pathcraft_oracle::profile::CutterShape;

/// Long enough that the flute top never matters (the opening's cutter has no upper end).
const FLUTE: f64 = 200.0;

fn flat(r: f64) -> CutterShape {
    CutterShape::Flat {
        radius: r,
        flute_length: FLUTE,
        shank_radius: r,
    }
}

fn ball(r: f64) -> CutterShape {
    CutterShape::Ball {
        radius: r,
        flute_length: FLUTE,
        shank_radius: r,
    }
}

fn bull(r: f64, corner: f64) -> CutterShape {
    CutterShape::Bull {
        radius: r,
        corner,
        flute_length: FLUTE,
        shank_radius: r,
    }
}

fn sq(x: f64) -> f64 {
    x * x
}

/// The profile height at `d` from the axis, written out here (radius `r`, corner `c`).
fn profile(r: f64, c: f64, d: f64) -> f64 {
    let a = r - c;
    if d <= a {
        0.0
    } else {
        c - (sq(c) - sq(d - a)).sqrt()
    }
}

fn opening(part: &ExactPart, c: &CutterShape, x: f64, y: f64) -> Option<f64> {
    part.opening(c, x, y).unwrap()
}

/// A prism over `[0, w] × [0, d]` from z = 0 up to the roof `z = roof(x)`, given at the
/// x positions `xs` (the roof is linear between them).
fn prism(xs: &[f64], roof: impl Fn(f64) -> f64, d: f64) -> Mesh {
    let n = xs.len();
    let mut verts = Vec::new();
    for &x in xs {
        verts.push(v(x, 0.0, roof(x))); // 4k: top, front
        verts.push(v(x, d, roof(x))); // 4k + 1: top, back
        verts.push(v(x, 0.0, 0.0)); // 4k + 2: bottom, front
        verts.push(v(x, d, 0.0)); // 4k + 3: bottom, back
    }
    let mut tris: Vec<[u32; 3]> = Vec::new();
    for k in 0..n - 1 {
        let (a, b) = (4 * k as u32, 4 * (k + 1) as u32);
        tris.push([a, b, a + 1]); // roof
        tris.push([b, b + 1, a + 1]);
        tris.push([a + 2, a + 3, b + 2]); // bottom
        tris.push([b + 2, a + 3, b + 3]);
        tris.push([a, a + 2, b]); // front (y = 0)
        tris.push([b, a + 2, b + 2]);
        tris.push([a + 1, b + 1, a + 3]); // back (y = d)
        tris.push([b + 1, b + 3, a + 3]);
    }
    let last = 4 * (n - 1) as u32;
    tris.push([0, 1, 2]); // x = xs[0]
    tris.push([1, 3, 2]);
    tris.push([last, last + 2, last + 1]); // x = xs[n − 1]
    tris.push([last + 1, last + 2, last + 3]);
    Mesh::new(verts, tris).unwrap()
}

#[test]
fn on_a_flat_top_and_over_its_edge() {
    // A block 0..20 × 0..20, top z = 5.
    let part = ExactPart::new(&box_mesh(v(0.0, 0.0, 0.0), v(20.0, 20.0, 5.0)));
    let (r, c) = (3.0, 1.0);
    for cutter in [flat(r), ball(r), bull(r, c)] {
        let cc = cutter.corner().unwrap_or(0.0);
        // Over the top, away from the edges: the tip rests on it.
        let z = opening(&part, &cutter, 10.0, 7.0).unwrap();
        assert!((z - 5.0).abs() < 1e-8, "{cutter:?}: {z}");
        // Beyond the edge by d < r: the edge carries the cutter, at the profile height there.
        for d in [0.0, 0.5, 1.5, 2.2, 2.9, 2.999] {
            let z = opening(&part, &cutter, 20.0 + d, 10.0).unwrap();
            let want = 5.0 - profile(r, cc, d);
            assert!((z - want).abs() < 1e-7, "{cutter:?} d {d}: {z} vs {want}");
        }
        // Out of reach.
        assert_eq!(opening(&part, &cutter, 23.01, 10.0), None, "{cutter:?}");
        assert_eq!(opening(&part, &cutter, 40.0, 40.0), None, "{cutter:?}");
    }
}

#[test]
fn on_sloped_planes_every_cutter_sits_where_its_core_is_rho_from_the_plane() {
    // The roof z = 10 + k·x over x in [0, 40]. A cutter of radius R and corner ρ (core
    // radius a = R − ρ) touches the plane where the core circle comes nearest it:
    // z_tip = 10 + k·x0 + a·|k| + ρ·√(1 + k²) − ρ.
    for k in [0.1, -0.3, 0.7, 1.5] {
        let part = ExactPart::new(&prism(&[0.0, 40.0], |x| 10.0 + k * x, 20.0));
        for cutter in [flat(3.0), ball(3.0), bull(3.0, 1.0), ball(0.5)] {
            let (r, c) = (cutter.radius(), cutter.corner().unwrap_or(0.0));
            let a = r - c;
            for x0 in [12.0, 20.3, 27.7] {
                let want = 10.0 + k * x0 + a * k.abs() + c * (1.0 + k * k).sqrt() - c;
                let z = opening(&part, &cutter, x0, 10.0).unwrap();
                assert!(
                    (z - want).abs() < 1e-7,
                    "k {k} {cutter:?} x {x0}: {z} vs {want}"
                );
            }
        }
    }
}

#[test]
fn a_ball_on_a_ridge_sits_on_the_ridge_line_or_on_a_face() {
    // The roof z = 10 − s·|x − 20|: the ridge line at x = 20. A ball of radius R at x0 sits on
    // the ridge (z = 10 − R + √(R² − u²), u = |x0 − 20|) or on the face it is over, where its
    // contact point x0 ∓ R·s/√(1 + s²) is still on that face; the opening is the higher.
    for s in [0.2, 0.6, 1.2] {
        let part = ExactPart::new(&prism(
            &[0.0, 20.0, 40.0],
            |x| 10.0 - s * (x - 20.0).abs(),
            20.0,
        ));
        for r in [3.0, 0.8] {
            let cutter = ball(r);
            for u in [0.0, 0.05, 0.3, 0.9, 1.7, 2.5, 4.0] {
                let x0 = 20.0 + u;
                let mut want = f64::NEG_INFINITY;
                if u <= r {
                    want = want.max(10.0 - r + (r * r - u * u).sqrt());
                }
                let n = (1.0 + s * s).sqrt();
                // The face x ≥ 20: its outward normal (s, 0, 1)/n leans towards +x, so the
                // contact point lies R·s/n on the ridge side of the centre.
                if x0 - r * s / n >= 20.0 {
                    want = want.max(10.0 - s * u + r * (n - 1.0));
                }
                let z = opening(&part, &cutter, x0, 10.0).unwrap();
                assert!((z - want).abs() < 1e-7, "s {s} R {r} u {u}: {z} vs {want}");
            }
        }
    }
}

/// A closed solid: the bumpy top `z = 5 + 1.5·sin(0.7x)·cos(0.5y) + 0.2x` over a 24 × 24 grid
/// on [0, 20]², vertical sides and a bottom fan at z = 0.
fn bumpy() -> Mesh {
    let n = 24usize;
    let h = 20.0 / n as f64;
    let top = |x: f64, y: f64| 5.0 + 1.5 * m::sin(0.7 * x) * m::cos(0.5 * y) + 0.2 * x;
    let id = |i: usize, j: usize| (j * (n + 1) + i) as u32;
    let mut verts = Vec::new();
    for j in 0..=n {
        for i in 0..=n {
            let (x, y) = (i as f64 * h, j as f64 * h);
            verts.push(v(x, y, top(x, y)));
        }
    }
    let mut tris: Vec<[u32; 3]> = Vec::new();
    for j in 0..n {
        for i in 0..n {
            tris.push([id(i, j), id(i + 1, j), id(i + 1, j + 1)]);
            tris.push([id(i, j), id(i + 1, j + 1), id(i, j + 1)]);
        }
    }
    // The boundary counter-clockwise seen from above, each top vertex with one at z = 0.
    let mut ring = Vec::new();
    ring.extend((0..n).map(|i| (i, 0)));
    ring.extend((0..n).map(|j| (n, j)));
    ring.extend((0..n).map(|i| (n - i, n)));
    ring.extend((0..n).map(|j| (0, n - j)));
    let base = verts.len() as u32;
    for &(i, j) in &ring {
        verts.push(v(i as f64 * h, j as f64 * h, 0.0));
    }
    let centre = verts.len() as u32;
    verts.push(v(10.0, 10.0, 0.0));
    let k = ring.len() as u32;
    for (q, w) in ring.iter().zip(ring.iter().cycle().skip(1)) {
        let (t0, t1) = (id(q.0, q.1), id(w.0, w.1));
        let qi = ring.iter().position(|p| p == q).unwrap() as u32;
        let (b0, b1) = (base + qi, base + (qi + 1) % k);
        tris.push([t0, b0, b1]); // side, outward
        tris.push([t0, b1, t1]);
        tris.push([centre, b1, b0]); // bottom, facing down
    }
    Mesh::new(verts, tris).unwrap()
}

#[test]
fn on_a_bumpy_solid_the_opening_is_the_lowest_height_that_enters_no_triangle() {
    let mesh = bumpy();
    let part = ExactPart::new(&mesh);
    let tris: Vec<[Vec3; 3]> = (0..mesh.triangle_count())
        .filter_map(|i| mesh.triangle(i))
        .collect();
    // Deterministic points, some over the solid's edges.
    let mut seed = 0x2545_f491_4f6c_dd1du64;
    let mut next = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 11) as f64 / (1u64 << 53) as f64
    };
    let mut checked = 0;
    for cutter in [
        flat(3.0),
        ball(3.0),
        bull(3.0, 1.0),
        ball(0.6),
        bull(2.0, 0.4),
    ] {
        let r = cutter.radius();
        for _ in 0..40 {
            let (x, y) = (-2.0 + 24.0 * next(), -2.0 + 24.0 * next());
            let Some(z) = opening(&part, &cutter, x, y) else {
                continue;
            };
            let deepest = |z: f64| {
                tris.iter()
                    .filter(|t| {
                        t.iter().any(|p| p.x >= x - r)
                            && t.iter().any(|p| p.x <= x + r)
                            && t.iter().any(|p| p.y >= y - r)
                            && t.iter().any(|p| p.y <= y + r)
                    })
                    .map(|t| depth_shape(t, v(x, y, z), &cutter))
                    .fold(f64::NEG_INFINITY, f64::max)
            };
            let at = deepest(z);
            assert!(
                at <= 1e-6,
                "{cutter:?} at ({x}, {y}): {at} mm in at the opening {z}"
            );
            let below = deepest(z - 1e-4);
            assert!(
                below > 1e-6,
                "{cutter:?} at ({x}, {y}): {below} mm in below {z}"
            );
            checked += 1;
        }
    }
    assert!(checked >= 180, "{checked}");
}

#[test]
fn bad_input_is_an_error() {
    let part = ExactPart::new(&box_mesh(v(0.0, 0.0, 0.0), v(20.0, 20.0, 5.0)));
    for (x, y) in [(f64::NAN, 1.0), (1.0, f64::INFINITY)] {
        let e = part.opening(&ball(3.0), x, y).unwrap_err();
        assert_eq!(e.code, code::INVALID_INPUT, "{e:?}");
    }
    for c in [flat(0.0), ball(f64::NAN), bull(3.0, 4.0)] {
        let e = part.opening(&c, 1.0, 1.0).unwrap_err();
        assert_eq!(e.code, code::INVALID_INPUT, "{c:?}: {e:?}");
    }
}
