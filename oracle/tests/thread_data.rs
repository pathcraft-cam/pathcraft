//! The thread as data and the thread mill's pieces (oracle.md §2c items 1 and 4): the ISO 68-1
//! basic profile from its formulas, the screw symmetry of the wall, the axial distance and its
//! lead-angle bound, the checks on the data, and the oracle's own reading of a thread mill. That
//! reading is cross-checked against `pathcraft-tool`'s independent `ThreadForm`: two derivations
//! of the same shape must agree, so a mistake in either shows up.

use pathcraft_geom::m;
use pathcraft_oracle::dexel::thread_material;
use pathcraft_oracle::thread::Hand;
use pathcraft_oracle::thread::MillData;
use pathcraft_oracle::thread::ThreadError;
use pathcraft_oracle::thread::ThreadKind;
use pathcraft_oracle::thread::ThreadSpec;
use pathcraft_tool::Cutter;
use std::f64::consts::TAU;

fn m6(kind: ThreadKind, hand: Hand) -> ThreadSpec {
    ThreadSpec {
        crest_d: pathcraft_oracle::thread::basic_crest_d(6.0, 1.0, kind),
        root_d: pathcraft_oracle::thread::basic_root_d(6.0, 1.0, kind),
        axis_point: [10.0, 20.0, 0.0],
        axis_dir: [0.0, 0.0, 1.0],
        major_d: 6.0,
        pitch: 1.0,
        hand,
        kind,
        z_lo: -12.0,
        z_hi: 0.0,
        phase_z: -0.3,
    }
}

#[test]
fn the_basic_profile_has_the_iso_flats_and_flanks() {
    let t = m6(ThreadKind::Internal, Hand::Right);
    let h = 0.75f64.sqrt();
    assert!((t.h_fund() - h).abs() < 1e-15);
    assert!((t.minor_d() - (6.0 - 1.25 * h)).abs() < 1e-12);
    let (r1, r2) = (0.5 * t.minor_d(), 3.0);
    // The minor flat is P/4 wide, the major flat P/8, the flank 5P/16 axially over 5/8 H.
    for s in [-0.125, -0.06, 0.0, 0.1, 0.125] {
        assert_eq!(t.wall_radius(s), r1, "{s}");
    }
    for s in [0.4375, 0.47, 0.5, -0.5, -0.4375, 1.5] {
        assert_eq!(t.wall_radius(s), r2, "{s}");
    }
    let mid = 0.125 + 5.0 / 32.0;
    assert!((t.wall_radius(mid) - 0.5 * (r1 + r2)).abs() < 1e-12);
    // The flank's slope: 30° from the plane normal to the axis (dr/ds = tan 60°).
    let slope = (t.wall_radius(0.3) - t.wall_radius(0.2)) / 0.1;
    assert!((slope - 3f64.sqrt()).abs() < 1e-9, "{slope}");
    // Periodic.
    for s in [0.07, 0.29, 0.44] {
        assert!((t.wall_radius(s) - t.wall_radius(s + 3.0)).abs() < 1e-12);
    }
}

#[test]
fn the_wall_is_invariant_under_its_screw_motion() {
    for hand in [Hand::Right, Hand::Left] {
        for kind in [ThreadKind::Internal, ThreadKind::External] {
            let t = m6(kind, hand);
            let sign = if hand == Hand::Right { 1.0 } else { -1.0 };
            for (r, th, z) in [(2.6, 0.3, -5.0), (2.9, 2.0, -3.3), (2.5, -1.2, -7.7)] {
                let at = |th: f64, z: f64| [10.0 + r * m::cos(th), 20.0 + r * m::sin(th), z];
                let base = t.is_material(at(th, z));
                for phi in [0.4, 1.7, 3.9] {
                    let p = at(th + phi, z + sign * t.pitch * phi / TAU);
                    assert_eq!(
                        t.is_material(p),
                        base,
                        "{hand:?} {kind:?} {r} {th} {z} {phi}"
                    );
                    assert!((t.axial_distance(p) - t.axial_distance(at(th, z))).abs() < 1e-9);
                }
            }
        }
    }
}

