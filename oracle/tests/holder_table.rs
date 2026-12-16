//! The holder stack on a table setup (M6.21, D118; oracle.md §2 step 3, "Shank and holder"):
//! hand-written programs with injected faults, each found at its line, and a variant just under
//! each threshold that is not reported. The stock is a 60 × 60 × 20 mm plate with its top at
//! z = 0, the part the same block; T1 a 6 mm flat cutter with a holder section above its
//! stickout.

mod common;
use common::*;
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

/// A 6 mm flat cutter with 8 mm of flutes and a 6 mm shank to `stickout`, and one holder
/// section from the stickout up 12 mm, of diameters `d0` to `d1`.
fn holder_tool(stickout: f64, d0: f64, d1: f64) -> Tool {
    let mut t = flat_tool(1, 6.0);
    t.flute_length = 8.0;
    t.shank_d = 6.0;
    t.stickout = stickout;
    t.gauge_length = stickout + 40.0;
    t.holder = vec![HolderSection {
        z0: stickout,
        z1: stickout + 12.0,
        d0,
        d1,
    }];
    t
}

/// The plate with `tool` as T1, at a 0.25 mm cell.
fn plate(tool: Tool) -> VerifyInput {
    let mut inp = input(
        box_mesh(v(0.0, 0.0, -20.0), v(60.0, 60.0, 0.0)),
        v(0.0, 0.0, -20.0),
        v(60.0, 60.0, 0.0),
    );
    inp.resolution.cell = 0.25;
    inp.tools.insert(1, tool);
    inp
}

fn run(body: &[String], inp: &VerifyInput) -> (Vec<String>, Report) {
    let l = program(body);
    let r = verify(&text(&l), inp);
    (l, r)
}

/// The `holder_contact` findings whose detail starts with `what`: (line, depth).
fn holder_hits(r: &Report, what: &str) -> Vec<(usize, f64)> {
    r.with_code(code::HOLDER_CONTACT)
        .filter(|f| f.detail.as_deref().is_some_and(|d| d.starts_with(what)))
        .map(|f| (f.line, f.value.unwrap_or(0.0)))
        .collect()
}

/// Four decimals: the thresholds tested are a few ten-thousandths.
fn f4(x: f64) -> String {
    format!("{x:.4}")
}

/// A plunge at the plate's middle to the tip height `z`.
fn plunge(z: f64) -> Vec<String> {
    vec![
        "G0 X30 Y30".to_owned(),
        "G0 Z1".to_owned(),
        format!("G1 Z{} F300", f4(z)),
        "G0 Z5".to_owned(),
    ]
}

/// A holder 20 mm across that starts 10 mm above the tip: a plunge to −10 leaves it exactly at
/// the stock's top (depth 0, no contact), one `height_noise_mm` − 0.0002 deeper still none, and
/// 0.0025 deeper it is `holder_contact` at the plunge's line, 0.0025 deep.
#[test]
fn a_holder_at_the_stock_top_is_clear_and_one_just_past_the_noise_hits() {
    let inp = plate(holder_tool(10.0, 20.0, 20.0));
    for z in [-10.0, -10.0 - (NOISE - 0.0002)] {
        let (_, r) = run(&plunge(z), &inp);
        assert!(
            holder_hits(&r, "holder").is_empty(),
            "z {z}: {:?}",
            blocks(&r)
        );
    }
    let (l, r) = run(&plunge(-10.0025), &inp);
    let hits = holder_hits(&r, "holder[0]");
    let line = line_of(&l, &format!("G1 Z{} F300", f4(-10.0025)));
    assert!(
        hits.iter()
            .any(|&(n, d)| n == line && (d - 0.0025).abs() < 1e-4),
        "{hits:?} {:?}",
        blocks(&r)
    );
    assert!(!r.pass);
}

