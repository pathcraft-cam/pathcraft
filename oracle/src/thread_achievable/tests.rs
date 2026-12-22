use super::*;
use crate::thread::Hand;
use crate::thread::MillData;
use crate::thread::MillShape;

fn spec(kind: ThreadKind) -> ThreadSpec {
    ThreadSpec {
        crest_d: crate::thread::basic_crest_d(6.0, 1.0, kind),
        root_d: crate::thread::basic_root_d(6.0, 1.0, kind),
        axis_point: [0.0, 0.0, 0.0],
        axis_dir: [0.0, 0.0, 1.0],
        major_d: 6.0,
        pitch: 1.0,
        hand: Hand::Right,
        kind,
        z_lo: -3.0,
        z_hi: 0.0,
        phase_z: 0.0,
    }
}

fn shape(crest_flat: Option<f64>, crest_r: Option<f64>) -> MillShape {
    match (MillData {
        d: 3.2,
        form_angle: 60.0,
        crest_flat,
        crest_r,
        teeth: 1,
        pitch: None,
        neck_d: 2.0,
        neck_len: 5.0,
        shank_d: 4.0,
    })
    .shape()
    {
        Ok(s) => s,
        Err(e) => panic!("{e}"),
    }
}

fn achievable(t: &ThreadSpec, sh: &MillShape) -> Achievable {
    let teeth: Vec<&Piece> = sh.teeth.iter().take(1).collect();
    match Achievable::new(t, &teeth) {
        Some(a) => a,
        None => panic!("no achievable surface"),
    }
}

/// The largest gap between the wall and the reachable profile over one period.
fn worst_gap(t: &ThreadSpec, a: &Achievable) -> (f64, f64) {
    let sign = if t.kind == ThreadKind::Internal {
        1.0
    } else {
        -1.0
    };
    (0..4000)
        .map(|i| {
            let s = f64::from(i) / 4000.0;
            (sign * t.wall_radius(s) - a.reach_at(s), s)
        })
        .fold((0.0, 0.0), |b, x| if x.0 > b.0 { x } else { b })
}

/// A tooth that fills the ISO groove (the 60° flanks and a crest flat the root's width) reaches
/// all of it, inside (root P/8) and outside (root P/4), to within the sampling bound.
#[test]
fn a_tooth_that_fills_the_root_reaches_the_whole_groove() {
    for (kind, flat) in [(ThreadKind::Internal, 0.125), (ThreadKind::External, 0.25)] {
        let t = spec(kind);
        let a = achievable(&t, &shape(Some(flat), None));
        let (gap, s) = worst_gap(&t, &a);
        assert!(gap < 1e-3, "{kind:?}: {gap} at s = {s}");
    }
}

/// A crest rounded with radius `H/4` touches an external thread's root flat (P/4, on the minor
/// diameter) at its middle and the flanks on the flanks: it leaves the two root corners, each
/// `ρ꜀ (1/sin 60° − 1)` ≈ 0.0335 mm deep along the bisector, and nothing else.
#[test]
fn a_rounded_crest_leaves_the_root_corners() {
    let t = spec(ThreadKind::External);
    let rc = 0.25 * 0.75f64.sqrt();
    let a = achievable(&t, &shape(None, Some(rc)));
    // The corners lie at s = ±P/8 (the minor flat's ends); the flanks and the flat's middle
    // are reached.
    let sign = -1.0;
    let gap = |s: f64| sign * t.wall_radius(s) - a.reach_at(s);
    assert!(gap(0.0) < 1e-3, "{}", gap(0.0));
    assert!(gap(0.3) < 1e-3, "{}", gap(0.3));
    assert!(gap(-0.3) < 1e-3, "{}", gap(-0.3));
    // At a corner the radial gap is the arc's height above the flat's end.
    let at_corner = gap(0.125);
    let flat_end_gap = rc - (rc * rc - 0.125 * 0.125).sqrt();
    assert!(
        (at_corner - flat_end_gap).abs() < 2e-3,
        "{at_corner} against {flat_end_gap}"
    );
    // A point in the corner is excused; one below the reachable profile is measured to it.
    let r1 = 0.5 * t.minor_d();
    // Just outside the root flat's end, in the corner (external: air is r > W).
    assert_eq!(a.leftover(r1 + 0.001, 0.124), 0.0);
    // On the flank, 0.05 mm out from the wall into the groove (air): the distance to the
    // reachable profile, which is the wall there.
    let s = 0.3;
    let w = t.wall_radius(s);
    let d = a.leftover(w + 0.05, s);
    let along = 0.05 * pathcraft_geom::m::cos(std::f64::consts::PI / 3.0);
    assert!((d - along).abs() < 2e-3, "{d} against {along}");
}