#[test]
fn material_and_distance_on_the_minor_flat() {
    let t = m6(ThreadKind::Internal, Hand::Right);
    let r1 = 0.5 * t.minor_d();
    // On θ = 0 at z = phase_z the minor flat's middle: material from r1 out.
    let p = |r: f64| [10.0 + r, 20.0, -0.3];
    assert!(t.is_material(p(r1 + 0.01)));
    assert!(!t.is_material(p(r1 - 0.01)));
    assert!((t.axial_distance(p(r1 + 0.05)) - 0.05).abs() < 1e-12);
    let ext = m6(ThreadKind::External, Hand::Right);
    assert!(!ext.is_material(p(r1 + 0.01)));
    assert!(ext.is_material(p(r1 - 0.01)));
    // The ring and the Z range decide; outside them the mesh does.
    assert!(t.decides(p(r1 + 0.01)));
    assert!(!t.decides(p(r1 - 0.01)));
    assert!(!t.decides([10.0 + r1 + 0.1, 20.0, 0.5]));
}

/// D116: the crest is cut off at `crest_d`. Inside a hole drawn at 5.05 mm the wall stays at
/// the bore's radius where the basic profile's minor flat would stand, and the column between
/// `D₁/2` and the bore holds no material; around a stud drawn at 5.90 mm the major flat is the
/// stud's radius. The flanks and roots are the basic profile's. A crest outside `[D₁, D]` is
/// refused.
#[test]
fn the_crest_is_cut_off_at_crest_d() {
    let basic = m6(ThreadKind::Internal, Hand::Right);
    let r1 = 0.5 * basic.minor_d();
    let hole = ThreadSpec {
        crest_d: 5.05,
        ..basic
    };
    assert_eq!(hole.check(), Ok(()));
    assert_eq!(hole.wall_radii(), (2.525, 3.0));
    // θ = 0, z = phase_z: the middle of the minor flat.
    let p = |r: f64, z: f64| [10.0 + r, 20.0, z];
    assert_eq!(hole.wall_radius(0.0), 2.525);
    assert!(basic.is_material(p(r1 + 0.01, -0.3)));
    assert!(!hole.is_material(p(r1 + 0.01, -0.3)));
    assert!(hole.is_material(p(2.526, -0.3)));
    assert!((hole.axial_distance(p(2.575, -0.3)) - 0.05).abs() < 1e-12);
    // The major flat (half a pitch away) and the flank between are the basic profile's.
    for s in [0.2, 0.3, 0.45, 0.5] {
        assert_eq!(hole.wall_radius(s), basic.wall_radius(s).max(2.525), "{s}");
    }
    assert_eq!(hole.wall_radius(0.5), 3.0);
    // The column at radius r1 + 0.05, inside the bore: no material; at 2.6 as the basic one.
    let col = |t: &ThreadSpec, r: f64| thread_material(t, 10.0 + r, 20.0, -8.0, 0.0, 256);
    assert_eq!(col(&hole, r1 + 0.05), Ok(Vec::new()));
    assert!(!col(&basic, r1 + 0.05).unwrap().is_empty());
    assert_eq!(col(&hole, 2.6), col(&basic, 2.6));

    let stud = ThreadSpec {
        crest_d: 5.9,
        ..m6(ThreadKind::External, Hand::Right)
    };
    assert_eq!(stud.check(), Ok(()));
    assert_eq!(stud.wall_radii(), (r1, 2.95));
    // z = phase_z − P/2: the middle of the major flat.
    assert!(stud.is_material(p(2.94, -0.8)));
    assert!(!stud.is_material(p(2.96, -0.8)));
    assert!(m6(ThreadKind::External, Hand::Right).is_material(p(2.96, -0.8)));
    assert!((stud.axial_distance(p(2.9, -0.8)) - 0.05).abs() < 1e-12);
    assert_eq!(col(&stud, 2.97), Ok(Vec::new()));

    for crest_d in [r1 * 2.0 - 1e-6, 6.0 + 1e-6, f64::NAN, f64::INFINITY] {
        let bad = ThreadSpec { crest_d, ..basic };
        assert!(
            matches!(bad.check(), Err(ThreadError::Invalid(_))),
            "{crest_d}"
        );
    }
}

