//! Ball and bull-nose cutters (M3.3): their profile, the grown shape that stands for an arc's
//! chords, and the golden-section sweep against closed forms and dense sampling.

mod common;
use common::*;
use pathcraft_geom::Pose;
use pathcraft_geom::UnitVec3;
use pathcraft_geom::Vec3;
use pathcraft_oracle::StockShape;
use pathcraft_oracle::fk::PoseSegment;
use pathcraft_oracle::heightmap::Heightmap;
use pathcraft_oracle::heightmap::StockModel;
use pathcraft_oracle::heightmap::cutter_min_z;
use pathcraft_oracle::profile::CutterShape;
use pathcraft_oracle::profile::height;

fn ball(r: f64) -> CutterShape {
    CutterShape::Ball {
        radius: r,
        flute_length: 20.0,
        shank_radius: r,
    }
}

fn bull(r: f64, c: f64) -> CutterShape {
    CutterShape::Bull {
        radius: r,
        corner: c,
        flute_length: 20.0,
        shank_radius: r,
    }
}

/// The profile written out again, independently of `profile::height`.
fn profile_ref(s: &CutterShape, rho: f64) -> f64 {
    match *s {
        CutterShape::Flat { .. } => 0.0,
        CutterShape::Ball { radius, .. } => radius - (radius * radius - rho * rho).sqrt(),
        CutterShape::Bull { radius, corner, .. } => {
            let u = rho - (radius - corner);
            if u <= 0.0 {
                0.0
            } else {
                corner - (corner * corner - u * u).sqrt()
            }
        }
        CutterShape::Cone {
            radius, tip, tan, ..
        } => ((rho - tip).max(0.0) / tan).min((radius - tip) / tan),
    }
}

