//! The tri-dexel stock (oracle.md §2 step 3, M5.47): each X or Y ray's chord of a move's swept
//! solid against the Z rays' own membership test (the heightmap's lowest cutter height at the
//! point), every lattice point of a small stock agreeing in all three directions after a
//! series of moves of every cutter kind, the Z rays equal to the heightmap's cells bit for bit,
//! the ray cap, the interval cap, and hostile input.

mod common;
use common::*;
use pathcraft_geom::Pose;
use pathcraft_geom::UnitVec3;
use pathcraft_geom::Vec3;
use pathcraft_oracle::Resolution;
use pathcraft_oracle::StockShape;
use pathcraft_oracle::fk::PoseSegment;
use pathcraft_oracle::heightmap::Heightmap;
use pathcraft_oracle::heightmap::StockModel;
use pathcraft_oracle::heightmap::cutter_min_z;
use pathcraft_oracle::profile::CutterShape;
use pathcraft_oracle::tridexel::TriDexel;
use pathcraft_oracle::tridexel::line_chord;

fn seg(a: Vec3, b: Vec3) -> PoseSegment {
    PoseSegment {
        from: Pose::new(a, UnitVec3::Z),
        to: Pose::new(b, UnitVec3::Z),
    }
}

fn cutters() -> Vec<CutterShape> {
    vec![
        CutterShape::Flat {
            radius: 3.0,
            flute_length: 20.0,
            shank_radius: 3.0,
        },
        CutterShape::Ball {
            radius: 2.0,
            flute_length: 20.0,
            shank_radius: 2.0,
        },
        CutterShape::Bull {
            radius: 3.0,
            corner: 1.0,
            flute_length: 20.0,
            shank_radius: 3.0,
        },
        CutterShape::Cone {
            radius: 3.0,
            tip: 0.1,
            tan: pathcraft_geom::m::tan(30.0f64.to_radians()),
            flute_length: 20.0,
            shank_radius: 3.0,
        },
    ]
}

/// Moves of every kind: horizontal along X, Y and a diagonal, ramps down and up, a plunge, a
/// helical-looking ramp across.
fn moves() -> Vec<(Vec3, Vec3)> {
    vec![
        (v(2.0, 5.0, -1.0), v(18.0, 5.0, -1.0)),
        (v(10.0, 1.0, -2.0), v(10.0, 19.0, -2.0)),
        (v(3.0, 3.0, -1.5), v(17.0, 16.0, -1.5)),
        (v(4.0, 14.0, 0.5), v(16.0, 12.0, -3.0)),
        (v(15.0, 8.0, -3.5), v(6.0, 10.0, -0.5)),
        (v(12.0, 12.0, 1.0), v(12.0, 12.0, -4.0)),
        (v(5.0, 9.0, -0.2), v(14.0, 18.0, -2.7)),
    ]
}

/// Is the point inside the swept solid, by the Z test: the lowest cutter height over `(x, y)`
/// is at or below `z`.
fn inside(c: &CutterShape, a: Vec3, b: Vec3, x: f64, y: f64, z: f64) -> Option<bool> {
    Some(cutter_min_z(c, x, y, a, b)? <= z)
}

/// The chord on every line of a fine family through each move's reach, for every cutter: just
/// inside its ends the Z test finds the point swept, just outside it does not, and a line the
/// chord misses holds no swept point on a fine sample.
#[test]
fn every_chord_matches_the_z_test() {
    let eps = 1e-5;
    for c in cutters() {
        for (a, b) in moves() {
            for yi in 0..=60 {
                let y0 = -1.0 + 0.37 * yi as f64;
                for zi in 0..=24 {
                    let z0 = -4.5 + 0.25 * zi as f64;
                    match line_chord(&c, a, b, y0, z0) {
                        Some((lo, hi)) => {
                            assert!(lo <= hi);
                            if hi - lo > 4.0 * eps {
                                for x in [lo + eps, hi - eps, 0.5 * (lo + hi)] {
                                    assert_eq!(
                                        inside(&c, a, b, x, y0, z0 + 1e-9),
                                        Some(true),
                                        "{c:?} {a}->{b} y {y0} z {z0}: {x} in [{lo}, {hi}]"
                                    );
                                }
                            }
                            for x in [lo - eps, hi + eps] {
                                assert_ne!(
                                    inside(&c, a, b, x, y0, z0 - 1e-9),
                                    Some(true),
                                    "{c:?} {a}->{b} y {y0} z {z0}: {x} outside [{lo}, {hi}]"
                                );
                            }
                        }
                        None => {
                            for xi in 0..=400 {
                                let x = -2.0 + 0.06 * xi as f64;
                                assert_ne!(
                                    inside(&c, a, b, x, y0, z0 - 1e-9),
                                    Some(true),
                                    "{c:?} {a}->{b} y {y0} z {z0}: {x} swept, no chord"
                                );
                            }
                        }
                    }
                }
            }
        }
    }
}