/// Beside the plate (the axis 4 mm from its edge, the cutter and shank clear of it) a section
/// widening from 5 to 12 mm reaches over the edge at the stock's top: the stock and the part
/// lie in it, about 0.24 mm. Narrowing from 5 to 2 mm it stays clear.
#[test]
fn a_widening_section_reaches_over_the_edge_and_a_narrowing_one_does_not() {
    let body = vec![
        "G0 X-4 Y30".to_owned(),
        "G0 Z1".to_owned(),
        "G1 Z-16 F300".to_owned(),
        "G0 Z5".to_owned(),
    ];
    let (l, r) = run(&body, &plate(holder_tool(10.0, 5.0, 12.0)));
    let line = line_of(&l, "G1 Z-16 F300");
    // The section's radius at the stock's top is 2.5 + 3.5 · 6/12 = 4.25: 0.25 mm over the
    // edge, measured across its flank (cos φ = 12 / √(12² + 3.5²)). The part's check is exact;
    // the stock's columns stand at cell centres, the nearest at (0.125, 30 ± 0.125), so it sees
    // 4.25 − √(4.125² + 0.125²).
    let cos = 12.0 / (12.0f64 * 12.0 + 3.5 * 3.5).sqrt();
    let near = (4.25 - (4.125f64 * 4.125 + 0.125 * 0.125).sqrt()) * cos;
    let stock: Vec<f64> = holder_hits(&r, "holder[0]")
        .into_iter()
        .filter(|&(n, _)| n == line)
        .map(|(_, d)| d)
        .collect();
    let part: Vec<f64> = r
        .with_code(code::HOLDER_CONTACT)
        .filter(|f| f.detail.as_deref() == Some("holder[0], exact") && f.line == line)
        .filter_map(|f| f.value)
        .collect();
    let stock_only: Vec<f64> = r
        .with_code(code::HOLDER_CONTACT)
        .filter(|f| f.detail.as_deref() == Some("holder[0]") && f.line == line)
        .filter_map(|f| f.value)
        .collect();
    assert!(!stock.is_empty(), "{:?}", blocks(&r));
    assert!(
        part.iter().any(|&d| (d - 0.25 * cos).abs() < 1e-3),
        "part {part:?} vs {}",
        0.25 * cos
    );
    assert!(
        stock_only.iter().any(|&d| (d - near).abs() < 1e-6),
        "stock {stock_only:?} vs {near}"
    );
    let (_, r) = run(&body, &plate(holder_tool(10.0, 5.0, 2.0)));
    assert!(holder_hits(&r, "holder").is_empty(), "{:?}", blocks(&r));
}

/// A clamp beside the plate whose face stands 5 mm from the tool's axis: the widening section
/// reaches into it near the clamp's top (`fixture_contact`, about 0.7 mm across the flank); with
/// the face 6.5 mm away, nothing.
#[test]
fn the_holder_hits_a_clamp_and_misses_one_further_away() {
    let body = vec![
        "G0 X-4 Y30".to_owned(),
        "G0 Z1".to_owned(),
        "G1 Z-16 F300".to_owned(),
        "G0 Z5".to_owned(),
    ];
    let clamp = |face: f64| KeepOut {
        name: "clamp".into(),
        min: v(-20.0, 20.0, -20.0),
        max: v(-4.0 - face, 40.0, 5.0),
        frame: FixtureFrame::Workpiece,
    };
    let mut inp = plate(holder_tool(10.0, 5.0, 12.0));
    inp.fixtures.push(clamp(5.0));
    let (l, r) = run(&body, &inp);
    let line = line_of(&l, "G1 Z-16 F300");
    let hits: Vec<_> = r
        .with_code(code::FIXTURE_CONTACT)
        .filter(|f| f.detail.as_deref() == Some("holder[0]"))
        .collect();
    assert!(hits.iter().any(|f| f.line == line), "{:?}", blocks(&r));
    let depth = hits.iter().filter_map(|f| f.value).fold(0.0, f64::max);
    // At the clamp's top (h = 11 above the section's bottom) the radius is 2.5 + 3.5 · 11/12.
    let r_top = 2.5 + 3.5 * 11.0 / 12.0;
    let want = (r_top - 5.0) * 12.0 / (12.0f64 * 12.0 + 3.5 * 3.5).sqrt();
    assert!((depth - want).abs() < 1e-3, "{depth} vs {want}");
    let mut far = plate(holder_tool(10.0, 5.0, 12.0));
    far.fixtures.push(clamp(6.5));
    let (_, r) = run(&body, &far);
    assert_eq!(r.count(code::FIXTURE_CONTACT), 0, "{:?}", blocks(&r));
}