fn sq(x: f64) -> f64 {
    x * x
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

#[test]
fn profiles_are_the_ball_and_the_torus() {
    let b = ball(3.0);
    assert_eq!(height(&b, 0.0), Some(0.0));
    assert!((height(&b, 3.0).unwrap() - 3.0).abs() < 1e-12);
    assert!((height(&b, 1.8).unwrap() - (3.0 - 2.4)).abs() < 1e-12); // 3-4-5 triangle ×0.6
    assert_eq!(height(&b, 3.0 + 1e-9), None);
    assert_eq!(height(&b, -0.1), None);
    let t = bull(4.0, 1.0);
    assert_eq!(height(&t, 2.9), Some(0.0));
    assert_eq!(height(&t, 3.0), Some(0.0));
    assert!((height(&t, 4.0).unwrap() - 1.0).abs() < 1e-12);
    assert!((height(&t, 3.6).unwrap() - 0.2).abs() < 1e-12); // u = 0.6: 1 − 0.8
    // Convex and nondecreasing on [0, R] (oracle.md §2 step 3 relies on it).
    for s in [ball(3.0), bull(4.0, 1.0), bull(2.0, 0.5)] {
        let r = s.radius();
        let n = 2000;
        let hs: Vec<f64> = (0..=n)
            .map(|k| height(&s, r * k as f64 / n as f64).unwrap())
            .collect();
        for w in hs.windows(3) {
            assert!(w[1] >= w[0] - 1e-15);
            assert!(w[2] - 2.0 * w[1] + w[0] >= -1e-12, "{s:?} not convex");
        }
        for k in 0..=n {
            let rho = r * k as f64 / n as f64;
            assert!((height(&s, rho).unwrap() - profile_ref(&s, rho)).abs() < 1e-12);
        }
    }
}

/// Inside the cutter with its tip at the origin (up to its flute length).
fn inside(s: &CutterShape, p: Vec3) -> bool {
    let rho = (p.x * p.x + p.y * p.y).sqrt();
    rho <= s.radius() && p.z <= s.flute_length() && height(s, rho).is_some_and(|h| p.z >= h)
}

#[test]
fn a_grown_shape_holds_the_shape_moved_by_up_to_its_growth() {
    let mut rng = Rng(0x2545_f491_4f6c_dd1d);
    let e = 0.0025;
    for s in [
        ball(3.0),
        bull(4.0, 1.0),
        bull(2.0, 0.5),
        CutterShape::Flat {
            radius: 3.0,
            flute_length: 20.0,
            shank_radius: 3.0,
        },
    ] {
        let g = s.grown(e);
        let mut n = 0;
        while n < 20_000 {
            let r = s.radius();
            let p = v(
                rng.range(-r, r),
                rng.range(-r, r),
                rng.range(0.0, s.flute_length()),
            );
            if !inside(&s, p) {
                continue;
            }
            // A random shift of length ≤ e.
            let d = v(
                rng.range(-1.0, 1.0),
                rng.range(-1.0, 1.0),
                rng.range(-1.0, 1.0),
            );
            let len = d.length();
            if len == 0.0 || len > 1.0 {
                continue;
            }
            let q = p + d * (e * rng.next() / len);
            // The grown shape's tip is e lower.
            assert!(inside(&g, q + v(0.0, 0.0, e)), "{s:?}: {p:?} → {q:?}");
            n += 1;
        }
    }
}

#[test]
fn the_sweep_is_exact_on_horizontal_and_vertical_moves() {
    let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
    for s in [ball(1.5), bull(2.0, 0.5), bull(3.0, 2.5)] {
        let r = s.radius();
        for _ in 0..2000 {
            let q = (rng.range(-1.0, 7.0), rng.range(-1.0, 7.0));
            let a = v(
                rng.range(0.0, 6.0),
                rng.range(0.0, 6.0),
                rng.range(-3.0, 0.0),
            );
            // Horizontal: z + profile(distance from q to the segment).
            let b = v(rng.range(0.0, 6.0), rng.range(0.0, 6.0), a.z);
            let (ex, ey) = (b.x - a.x, b.y - a.y);
            let l = ex * ex + ey * ey;
            let t = if l > 0.0 {
                (((q.0 - a.x) * ex + (q.1 - a.y) * ey) / l).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let d = (sq(a.x + ex * t - q.0) + sq(a.y + ey * t - q.1)).sqrt();
            let got = cutter_min_z(&s, q.0, q.1, a, b);
            if d <= r {
                let want = a.z + profile_ref(&s, d);
                let got = got.unwrap();
                assert!(
                    (got - want).abs() < 1e-9,
                    "{s:?} horizontal: {got} vs {want}"
                );
            } else {
                assert_eq!(got, None);
            }
            // Vertical: the lower end plus the profile at the fixed distance.
            let c = v(a.x, a.y, rng.range(-3.0, 0.0));
            let d = (sq(a.x - q.0) + sq(a.y - q.1)).sqrt();
            let got = cutter_min_z(&s, q.0, q.1, a, c);
            if d <= r {
                let want = a.z.min(c.z) + profile_ref(&s, d);
                assert!((got.unwrap() - want).abs() < 1e-12);
            } else {
                assert_eq!(got, None);
            }
        }
    }
}

/// `min_t z(t) + profile(ρ(t))` by dense sampling (without the stretch ends).
fn sampled_min(s: &CutterShape, q: (f64, f64), a: Vec3, b: Vec3) -> Option<f64> {
    let r = s.radius();
    let f = |t: f64| {
        let (x, y) = (a.x + t * (b.x - a.x), a.y + t * (b.y - a.y));
        let rho = (sq(x - q.0) + sq(y - q.1)).sqrt();
        (rho <= r).then(|| a.z + t * (b.z - a.z) + profile_ref(s, rho))
    };
    let n = 200_000;
    let mut best: Option<f64> = None;
    let mut take = |v: Option<f64>| {
        if let Some(v) = v {
            best = Some(best.map_or(v, |b: f64| b.min(v)));
        }
    };
    for k in 0..=n {
        take(f(k as f64 / n as f64));
    }
    best
}

#[test]
fn the_sweep_finds_the_minimum_of_ramps() {
    let mut rng = Rng(0x0123_4567_89ab_cdef);
    let mut compared = 0;
    for s in [ball(1.5), bull(2.0, 0.5), bull(3.0, 2.5)] {
        for _ in 0..300 {
            let q = (rng.range(0.0, 6.0), rng.range(0.0, 6.0));
            let a = v(
                rng.range(0.0, 6.0),
                rng.range(0.0, 6.0),
                rng.range(-3.0, 0.0),
            );
            let b = v(
                rng.range(0.0, 6.0),
                rng.range(0.0, 6.0),
                rng.range(-3.0, 0.0),
            );
            let got = cutter_min_z(&s, q.0, q.1, a, b);
            let want = sampled_min_shape(&s, q, a, b);
            match (got, want) {
                (Some(g), Some(w)) => {
                    // The golden-section minimum is never above a sampled value by more than its
                    // own accuracy, and sampling at 200 000 points comes within 1e-3 mm of it.
                    assert!(g <= w + 1e-7, "{s:?}: golden {g} above sampled {w}");
                    assert!(w - g <= 1e-3, "{s:?}: sampled {w} far above golden {g}");
                    compared += 1;
                }
                (None, None) => {}
                (g, w) => {
                    // Only a centre exactly on the reach can disagree.
                    let d = dist_xy(q, a, b);
                    assert!(
                        (d - s.radius()).abs() < 1e-9,
                        "{s:?}: {g:?} vs {w:?} at {d}"
                    );
                }
            }
        }
    }
    assert!(compared > 300, "{compared}");
}

fn dist_xy(q: (f64, f64), a: Vec3, b: Vec3) -> f64 {
    let (ex, ey) = (b.x - a.x, b.y - a.y);
    let l = ex * ex + ey * ey;
    let t = if l > 0.0 {
        (((q.0 - a.x) * ex + (q.1 - a.y) * ey) / l).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (sq(a.x + ex * t - q.0) + sq(a.y + ey * t - q.1)).sqrt()
}

/// [`sampled_min`] with the rim height of `s` itself at the stretch ends.
fn sampled_min_shape(s: &CutterShape, q: (f64, f64), a: Vec3, b: Vec3) -> Option<f64> {
    let base = sampled_min(s, q, a, b);
    let r = s.radius();
    let (dx, dy, ex, ey) = (a.x - q.0, a.y - q.1, b.x - a.x, b.y - a.y);
    let (qa, qb, qc) = (
        ex * ex + ey * ey,
        2.0 * (dx * ex + dy * ey),
        dx * dx + dy * dy - r * r,
    );
    let mut best = base;
    if qa > 0.0 && qb * qb - 4.0 * qa * qc >= 0.0 {
        let sq = (qb * qb - 4.0 * qa * qc).sqrt();
        for t in [(-qb - sq) / (2.0 * qa), (-qb + sq) / (2.0 * qa)] {
            if (0.0..=1.0).contains(&t) {
                let v = a.z + t * (b.z - a.z) + profile_ref(s, r);
                best = Some(best.map_or(v, |b: f64| b.min(v)));
            }
        }
    }
    best
}

#[test]
fn a_ball_sweep_reaches_every_stamp_and_does_not_depend_on_move_order() {
    // The heightmap with a ball: no cell is left above any densely stamped position of the
    // tool's lower envelope, and the final stock does not depend on the order or direction of
    // the moves.
    let t = tolerances();
    let stock = StockShape::Box {
        min: v(0.0, 0.0, -5.0),
        max: v(6.0, 6.0, 0.0),
    };
    let fresh = || {
        Heightmap::from_stock(
            &stock,
            &pathcraft_oracle::Resolution::owner(&t),
            1.5,
            t.cell_cap,
            &t.cell_coarsening_mm,
        )
        .unwrap()
    };
    let seg = |a: Vec3, b: Vec3| PoseSegment {
        from: Pose::new(a, UnitVec3::Z),
        to: Pose::new(b, UnitVec3::Z),
    };
    let s = ball(1.5);
    let mut rng = Rng(0x5151_5151_abcd_0001);
    let moves: Vec<(Vec3, Vec3)> = (0..12)
        .map(|_| {
            (
                v(
                    rng.range(0.0, 6.0),
                    rng.range(0.0, 6.0),
                    rng.range(-2.0, 0.2),
                ),
                v(
                    rng.range(0.0, 6.0),
                    rng.range(0.0, 6.0),
                    rng.range(-2.0, 0.2),
                ),
            )
        })
        .collect();
    let mut fwd = fresh();
    for (k, &(a, b)) in moves.iter().enumerate() {
        fwd.cut(&s, &seg(a, b), k as u32 + 1, 0.0).unwrap();
    }
    let mut rev = fresh();
    for (k, &(a, b)) in moves.iter().enumerate().rev() {
        rev.cut(&s, &seg(b, a), k as u32 + 1, 0.0).unwrap();
    }
    assert_eq!(fwd.heights(), rev.heights());
    let g = fwd.grid;
    for j in 0..g.ny {
        for i in 0..g.nx {
            let h = fwd.heights()[j * g.nx + i];
            if h == f32::NEG_INFINITY {
                continue;
            }
            let (x, y) = (g.cx(i), g.cy(j));
            // Dense stamps: no stamp is below the cell's height.
            for &(a, b) in &moves {
                for k in 0..=400 {
                    let p = a + (b - a) * (k as f64 / 400.0);
                    let rho = (sq(x - p.x) + sq(y - p.y)).sqrt();
                    if rho <= 1.5 {
                        let z = p.z + profile_ref(&s, rho);
                        assert!(h as f64 <= z + 1e-6, "({i},{j}): {h} above a stamp at {z}");
                    }
                }
            }
        }
    }
}

/// A point's depth into the cutter with its tip at `c`, written out independently: the largest
/// `d` with the point inside the cutter shrunk by `d` (its distance to the cutter's boundary,
/// from inside), by bisection on point membership.
fn point_depth(s: &CutterShape, c: Vec3, y: Vec3) -> f64 {
    let inside_shrunk = |d: f64| {
        // Inside the cutter shrunk by d: the tip moves up by d, the radius and corner shrink
        // by d (the corner not below 0), the top comes down by d.
        let rho = sq(y.x - c.x) + sq(y.y - c.y);
        let rho = rho.sqrt();
        let (r, l) = (s.radius() - d, s.flute_length() - 2.0 * d);
        if r < 0.0 || l < 0.0 {
            return false;
        }
        let zr = y.z - (c.z + d);
        if zr < 0.0 || zr > l || rho > r {
            return false;
        }
        let corner = (s.corner().unwrap_or(0.0) - d).max(0.0);
        let flat = r - corner;
        let floor = if rho <= flat {
            0.0
        } else {
            corner - (sq(corner) - sq(rho - flat)).max(0.0).sqrt()
        };
        zr >= floor
    };
    if !inside_shrunk(0.0) {
        return -1.0;
    }
    let (mut lo, mut hi) = (0.0, s.radius());
    for _ in 0..60 {
        let mid = 0.5 * (lo + hi);
        if inside_shrunk(mid) {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    lo
}

/// The deepest of a dense barycentric grid of the triangle; the depth is 1-Lipschitz, so the
/// true maximum is at most the grid's spacing above it.
fn sampled_depth(s: &CutterShape, c: Vec3, tri: &[Vec3; 3], n: usize) -> (f64, f64) {
    let mut best = f64::NEG_INFINITY;
    for i in 0..=n {
        for j in 0..=n - i {
            let (u, w) = (i as f64 / n as f64, j as f64 / n as f64);
            let y = tri[0] + (tri[1] - tri[0]) * u + (tri[2] - tri[0]) * w;
            best = best.max(point_depth(s, c, y));
        }
    }
    let edge = (tri[1] - tri[0]).length().max((tri[2] - tri[0]).length());
    (best, edge / n as f64)
}

#[test]
fn the_exact_depth_matches_dense_sampling_for_ball_and_bull_nose() {
    use pathcraft_oracle::exact::depth_shape;
    let mut rng = Rng(0xfeed_beef_1234_5678);
    let mut deep = 0;
    for s in [ball(3.0), bull(4.0, 1.0), bull(2.0, 0.5)] {
        for _ in 0..150 {
            let c = v(0.0, 0.0, 0.0);
            let r = s.radius();
            let p = |rng: &mut Rng| v(rng.range(-r, r), rng.range(-r, r), rng.range(-0.5, 2.0 * r));
            let tri = [p(&mut rng), p(&mut rng), p(&mut rng)];
            let got = depth_shape(&tri, c, &s);
            let (want, spacing) = sampled_depth(&s, c, &tri, 120);
            if want <= 0.0 && got <= 0.0 {
                continue;
            }
            assert!(
                got >= want - 1e-7,
                "{s:?}: exact {got} below sampled {want}"
            );
            assert!(
                got <= want.max(0.0) + spacing + 1e-7,
                "{s:?}: exact {got} above sampled {want} + {spacing}"
            );
            if want > 0.1 {
                deep += 1;
            }
        }
    }
    assert!(deep > 100, "{deep}");
}

#[test]
fn the_unified_depth_agrees_with_the_flat_one_and_a_near_flat_bull_nose() {
    use pathcraft_oracle::exact::depth_shape;
    use pathcraft_oracle::exact::depth_static;
    let mut rng = Rng(0x7777_1111_2222_3333);
    let flat = CutterShape::Flat {
        radius: 3.0,
        flute_length: 20.0,
        shank_radius: 3.0,
    };
    let near = bull(3.0, 1e-6);
    for _ in 0..500 {
        let p = |rng: &mut Rng| {
            v(
                rng.range(-3.0, 3.0),
                rng.range(-3.0, 3.0),
                rng.range(-0.5, 6.0),
            )
        };
        let tri = [p(&mut rng), p(&mut rng), p(&mut rng)];
        let c = v(0.0, 0.0, 0.0);
        let old = depth_static(&tri, c, 3.0, 20.0);
        assert!((depth_shape(&tri, c, &flat) - old).abs() < 1e-9);
        if old > 0.0 {
            // The bull-nose is the flat cutter less a corner of 1e-6 mm.
            assert!((depth_shape(&tri, c, &near) - old).abs() < 2e-6, "{old}");
        }
    }
}

#[test]
fn the_exact_check_finds_ball_and_bull_nose_gouges_at_their_depth() {
    use pathcraft_oracle::exact::ExactPart;
    // A block whose top is z = 0; a cutter whose tip moves along z = −δ over it gouges by δ;
    // one that rides at z = +0.001 does not.
    let part = box_mesh(v(0.0, 0.0, -10.0), v(20.0, 20.0, 0.0));
    let ex = ExactPart::new(&part);
    let seg = |a: Vec3, b: Vec3| PoseSegment {
        from: Pose::new(a, UnitVec3::Z),
        to: Pose::new(b, UnitVec3::Z),
    };
    for s in [ball(3.0), bull(4.0, 1.0)] {
        let tol = 0.01;
        for delta in [0.02, 0.5] {
            let g = ex
                .gouge(&s, &seg(v(5.0, 10.0, -delta), v(15.0, 10.0, -delta)), tol)
                .unwrap()
                .expect("gouge");
            assert!(
                (g.depth - delta).abs() < 1e-6,
                "{s:?}: {} vs {delta}",
                g.depth
            );
        }
        assert!(
            ex.gouge(&s, &seg(v(5.0, 10.0, 0.001), v(15.0, 10.0, 0.001)), tol)
                .unwrap()
                .is_none()
        );
        // Beside a wall: the ball's side 0.1 mm into the block's x = 20 face, its tip above
        // the top. A ball centred 2.9 mm from the face at the height of its centre... only
        // the sphere reaches: depth 0.1 at the sphere's equator.
        let r = s.radius();
        let g = ex
            .gouge(
                &s,
                &seg(v(20.0 + r - 0.1, 5.0, -5.0), v(20.0 + r - 0.1, 15.0, -5.0)),
                tol,
            )
            .unwrap()
            .expect("side gouge");
        assert!((g.depth - 0.1).abs() < 1e-6, "{s:?} side: {}", g.depth);
    }
}

#[test]
fn the_profile_closing_is_the_brute_force_bit_for_bit() {
    use pathcraft_oracle::achievable::{closing_brute, closing_profile, closing_profile_brute};
    let (nx, ny, cell) = (36usize, 30usize, 0.1);
    let mut rng = Rng(0x1357_9bdf_2468_ace0);
    for case in 0..6 {
        // A rough random field with a few walls and pits.
        let field: Vec<f64> = (0..nx * ny)
            .map(|_| {
                let x = rng.next();
                if x < 0.05 {
                    2.0
                } else if x < 0.1 {
                    -1.0
                } else {
                    0.3 * rng.next()
                }
            })
            .collect();
        let target = |i: usize, j: usize| field[j * nx + i];
        let cells: Vec<(usize, usize)> = (0..ny)
            .step_by(3)
            .flat_map(|j| (0..nx).step_by(2).map(move |i| (i, j)))
            .collect();
        for s in [ball(0.6), bull(0.7, 0.3), bull(0.5, 0.05)] {
            let mut work = u64::MAX;
            let got = closing_profile(&target, nx, ny, cell, &s, &cells, &mut work);
            for (&(i, j), g) in cells.iter().zip(&got) {
                let want = closing_profile_brute(&target, nx, ny, cell, &s, i, j);
                assert_eq!(
                    g.unwrap().to_bits(),
                    want.to_bits(),
                    "case {case} {s:?} ({i},{j})"
                );
            }
        }
        // A flat profile gives the flat closing's terms.
        let flat = CutterShape::Flat {
            radius: 0.6,
            flute_length: 20.0,
            shank_radius: 0.6,
        };
        let mut work = u64::MAX;
        let got = closing_profile(&target, nx, ny, cell, &flat, &cells, &mut work);
        for (&(i, j), g) in cells.iter().zip(&got) {
            let want = closing_brute(&target, nx, ny, cell, 0.6, i, j);
            assert_eq!(g.unwrap().to_bits(), want.to_bits());
        }
        // Past the work cap the remaining cells have no value, never a wrong one.
        let mut work = 500;
        let got = closing_profile(&target, nx, ny, cell, &ball(0.6), &cells, &mut work);
        assert!(got.iter().any(Option::is_none));
        for (&(i, j), g) in cells.iter().zip(&got) {
            if let Some(g) = g {
                let want = closing_profile_brute(&target, nx, ny, cell, &ball(0.6), i, j);
                assert_eq!(g.to_bits(), want.to_bits());
            }
        }
    }
}

#[test]
fn a_ball_cannot_reach_into_a_corner_that_a_flat_cutter_reaches() {
    use pathcraft_oracle::achievable::{closing_brute, closing_profile_brute};
    // A floor at 0 and a wall (height 5) for i ≥ 20: the flat cutter reaches the floor up to
    // the wall; a ball of radius 1 leaves the fillet R − √(R² − (R − x)²) at distance x from it.
    let (nx, ny, cell) = (100usize, 10usize, 0.05);
    let target = |i: usize, _j: usize| if i >= 60 { 5.0 } else { 0.0 };
    let s = ball(1.0);
    let mut last = 0.0;
    for i in 30..60 {
        let flat = closing_brute(&target, nx, ny, cell, 1.0, i, 5);
        assert_eq!(flat, 0.0, "{i}");
        let b = closing_profile_brute(&target, nx, ny, cell, &s, i, 5);
        // The wall's cell at i = 60 starts half a cell before its centre (its square); the ball is taken
        // to reach the square h sooner, so its fillet sits h further out.
        let x = (59.5 - i as f64) * cell - pathcraft_oracle::achievable::half_diagonal(cell);
        let want = if x >= 1.0 {
            0.0
        } else {
            1.0 - (1.0 - sq(1.0 - x.max(0.0))).sqrt()
        };
        // The fillet is nearly vertical next to the wall, where the cell centres' spacing moves
        // it most: compare where its slope is moderate.
        if x >= 0.1 {
            assert!(b >= want - 0.03 && b <= want + 0.03, "{i}: {b} vs {want}");
        }
        assert!(b >= flat);
        assert!(b >= last, "{i}: the fillet must rise towards the wall");
        last = b;
    }
}

/// Inside the cutter with its tip at the origin, shank included, up to `top` above the tip.
fn inside_with_shank(s: &CutterShape, p: Vec3, top: f64) -> bool {
    let rho = (p.x * p.x + p.y * p.y).sqrt();
    if p.z <= s.flute_length() {
        inside(s, p)
    } else {
        rho <= s.shank_radius() && p.z <= top
    }
}

/// The grown shape holds the shape moved by up to its growth with the shank too, whether the
/// shank is wider than the flutes (it then reaches `e` below the flute length, M2h.15 review)
/// or not. The growth is large, so the band where the two meet is sampled often.
#[test]
fn a_grown_shape_holds_the_shank_moved_by_up_to_its_growth() {
    let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
    let e = 0.5;
    let cone = CutterShape::Cone {
        radius: 3.0,
        tip: 0.0,
        tan: 1.0,
        flute_length: 6.0,
        shank_radius: 4.0,
    };
    let flat = |radius: f64, shank_radius: f64| CutterShape::Flat {
        radius,
        flute_length: 5.0,
        shank_radius,
    };
    let ball_shank = CutterShape::Ball {
        radius: 1.0,
        flute_length: 5.0,
        shank_radius: 4.0,
    };
    let bull_shank = CutterShape::Bull {
        radius: 2.0,
        corner: 0.5,
        flute_length: 5.0,
        shank_radius: 3.0,
    };
    for s in [
        flat(1.0, 4.0),
        flat(3.0, 2.0),
        flat(3.0, 3.0),
        ball_shank,
        bull_shank,
        cone,
    ] {
        let g = s.grown(e);
        let top = s.flute_length() + 3.0;
        let w = s.radius().max(s.shank_radius());
        let mut n = 0;
        while n < 20_000 {
            let p = v(rng.range(-w, w), rng.range(-w, w), rng.range(0.0, top));
            if !inside_with_shank(&s, p, top) {
                continue;
            }
            let d = v(
                rng.range(-1.0, 1.0),
                rng.range(-1.0, 1.0),
                rng.range(-1.0, 1.0),
            );
            let len = d.length();
            if len == 0.0 || len > 1.0 {
                continue;
            }
            let q = p + d * (e * rng.next() / len);
            assert!(
                inside_with_shank(&g, q + v(0.0, 0.0, e), top + 2.0 * e),
                "{s:?}: {p:?} → {q:?}"
            );
            n += 1;
        }
    }
}