/// Below the reachable profile the leftover is never more than the axial distance to the wall
/// (the profile lies inside the groove), and it is 1-Lipschitz along the axis.
#[test]
fn the_leftover_is_at_most_the_axial_distance_and_lipschitz() {
    for kind in [ThreadKind::Internal, ThreadKind::External] {
        let t = spec(kind);
        let a = achievable(&t, &shape(None, Some(0.15)));
        let sign = if kind == ThreadKind::Internal {
            1.0
        } else {
            -1.0
        };
        let r = 0.5 * (0.5 * t.minor_d() + 0.5 * t.major_d) - sign * 0.1;
        let mut prev: Option<f64> = None;
        for i in 0..2000 {
            let z = f64::from(i) * 0.0005;
            let p = [r, 0.0, z];
            let d = a.leftover(r, t.phase(0.0, z));
            let ax = if t.is_material(p) {
                0.0
            } else {
                t.axial_distance(p)
            };
            assert!(d <= ax + 1e-9, "{kind:?} z {z}: {d} against {ax}");
            if let Some(q) = prev {
                assert!(
                    (d - q).abs() <= 0.0005 + 1e-9,
                    "{kind:?} z {z}: {q} then {d}"
                );
            }
            prev = Some(d);
        }
    }
}

/// The search for the nearest point of the profile stops at half a period either way (the
/// profile repeats): the distance of a point far below it is the same as a search over two
/// whole periods.
#[test]
fn the_half_period_cap_does_not_change_the_distance() {
    for kind in [ThreadKind::Internal, ThreadKind::External] {
        let t = spec(kind);
        let a = achievable(&t, &shape(None, Some(0.15)));
        let sign = if kind == ThreadKind::Internal {
            1.0
        } else {
            -1.0
        };
        for (depth, s) in [(0.3, 0.1), (0.9, 0.37), (2.5, 0.81), (0.05, 0.5)] {
            let r = sign * (sign * t.wall_radius(s) - depth);
            let got = a.leftover(r, s);
            // Brute force over two periods either side.
            let rt = sign * r;
            let n = 8000;
            let mut brute = f64::INFINITY;
            for i in -n..n {
                let s0 = s + f64::from(i) * 2.0 / f64::from(n);
                let s1 = s0 + 2.0 / f64::from(n);
                brute = brute.min(seg_dist(
                    (s, rt),
                    (s0, a.reach_at(s0)),
                    (s1, a.reach_at(s1)),
                ));
            }
            assert!(
                (got - brute).abs() < 1e-3,
                "{kind:?} {depth} {s}: {got} against {brute}"
            );
        }
    }
}

/// The leftover query's scan over every segment within `gap` in phase (capped at half a
/// period): the search `leftover` prunes by blocks.
fn leftover_every_segment(a: &Achievable, r: f64, s: f64) -> f64 {
    let rt = a.sign * r;
    let gap = a.reach_at(s) - rt;
    if gap <= 0.0 {
        return 0.0;
    }
    let mut best = gap;
    let half = (a.reach.len() / 2) as i64 + 1;
    let span = ((gap / a.step).ceil() as i64 + 1).min(half);
    let base = (s / a.step).floor() as i64;
    for j in -span..=span {
        let s0 = (base + j) as f64 * a.step;
        let s1 = s0 + a.step;
        best = best.min(seg_dist(
            (s, rt),
            (s0, a.reach_at(s0)),
            (s1, a.reach_at(s1)),
        ));
    }
    best
}

/// The block pruning skips only segments that cannot be nearer: over points at every phase and
/// at depths from a hair to past the thread's height, inside and outside, with a sharp, a flat
/// and a rounded crest, the distance is the one every segment gives, to the last bit.
#[test]
fn the_pruned_leftover_is_the_distance_over_every_segment() {
    for kind in [ThreadKind::Internal, ThreadKind::External] {
        let t = spec(kind);
        for sh in [
            shape(Some(0.0), None),
            shape(Some(0.125), None),
            shape(None, Some(0.15)),
        ] {
            let a = achievable(&t, &sh);
            for i in 0..397 {
                let s = -1.3 + f64::from(i) * 0.0173;
                for depth in [1e-6, 0.004, 0.03, 0.2, 0.55, 1.4, 3.0] {
                    let r = a.sign * (a.reach_at(s) - depth);
                    let (got, want) = (a.leftover(r, s), leftover_every_segment(&a, r, s));
                    assert_eq!(got.to_bits(), want.to_bits(), "{kind:?} {s} {depth}");
                }
            }
        }
    }
}
