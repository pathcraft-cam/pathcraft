//! The exact sweep against an independent second implementation kept in tests only: dense
//! stamping at spacing cell/8 (oracle.md §2 step 3), plus the order and split metamorphic
//! properties of the heightmap (oracle.md §4).

mod common;
use common::*;
use pathcraft_geom::Pose;
use pathcraft_geom::UnitVec3;
use pathcraft_geom::Vec3;
use pathcraft_oracle::StockShape;
use pathcraft_oracle::fk::PoseSegment;
use pathcraft_oracle::heightmap::Heightmap;
use pathcraft_oracle::heightmap::StockModel;
use pathcraft_oracle::profile::CutterShape;

const R: f64 = 1.5;

fn cutter() -> CutterShape {
    CutterShape::Flat {
        radius: R,
        flute_length: 100.0,
        shank_radius: R,
    }
}

fn seg(a: Vec3, b: Vec3) -> PoseSegment {
    PoseSegment {
        from: Pose::new(a, UnitVec3::Z),
        to: Pose::new(b, UnitVec3::Z),
    }
}

fn stock() -> StockShape {
    StockShape::Box {
        min: v(0.0, 0.0, -5.0),
        max: v(6.0, 6.0, 0.0),
    }
}

fn fresh() -> Heightmap {
    let t = tolerances();
    Heightmap::from_stock(
        &stock(),
        &pathcraft_oracle::Resolution::owner(&t),
        R,
        t.cell_cap,
        &t.cell_coarsening_mm,
    )
    .unwrap()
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

fn random_move(rng: &mut Rng) -> (Vec3, Vec3) {
    let a = v(
        rng.range(-1.0, 7.0),
        rng.range(-1.0, 7.0),
        rng.range(-3.0, 0.5),
    );
    let b = match (rng.next() * 4.0) as u32 {
        0 => v(a.x, a.y, rng.range(-3.0, 0.5)), // vertical
        1 => v(rng.range(-1.0, 7.0), rng.range(-1.0, 7.0), a.z), // horizontal
        _ => v(
            rng.range(-1.0, 7.0),
            rng.range(-1.0, 7.0),
            rng.range(-3.0, 0.5),
        ),
    };
    (a, b)
}

fn dist_to_segment_xy(x: f64, y: f64, a: Vec3, b: Vec3) -> f64 {
    let (ex, ey) = (b.x - a.x, b.y - a.y);
    let l = ex * ex + ey * ey;
    let t = if l > 0.0 {
        (((x - a.x) * ex + (y - a.y) * ey) / l).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let (dx, dy) = (a.x + ex * t - x, a.y + ey * t - y);
    (dx * dx + dy * dy).sqrt()
}

/// Stated bound of the stamping reference against the exact sweep, per cell:
/// * stamping never cuts deeper than the exact sweep, and where both cut, it is at most
///   `slope · s` higher (`s` = stamp spacing in XY, `slope` = |Δz| / |Δxy|);
/// * a cell the exact sweep cuts and stamping misses has its centre within
///   `R − s²/(8R)` and `R` of the move's XY segment (between the stamps' discs).
#[test]
fn exact_sweep_agrees_with_dense_stamping_within_its_bound() {
    let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
    let mut checked = 0u64;
    for _ in 0..60 {
        let (a, b) = random_move(&mut rng);
        let mut hm = fresh();
        let g = hm.grid;
        let before: Vec<f32> = hm.heights().to_vec();
        hm.cut(&cutter(), &seg(a, b), 1, 0.0).unwrap();
        let s = g.cell / 8.0;
        let lxy = ((b.x - a.x) * (b.x - a.x) + (b.y - a.y) * (b.y - a.y)).sqrt();
        let n = ((lxy / s).ceil() as usize).max(1);
        let s_eff = lxy / n as f64;
        let slope = if lxy > 0.0 {
            (b.z - a.z).abs() / lxy
        } else {
            0.0
        };
        // Lowest stamped tip height per cell (+∞: no stamp covers it).
        let mut stamp = vec![f32::INFINITY; before.len()];
        for k in 0..=n {
            let t = k as f64 / n as f64;
            let p = a + (b - a) * t;
            let (i0, i1) = g.i_range(p.x - R, p.x + R);
            let (j0, j1) = g.j_range(p.y - R, p.y + R);
            for j in j0..j1 {
                for i in i0..i1 {
                    let (dx, dy) = (g.cx(i) - p.x, g.cy(j) - p.y);
                    if dx * dx + dy * dy <= R * R {
                        let c = &mut stamp[j * g.nx + i];
                        *c = c.min(p.z as f32);
                    }
                }
            }
        }
        for j in 0..g.ny {
            for i in 0..g.nx {
                let k = j * g.nx + i;
                let (h0, he, hs) = (before[k], hm.heights()[k], stamp[k]);
                if h0 == f32::NEG_INFINITY {
                    continue;
                }
                let cut_e = he < h0;
                let covered = hs.is_finite();
                assert!(he <= hs.min(h0), "stamping deeper than exact at ({i},{j})");
                if covered && cut_e {
                    let d = hs as f64 - he as f64;
                    assert!(d <= slope * s_eff + 1e-6, "diff {d} > {}", slope * s_eff);
                    checked += 1;
                } else if cut_e {
                    // Exact cuts a cell no stamp disc covers: only next to the swept boundary.
                    let d = dist_to_segment_xy(g.cx(i), g.cy(j), a, b);
                    assert!(
                        d <= R + 1e-12 && d >= R - s_eff * s_eff / (8.0 * R) - 1e-9,
                        "{d}"
                    );
                }
            }
        }
    }
    assert!(checked > 10_000, "{checked}");
}

#[test]
fn final_heights_do_not_depend_on_order_splitting_or_direction() {
    let mut rng = Rng(0x1234_5678_9abc_def1);
    let moves: Vec<(Vec3, Vec3)> = (0..40).map(|_| random_move(&mut rng)).collect();
    let mut fwd = fresh();
    let mut rev = fresh();
    let mut split = fresh();
    for (a, b) in &moves {
        fwd.cut(&cutter(), &seg(*a, *b), 1, 0.0).unwrap();
        let m = *a + (*b - *a) * 0.37;
        split.cut(&cutter(), &seg(*a, m), 1, 0.0).unwrap();
        split.cut(&cutter(), &seg(m, *b), 1, 0.0).unwrap();
    }
    for (a, b) in moves.iter().rev() {
        rev.cut(&cutter(), &seg(*b, *a), 1, 0.0).unwrap();
    }
    for ((x, y), z) in fwd.heights().iter().zip(rev.heights()).zip(split.heights()) {
        if x.is_finite() {
            assert!(
                (*x as f64 - *y as f64).abs() <= 1e-9,
                "reversed: {x} vs {y}"
            );
            assert!((*x as f64 - *z as f64).abs() <= 1e-9, "split: {x} vs {z}");
        } else {
            assert_eq!(x, y);
            assert_eq!(x, z);
        }
    }
}

#[test]
fn flat_min_z_is_exact_on_simple_cases() {
    use pathcraft_oracle::heightmap::flat_min_z;
    // Horizontal pass: every cell within R of the path gets exactly z.
    assert_eq!(
        flat_min_z(0.0, 1.0, v(-5.0, 0.0, -1.0), v(5.0, 0.0, -1.0), 1.0),
        Some(-1.0)
    );
    assert_eq!(
        flat_min_z(0.0, 1.0001, v(-5.0, 0.0, -1.0), v(5.0, 0.0, -1.0), 1.0),
        None
    );
    // Ramp from z 0 to -10 over x 0..10: a cell at x = 3 sees the lowest tip at x = 4 (R = 1).
    let z = flat_min_z(3.0, 0.0, v(0.0, 0.0, 0.0), v(10.0, 0.0, -10.0), 1.0).unwrap();
    assert!((z + 4.0).abs() < 1e-12);
    // Plunge.
    assert_eq!(
        flat_min_z(0.5, 0.0, v(0.0, 0.0, 0.0), v(0.0, 0.0, -3.0), 1.0),
        Some(-3.0)
    );
}
