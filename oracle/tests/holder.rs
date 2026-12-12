//! The shank and the holder stack on a rotary setup (M6.9; oracle.md §2 step 3, "Shank and
//! holder"): hand-written programs with injected faults, each found at its line, and a variant
//! just under the limit that passes the check.
//!
//! The machine is a fourth axis (A about X through the WCS origin), the clearance cylinder
//! `safe_r` = 20 mm. The stock is a 40 × 20 × 20 mm bar about the axis. Every program indexes to
//! A = 90 first, so the pieces are judged in the turned frame.

mod common;
use common::*;
use pathcraft_geom::UnitVec3;
use pathcraft_kin::Chain;
use pathcraft_kin::Joint;
use pathcraft_kin::JointKind;
use pathcraft_kin::Range;
use pathcraft_oracle::AxisLimit;
use pathcraft_oracle::Clearance;
use pathcraft_oracle::FixtureFrame;
use pathcraft_oracle::KeepOut;
use pathcraft_oracle::Report;
use pathcraft_oracle::VerifyInput;
use pathcraft_oracle::code;
use pathcraft_oracle::verify;
use pathcraft_tool::HolderSection;
use pathcraft_tool::Tool;

/// `height_noise_mm`: stock this far inside a piece is not contact.
const NOISE: f64 = 0.0005;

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

/// The bar about the axis with the part `[0, 40] × [−h, h]²` inside it and `tool` as T1.
fn bar(h: f64, tool: Tool) -> VerifyInput {
    let mut inp = input(
        box_mesh(v(0.0, -h, -h), v(40.0, h, h)),
        v(0.0, -10.0, -10.0),
        v(40.0, 10.0, 10.0),
    );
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
    };
    inp.resolution.cell = 0.25;
    inp.start = v(0.0, 0.0, 30.0);
    inp.tools.insert(1, tool);
    inp
}

/// A 6 mm flat cutter with `flute` mm of flutes, a `shank_d` shank to `stickout`, and one
/// holder section above it from `z0` to `z0 + 12` of diameters `d0` to `d1`.
fn holder_tool(flute: f64, shank_d: f64, stickout: f64, z0: f64, d0: f64, d1: f64) -> Tool {
    let mut t = flat_tool(1, 6.0);
    t.flute_length = flute;
    t.shank_d = shank_d;
    t.stickout = stickout;
    t.gauge_length = z0 + 40.0;
    t.holder = vec![HolderSection {
        z0,
        z1: z0 + 12.0,
        d0,
        d1,
    }];
    t
}

