//! Fixtures (`KeepOut`, roadmap M1.15; oracle.md §2 step 3): contact with the cutter, the shank
//! and the column above it, by feeds, rapids and arcs, decided without the grid.

mod common;
use common::*;
use pathcraft_oracle::FixtureFrame;
use pathcraft_oracle::KeepOut;
use pathcraft_oracle::code;
use pathcraft_oracle::verify;

/// 40 × 20 stock with no part above z = −5, and a clamp at x 30..40, y 0..10 up to z = 5.
fn clamp_input() -> pathcraft_oracle::VerifyInput {
    let mut inp = input(
        box_mesh(v(0.0, 0.0, -10.0), v(40.0, 20.0, -5.0)),
        v(0.0, 0.0, -10.0),
        v(40.0, 20.0, 0.0),
    );
    inp.fixtures = vec![KeepOut {
        name: "clamp".into(),
        min: v(30.0, 0.0, -10.0),
        max: v(40.0, 10.0, 5.0),
        frame: FixtureFrame::Workpiece,
    }];
    inp.expect.clearance = pathcraft_oracle::Clearance::Plane { z: 10.0 };
    inp.start = v(0.0, 0.0, 10.0);
    inp
}

fn feed_to(x: f64) -> (Vec<String>, String) {
    let cut = format!("G1 X{} F800", f(x));
    let lines = program(&[
        "G0 Z10".to_owned(),
        "G0 X-5 Y5".to_owned(),
        "G0 Z1".to_owned(),
        "G1 Z-2 F300".to_owned(),
        cut.clone(),
        "G0 Z10".to_owned(),
    ]);
    (lines, cut)
}

#[test]
fn a_feed_move_reaching_the_clamp_is_fixture_contact_and_one_just_short_passes() {
    // Cutter radius 3: the edge reaches x + 3.
    let (lines, _) = feed_to(26.99);
    let r = verify(&text(&lines), &clamp_input());
    assert_eq!(r.count(code::FIXTURE_CONTACT), 0, "{:?}", blocks(&r));
    // 0.001 mm into the clamp, between cell centres: no grid would see it.
    let (lines, cut) = feed_to(27.001);
    let r = verify(&text(&lines), &clamp_input());
    let c: Vec<_> = r.with_code(code::FIXTURE_CONTACT).collect();
    let feeds: Vec<_> = c.iter().filter(|x| x.message.starts_with("feed")).collect();
    assert_eq!(feeds.len(), 1, "{:?}", blocks(&r));
    assert_eq!(feeds[0].line, line_of(&lines, &cut));
    // The retract beside the clamp touches it too: the column above the shank stands for the
    // unknown holder.
    assert!(c.iter().any(|x| x.message.starts_with("rapid")));
    assert!(!r.pass);
}

#[test]
fn rapids_below_the_clamp_top_touch_it_and_above_it_do_not() {
    for (z, hit) in [(4.0, true), (5.5, false)] {
        let rapid = format!("G0 X45 Z{}", f(z));
        let lines = program(&[
            "G0 Z10".to_owned(),
            "G0 X-5 Y5".to_owned(),
            format!("G0 Z{}", f(z)),
            rapid.clone(),
            "G0 Z10".to_owned(),
        ]);
        let mut inp = clamp_input();
        inp.expect.clearance = pathcraft_oracle::Clearance::Plane { z: 1.0 };
        let r = verify(&text(&lines), &inp);
        let c: Vec<_> = r.with_code(code::FIXTURE_CONTACT).collect();
        if hit {
            assert_eq!(c.len(), 1, "z {z}: {:?}", blocks(&r));
            assert_eq!(c[0].line, line_of(&lines, &rapid));
        } else {
            assert!(c.is_empty(), "z {z}: {:?}", blocks(&r));
        }
    }
}