fn stock() -> StockShape {
    StockShape::Box {
        min: v(0.0, 0.0, -5.0),
        max: v(20.0, 20.0, 0.0),
    }
}

fn res(cell: f64) -> Resolution {
    Resolution { cell }
}

/// After every move of every cutter, in turn, on one stock: the Z rays equal the heightmap's
/// cells bit for bit, with the same contact per move, and every lattice point `(xᵢ, yⱼ, zₖ)`
/// is material on its X, Y and Z rays alike, except within 1e-4 mm of a ray's end (f32
/// interval ends, the searches' 1e-7 mm).
#[test]
fn the_three_directions_and_the_heightmap_agree() {
    let cell = 0.1;
    let mut hm = Heightmap::from_stock(&stock(), &res(cell), 3.0, u64::MAX, &[]).unwrap();
    let mut td = TriDexel::from_stock(&stock(), &res(cell), 3.0, u64::MAX, &[]).unwrap();
    for c in cutters() {
        for (a, b) in moves() {
            let s = seg(a, b);
            let h = hm.cut(&c, &s, 1, 0.0).unwrap();
            let t = td.cut(&c, &s, 0.0).unwrap();
            assert_eq!(h.contact, t.contact, "{c:?} {a}->{b}");
            assert_eq!(h.deepest, t.deepest);
            assert_eq!(h.below_start, t.below_start);
            assert_eq!(h.shank, t.shank);
            assert_eq!(h.changed, t.changed);
        }
    }
    let g = td.grid;
    assert_eq!(g, hm.grid);
    for j in 0..g.ny {
        for i in 0..g.nx {
            let hz = hm
                .cell(i, j)
                .map(|c| c.0)
                .filter(|h| f64::from(*h) > hm.bottom());
            assert_eq!(td.z_top(i, j), hz, "cell {i} {j}");
        }
    }
    let near = |iv: &[[f32; 2]], q: f64| {
        iv.iter()
            .any(|&[a, b]| (f64::from(a) - q).abs() < 1e-4 || (f64::from(b) - q).abs() < 1e-4)
    };
    let holds = |iv: &[[f32; 2]], q: f64| {
        iv.iter()
            .any(|&[a, b]| f64::from(a) <= q && q <= f64::from(b))
    };
    let (mut points, mut cut) = (0u64, 0u64);
    for k in 0..td.zl.nz {
        let z = td.cz(k);
        for j in 0..g.ny {
            let xr = td.x_ray(j, k);
            for i in 0..g.nx {
                let (x, y) = (g.cx(i), g.cy(j));
                let zr = td.z_ray(i, j);
                let yr = td.y_ray(i, k);
                let (inx, iny, inz) = (holds(&xr, x), holds(&yr, y), holds(&zr, z));
                let boundary = near(&xr, x) || near(&yr, y) || near(&zr, z);
                if !boundary {
                    assert!(
                        inx == inz && iny == inz,
                        "point {x} {y} {z}: x {inx} y {iny} z {inz}"
                    );
                }
                points += 1;
                if (0.0..=20.0).contains(&x) && (0.0..=20.0).contains(&y) && !inz {
                    cut += 1;
                }
            }
        }
    }
    assert!(cut > points / 20, "{cut} of {points} lattice points cut");
    // Each direction's removal estimates the same volume, to the sampling of its own rays.
    let v = hm_removed(&hm, cell);
    for side in [td.side.x_mm3, td.side.y_mm3] {
        assert!((side - v).abs() < 0.02 * v, "{side} against {v}");
    }
}