/// D116 (c): with `root_d` deeper than basic the wall's flanks run on past the basic root to
/// `root_d/2`, where its root flat is; the target keeps the basic root. An M6×1 nut's root at
/// `D + H/4` (the flanks meet at `D/2 + H/8`, half a pitch from the minor flat's middle), a
/// bolt's at `d₃ = D₁ − H/6`. The thread decides out to the root. A root outside the basic root
/// and the flanks' meeting point is refused.
#[test]
fn the_root_runs_on_to_root_d() {
    let h = 0.75f64.sqrt();
    let basic = m6(ThreadKind::Internal, Hand::Right);
    let (r1, r2) = (0.5 * basic.minor_d(), 3.0);
    let nut = ThreadSpec {
        root_d: 6.0 + 0.25 * h,
        ..basic
    };
    assert_eq!(nut.check(), Ok(()));
    let tip = r2 + h / 8.0;
    assert!((nut.wall_radii().1 - tip).abs() < 1e-12);
    assert_eq!(nut.target_radii(), basic.wall_radii());
    assert!((nut.ring_radii().1 - tip).abs() < 1e-12);
    assert!((nut.wall_radius(0.5) - tip).abs() < 1e-12);
    // On the flank's line past D: 7P/16 + P/32 from the minor flat's middle.
    let s = 7.0 / 16.0 + 1.0 / 32.0;
    assert!((nut.wall_radius(s) - (r2 + h / 16.0)).abs() < 1e-12);
    assert_eq!(nut.target_radius(s), r2);
    for s in [0.0, 0.1, 0.2, 0.3, 0.4, 7.0 / 16.0] {
        assert_eq!(nut.wall_radius(s), basic.wall_radius(s), "{s}");
    }
    // θ = 0, z = phase_z − P + s, within the Z range.
    let p = |r: f64, s: f64| [10.0 + r, 20.0, -1.3 + s];
    let q = p(r2 + 0.05, 0.5);
    assert!(nut.decides(q) && !basic.decides(q));
    assert!(!nut.is_material(q));
    assert!(nut.is_target_material(q));
    assert!(nut.is_material(p(r2 + 0.05, 0.2)));
    assert!((nut.target_axial_distance(p(r2 - 0.05, 0.5)) - 0.05).abs() < 1e-12);
    // A column at r2 + 0.05 holds the root's groove: material except |s′| > a.
    let col = |t: &ThreadSpec, r: f64| thread_material(t, 10.0 + r, 20.0, -1.3, -0.3, 256);
    let a = 7.0 / 16.0 + 0.05 * 0.5 / (5.0 * h / 8.0) * (5.0 / 16.0) / 0.5;
    let iv = col(&nut, r2 + 0.05).unwrap();
    assert_eq!(iv.len(), 2, "{iv:?}");
    assert!((iv[0].1 - (-1.3 + a)).abs() < 1e-12, "{iv:?} {a}");
    assert!((iv[1].0 - (-0.3 - a)).abs() < 1e-12, "{iv:?} {a}");

    let bolt0 = m6(ThreadKind::External, Hand::Right);
    let bolt = ThreadSpec {
        root_d: 2.0 * r1 - h / 6.0,
        ..bolt0
    };
    assert_eq!(bolt.check(), Ok(()));
    let d3 = r1 - h / 12.0;
    assert!((bolt.wall_radii().0 - d3).abs() < 1e-12);
    assert!((bolt.ring_radii().0 - d3).abs() < 1e-12);
    assert!((bolt.wall_radius(0.0) - d3).abs() < 1e-12);
    assert_eq!(bolt.target_radius(0.0), r1);
    // The root flat at d₃ is P/6 wide: the flank's line meets it P/12 from the middle.
    assert!((bolt.wall_radius(1.0 / 12.0) - d3).abs() < 1e-12);
    assert!((bolt.wall_radius(0.1) - (d3 + (0.1 - 1.0 / 12.0) * 2.0 * h)).abs() < 1e-12);
    let q = p(r1 - 0.05, 0.0);
    assert!(bolt.decides(q) && !bolt0.decides(q));
    assert!(!bolt.is_material(q) && bolt.is_target_material(q));

    for (t, root_d) in [
        (basic, 6.0 - 1e-6),
        (basic, 6.0 + 0.25 * h + 1e-6),
        (bolt0, 2.0 * r1 + 1e-6),
        (bolt0, 2.0 * r1 - 0.5 * h - 1e-6),
        (basic, f64::NAN),
    ] {
        let bad = ThreadSpec { root_d, ..t };
        assert!(
            matches!(bad.check(), Err(ThreadError::Invalid(_))),
            "{root_d}"
        );
    }
}