/// A rapid along the plate's edge at a tip height that puts the widening section over it: the
/// conservative box takes the section as the cylinder of its larger radius (6 mm), 2 mm over
/// the edge, and reports it at the rapid's line. The narrowing section (2.5 mm) stays clear.
#[test]
fn a_rapid_beside_the_plate_is_judged_over_its_box() {
    let body = vec![
        "G0 X-4 Y10".to_owned(),
        "G0 Z-16".to_owned(),
        "G0 Y50".to_owned(),
        "G0 Z5".to_owned(),
    ];
    let (l, r) = run(&body, &plate(holder_tool(10.0, 5.0, 12.0)));
    let line = line_of(&l, "G0 Y50");
    let hits = holder_hits(&r, "holder[0]");
    assert!(
        hits.iter()
            .any(|&(n, d)| n == line && (d - 2.0).abs() < 0.13),
        "{hits:?} {:?}",
        blocks(&r)
    );
    let (_, r) = run(&body, &plate(holder_tool(10.0, 5.0, 2.0)));
    assert!(holder_hits(&r, "holder").is_empty(), "{:?}", blocks(&r));
}

/// Without holder data nothing is checked, and holder data that never meets the work leaves the
/// report as it was: findings and metrics alike.
#[test]
fn a_holder_clear_of_the_work_changes_nothing() {
    let body = facing(0.0, 60.0, 0.0, 60.0, -1.0, 4.0);
    let mut bare = flat_tool(1, 6.0);
    bare.flute_length = 20.0;
    bare.shank_d = 6.0;
    let (_, without) = run(&body, &plate(bare));
    let (_, with) = run(&body, &plate(holder_tool(30.0, 40.0, 40.0)));
    assert_eq!(
        format!("{:?}", without.findings),
        format!("{:?}", with.findings)
    );
    assert_eq!(
        format!("{:?}", without.metrics),
        format!("{:?}", with.metrics)
    );
}

/// Holder data the oracle cannot use is refused, never skipped.
#[test]
fn unusable_holder_data_is_refused() {
    let mut t = holder_tool(10.0, 20.0, 20.0);
    t.holder[0].z1 = 5.0; // below its own bottom
    let (_, r) = run(&plunge(-1.0), &plate(t));
    assert!(r.count(code::INVALID_INPUT) >= 1, "{:?}", blocks(&r));
    assert!(!r.pass);
}