fn hm_removed(hm: &Heightmap, cell: f64) -> f64 {
    let g = hm.grid;
    let mut v = 0.0;
    for j in 0..g.ny {
        for i in 0..g.nx {
            let (x, y) = (g.cx(i), g.cy(j));
            if !((0.0..=20.0).contains(&x) && (0.0..=20.0).contains(&y)) {
                continue;
            }
            let h = hm.cell(i, j).map_or(0.0, |c| f64::from(c.0)).max(-5.0);
            v += (0.0 - h) * cell * cell;
        }
    }
    v
}

/// The ray cap coarsens the cell along the ladder, and refuses past its end.
#[test]
fn the_ray_cap_coarsens_then_refuses() {
    let fine = TriDexel::from_stock(&stock(), &res(0.05), 0.0, u64::MAX, &[]).unwrap();
    let n = fine.rays() as u64;
    assert_eq!(n, 400 * 400 + 2 * 400 * 100);
    let c = TriDexel::from_stock(&stock(), &res(0.05), 0.0, n - 1, &[0.1, 0.2]).unwrap();
    assert!(c.coarsened);
    assert_eq!(c.grid.cell, 0.1);
    let e = TriDexel::from_stock(&stock(), &res(0.05), 0.0, 100, &[0.1, 0.2]).unwrap_err();
    assert_eq!(e.code, "unsupported");
}

/// A ray cut into more intervals than its cap is an `unsupported` error, never a truncation.
#[test]
fn too_many_intervals_on_a_ray_is_unsupported() {
    let c = CutterShape::Flat {
        radius: 0.2,
        flute_length: 10.0,
        shank_radius: 0.2,
    };
    let mut td = TriDexel::from_stock_capped(&stock(), &res(0.1), 0.2, u64::MAX, &[], 4).unwrap();
    let mut err = None;
    for n in 0..8 {
        let x = 2.0 + 2.0 * n as f64;
        if let Err(e) = td.cut(&c, &seg(v(x, 10.0, 1.0), v(x, 10.0, -3.0)), 0.0) {
            err = Some(e);
            break;
        }
    }
    let e = err.expect("a fifth interval on the X ray through the plunges");
    assert_eq!(e.code, "unsupported");
    assert!(e.message.contains("more than 4"), "{}", e.message);
}

/// Hostile input never panics: a non-finite move cuts nothing or errors; a turning axis is
/// `unsupported_axis_mode`; an empty or non-finite stock is refused.
#[test]
fn hostile_input_is_an_error_not_a_panic() {
    let c = cutters()[1];
    let mut td = TriDexel::from_stock(&stock(), &res(0.2), 3.0, u64::MAX, &[]).unwrap();
    for (a, b) in [
        (v(f64::NAN, 1.0, 0.0), v(2.0, 2.0, -1.0)),
        (v(1.0, 1.0, f64::INFINITY), v(2.0, 2.0, -1.0)),
        (v(1e300, 1.0, -1.0), v(-1e300, 2.0, -1.0)),
    ] {
        let _ = td.cut(&c, &seg(a, b), 0.0);
        let _ = line_chord(&c, a, b, 1.0, -1.0);
    }
    // A fixed axis other than +Z is swept (M6.7, `tridexel_tilted.rs`); a segment whose axis
    // turns is `unsupported_axis_mode` (the verifier sweeps a turning move in pieces at fixed
    // axes, M7.6).
    let tilted = PoseSegment {
        from: Pose::new(v(1.0, 1.0, 0.0), UnitVec3::X),
        to: Pose::new(v(2.0, 1.0, 0.0), UnitVec3::X),
    };
    assert!(td.cut(&c, &tilted, 0.0).is_ok());
    let turning = PoseSegment {
        from: Pose::new(v(1.0, 1.0, 0.0), UnitVec3::X),
        to: Pose::new(v(2.0, 1.0, 0.0), UnitVec3::Z),
    };
    assert_eq!(
        td.cut(&c, &turning, 0.0).unwrap_err().code,
        "unsupported_axis_mode"
    );
    for bad in [
        StockShape::Box {
            min: v(0.0, 0.0, 0.0),
            max: v(0.0, 1.0, 1.0),
        },
        StockShape::Box {
            min: v(f64::NAN, 0.0, 0.0),
            max: v(1.0, 1.0, 1.0),
        },
    ] {
        assert!(TriDexel::from_stock(&bad, &res(0.1), 0.0, u64::MAX, &[]).is_err());
    }
    assert!(TriDexel::from_stock(&stock(), &res(0.0), 0.0, u64::MAX, &[]).is_err());
}