#[test]
fn the_lead_angle_bounds_the_axial_distance() {
    let t = m6(ThreadKind::Internal, Hand::Right);
    let d2 = 6.0 - 0.75 * t.h_fund();
    assert!((t.lead_angle() - m::atan(1.0 / (std::f64::consts::PI * d2))).abs() < 1e-15);
    // M6×1: 3.40°.
    assert!((t.lead_angle().to_degrees() - 3.404).abs() < 1e-3);
}

#[test]
fn bad_thread_data_is_refused() {
    let ok = m6(ThreadKind::Internal, Hand::Right);
    assert_eq!(ok.check(), Ok(()));
    let mut tilted = ok;
    tilted.axis_dir = [0.0, 0.1, 1.0];
    assert!(matches!(tilted.check(), Err(ThreadError::Axis(_))));
    let mut down = ok;
    down.axis_dir = [0.0, 0.0, -1.0];
    assert!(matches!(down.check(), Err(ThreadError::Axis(_))));
    for bad in [
        ThreadSpec {
            crest_d: pathcraft_oracle::thread::basic_crest_d(ok.major_d, 0.0, ok.kind),
            root_d: pathcraft_oracle::thread::basic_root_d(ok.major_d, 0.0, ok.kind),
            pitch: 0.0,
            ..ok
        },
        ThreadSpec {
            crest_d: pathcraft_oracle::thread::basic_crest_d(ok.major_d, 7.0, ok.kind),
            root_d: pathcraft_oracle::thread::basic_root_d(ok.major_d, 7.0, ok.kind),
            pitch: 7.0,
            ..ok
        },
        ThreadSpec {
            crest_d: pathcraft_oracle::thread::basic_crest_d(f64::NAN, ok.pitch, ok.kind),
            root_d: pathcraft_oracle::thread::basic_root_d(f64::NAN, ok.pitch, ok.kind),
            major_d: f64::NAN,
            ..ok
        },
        ThreadSpec { z_hi: -12.0, ..ok },
        ThreadSpec {
            axis_point: [f64::INFINITY, 0.0, 0.0],
            ..ok
        },
    ] {
        assert!(
            matches!(bad.check(), Err(ThreadError::Invalid(_))),
            "{bad:?}"
        );
    }
}

fn mills() -> Vec<MillData> {
    let base = MillData {
        d: 4.8,
        form_angle: 60.0,
        crest_flat: Some(0.125),
        crest_r: None,
        teeth: 1,
        pitch: None,
        neck_d: 3.2,
        neck_len: 12.0,
        shank_d: 6.0,
    };
    vec![
        base,
        MillData {
            crest_flat: Some(0.0),
            ..base
        },
        MillData {
            crest_flat: None,
            crest_r: Some(0.1),
            ..base
        },
        MillData {
            teeth: 4,
            pitch: Some(1.0),
            ..base
        },
        MillData {
            crest_flat: None,
            crest_r: Some(0.08),
            teeth: 3,
            pitch: Some(0.7),
            neck_d: 2.0,
            ..base
        },
        MillData {
            form_angle: 55.0,
            teeth: 2,
            pitch: Some(2.5),
            ..base
        },
    ]
}

