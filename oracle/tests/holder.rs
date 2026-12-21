//! The shank and the holder stack on a rotary setup (M6.9; oracle.md §2 step 3, "Shank and
//! holder"): hand-written programs with injected faults, each found at its line, and a variant
//! just under the limit that passes the check.
//!
//! The machine is a fourth axis (A about X through the WCS origin), the clearance cylinder
//! `safe_r` = 20 mm. The stock is a 40 × 20 × 20 mm bar about the axis. Every program indexes to
//! A = 90 first, so the pieces are judged in the turned frame.

mod common;
mod holder_setup;
use common::*;
use holder_setup::program;
use holder_setup::*;
use pathcraft_oracle::FixtureFrame;
use pathcraft_oracle::KeepOut;
use pathcraft_oracle::VerifyInput;
use pathcraft_oracle::code;
use pathcraft_oracle::verify;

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
/// The flutes run up to the holder, so no neck is left between them (a necked end mill is
/// `unsupported`, #41).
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
    let widening = holder_tool(7.0, 6.0, 7.0, 7.0, 5.0, 12.0);
    let r = verify(&text(&l), &bar(2.0, widening));
    assert!(!holder(&r).is_empty(), "{:?}", blocks(&r));
    let narrowing = holder_tool(7.0, 6.0, 7.0, 7.0, 5.0, 2.0);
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

/// A narrowing stack: radius 20 three mm above the tip, 5 at fifteen, 5 above.
fn narrowing() -> pathcraft_tool::Tool {
    holder_tool(3.0, 6.0, 3.0, 3.0, 40.0, 10.0)
}

fn post(
    inp: &mut VerifyInput,
    min: pathcraft_geom::Vec3,
    max: pathcraft_geom::Vec3,
    frame: FixtureFrame,
) {
    inp.fixtures.push(KeepOut {
        name: "post".into(),
        min,
        max,
        frame,
    });
}

/// The deepest `fixture_contact` at `line` and the pieces it names.
fn contact_at(r: &pathcraft_oracle::Report, line: usize) -> (f64, Vec<String>) {
    let f: Vec<_> = r
        .with_code(code::FIXTURE_CONTACT)
        .filter(|f| f.line == line)
        .collect();
    (
        f.iter().filter_map(|f| f.value).fold(0.0f64, f64::max),
        f.iter().filter_map(|f| f.detail.clone()).collect(),
    )
}

/// A long feed past a tall machine-frame post (review of #605, B1): the narrowing section
/// reaches 3.68 mm into the post near X100, in the middle of a 200 mm move. Found on the whole
/// move as on the move split there.
#[test]
fn a_long_feed_past_a_tall_post_is_found() {
    let mut depths = Vec::new();
    for body in [
        vec!["G0 X-60 Y0", "G1 X140 F1000"],
        vec!["G0 X-60 Y0", "G1 X100 F1000", "G1 X140"],
    ] {
        let l = program(&body);
        let mut inp = bar(8.0, narrowing());
        post(
            &mut inp,
            v(99.0, 9.5, -5000.0),
            v(101.0, 12.0, 5000.0),
            FixtureFrame::Machine,
        );
        let r = verify(&text(&l), &inp);
        for mv in body.iter().filter(|m| m.starts_with("G1")) {
            let (d, names) = contact_at(&r, line_of(&l, mv));
            assert!(
                names.iter().any(|n| n == "holder[0]"),
                "{mv}: {:?}",
                blocks(&r)
            );
            depths.push(d);
        }
    }
    assert!(depths.iter().all(|d| (d - 3.68).abs() < 0.01), "{depths:?}");
}

/// A diagonal rapid on a narrowing stack (review of #605, B2): between its ends the wide
/// section passes the height of a machine-frame post beside the path, which no edge of the
/// box carries it to. Reported on the rapid, at least as deep as the feed along the same
/// line finds it.
#[test]
fn a_diagonal_rapid_meets_a_machine_frame_post() {
    let depth = |mv: &str| {
        let l = program(&["G0 X-40 Y0", "G0 Z30", mv]);
        let mut inp = bar(8.0, narrowing());
        post(
            &mut inp,
            v(-2.0, 10.5, 43.0),
            v(2.0, 12.0, 46.0),
            FixtureFrame::Machine,
        );
        let r = verify(&text(&l), &inp);
        let (d, names) = contact_at(&r, line_of(&l, mv));
        assert!(
            names.iter().any(|n| n == "holder[0]"),
            "{mv}: {:?}",
            blocks(&r)
        );
        d
    };
    let feed = depth("G1 X40 Z45 F1000");
    let rapid = depth("G0 X40 Z45");
    assert!((feed - 3.33).abs() < 0.01, "{feed}");
    assert!(rapid >= feed - 1e-6, "{rapid} < {feed}");
}