fn program(body: &[&str]) -> Vec<String> {
    let mut l: Vec<String> = [
        "(PathCraft holder test)",
        "G21",
        "G17 G90 G91.1 G94",
        "G40 G80 G49",
        "G54",
        "G0 Z30",
        "G0 A90",
        "M3 S18000",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    l.extend(body.iter().map(|s| s.to_string()));
    l.extend(["G0 Z30", "M5", "M9", "M30"].iter().map(|s| s.to_string()));
    l
}

fn holder(r: &Report) -> Vec<&pathcraft_oracle::Finding> {
    r.with_code(code::HOLDER_CONTACT).collect()
}

/// A slot along the bar in two passes, the second with its tip at z = 2: the walls of the slot
/// stand 8 mm above the tip. A holder of radius 10 whose bottom lies `NOISE + 0.002` below the
/// walls' top touches them, `holder_contact` at the plunge that brings it there; `NOISE −
/// 0.0002` below them it does not. The part is a thin core (±2 mm) the slot stays above.
#[test]
fn a_holder_that_dips_into_the_stock_is_found_at_its_line() {
    let slot = [
        "G0 X-5 Y0",
        "G1 Z5.5 F300",
        "G1 X45 F1000",
        "G0 Z30",
        "G0 X-5",
        "G1 Z2 F300",
        "G1 X45 F1000",
    ];
    let l = program(&slot);
    let touch = 8.0 - (NOISE + 0.002);
    let r = verify(
        &text(&l),
        &bar(2.0, holder_tool(7.5, 6.0, 7.5, touch, 20.0, 20.0)),
    );
    let h = holder(&r);
    assert!(!h.is_empty(), "{:?}", blocks(&r));
    let first = h.iter().map(|f| f.line).min().expect("a line");
    assert_eq!(first, line_of(&l, "G1 Z2 F300"), "{:?}", blocks(&r));
    let worst = h.iter().filter_map(|f| f.value).fold(0.0f64, f64::max);
    assert!((worst - (NOISE + 0.002)).abs() < 1e-4, "{worst}");
    assert!(
        h.iter().all(|f| f.detail.as_deref() == Some("holder[0]")),
        "{h:?}"
    );
    let clear = 8.0 - (NOISE - 0.0002);
    let r = verify(
        &text(&l),
        &bar(2.0, holder_tool(7.5, 6.0, 7.5, clear, 20.0, 20.0)),
    );
    assert!(holder(&r).is_empty(), "{:?}", blocks(&r));
    // The same tool without holder data: its shank is the column without end, nothing more.
    let mut bare = holder_tool(7.5, 6.0, 7.5, touch, 20.0, 20.0);
    bare.holder.clear();
    let r = verify(&text(&l), &bar(2.0, bare));
    assert!(holder(&r).is_empty(), "{:?}", blocks(&r));
}

/// A narrowing section is a frustum, not the cylinder of its larger radius: at the same slot a
/// section from radius 2.5 at its bottom (inside the 6 mm slot, 1 mm under the walls' top) out
/// to radius 6 at its top widens past the walls (contact), and one narrowing from radius 2.5 to
/// 1 stays inside the slot (none) although its larger radius would reach the walls if it were 6.
#[test]
fn a_tapered_section_is_judged_by_its_taper() {
    let slot = [
        "G0 X-5 Y0",
        "G1 Z5.5 F300",
        "G1 X45 F1000",
        "G0 Z30",
        "G0 X-5",
        "G1 Z2 F300",
        "G1 X45 F1000",
    ];
    let l = program(&slot);
    let widening = holder_tool(6.5, 5.0, 7.0, 7.0, 5.0, 12.0);
    let r = verify(&text(&l), &bar(2.0, widening));
    assert!(!holder(&r).is_empty(), "{:?}", blocks(&r));
    let narrowing = holder_tool(6.5, 5.0, 7.0, 7.0, 5.0, 2.0);
    let r = verify(&text(&l), &bar(2.0, narrowing));
    assert!(holder(&r).is_empty(), "{:?}", blocks(&r));
}

/// The holder reaches the part beside the cut: the tool plunges beside the bar's end (its
/// cutter clear of the part), and the holder above, of radius 10, overhangs the part's end
/// face. The exact check, turned, finds the part inside the holder (`holder_contact`, detail
/// `holder[0], exact, turned`); a shank wider than the cutter that overhangs the part is a
/// `gouge` (detail `shank, exact, turned`).
#[test]
fn the_holder_and_the_shank_meet_the_part_exactly() {
    let l = program(&["G0 X-4 Y0", "G1 Z2 F300", "G0 Z30"]);
    let r = verify(
        &text(&l),
        &bar(8.0, holder_tool(3.0, 6.0, 3.0, 3.0, 20.0, 20.0)),
    );
    let exact: Vec<_> = holder(&r)
        .into_iter()
        .filter(|f| f.detail.as_deref() == Some("holder[0], exact, turned"))
        .collect();
    assert!(!exact.is_empty(), "{:?}", blocks(&r));
    // First at the plunge; the retract that starts there finds it too.
    let first = exact.iter().map(|f| f.line).min().expect("a line");
    assert_eq!(first, line_of(&l, "G1 Z2 F300"), "{exact:?}");
    // The part's end face at x = 0 lies 6 mm inside the holder's radius of 10 at x = −4; the
    // holder's bottom 5 mm above the tip lies 3 mm under the part's top at 8: the depth is the
    // nearer face, 3 mm.
    let d = exact.iter().filter_map(|f| f.value).fold(0.0f64, f64::max);
    assert!((d - 3.0).abs() < 1e-3, "{d}");
    // A shank of 8 mm over a 6 mm cutter at x = −3.5: the cutter ends at −0.5, the shank at
    // +0.5, 0.5 mm into the part above the flutes.
    let l = program(&["G0 X-3.5 Y0", "G1 Z2 F300", "G0 Z30"]);
    let r = verify(
        &text(&l),
        &bar(8.0, holder_tool(3.0, 8.0, 20.0, 20.0, 20.0, 20.0)),
    );
    let shank: Vec<_> = r
        .with_code(code::GOUGE)
        .filter(|f| f.detail.as_deref() == Some("shank, exact, turned"))
        .collect();
    assert!(!shank.is_empty(), "{:?}", blocks(&r));
    let d = shank.iter().filter_map(|f| f.value).fold(0.0f64, f64::max);
    assert!((d - 0.5).abs() < 1e-3, "{d}");
}

/// A workpiece-frame clamp beyond the bar's end turns with the part: facing at A = 90 with the
/// holder 3 mm above the tip, the holder (radius 10) overhangs the clamp's top, `fixture_contact`
/// with detail `holder[0]`; with the holder 4.5 mm up it clears the clamp.
#[test]
fn the_holder_meets_a_turned_clamp() {
    let face = [
        "G0 X-5 Y-6",
        "G1 Z8 F300",
        "G1 X45 F1000",
        "G1 Y0",
        "G1 X-5",
        "G1 Y6",
        "G1 X45",
    ];
    let l = program(&face);
    let clamp = |inp: &mut VerifyInput| {
        inp.fixtures.push(KeepOut {
            name: "end clamp".into(),
            min: v(50.0, -12.0, -12.0),
            max: v(53.0, 12.0, 12.0),
            frame: FixtureFrame::Workpiece,
        })
    };
    let mut inp = bar(8.0, holder_tool(2.5, 6.0, 3.0, 3.0, 20.0, 20.0));
    clamp(&mut inp);
    let r = verify(&text(&l), &inp);
    let f: Vec<_> = r
        .with_code(code::FIXTURE_CONTACT)
        .filter(|f| f.detail.as_deref() == Some("holder[0]"))
        .collect();
    assert!(!f.is_empty(), "{:?}", blocks(&r));
    assert!(
        f.iter().any(|x| x.line == line_of(&l, "G1 X45 F1000")),
        "{f:?}"
    );
    let mut inp = bar(8.0, holder_tool(2.5, 6.0, 4.5, 4.5, 20.0, 20.0));
    clamp(&mut inp);
    let r = verify(&text(&l), &inp);
    assert_eq!(r.count(code::FIXTURE_CONTACT), 0, "{:?}", blocks(&r));
}

/// A machine-frame keep-out (the rotary unit's body) does not turn: lowering the tool to Z25
/// beside it brings the holder (radius 10) 1 mm into it at X9, `fixture_contact` at that line;
/// at X7 the holder stays 1 mm short. The shank's column alone never reaches it.
#[test]
fn the_holder_meets_a_machine_frame_keep_out() {
    let body = |inp: &mut VerifyInput| {
        inp.fixtures.push(KeepOut {
            name: "unit body".into(),
            min: v(18.0, -2.0, 24.0),
            max: v(22.0, 2.0, 32.0),
            frame: FixtureFrame::Machine,
        })
    };
    for (x, hit) in [("X9", true), ("X7", false)] {
        let l = program(&[&format!("G0 {x} Y0"), "G0 Z25"]);
        let mut inp = bar(8.0, holder_tool(3.0, 6.0, 3.0, 3.0, 20.0, 20.0));
        body(&mut inp);
        let r = verify(&text(&l), &inp);
        let f: Vec<_> = r
            .with_code(code::FIXTURE_CONTACT)
            .filter(|f| f.line == line_of(&l, "G0 Z25"))
            .collect();
        assert_eq!(!f.is_empty(), hit, "{x}: {:?}", blocks(&r));
        if hit {
            let d = f.iter().filter_map(|f| f.value).fold(0.0f64, f64::max);
            assert!((d - 1.0).abs() < 1e-3, "{d}");
        }
    }
}

/// A rapid beyond the bar's end, low: the cutter (radius 3) stays 5 mm off the end face, so the
/// rapid does not come over the clearance cylinder by the cutter's footprint, but the holder
/// (radius 10, 3 mm above the tip) overhangs the end of the stock by 2 mm and dips 2 mm under
/// its top: `holder_contact` on the rapid, 2 mm deep. With the tip 2.5 mm higher the holder
/// clears the stock's top.
#[test]
fn a_rapid_whose_holder_overhangs_the_stock() {
    for (z, hit) in [("Z5", true), ("Z7.5", false)] {
        let l = program(&["G0 X-8 Y-15", &format!("G0 {z}"), "G0 Y15"]);
        let r = verify(
            &text(&l),
            &bar(8.0, holder_tool(3.0, 6.0, 3.0, 3.0, 20.0, 20.0)),
        );
        let h: Vec<_> = holder(&r)
            .into_iter()
            .filter(|f| f.line == line_of(&l, "G0 Y15"))
            .collect();
        assert_eq!(!h.is_empty(), hit, "{z}: {:?}", blocks(&r));
        if hit {
            let d = h.iter().filter_map(|f| f.value).fold(0.0f64, f64::max);
            // Sampled at the rays: the nearest lies half a cell inside the end face.
            assert!((d - 2.0).abs() <= 0.25, "{d}");
        } else {
            assert!(holder(&r).is_empty(), "{z}: {:?}", blocks(&r));
        }
    }
}

/// Holder data the oracle cannot use is refused with the field, never skipped: a section that
/// starts below the stickout.
#[test]
fn unusable_holder_data_is_refused() {
    let l = program(&["G0 X-5 Y0"]);
    let mut t = holder_tool(3.0, 6.0, 10.0, 12.0, 20.0, 20.0);
    if let Some(s) = t.holder.first_mut() {
        s.z0 = 5.0;
    }
    let r = verify(&text(&l), &bar(8.0, t));
    assert!(
        r.with_code(code::INVALID_INPUT)
            .any(|f| f.message.contains("holder[0]")),
        "{:?}",
        blocks(&r)
    );
    assert!(!r.pass);
}

/// What the holder check costs (run by hand: `cargo test --release -p pathcraft-oracle --test
/// holder -- --ignored --nocapture`): the bar faced at four indices (`rotary_judging.rs`'s
/// program) with a holder of radius 10 three millimetres above the flutes, against the same tool
/// without holder data.
#[test]
#[ignore]
#[allow(clippy::disallowed_methods)]
fn holder_cost() {
    let mut body: Vec<String> = Vec::new();
    for a in [0.0, 90.0, 180.0, 270.0] {
        body.push(format!("G0 A{}", f(a)));
        body.push("G0 X-5 Y-13".to_owned());
        body.push("G1 Z8 F300".to_owned());
        let mut y = -13.0;
        let mut right = true;
        while y <= 13.0 + 1e-9 {
            body.push(format!(
                "G1 X{} Y{} F1000",
                if right { 45 } else { -5 },
                f(y)
            ));
            right = !right;
            y += 4.0;
        }
        body.push("G0 Z30".to_owned());
    }
    let refs: Vec<&str> = body.iter().map(String::as_str).collect();
    let l = program(&refs);
    let with = holder_tool(3.0, 6.0, 3.0, 3.0, 20.0, 20.0);
    let mut without = with.clone();
    without.holder.clear();
    // The slot of the first test, its walls 0.0025 mm into the holder over the whole bar: every
    // interval near the walls is measured.
    let slot = program(&[
        "G0 X-5 Y0",
        "G1 Z5.5 F300",
        "G1 X45 F1000",
        "G0 Z30",
        "G0 X-5",
        "G1 Z2 F300",
        "G1 X45 F1000",
    ]);
    let near = holder_tool(7.5, 6.0, 7.5, 8.0 - (NOISE + 0.002), 20.0, 20.0);
    let mut bare = near.clone();
    bare.holder.clear();
    for (name, t) in [("slot without holder", bare), ("slot with holder", near)] {
        let inp = bar(2.0, t);
        let t0 = std::time::Instant::now();
        let r = verify(&text(&slot), &inp);
        eprintln!(
            "{name}: {:.2} s, {} findings",
            t0.elapsed().as_secs_f64(),
            r.findings.len()
        );
    }
    for (name, t) in [("without holder", without), ("with holder", with)] {
        let inp = bar(8.0, t);
        let t0 = std::time::Instant::now();
        let r = verify(&text(&l), &inp);
        eprintln!(
            "{name}: {:.2} s, {} findings",
            t0.elapsed().as_secs_f64(),
            r.findings.len()
        );
    }
}