fn cutter(m: &MillData) -> Cutter {
    Cutter::ThreadMill {
        d: m.d,
        form_angle: m.form_angle,
        crest_flat: m.crest_flat,
        crest_r: m.crest_r,
        teeth: m.teeth,
        pitch: m.pitch,
        neck_d: m.neck_d,
        neck_len: m.neck_len,
    }
}

/// The oracle's pieces and `pathcraft-tool`'s `ThreadForm` are two derivations of one shape:
/// the section radius and the lower envelope agree at every sampled height and radius.
#[test]
fn the_oracle_reads_a_thread_mill_as_the_tool_crate_does_independently() {
    for data in mills() {
        let shape = data.shape().unwrap();
        let form = cutter(&data).thread_form().unwrap();
        assert!((shape.neck_top - form.neck_top()).abs() < 1e-9, "{data:?}");
        assert!(
            (shape.teeth_top - form.teeth_height()).abs() < 1e-9,
            "{data:?}"
        );
        let n = 4000;
        for i in 0..=n {
            let h = shape.neck_top * i as f64 / n as f64;
            let a = shape.section_radius(h).unwrap();
            let b = form.section_radius(h).unwrap();
            assert!((a - b).abs() < 1e-9, "{data:?} at h {h}: {a} vs {b}");
        }
        for i in 0..=n {
            let rho = shape.crest_radius * i as f64 / n as f64;
            let a = shape.lower(rho).unwrap();
            let b = form.lower(rho).unwrap();
            assert!((a - b).abs() < 1e-9, "{data:?} at ρ {rho}: {a} vs {b}");
        }
        assert_eq!(shape.lower(shape.crest_radius + 1e-6), None);
    }
}

#[test]
fn bad_thread_mill_data_is_refused() {
    let ok = mills()[0];
    for bad in [
        MillData { neck_d: 4.8, ..ok },
        MillData { neck_d: 0.0, ..ok },
        MillData {
            form_angle: 180.0,
            ..ok
        },
        MillData {
            crest_flat: None,
            ..ok
        },
        MillData {
            crest_r: Some(0.1),
            ..ok
        },
        MillData {
            crest_flat: Some(-0.1),
            ..ok
        },
        MillData { teeth: 0, ..ok },
        MillData {
            teeth: 3,
            pitch: None,
            ..ok
        },
        MillData {
            teeth: 3,
            pitch: Some(0.1),
            ..ok
        },
        MillData {
            crest_flat: None,
            crest_r: Some(5.0),
            ..ok
        },
        MillData { d: f64::NAN, ..ok },
        MillData {
            neck_len: -1.0,
            ..ok
        },
    ] {
        assert!(bad.shape().is_err(), "{bad:?}");
    }
}

/// A pitch so fine that the thread has more turns than the sweep's bound is refused at once
/// (review of #459): before, a column's wall pushed one interval a turn, about 1e10 for a
/// pitch of 1e-9 mm over 10 mm.
#[test]
fn a_thread_of_too_many_turns_is_refused() {
    use pathcraft_oracle::thread::{Hand, ThreadError, ThreadKind, ThreadSpec};
    let t = ThreadSpec {
        crest_d: pathcraft_oracle::thread::basic_crest_d(6.0, 1e-9, ThreadKind::Internal),
        root_d: pathcraft_oracle::thread::basic_root_d(6.0, 1e-9, ThreadKind::Internal),
        axis_point: [0.0, 0.0, 0.0],
        axis_dir: [0.0, 0.0, 1.0],
        major_d: 6.0,
        pitch: 1e-9,
        hand: Hand::Right,
        kind: ThreadKind::Internal,
        z_lo: -10.0,
        z_hi: 0.0,
        phase_z: 0.0,
    };
    assert!(matches!(t.check(), Err(ThreadError::Invalid(_))));
    let ok = ThreadSpec {
        crest_d: pathcraft_oracle::thread::basic_crest_d(t.major_d, 1.0, t.kind),
        root_d: pathcraft_oracle::thread::basic_root_d(t.major_d, 1.0, t.kind),
        pitch: 1.0,
        ..t
    };
    assert!(ok.check().is_ok());
}