/// Memory and run time against the heightmap on a 100 × 100 × 50 mm and a 300 × 300 × 50 mm
/// stock: a 6 mm flat end mill facing the whole top 1 mm deep at 3 mm stepover, then one
/// 45° ramp across. Run with `--release --ignored --nocapture`.
#[test]
#[ignore]
// A measurement printed for people, never an output path (architecture §10).
#[allow(clippy::disallowed_methods)]
fn tri_dexel_memory_and_time() {
    let c = cutters()[0];
    for side in [100.0, 300.0] {
        let shape = StockShape::Box {
            min: v(0.0, 0.0, -50.0),
            max: v(side, side, 0.0),
        };
        let tol = pathcraft_oracle::Tolerances::owner().unwrap();
        let mut moves = Vec::new();
        let mut y = 0.0;
        let mut right = true;
        while y <= side {
            let (x0, x1) = if right {
                (-4.0, side + 4.0)
            } else {
                (side + 4.0, -4.0)
            };
            moves.push((v(x0, y, -1.0), v(x1, y, -1.0)));
            y += 3.0;
            right = !right;
        }
        moves.push((v(0.0, side / 2.0, -1.0), v(side, side / 2.0, -21.0)));
        let t = std::time::Instant::now();
        let mut hm = Heightmap::from_stock(
            &shape,
            &res(tol.cell_mm),
            3.0,
            tol.cell_cap,
            &tol.cell_coarsening_mm,
        )
        .unwrap();
        for (a, b) in &moves {
            hm.cut(&c, &seg(*a, *b), 1, 0.0).unwrap();
        }
        let th = t.elapsed();
        let t = std::time::Instant::now();
        let mut td = TriDexel::from_stock_capped(
            &shape,
            &res(tol.cell_mm),
            3.0,
            tol.tridexel_rays_max,
            &tol.cell_coarsening_mm,
            tol.dexel_intervals_max,
        )
        .unwrap();
        let built = t.elapsed();
        for (a, b) in &moves {
            td.cut(&c, &seg(*a, *b), 0.0).unwrap();
        }
        let tt = t.elapsed();
        println!(
            "{side} mm: heightmap {} cells at {} mm, {:?}; tri-dexel {} rays at {} mm (≈ {} MB at 12 B a ray, before pool), built in {built:?}, {:?} in all; {} moves",
            hm.grid.cells(),
            hm.grid.cell,
            th,
            td.rays(),
            td.grid.cell,
            td.rays() * 12 / 1_000_000,
            tt,
            moves.len()
        );
    }
}

/// Necked cutters (#41, oracle.md §2 step 3, "A necked cutter"): flutes 1 mm long on a neck
/// narrower than the cutter. Each move's swept solid is its flutes' and its shank's, so the rays
/// hold hollows under stock the flutes do not reach the top of.
fn necked() -> Vec<CutterShape> {
    vec![
        CutterShape::Flat {
            radius: 3.0,
            flute_length: 1.0,
            shank_radius: 1.0,
        },
        CutterShape::Ball {
            radius: 2.0,
            flute_length: 1.5,
            shank_radius: 0.75,
        },
        CutterShape::Bull {
            radius: 3.0,
            corner: 1.0,
            flute_length: 1.25,
            shank_radius: 1.5,
        },
    ]
}

/// Whether `(x, y, z)` lies in the solid a necked cutter sweeps from `a` to `b`, by sampling the
/// move: within its flutes (above the lower envelope, at most the flute length above the tip)
/// or its shank (within the shank's radius, above the flutes). Independent of the chords.
fn in_necked(c: &CutterShape, a: Vec3, b: Vec3, x: f64, y: f64, z: f64) -> bool {
    let (fl, rs) = (c.flute_length(), c.shank_radius());
    let n = 4000;
    (0..=n).any(|i| {
        let t = f64::from(i) / f64::from(n);
        let p = a + (b - a) * t;
        let rho = ((x - p.x) * (x - p.x) + (y - p.y) * (y - p.y)).sqrt();
        let up = z - p.z;
        let flutes = pathcraft_oracle::profile::height(c, rho).is_some_and(|h| h <= up && up <= fl);
        let shank = rho <= rs && up >= fl;
        flutes || shank
    })
}

