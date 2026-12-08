//! The sweep of a thread mill's piece on a horizontal ray (oracle.md §2c item 2) against the Z
//! columns' exact sweep at the same points: just inside each end the column holds the ray's
//! height, just outside it does not, and every point of a fine sample that the column finds
//! swept lies in the ray's intervals. The column is exact to `ARC_EPS` in Z on a crest arc, so
//! its verdict counts to that slack: where the swept surface runs nearly along the ray, a Z
//! error of 1e-7 mm moves the end along the ray by far more.

use pathcraft_oracle::ray_sweep::TipPath;
use pathcraft_oracle::ray_sweep::section;
use pathcraft_oracle::ray_sweep::section_reference;
use pathcraft_oracle::ray_sweep::x_ray_intervals;
use pathcraft_oracle::ray_sweep::x_ray_intervals_coarse;
use pathcraft_oracle::ray_sweep::x_ray_intervals_in;
use pathcraft_oracle::ray_sweep::y_ray_intervals;
use pathcraft_oracle::thread::ARC_EPS;
use pathcraft_oracle::thread::Helix;
use pathcraft_oracle::thread::MillData;
use pathcraft_oracle::thread::Piece;
use pathcraft_oracle::thread::helix_intervals;
use pathcraft_oracle::thread::line_intervals;
use std::f64::consts::PI;

fn mill(flat: Option<f64>, round: Option<f64>) -> MillData {
    MillData {
        d: 3.2,
        form_angle: 60.0,
        crest_flat: flat,
        crest_r: round,
        teeth: 2,
        pitch: Some(1.0),
        neck_d: 2.0,
        neck_len: 6.0,
        shank_d: 4.0,
    }
}

fn pieces() -> Vec<Piece> {
    let mut v = Vec::new();
    for m in [mill(Some(0.125), None), mill(None, Some(0.08))] {
        let s = m.shape().unwrap();
        v.extend(s.teeth.iter().cloned());
        v.push(s.neck.clone());
    }
    v
}

fn paths() -> Vec<TipPath> {
    vec![
        TipPath::Helix(Helix {
            cx: 0.0,
            cy: 0.0,
            e: 1.4,
            alpha0: 0.3,
            sweep: 2.0 * PI,
            z0: -2.0,
            k: 1.0 / (2.0 * PI),
        }),
        TipPath::Helix(Helix {
            cx: 0.2,
            cy: -0.1,
            e: 1.1,
            alpha0: 2.0,
            sweep: -1.5 * PI,
            z0: -1.0,
            k: -0.5 / (2.0 * PI),
        }),
        TipPath::Line([-1.0, -0.5, -2.0], [1.5, 0.7, -1.2]),
        TipPath::Line([0.0, 0.0, -2.5], [1.4, 0.0, -2.5]),
    ]
}

/// The Z column's swept heights at `(x, y)`.
fn column(p: &Piece, path: &TipPath, x: f64, y: f64) -> Vec<(f64, f64)> {
    match path {
        TipPath::Helix(h) => helix_intervals(p, h, x, y).unwrap(),
        TipPath::Line(a, b) => line_intervals(p, *a, *b, x, y).unwrap(),
    }
}

fn holds(iv: &[(f64, f64)], q: f64, slack: f64) -> bool {
    iv.iter().any(|&(a, b)| a - slack <= q && q <= b + slack)
}