#[test]
fn a_wide_shank_passing_a_tall_clamp_is_fixture_contact() {
    let mut inp = clamp_input();
    inp.fixtures[0].max.z = 30.0;
    let t = inp.tools.get_mut(&1).unwrap();
    t.shank_d = 10.0;
    inp.expect.clearance = pathcraft_oracle::Clearance::Plane { z: 40.0 };
    inp.start = v(0.0, 0.0, 40.0);
    // The cutter stays 4 mm clear (radius 3), the shank (radius 5) does not.
    let pass = "G1 X34 F800".to_owned();
    let lines = program(&[
        "G0 Z40".to_owned(),
        "G0 X-5 Y14".to_owned(),
        "G0 Z1".to_owned(),
        "G1 Z-2 F300".to_owned(),
        pass.clone(),
        "G0 Z40".to_owned(),
    ]);
    let r = verify(&text(&lines), &inp);
    let c: Vec<_> = r.with_code(code::FIXTURE_CONTACT).collect();
    let feeds: Vec<_> = c.iter().filter(|x| x.message.starts_with("feed")).collect();
    assert_eq!(feeds.len(), 1, "{:?}", blocks(&r));
    assert_eq!(feeds[0].line, line_of(&lines, &pass));
    assert!(feeds[0].message.contains("shank"), "{}", feeds[0].message);
}

#[test]
fn an_arc_past_the_clamp_corner_is_checked_along_its_whole_sweep() {
    // A quarter circle about (26, 14) from angle 0° down to −90°: its ends stay more than 4 mm
    // from the clamp corner (30, 10), its middle comes within 5.657 − r of it.
    for (r, hit) in [(2.0, false), (3.2, true)] {
        let arc = format!("G2 X26 Y{} I{} J0 F800", f(14.0 - r), f(-r));
        let lines = program(&[
            "G0 Z10".to_owned(),
            format!("G0 X{} Y14", f(26.0 + r)),
            "G0 Z1".to_owned(),
            "G1 Z-2 F300".to_owned(),
            arc.clone(),
            "G0 Z10".to_owned(),
        ]);
        let rep = verify(&text(&lines), &clamp_input());
        let c: Vec<_> = rep.with_code(code::FIXTURE_CONTACT).collect();
        if hit {
            assert_eq!(c.len(), 1, "r {r}: {:?}", blocks(&rep));
            assert_eq!(c[0].line, line_of(&lines, &arc));
        } else {
            assert!(c.is_empty(), "r {r}: {:?}", blocks(&rep));
        }
    }
}

#[test]
fn machine_frame_fixtures_need_the_wcs_origin() {
    let mut inp = clamp_input();
    inp.fixtures[0].frame = FixtureFrame::Machine;
    // Origin at (100, 0, 0): the clamp in the WCS is at x −70..−60, out of the way.
    inp.limits.wcs_origin = Some(v(100.0, 0.0, 0.0));
    inp.limits.axes[0].max = Some(2000.0);
    let (lines, _) = feed_to(27.001);
    let r = verify(&text(&lines), &inp);
    assert_eq!(r.count(code::FIXTURE_CONTACT), 0, "{:?}", blocks(&r));
    // At the machine origin the clamp is where the workpiece frame has it.
    inp.limits.wcs_origin = Some(v(0.0, 0.0, 0.0));
    let r = verify(&text(&lines), &inp);
    assert!(r.count(code::FIXTURE_CONTACT) >= 1, "{:?}", blocks(&r));
    // Without the origin the fixture cannot be placed: a block finding, never a pass.
    inp.limits.wcs_origin = None;
    let (lines, _) = feed_to(10.0);
    let r = verify(&text(&lines), &inp);
    assert_eq!(r.count(code::UNSUPPORTED), 1, "{:?}", blocks(&r));
    assert!(!r.pass);
}

#[test]
fn a_fixture_that_is_not_a_box_is_invalid_input() {
    let mut inp = clamp_input();
    inp.fixtures[0].max.x = f64::NAN;
    let (lines, _) = feed_to(10.0);
    let r = verify(&text(&lines), &inp);
    assert!(r.count(code::INVALID_INPUT) >= 1, "{:?}", blocks(&r));
    assert!(!r.pass);
}
