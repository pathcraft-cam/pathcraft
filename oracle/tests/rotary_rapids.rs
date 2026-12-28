//! Rapids beside walls the tool just cut, on the tri-dexel stock of a rotary setup and on the
//! heightmap of a table setup (#140; oracle.md §2 step 3, `TriDexel::rapid_contact_frame`).
//!
//! A wall the tool cut ends on the edge of the tool's footprint. The heightmap's cells beside
//! the tool carry the height the cut left them, so it passes a retract or a re-entry there; the
//! tri-dexel's X and Y rays end on the footprint's edge, within the rounding of their ends, and
//! counted that as contact. These tests hold both models to the same verdict on such tangent
//! walls, and hold that stock reaching into the tool past `touch` (the rounding of the rays'
//! ends) is still reported. Elsewhere the models differ by their sampling: sideways the rays
//! see stock a few micrometres into the tool, the heightmap only at its cell centres.
//!
//! The setup: a 40 × 20 × 20 mm bar about X, a 40 × 8 × 8 mm part inside it (each face 6 mm
//! under the stock's), T1 the 6 mm flat cutter, the lattice at 0.25 mm. On the rotary setup
//! the machine is a fourth axis (A about X through the origin) under a clearance cylinder of
//! radius 20 mm; on the table the same bar stands under a clearance plane at Z20. The bar is
//! symmetric about X, so a program at A = 0 or A = 90 cuts the same shape as on the table, and
//! at A = 90 every ray runs across the tool axis or along it in another family.

mod common;
use common::*;
use pathcraft_geom::UnitVec3;
use pathcraft_kin::Chain;
use pathcraft_kin::Joint;
use pathcraft_kin::JointKind;
use pathcraft_kin::Range;
use pathcraft_oracle::AxisLimit;
use pathcraft_oracle::Clearance;
use pathcraft_oracle::Report;
use pathcraft_oracle::VerifyInput;
use pathcraft_oracle::code;
use pathcraft_oracle::verify;

fn fourth_axis() -> Chain {
    let lin = |name: &str, d: pathcraft_geom::Vec3| Joint {
        name: name.into(),
        dir: UnitVec3::new(d).expect("a unit vector"),
        kind: JointKind::Linear { limits: None },
        max_feed: 5000.0,
        max_accel: 500.0,
    };
    let a = Joint {
        name: "A".into(),
        dir: UnitVec3::X,
        kind: JointKind::Rotary {
            pivot: v(0.0, 0.0, 0.0),
            range: Range::Continuous,
        },
        max_feed: 3600.0,
        max_accel: 500.0,
    };
    Chain::new(
        vec![
            lin("X", v(1.0, 0.0, 0.0)),
            lin("Y", v(0.0, 1.0, 0.0)),
            lin("Z", v(0.0, 0.0, 1.0)),
            a,
        ],
        &["A"],
        &["X", "Y", "Z"],
    )
    .expect("a valid chain")
}

fn table() -> VerifyInput {
    let mut inp = input(
        box_mesh(v(0.0, -4.0, -4.0), v(40.0, 4.0, 4.0)),
        v(0.0, -10.0, -10.0),
        v(40.0, 10.0, 10.0),
    );
    inp.expect.clearance = Clearance::Plane { z: 20.0 };
    inp.start = v(0.0, 0.0, 30.0);
    inp.resolution.cell = 0.25;
    inp
}

fn rotary() -> VerifyInput {
    let mut inp = table();
    inp.kinematics = fourth_axis();
    inp.limits.axes.push(AxisLimit {
        name: 'A',
        min: None,
        max: None,
        max_feed: 3600.0,
    });
    inp.expect.clearance = Clearance::Cylinder {
        point: v(0.0, 0.0, 0.0),
        axis: UnitVec3::X,
        radius: 20.0,
        unit_body_in_fixtures: true,
    };
    inp
}