/// A diagonal rapid beside the plate with a narrowing stack (radius 20 at the stickout, 5 at
/// 12 mm above it; review of #605, B2): between the rapid's ends the wide section passes the
/// height of a post beside the path, which no edge of the box carries it to. Reported on the
/// rapid, at least as deep as the feed along the same line finds it (3.33 mm).
#[test]
fn a_diagonal_rapid_meets_a_post_beside_its_path() {
    let depth = |mv: &str| {
        let body = vec!["G0 X60 Y-40".to_owned(), "G0 Z30".to_owned(), mv.to_owned()];
        let mut inp = plate(holder_tool(10.0, 40.0, 10.0));
        inp.fixtures.push(KeepOut {
            name: "post".into(),
            min: v(98.0, -29.5, 50.0),
            max: v(102.0, -28.0, 53.0),
            frame: FixtureFrame::Workpiece,
        });
        let (l, r) = run(&body, &inp);
        let line = line_of(&l, mv);
        let hits: Vec<_> = r
            .with_code(code::FIXTURE_CONTACT)
            .filter(|f| f.line == line && f.detail.as_deref() == Some("holder[0]"))
            .collect();
        assert!(!hits.is_empty(), "{mv}: {:?}", blocks(&r));
        // Nothing else meets the post.
        assert_eq!(
            r.with_code(code::FIXTURE_CONTACT).count(),
            hits.len(),
            "{mv}: {:?}",
            blocks(&r)
        );
        hits.iter().filter_map(|f| f.value).fold(0.0, f64::max)
    };
    let feed = depth("G1 X140 Z45 F1000");
    let rapid = depth("G0 X140 Z45");
    assert!((feed - 3.33).abs() < 0.01, "{feed}");
    assert!(rapid >= feed - 1e-6, "{rapid} < {feed}");
}

/// An arc's chord tolerance grows each piece instead of lowering it (review of #608, B1). At
/// the apex of `G2` about (100, 0) at Z30, two workpiece-frame posts:
/// - one whose underside lies 0.005 mm into `holder[0]`'s top face, with the narrower section
///   above leaving a gap over it;
/// - one 0.05 mm across the axis inside a steep flank (slope −7.5) 16 mm above the tip.
///
/// A straight feed through the apex finds each; the arc must too, at least as deep. Lowering
/// the tip by the chord tolerance (0.0125 mm at this cell) lost both.
#[test]
fn an_arc_meets_what_a_line_through_its_apex_meets() {
    let mut top = holder_tool(10.0, 40.0, 40.0);
    top.holder.push(HolderSection {
        z0: 22.0,
        z1: 34.0,
        d0: 10.0,
        d1: 10.0,
    });
    top.gauge_length = 74.0;
    let steep = holder_tool(10.0, 200.0, 20.0);
    // The top face at Z 52 (tip at Z 30); the flank at Z 46, radius 55.
    let flank_r = 100.0 - 7.5 * 6.0;
    let scenes = [
        (
            "top face",
            top,
            v(97.0, 49.0, 51.995),
            v(103.0, 55.0, 57.0),
            0.005,
        ),
        (
            "steep flank",
            steep,
            v(99.0, 40.0 + flank_r - 0.05, 46.0),
            v(101.0, 40.0 + flank_r + 1.0, 57.0),
            0.05 / (1.0f64 + 7.5 * 7.5).sqrt(),
        ),
    ];
    for (what, tool, min, max, line_depth) in scenes {
        let depth = |body: &[&str]| {
            let body: Vec<String> = body.iter().map(|s| s.to_string()).collect();
            let mut inp = plate(tool.clone());
            inp.fixtures.push(KeepOut {
                name: "post".into(),
                min,
                max,
                frame: FixtureFrame::Workpiece,
            });
            let mv = body.last().cloned().unwrap_or_default();
            let (l, r) = run(&body, &inp);
            let line = line_of(&l, &mv);
            let hits: Vec<_> = r
                .with_code(code::FIXTURE_CONTACT)
                .filter(|f| f.line == line && f.detail.as_deref() == Some("holder[0]"))
                .collect();
            assert!(!hits.is_empty(), "{what}, {mv}: {:?}", blocks(&r));
            hits.iter().filter_map(|f| f.value).fold(0.0, f64::max)
        };
        let line = depth(&["G0 X60 Y40", "G0 Z30", "G1 X140 F1000"]);
        assert!((line - line_depth).abs() < 1e-4, "{what}: line {line}");
        let arc = depth(&["G0 X60 Y0", "G0 Z30", "G2 X140 Y0 I40 J0 F1000"]);
        assert!(arc >= line - 1e-6, "{what}: arc {arc} < line {line}");
    }
}