#[test]
fn x_and_y_rays_match_the_z_columns() {
    let eps = 2e-6;
    let mut ends = 0;
    for p in pieces() {
        for path in paths() {
            for (yi, zi) in (0..14).flat_map(|i| (0..12).map(move |j| (i, j))) {
                let y0 = -3.1 + 0.47 * yi as f64;
                let z0 = -2.9 + 0.31 * zi as f64;
                for swap in [false, true] {
                    let iv = if swap {
                        y_ray_intervals(&p, &path, y0, z0).unwrap()
                    } else {
                        x_ray_intervals(&p, &path, y0, z0).unwrap()
                    };
                    // The point at position `q` along the ray.
                    let col = |q: f64| {
                        if swap {
                            column(&p, &path, y0, q)
                        } else {
                            column(&p, &path, q, y0)
                        }
                    };
                    for &(a, b) in &iv {
                        assert!(a <= b);
                        ends += 2;
                        if b - a > 4.0 * eps {
                            for q in [a + eps, b - eps] {
                                assert!(
                                    holds(&col(q), z0, ARC_EPS),
                                    "{path:?} y {y0} z {z0} swap {swap}: {q} in [{a}, {b}] not swept"
                                );
                            }
                        }
                        for q in [a - eps, b + eps] {
                            if holds(&iv, q, 0.0) {
                                continue;
                            }
                            assert!(
                                !holds(&col(q), z0, -ARC_EPS),
                                "{path:?} y {y0} z {z0} swap {swap}: {q} outside {iv:?} swept"
                            );
                        }
                    }
                    // Nothing swept lies just beyond an end (review of #459, B5): a swept piece
                    // up to the coarse stage's reach from an end, not joined to it, would show
                    // here.
                    for &(a, b) in &iv {
                        for n in 1..=30 {
                            for q in [a - 1e-5 * n as f64, b + 1e-5 * n as f64] {
                                if holds(&iv, q, 0.0) {
                                    continue;
                                }
                                assert!(
                                    !holds(&col(q), z0, -ARC_EPS),
                                    "{path:?} y {y0} z {z0} swap {swap}: {q} beside {iv:?} swept"
                                );
                            }
                        }
                    }
                    for qi in 0..=300 {
                        let q = -3.2 + 0.0213 * qi as f64;
                        if holds(&col(q), z0, -1e-6) {
                            assert!(
                                holds(&iv, q, 1e-6),
                                "{path:?} y {y0} z {z0} swap {swap}: {q} swept, not in {iv:?}"
                            );
                        }
                    }
                }
            }
        }
    }
    assert!(ends > 1000, "{ends} interval ends checked");
}

/// The closed-form section radius equals the bisection's on every piece at every height.
#[test]
fn the_section_radius_matches_its_reference() {
    for p in pieces() {
        for i in 0..=2000 {
            let h = -0.5 + 8.0 * i as f64 / 2000.0;
            match (section(&p, h), section_reference(&p, h)) {
                (Some(a), Some(b)) => assert!((a - b).abs() < 1e-12, "{p:?} h {h}: {a} {b}"),
                (a, b) => assert_eq!(a.is_some(), b.is_some(), "{p:?} h {h}"),
            }
        }
    }
}

#[test]
fn hostile_paths_are_errors() {
    let p = pieces().remove(0);
    let bad = TipPath::Line([f64::NAN, 0.0, 0.0], [1.0, 0.0, 0.0]);
    assert!(x_ray_intervals(&p, &bad, 0.0, 0.0).is_err());
    let h = TipPath::Helix(Helix {
        cx: 0.0,
        cy: 0.0,
        e: 1.0,
        alpha0: 0.0,
        sweep: f64::INFINITY,
        z0: 0.0,
        k: 0.0,
    });
    assert!(x_ray_intervals(&p, &h, 0.0, 0.0).is_err());
}

#[test]
#[ignore]
#[allow(clippy::disallowed_methods)]
fn zz_timing() {
    let p = mill(Some(0.125), None).shape().unwrap().teeth[0].clone();
    let path = TipPath::Helix(Helix {
        cx: 0.0,
        cy: 0.0,
        e: 1.4,
        alpha0: 0.0,
        sweep: 2.0 * PI,
        z0: -0.909,
        k: 1.0 / (2.0 * PI),
    });
    let t = std::time::Instant::now();
    let mut n = 0;
    let mut ivs = 0;
    for yi in 0..300 {
        let y0 = -3.0 + 0.02 * yi as f64;
        for zi in 0..90 {
            let z0 = -0.9 + 0.02 * zi as f64;
            ivs += x_ray_intervals_in(&p, &path, y0, z0, &[(2.0, 3.28)])
                .unwrap()
                .len();
            n += 1;
        }
    }
    eprintln!("{n} rays, {ivs} intervals, {:?} per ray", t.elapsed() / n);
}

