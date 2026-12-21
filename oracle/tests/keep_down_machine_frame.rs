//! Keep-down rapids against machine-frame fixtures (#42; oracle.md §2 step 3 "Rapids", D121
//! Q1 (a), D123). The issue found a generator that kept its keep-down rapids clear of
//! workpiece-frame fixtures but not of machine-frame ones. These are its two cases with the
//! rapids written by hand: the oracle reports each the same way in either frame.
//!
//! The machine's G54 origin is [150, 150, −40] (the issue's `wcs_hint`), so a machine-frame
//! fixture is the workpiece-frame box moved by it. The stock is 40 × 40 mm, its top at z = 0.

mod common;
use common::*;
use pathcraft_geom::Vec3;
use pathcraft_oracle::FixtureFrame;
use pathcraft_oracle::KeepOut;
use pathcraft_oracle::RapidPolicy;
use pathcraft_oracle::Report;
use pathcraft_oracle::code;
use pathcraft_oracle::verify;
use pathcraft_tool::HolderSection;

const ORIGIN: Vec3 = Vec3::new(150.0, 150.0, -40.0);

/// A fixture given in workpiece coordinates, stated in `frame`.
fn tower(frame: FixtureFrame, min: Vec3, max: Vec3) -> KeepOut {
    let at = |p: Vec3| match frame {
        FixtureFrame::Machine => p + ORIGIN,
        _ => p,
    };
    KeepOut {
        name: "tower".into(),
        min: at(min),
        max: at(max),
        frame,
    }
}

/// T1, a flat cutter of diameter `d` with the given stickout and a Ø30 holder from its
/// stickout up, under keep-down rapids at the owner's minimum clearance.
fn job(d: f64, stickout: f64, fixture: KeepOut) -> pathcraft_oracle::VerifyInput {
    let mut inp = input(
        box_mesh(v(0.0, 0.0, -10.0), v(40.0, 40.0, -8.0)),
        v(0.0, 0.0, -10.0),
        v(40.0, 40.0, 0.0),
    );
    inp.limits.wcs_origin = Some(ORIGIN);
    inp.expect.rapid_policy = RapidPolicy::KeepDown {
        clearance: tolerances().rapid_keep_down_min_mm,
    };
    inp.start = v(0.0, 0.0, 50.0);
    inp.fixtures.push(fixture);
    let mut t = flat_tool(1, d);
    t.flute_length = stickout - 5.0;
    t.stickout = stickout;
    t.gauge_length = stickout + 20.0;
    t.holder = vec![HolderSection {
        z0: stickout,
        z1: stickout + 30.0,
        d0: 30.0,
        d1: 30.0,
    }];
    inp.tools.insert(1, t);
    inp
}

/// A rapid along X at height `z` and y = `y`, entered and left above everything.
fn along(y: f64, z: f64) -> Vec<String> {
    let mut l = program(&[]);
    // The program's own clearance moves are at Z5; this one goes higher, above the tower.
    l.retain(|s| s != "G0 Z5");
    let body = [
        "G0 Z50".to_owned(),
        format!("G0 X-10 Y{}", f(y)),
        format!("G0 Z{}", f(z)),
        format!("G0 X80 Y{}", f(y)),
        "G0 Z50".to_owned(),
    ];
    let at = l.iter().position(|s| s == "M3 S18000").map_or(0, |i| i + 1);
    for (k, s) in body.into_iter().enumerate() {
        l.insert(at + k, s);
    }
    l
}

fn run(l: &[String], inp: &pathcraft_oracle::VerifyInput) -> Report {
    verify(&text(l), inp)
}

/// Case 1: a tower beside the rapids' path, its top at +35, outside the stock. The keep-down
/// rapids of the issue run at −0.43 (6 mm cutter, stickout 30) and 1.07 (2 mm cutter, stickout
/// 20), their holder faces 5.43 and 13.93 mm below the tower's top. The cutter passes 2 mm
/// from the tower (clear of `c`); the Ø30 holder overlaps it, so the holder meets it: `fixture_contact`, naming
/// the holder. With the holder face 1 mm above the top there is no contact.
#[test]
fn a_holder_below_a_machine_frame_towers_top_is_reported() {
    for frame in [FixtureFrame::Workpiece, FixtureFrame::Machine] {
        for (d, stickout, z) in [(6.0, 30.0, -0.43), (2.0, 20.0, 1.07)] {
            let r = d / 2.0;
            // The tower's near face 2 mm from the cutter's edge, the rapid at y = −20.
            let near = -20.0 + r + 2.0;
            let fixture = tower(frame, v(55.0, near, -10.0), v(65.0, near + 10.0, 35.0));
            let inp = job(d, stickout, fixture);
            let low = run(&along(-20.0, z), &inp);
            assert!(!low.pass, "{frame:?} Ø{d} at Z{z}: {:?}", blocks(&low));
            assert!(
                low.with_code(code::FIXTURE_CONTACT)
                    .any(|f| f.message.contains("holder")),
                "{frame:?} Ø{d} at Z{z}: {:?}",
                blocks(&low)
            );
            // The holder face 1 mm above the tower's top: no contact with it.
            let high = run(&along(-20.0, 36.0 - stickout), &inp);
            assert_eq!(
                high.count(code::HOLDER_CONTACT) + high.count(code::FIXTURE_CONTACT),
                0,
                "{frame:?} Ø{d} high: {:?}",
                blocks(&high)
            );
        }
    }
}

/// Case 2: a tower at y 46–47, its top at +0.5, outside the stock. The 2 mm cutter's keep-down
/// rapid at Z 1.07 passes it 0.74 mm sideways and 0.57 mm above (the issue's distances): inside
/// `c` = 1 mm in every direction, so `fixture_contact`. 1.1 mm sideways and 1.1 mm above, it
/// is clear.
#[test]
fn a_rapid_inside_c_of_a_machine_frame_tower_is_reported() {
    let c = tolerances().rapid_keep_down_min_mm;
    assert_eq!(c, 1.0, "the case is set around c = 1 mm");
    for frame in [FixtureFrame::Workpiece, FixtureFrame::Machine] {
        let fixture = tower(frame, v(10.0, 46.0, -10.0), v(30.0, 47.0, 0.5));
        let inp = job(2.0, 20.0, fixture);
        let y = 46.0 - 0.74 - 1.0;
        let near = run(&along(y, 0.5 + 0.57), &inp);
        assert!(!near.pass, "{frame:?}: {:?}", blocks(&near));
        assert!(
            near.with_code(code::FIXTURE_CONTACT)
                .any(|f| f.message.contains("keep-down")),
            "{frame:?}: {:?}",
            blocks(&near)
        );
        let clear = run(&along(46.0 - 1.1 - 1.0, 0.5 + 1.1), &inp);
        assert_eq!(
            clear.count(code::FIXTURE_CONTACT),
            0,
            "{frame:?}: {:?}",
            blocks(&clear)
        );
    }
}