/// The same on a workpiece-frame post at A0, beside the clearance cylinder (review of #605,
/// B2): the rapid is reported, at least as deep as the feed along it.
#[test]
fn a_diagonal_rapid_meets_a_workpiece_frame_post() {
    let depth = |mv: &str| {
        let l = program(&["G0 X65 Y24", "G0 A0", "G0 Z-7.5", mv]);
        let mut inp = bar(8.0, narrowing());
        post(
            &mut inp,
            v(98.0, 8.0, 4.0),
            v(102.0, 10.0, 5.5),
            FixtureFrame::Workpiece,
        );
        let r = verify(&text(&l), &inp);
        let (d, names) = contact_at(&r, line_of(&l, mv));
        assert!(
            names.iter().any(|n| n == "holder[0]"),
            "{mv}: {:?}",
            blocks(&r)
        );
        d
    };
    let feed = depth("G1 X135 Z7.5 F1000");
    let rapid = depth("G0 X135 Z7.5");
    assert!((feed - 2.10).abs() < 0.01, "{feed}");
    assert!(rapid >= feed - 1e-6, "{rapid} < {feed}");
}

/// An arc's chord tolerance grows each piece instead of lowering it (review of #608, B1). At
/// the apex of `G2` about the origin (machine (0, 40, 30), A90), two machine-frame posts:
/// - one whose underside lies 0.005 mm into `holder[0]`'s top face, with the narrower section
///   above leaving a gap over it;
/// - one 0.05 mm across the axis inside a steep flank (slope −7.5) 9 mm above the tip.
///
/// A straight feed through the apex finds each; the arc must too, at least as deep. Lowering
/// the tip by the chord tolerance (0.0125 mm at this cell) lost both.
#[test]
fn an_arc_meets_what_a_line_through_its_apex_meets() {
    let mut top = holder_tool(3.0, 6.0, 3.0, 3.0, 40.0, 40.0);
    top.holder.push(pathcraft_tool::HolderSection {
        z0: 15.0,
        z1: 27.0,
        d0: 10.0,
        d1: 10.0,
    });
    top.gauge_length = 70.0;
    let steep = holder_tool(3.0, 6.0, 3.0, 3.0, 200.0, 20.0);
    // The top face at Z 45 (tip at Z 30); the flank at Z 39, radius 55.
    let flank_r = 100.0 - 7.5 * 6.0;
    let scenes = [
        (
            "top face",
            top,
            v(-3.0, 49.0, 44.995),
            v(3.0, 55.0, 50.0),
            0.005,
        ),
        (
            "steep flank",
            steep,
            v(-1.0, 40.0 + flank_r - 0.05, 39.0),
            v(1.0, 40.0 + flank_r + 1.0, 50.0),
            0.05 / (1.0f64 + 7.5 * 7.5).sqrt(),
        ),
    ];
    for (what, tool, min, max, line_depth) in scenes {
        let depth = |body: &[&str], mv: &str| {
            let l = program(body);
            let mut inp = bar(8.0, tool.clone());
            post(&mut inp, min, max, FixtureFrame::Machine);
            let r = verify(&text(&l), &inp);
            let (d, names) = contact_at(&r, line_of(&l, mv));
            assert!(
                names.iter().any(|n| n == "holder[0]"),
                "{what}, {mv}: {:?}",
                blocks(&r)
            );
            d
        };
        let line = depth(&["G0 X-40 Y40", "G1 X40 F1000"], "G1 X40 F1000");
        assert!((line - line_depth).abs() < 1e-4, "{what}: line {line}");
        let arc = depth(
            &["G0 X-40 Y0", "G2 X40 Y0 I40 J0 F1000"],
            "G2 X40 Y0 I40 J0 F1000",
        );
        assert!(arc >= line - 1e-6, "{what}: arc {arc} < line {line}");
    }
}

/// The same through the workpiece-frame path (review of #605's arc fix, N1): at A0 a post
/// lies 0.005 mm into `holder[0]`'s top face, with the narrower section above leaving a gap
/// over it. The line finds 0.005; the arc at least as much, at its own line (the rapids around
/// it meet the post too).
#[test]
fn an_arc_meets_a_workpiece_frame_post_as_a_line_does() {
    let mut top = holder_tool(3.0, 6.0, 3.0, 3.0, 40.0, 40.0);
    top.holder.push(pathcraft_tool::HolderSection {
        z0: 15.0,
        z1: 27.0,
        d0: 10.0,
        d1: 10.0,
    });
    top.gauge_length = 70.0;
    let depth = |body: &[&str]| {
        let mv = body.last().copied().unwrap_or_default();
        let l = program(body);
        let mut inp = bar(8.0, top.clone());
        post(
            &mut inp,
            v(99.0, 16.0, 3.0 - 0.005),
            v(101.0, 18.0, 4.0),
            FixtureFrame::Workpiece,
        );
        let r = verify(&text(&l), &inp);
        let (d, names) = contact_at(&r, line_of(&l, mv));
        assert!(
            names.iter().any(|n| n == "holder[0]"),
            "{mv}: {:?}",
            blocks(&r)
        );
        d
    };
    let line = depth(&["G0 X90 Y10", "G0 A0", "G0 Z-12", "G1 X110 Y10 F1000"]);
    assert!((line - 0.005).abs() < 1e-4, "line {line}");
    let arc = depth(&["G0 X90 Y0", "G0 A0", "G0 Z-12", "G2 X110 Y0 I10 J0 F1000"]);
    assert!(arc >= line - 1e-6, "arc {arc} < line {line}");
}