/// The program around `body`: on the table without a rotary word, on the rotary setup at `A`.
fn prog(a: Option<f64>, body: &[String]) -> Vec<String> {
    let mut l: Vec<String> = [
        "(PathCraft rotary rapid test)",
        "G21",
        "G17 G90 G91.1 G94",
        "G40 G80 G49",
        "G54",
        "G0 Z30",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    if let Some(a) = a {
        l.push(format!("G0 A{}", f(a)));
    }
    l.push("M3 S18000".into());
    l.extend(body.iter().cloned());
    l.extend(["G0 Z30", "M5", "M9", "M30"].iter().map(|s| s.to_string()));
    l
}

fn lines(body: &[&str]) -> Vec<String> {
    body.iter().map(|s| s.to_string()).collect()
}

/// The setups a body runs on: the table, and the rotary setup at A = 0 and A = 90.
fn setups(body: &[String]) -> Vec<(String, Vec<String>, Report)> {
    let mut out = Vec::new();
    let l = prog(None, body);
    let r = verify(&text(&l), &table());
    out.push(("table".to_owned(), l, r));
    for a in [0.0, 90.0] {
        let l = prog(Some(a), body);
        let r = verify(&text(&l), &rotary());
        out.push((format!("A{a}"), l, r));
    }
    out
}

/// The body passes on the table and at both indices: on these tangent walls both models give the
/// same verdict.
fn passes_everywhere(body: &[String]) {
    for (name, _, r) in setups(body) {
        assert!(r.pass, "{name}: {:?}", blocks(&r));
    }
}

/// A rectangular pocket 22 × 10 mm with r4 corners at `z`, X9..31 and Y−5..5: the tool's centre
/// loops a 16 × 4 mm rectangle with r1 corners, from and back to (13, −2), where the tool is
/// tangent to the corner at (9, −5) along its arc and to the wall at Y−5.
fn pocket_loop() -> Vec<String> {
    lines(&[
        "G1 X27 Y-2 F1000",
        "G3 X28 Y-1 I0 J1",
        "G1 Y1",
        "G3 X27 Y2 I-1 J0",
        "G1 X13",
        "G3 X12 Y1 I0 J-1",
        "G1 Y-1",
        "G3 X13 Y-2 I1 J0",
    ])
}

/// #140, the pocket's final retract: one level at Z7, then straight up from beside its wall
/// and r4 corner. Blocked as `rapid_contact` on the rotary setup before the fix.
#[test]
fn a_pockets_final_retract_passes() {
    let mut b = lines(&["G0 X13 Y-2", "G0 Z11", "G1 Z7 F300"]);
    b.extend(pocket_loop());
    b.push("G0 Z30".into());
    passes_everywhere(&b);
}

/// #140, the step-down re-entry at a tangent r4 corner: after the level at Z8 the tool lifts,
/// comes down again to 1 mm above that level (the standoff, `rapid_standoff_mm`) beside the
/// corner, and cuts the level at Z6. Blocked as `rapid_clearance` and `rapid_contact` on the
/// rotary setup before the fix.
#[test]
fn a_step_down_re_entry_at_a_tangent_corner_passes() {
    let mut b = lines(&["G0 X13 Y-2", "G0 Z11", "G1 Z8 F300"]);
    b.extend(pocket_loop());
    b.extend(lines(&["G0 Z11", "G0 Z9", "G1 Z6 F300"]));
    b.extend(pocket_loop());
    b.push("G0 Z30".into());
    passes_everywhere(&b);
}

/// #140, the retract from a hole the size of the tool: a plain drill to Z5, and a pecked one
/// that comes back down to 1 mm above its first peck. Blocked as `rapid_contact` on the rotary
/// setup before the fix.
#[test]
fn a_retract_from_a_tool_sized_hole_passes() {
    passes_everywhere(&lines(&["G0 X20 Y0", "G0 Z11", "G1 Z5 F300", "G0 Z30"]));
    passes_everywhere(&lines(&[
        "G0 X20 Y0",
        "G0 Z11",
        "G1 Z8 F300",
        "G0 Z11",
        "G0 Z9",
        "G1 Z5 F300",
        "G0 Z30",
    ]));
}

/// The z-level cut around a boss: a pass along Y−6 at Z7 (the tool tangent to the boss's face
/// at Y−3 and to the uncut strip at Y−9..−10), a retract, and a clean-up pass along X12 (tangent
/// to the boss's face at X15), each followed by a retract straight up. The boss is the uncut
/// stock at X ≥ 15, Y ≥ −3, its corner at (15, −3).
fn around_a_boss() -> Vec<String> {
    lines(&[
        "G0 X5 Y-6",
        "G0 Z11",
        "G1 Z7 F300",
        "G1 X35 F1000",
        "G0 Z30",
        "G0 X12 Y-6",
        "G0 Z11",
        "G1 Z7 F300",
        "G1 Y6 F1000",
        "G0 Z30",
    ])
}

/// #140, z-level clean-up beside a boss: every retract from beside its faces passes.
#[test]
fn z_level_clean_up_beside_a_boss_passes() {
    passes_everywhere(&around_a_boss());
}

/// Just past the new limit (AGENTS.md, a relaxed check): after a slot along Y0 at Z7 (walls at
/// Y±3), a descent to Z8 beside it at X20.125, on a lattice line (cell centres lie at odd
/// multiples of half a cell), so a ray meets the wall where the tool reaches furthest into it.
/// Tangent to the walls it passes on both models.
/// - On the rotary setup the limit is `touch`, about 3e-6 mm here (f32 spacing at the rays' ends
///   plus `CHORD_END_MM`): 1e-6 mm into the wall passes, 1e-5 mm is `rapid_contact`.
/// - Reaching past the next cell centre (half a cell and `height_noise_mm`), it is
///   `rapid_contact` on both models: the heightmap sees a wall only at its cell centres.
#[test]
fn a_rapid_into_a_wall_is_still_contact() {
    let tol = tolerances();
    let slot = |y: f64| {
        lines(&[
            "G0 X5 Y0",
            "G0 Z11",
            "G1 Z7 F300",
            "G1 X35 F1000",
            "G0 Z30",
            &format!("G0 X20.125 Y{y:.7}"),
            "G0 Z8",
            "G0 Z30",
        ])
    };
    let contact = |l: &[String], r: &Report| {
        r.with_code(code::RAPID_CONTACT)
            .any(|x| x.line == line_of(l, "G0 Z8"))
    };
    passes_everywhere(&slot(0.0));
    for a in [0.0, 90.0] {
        let l = prog(Some(a), &slot(1e-6));
        let r = verify(&text(&l), &rotary());
        assert!(r.pass, "A{a}, 1e-6 mm: {:?}", blocks(&r));
        let l = prog(Some(a), &slot(1e-5));
        let r = verify(&text(&l), &rotary());
        assert!(contact(&l, &r), "A{a}, 1e-5 mm: {:?}", blocks(&r));
    }
    let past_a_centre = table().resolution.cell / 2.0 + tol.height_noise_mm;
    for (name, l, r) in setups(&slot(past_a_centre)) {
        assert!(contact(&l, &r), "{name}: {:?}", blocks(&r));
    }
}

/// Just past the limits (AGENTS.md, a relaxed check): a re-entry into the slot that stops 1e-5 mm
/// short of where the standoff probe starts (`rapid_standoff_mm` less `height_noise_mm` over the
/// floor) is `rapid_clearance`, and one that ends 1e-5 mm past `height_noise_mm` inside the floor
/// is `rapid_clearance` and `rapid_contact`, on both models; beside the slot's tangent walls, at
/// the standoff, it passes.
#[test]
fn a_re_entry_into_stock_is_still_found() {
    let tol = tolerances();
    let (stand, noise) = (tol.rapid_standoff_mm, tol.height_noise_mm);
    let down = |z: f64| format!("G0 Z{z:.5}");
    let re_entry = |z: f64| {
        lines(&[
            "G0 X5 Y0",
            "G0 Z11",
            "G1 Z7 F300",
            "G1 X35 F1000",
            "G0 Z30",
            "G0 X20",
            &down(z),
            "G0 Z30",
        ])
    };
    passes_everywhere(&re_entry(7.0 + stand));
    let short = 7.0 + stand - noise - 1e-5;
    for (name, l, r) in setups(&re_entry(short)) {
        assert!(
            r.with_code(code::RAPID_CLEARANCE)
                .any(|x| x.line == line_of(&l, &down(short))),
            "{name}: {:?}",
            blocks(&r)
        );
        assert_eq!(r.count(code::RAPID_CONTACT), 0, "{name}: {:?}", blocks(&r));
    }
    let into = 7.0 - noise - 1e-5;
    for (name, l, r) in setups(&re_entry(into)) {
        let at = line_of(&l, &down(into));
        for c in [code::RAPID_CLEARANCE, code::RAPID_CONTACT] {
            assert!(
                r.with_code(c).any(|x| x.line == at),
                "{name} {c}: {:?}",
                blocks(&r)
            );
        }
    }
}

/// The footprint is the tool's circle, not its square (#140): after the cut around the boss, a
/// descent to Z8 whose circle stays 0.54 mm off the boss's corner at (15, −3) passes, though the
/// square about the tool holds the corner; one whose circle crosses the corner by 0.45 mm is
/// `rapid_contact`, on both models.
#[test]
fn a_circle_across_a_boss_corner_is_contact_and_its_square_is_not() {
    let descent = |x: f64, y: f64| {
        let mut b = around_a_boss();
        b.extend(lines(&[
            &format!("G0 X{} Y{}", f(x), f(y)),
            "G0 Z8",
            "G0 Z30",
        ]));
        b
    };
    // (12.5, −5.5) is 3.54 mm from the corner, its square ±3 mm holds it.
    passes_everywhere(&descent(12.5, -5.5));
    // (13.2, −4.8) is 2.55 mm from it.
    for (name, l, r) in setups(&descent(13.2, -4.8)) {
        assert!(
            r.with_code(code::RAPID_CONTACT)
                .any(|x| x.line == line_of(&l, "G0 Z8")),
            "{name}: {:?}",
            blocks(&r)
        );
    }
}

/// A rapid that slides along the slot's floor just into it (#153): reaching `height_noise_mm`
/// and 1e-5 mm into the floor it is `rapid_contact` on both models, beside `rapid_clearance`;
/// 1e-5 mm short of that it is `rapid_clearance` alone. Before the fix the rotary setup stopped
/// at the clearance cylinder's finding and never judged the stock.
#[test]
fn a_rapid_sliding_into_the_floor_is_contact_on_both_models() {
    let noise = tolerances().height_noise_mm;
    let slide = |z: f64| {
        lines(&[
            "G0 X5 Y0",
            "G0 Z11",
            "G1 Z7 F300",
            "G1 X35 F1000",
            &format!("G1 Z{z:.5} F300"),
            "G1 X20 F1000",
            "G0 X10",
            "G0 Z30",
        ])
    };
    for (z, contact) in [(7.0 - noise - 1e-5, true), (7.0 - noise + 1e-5, false)] {
        for (name, l, r) in setups(&slide(z)) {
            let at = line_of(&l, "G0 X10");
            let has = |c| r.with_code(c).any(|x| x.line == at);
            assert!(
                has(code::RAPID_CLEARANCE),
                "{name} at {z}: {:?}",
                blocks(&r)
            );
            assert_eq!(
                has(code::RAPID_CONTACT),
                contact,
                "{name} at {z}: {:?}",
                blocks(&r)
            );
        }
    }
}