/// After every move of every necked cutter on one stock: every lattice point is material on
/// its X, Y and Z rays alike, the Z rays' tops are at or below the heightmap's cells (the
/// heightmap keeps a column's top over a hollow), and a point is cut exactly where it lies in a
/// move's swept solid by the sampling test, away from the solids' boundaries. Some points under
/// stock that stays are cut: the rays hold hollows.
#[test]
fn necked_cutters_leave_the_stock_above_their_flutes_in_every_direction() {
    let cell = 0.1;
    let mut hm = Heightmap::from_stock(&stock(), &res(cell), 3.0, u64::MAX, &[]).unwrap();
    let mut td = TriDexel::from_stock(&stock(), &res(cell), 3.0, u64::MAX, &[]).unwrap();
    let mut swept: Vec<(CutterShape, Vec3, Vec3)> = Vec::new();
    for c in necked() {
        for (a, b) in moves() {
            let s = seg(a, b);
            let h = hm.cut(&c, &s, 1, 0.0).unwrap();
            let t = td.cut(&c, &s, 0.0).unwrap();
            // The heightmap keeps a column's top over a hollow, so it may count stock that
            // a hollow lacks when a later move cuts through: never less than the rays.
            let what = format!("{c:?} {a}->{b}\n{h:?}\n{t:?}");
            assert!(t.contact.cells <= h.contact.cells, "{what}");
            assert!(
                t.contact.removed_volume <= h.contact.removed_volume + 1e-9,
                "{what}"
            );
            swept.push((c, a, b));
        }
    }
    let g = td.grid;
    for j in 0..g.ny {
        for i in 0..g.nx {
            let hz = hm
                .cell(i, j)
                .map(|c| c.0)
                .filter(|h| f64::from(*h) > hm.bottom());
            // At or below the heightmap's: it keeps a column's top over a hollow.
            let tz = td.z_top(i, j).map_or(f64::NEG_INFINITY, f64::from);
            let hz = hz.map_or(f64::NEG_INFINITY, f64::from);
            assert!(tz <= hz, "cell {i} {j}: {tz} over {hz}");
        }
    }
    let near = |iv: &[[f32; 2]], q: f64| {
        iv.iter()
            .any(|&[a, b]| (f64::from(a) - q).abs() < 1e-3 || (f64::from(b) - q).abs() < 1e-3)
    };
    let holds = |iv: &[[f32; 2]], q: f64| {
        iv.iter()
            .any(|&[a, b]| f64::from(a) <= q && q <= f64::from(b))
    };
    let (mut hollow, mut checked) = (0u64, 0u64);
    // Every second lattice point, to keep the sampling test's cost down.
    for k in (0..td.zl.nz).step_by(2) {
        let z = td.cz(k);
        for j in (0..g.ny).step_by(2) {
            let xr = td.x_ray(j, k);
            for i in (0..g.nx).step_by(2) {
                let (x, y) = (g.cx(i), g.cy(j));
                if !((0.0..=20.0).contains(&x) && (0.0..=20.0).contains(&y)) {
                    continue;
                }
                let zr = td.z_ray(i, j);
                let yr = td.y_ray(i, k);
                if near(&xr, x) || near(&yr, y) || near(&zr, z) {
                    continue;
                }
                let (inx, iny, inz) = (holds(&xr, x), holds(&yr, y), holds(&zr, z));
                assert!(
                    inx == inz && iny == inz,
                    "point {x} {y} {z}: x {inx} y {iny} z {inz}"
                );
                let cut = swept.iter().any(|&(c, a, b)| in_necked(&c, a, b, x, y, z));
                assert_eq!(inz, !cut, "point {x} {y} {z}");
                checked += 1;
                let top = hm.cell(i, j).map_or(f64::NEG_INFINITY, |c| f64::from(c.0));
                if !inz && z < top {
                    hollow += 1;
                }
            }
        }
    }
    assert!(checked > 1000, "{checked}");
    assert!(hollow > 0, "no point under the stock that stays was cut");
}