/// The ray sweep's result does not depend on its coarse stage (review of #459): the swept
/// intervals at `COARSE` 1e-4 and 5e-2 are the same bit for bit, on the rays of a correct M6
/// helix and of one 0.0068 mm too wide (a flank gouge), X and Y, among them swept intervals
/// narrower than 5e-2 mm.
#[test]
fn the_result_does_not_depend_on_the_coarse_stage() {
    let tooth = mill(Some(0.125), None).shape().unwrap().teeth[0].clone();
    let mut narrow = 0;
    let mut compared = 0;
    for e in [1.4, 1.4068] {
        let path = TipPath::Helix(Helix {
            cx: 0.0,
            cy: 0.0,
            e,
            alpha0: 0.0,
            sweep: 2.0 * PI,
            z0: -0.909,
            k: 1.0 / (2.0 * PI),
        });
        // A grid of rays, and rays grazing the tooth's outermost reach `e + R`, whose swept
        // intervals are short.
        let grazing = [1e-4, 3e-4, 1e-3].map(|d| e + 1.6 - d);
        let ys: Vec<f64> = (0..40)
            .map(|yi| -3.05 + 0.1531 * yi as f64)
            .chain(grazing)
            .collect();
        for y0 in ys {
            for zi in 0..12 {
                let z0 = -0.9 + 0.147 * zi as f64;
                for path in [path, path.swapped()] {
                    let all = [(f64::NEG_INFINITY, f64::INFINITY)];
                    let fine = x_ray_intervals_coarse(&tooth, &path, y0, z0, &all, 1e-4).unwrap();
                    let coarse = x_ray_intervals_coarse(&tooth, &path, y0, z0, &all, 5e-2).unwrap();
                    assert_eq!(fine, coarse, "e {e} y {y0} z {z0}");
                    narrow += fine.iter().filter(|v| v.1 - v.0 < 5e-2).count();
                    compared += fine.len();
                }
            }
        }
    }
    assert!(
        narrow > 0 && compared > 500,
        "{narrow} narrow of {compared} intervals"
    );
}

/// A stretch whose chord vanishes inside it and comes back (review of #459): an arc of radius 5
/// (wider than the tooth's 1.6) around ψ = π/2, at the crest's height, against a ray 3e-7 mm
/// beyond the tooth's reach there. Where |ψ − π/2| < 3.5e-4 the section misses the ray, and the
/// path moves sideways faster than the chord widens, so the sweep is two pieces about 0.0015 mm
/// apart. The arc is placed so that one seed stretch holds the whole gap and its midpoint still
/// has a chord: calling that stretch tight from its chord and outer bound alone fills the gap. At
/// both coarse stages every point of a dense sample agrees with the exact Z test, and the two
/// results are equal.
#[test]
fn a_stretch_whose_chord_vanishes_inside_keeps_both_pieces() {
    let tooth = mill(Some(0.125), None).shape().unwrap().teeth[0].clone();
    let path = TipPath::Helix(Helix {
        cx: 0.0,
        cy: 0.0,
        e: 5.0,
        alpha0: 0.5 * PI - 8.0 * 0.005 - 0.0035,
        sweep: 0.08,
        z0: 0.0,
        k: 0.0,
    });
    let (y0, z0) = (5.0 - 1.6 - 3e-7, 0.4);
    let all = [(f64::NEG_INFINITY, f64::INFINITY)];
    let fine = x_ray_intervals_coarse(&tooth, &path, y0, z0, &all, 1e-4).unwrap();
    let coarse = x_ray_intervals_coarse(&tooth, &path, y0, z0, &all, 5e-2).unwrap();
    assert_eq!(fine, coarse);
    assert!(fine.len() >= 2, "{fine:?}");
    let mut gap = 0;
    for qi in 0..=80_000 {
        let q = -0.4 + 1e-5 * qi as f64;
        let col = column(&tooth, &path, q, y0);
        if holds(&col, z0, -ARC_EPS) {
            assert!(holds(&fine, q, 1e-6), "{q} swept, not in {fine:?}");
        }
        if !holds(&col, z0, ARC_EPS) {
            assert!(!holds(&fine, q, -1e-6), "{q} not swept, in {fine:?}");
            gap += usize::from(q.abs() < 1e-3);
        }
    }
    assert!(gap > 50, "{gap}");
}
