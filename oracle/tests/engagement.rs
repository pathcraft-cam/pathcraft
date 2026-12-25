//! The radial engagement of the cutting moves (roadmap M4.1, oracle.md §2 step 3c), on
//! programs whose engagement has a closed form: a slot (180°), a pass of known radial depth
//! along the stock's edge (arccos(1 − a/R)), the end of a pass into an inside corner
//! (90° + arccos(1 − a/R)), a turn out of a slot, a ramp, and ball cutters. The oracle reads the
//! edge moved outward by `e` = half a cell diagonal, so a straight cut of radial depth `a` reads
//! arccos((R − a)/(R + e)): the tests hold the reading between the true angle and that bound.

mod common;
mod corpus;
use common::*;
use corpus::*;
use pathcraft_geom::Cancel;
use pathcraft_geom::Cancelled;
use pathcraft_oracle::OpEngagement;
use pathcraft_oracle::OpSpan;
use pathcraft_oracle::ProgramFile;
use pathcraft_oracle::Report;
use pathcraft_oracle::Severity;
use pathcraft_oracle::VerifyInput;
use pathcraft_oracle::code;
use pathcraft_oracle::engagement::edge_offset;
use pathcraft_oracle::verify_operations;
use pathcraft_oracle::verify_sequence;
use pathcraft_tool::Cutter;

const R: f64 = 3.0;
const CELL: f64 = 0.05;

/// 40 × 40 × 10 stock with its top at 0; the part is the slab below z = −5, so cuts at z = −2
/// touch no part. T1 is the 6 mm flat end mill of `common`.
fn slab() -> VerifyInput {
    input(
        box_mesh(v(0.0, 0.0, -10.0), v(40.0, 40.0, -5.0)),
        v(0.0, 0.0, -10.0),
        v(40.0, 40.0, 0.0),
    )
}

fn files(lines: &[String]) -> Vec<ProgramFile> {
    vec![ProgramFile {
        name: "program".to_owned(),
        text: text(lines),
        tool: None,
    }]
}

fn span(name: &str, lines: &[String], first: &str, last: &str, target: Option<f64>) -> OpSpan {
    OpSpan {
        name: name.to_owned(),
        file: 0,
        first_line: line_of(lines, first),
        last_line: line_of(lines, last),
        target_deg: target,
    }
}

fn run(lines: &[String], input: &VerifyInput, ops: &[OpSpan]) -> Report {
    verify_operations(&files(lines), input, ops, &Cancel::never())
        .unwrap()
        .0
}

fn op<'a>(r: &'a Report, name: &str) -> &'a OpEngagement {
    r.engagement
        .as_ref()
        .unwrap()
        .operations
        .iter()
        .find(|o| o.name.as_deref() == Some(name))
        .unwrap()
}

fn deg(x: f64) -> f64 {
    x.to_degrees()
}

/// The ring's angular step for a tool of radius `r` (degrees).
fn step(r: f64) -> f64 {
    180.0 / (4.0 * std::f64::consts::PI * (r + edge_offset(CELL)) / CELL).ceil()
}

/// The reading of a straight cut of radial depth `a`: between the true angle (less one ring
/// step) and the angle of a cutter `e` larger with the stock's edge half a cell diagonal
/// nearer (plus one ring step).
fn straight_cut_band(a: f64) -> (f64, f64) {
    let e = edge_offset(CELL);
    (
        deg(pathcraft_geom::m::acos((R - a) / R)) - step(R),
        deg(pathcraft_geom::m::acos((R - a - e) / (R + e))) + step(R),
    )
}

/// A slot through the stock at z = −2, entered from outside.
fn slot() -> Vec<String> {
    program(&[
        "G0 X-5 Y20".to_owned(),
        "G0 Z1".to_owned(),
        "G1 Z-2 F300".to_owned(),
        "G1 X20 F1000".to_owned(),
        "G1 X45".to_owned(),
        "G0 Z5".to_owned(),
    ])
}

#[test]
fn a_full_width_slot_reads_180_degrees_at_its_line() {
    let l = slot();
    let ops = [span("slot", &l, "G1 Z-2 F300", "G1 X45", None)];
    let r = run(&l, &slab(), &ops);
    assert!(r.pass, "{:?}", blocks(&r));
    let o = op(&r, "slot");
    let mx = o.max.unwrap();
    assert_eq!(mx.deg, 180.0);
    assert!((mx.axial_depth_mm - 2.0).abs() < 1e-6, "{mx:?}");
    // The whole arc cuts the full 2 mm.
    assert!((mx.mean_axial_depth_mm - 2.0).abs() < 1e-6, "{mx:?}");
    assert_eq!(mx.line, line_of(&l, "G1 X20 F1000"));
    assert_eq!((mx.at[1], mx.at[2]), (20.0, -2.0));
    // Both collinear moves cut; the plunge outside the stock does not.
    assert_eq!(o.cutting_moves, 2);
    assert_eq!(o.descending_max, None);
    assert_eq!(o.target_deg, None);
    assert_eq!(r.count(code::ENGAGEMENT_OVER_TARGET), 0);
    let e = r.engagement.as_ref().unwrap();
    assert_eq!(e.edge_offset_mm, edge_offset(CELL));
    assert!(e.outside_operations.is_none());
}

/// The second of two collinear moves starts where the first has just cut: it is a slot from
/// its first position on.
#[test]
fn the_second_of_two_collinear_slot_moves_reads_180_degrees_too() {
    let l = slot();
    let ops = [
        span("first", &l, "G1 X20 F1000", "G1 X20 F1000", None),
        span("second", &l, "G1 X45", "G1 X45", None),
    ];
    let r = run(&l, &slab(), &ops);
    assert_eq!(op(&r, "first").max.unwrap().deg, 180.0);
    let second = op(&r, "second").max.unwrap();
    assert_eq!(second.deg, 180.0);
    // On equal angles the first position is kept: the start of the move.
    assert_eq!(second.at, [20.0, 20.0, -2.0]);
}

/// A pass along the stock's edge y = 0 with the tool centre at y = a − R: radial depth `a`.
fn edge_pass(a: f64) -> Vec<String> {
    program(&[
        format!("G0 X-5 Y{}", f(a - R)),
        "G0 Z1".to_owned(),
        "G1 Z-2 F300".to_owned(),
        "G1 X45 F1000".to_owned(),
        "G0 Z5".to_owned(),
    ])
}

#[test]
fn a_pass_of_known_radial_depth_reads_its_closed_form() {
    for a in [0.3, 0.6, 1.2, 2.4, 3.0] {
        let l = edge_pass(a);
        let ops = [span("pass", &l, "G1 X45 F1000", "G1 X45 F1000", None)];
        let r = run(&l, &slab(), &ops);
        let got = op(&r, "pass").max.unwrap().deg;
        let (lo, hi) = straight_cut_band(a);
        assert!(lo <= got && got <= hi, "a = {a}: {got} not in {lo}..{hi}");
        // The stock's edge lies on the grid, so the reading is the larger cutter's angle to
        // within a ring step.
        let e = edge_offset(CELL);
        let exact = deg(pathcraft_geom::m::acos((R - a) / (R + e)));
        assert!((got - exact).abs() <= step(R), "a = {a}: {got} vs {exact}");
    }
}

/// The same pass along the other three edges and in both directions: the reading does not
/// depend on the direction of travel or the side the material is on.
#[test]
fn the_reading_is_the_same_in_every_direction_and_on_either_side() {
    let a = 1.2;
    let c = a - R;
    let far = 40.0 - c;
    let passes = [
        (format!("G0 X-5 Y{}", f(c)), "G1 X45 F1000"),
        (format!("G0 X45 Y{}", f(c)), "G1 X-5 F1000"),
        (format!("G0 X-5 Y{}", f(far)), "G1 X45 F1000"),
        (format!("G0 X{} Y-5", f(c)), "G1 Y45 F1000"),
        (format!("G0 X{} Y45", f(far)), "G1 Y-5 F1000"),
    ];
    let mut readings = Vec::new();
    for (start, cut) in passes {
        let l = program(&[
            start,
            "G0 Z1".to_owned(),
            "G1 Z-2 F300".to_owned(),
            cut.to_owned(),
            "G0 Z5".to_owned(),
        ]);
        let r = run(&l, &slab(), &[span("pass", &l, cut, cut, None)]);
        readings.push(op(&r, "pass").max.unwrap().deg);
    }
    let (lo, hi) = straight_cut_band(a);
    for g in &readings {
        assert!(lo <= *g && *g <= hi, "{readings:?} not in {lo}..{hi}");
    }
    let spread = readings.iter().cloned().fold(f64::MIN, f64::max)
        - readings.iter().cloned().fold(f64::MAX, f64::min);
    assert!(spread <= step(R), "{readings:?}");
}

/// A pass at 45° to the grid along a diagonal cut: the boundary of the stock the first pass
/// left does not follow the grid.
#[test]
fn a_diagonal_pass_of_known_radial_depth_stays_in_the_band() {
    let a = 1.2;
    // First a slot along the diagonal y = x, then a pass parallel to it, `a` to its left.
    // Centre lines `a` apart: the second pass overlaps the slot by 2R − a and cuts `a`.
    let d = a / std::f64::consts::SQRT_2;
    let l = program(&[
        "G0 X-5 Y-5".to_owned(),
        "G0 Z1".to_owned(),
        "G1 Z-2 F300".to_owned(),
        "G1 X45 Y45 F1000".to_owned(),
        "G0 Z5".to_owned(),
        format!("G0 X{} Y{}", f(-5.0 - d), f(-5.0 + d)),
        "G0 Z1".to_owned(),
        "G1 Z-2 F300".to_owned(),
        // Into the stock (entering it across its edge engages more), then the stretch measured.
        format!("G1 X{} Y{} F1000", f(12.0 - d), f(12.0 + d)),
        format!("G1 X{} Y{}", f(28.0 - d), f(28.0 + d)),
        format!("G1 X{} Y{}", f(45.0 - d), f(45.0 + d)),
        "G0 Z5".to_owned(),
    ]);
    let cut = format!("G1 X{} Y{}", f(28.0 - d), f(28.0 + d));
    let r = run(&l, &slab(), &[span("pass", &l, &cut, &cut, None)]);
    let got = op(&r, "pass").max.unwrap().deg;
    let (lo, hi) = straight_cut_band(a);
    assert!(lo <= got && got <= hi, "{got} not in {lo}..{hi}");
}

/// A quadrant cleared by a raster (tool centres up to x = 15, y = 15), then a pass `a` beside
/// it that ends in the quadrant's corner: along the pass arccos(1 − a/R), at its end
/// 90° + arccos(1 − a/R), the jump of an offset path at an inside corner (Choy & Chan 2003).
#[test]
fn a_pass_into_an_inside_corner_reads_ninety_degrees_more_at_its_end() {
    let a = 1.2;
    let mut body = facing(-5.0, 15.0, -5.0, 15.0, -2.0, 2.0);
    body.extend([
        // The raster's turns leave cusps on the wall x = 18; one pass along it makes it straight.
        "G0 X15 Y-5".to_owned(),
        "G0 Z1".to_owned(),
        "G1 Z-2 F200".to_owned(),
        "G1 Y15 F800".to_owned(),
        "G0 Z5".to_owned(),
        format!("G0 X-5 Y{}", f(15.0 + a)),
        "G0 Z1".to_owned(),
        "G1 Z-2 F250".to_owned(),
        // Stops well before the corner: the steady pass.
        "G1 X10 F900".to_owned(),
        // On into the corner.
        format!("G1 X{}", f(15.0 + a)),
        "G0 Z5".to_owned(),
    ]);
    let l = program(&body);
    let corner = format!("G1 X{}", f(15.0 + a));
    let ops = [
        span("steady", &l, "G1 X10 F900", "G1 X10 F900", None),
        span("corner", &l, &corner, &corner, None),
    ];
    let r = run(&l, &slab(), &ops);
    assert!(r.pass, "{:?}", blocks(&r));
    let steady = op(&r, "steady").max.unwrap().deg;
    let (lo, hi) = straight_cut_band(a);
    assert!(lo <= steady && steady <= hi, "{steady} not in {lo}..{hi}");
    let at_corner = op(&r, "corner").max.unwrap();
    assert!(
        lo + 90.0 <= at_corner.deg && at_corner.deg <= hi + 90.0,
        "{at_corner:?} not in {}..{}",
        lo + 90.0,
        hi + 90.0
    );
    // The maximum is where the pass ends, within a cell.
    assert!(
        (at_corner.at[0] - (15.0 + a)).abs() <= CELL,
        "{at_corner:?}"
    );
    // The raster's passes are outside the two spans.
    let outside = r
        .engagement
        .as_ref()
        .unwrap()
        .outside_operations
        .as_ref()
        .unwrap();
    assert_eq!(outside.name, None);
    assert!(outside.cutting_moves > 0);
}

/// Leaving the end of a slot sideways: 90° at the turn (the slot's wall is behind one half of
/// the front), a full slot once the tool has left the old slot's width.
#[test]
fn a_turn_out_of_a_slot_becomes_a_slot() {
    let l = program(&[
        "G0 X-5 Y10".to_owned(),
        "G0 Z1".to_owned(),
        "G1 Z-2 F300".to_owned(),
        "G1 X20 F1000".to_owned(),
        "G1 Y10.5".to_owned(),
        "G1 Y30".to_owned(),
        "G0 Z5".to_owned(),
    ]);
    let ops = [
        span("turn", &l, "G1 Y10.5", "G1 Y10.5", None),
        span("on", &l, "G1 Y30", "G1 Y30", None),
    ];
    let r = run(&l, &slab(), &ops);
    // After 0.5 mm: 90° + arccos((R − 0.5)/R) = 123.6°, read with the larger cutter.
    let turn = op(&r, "turn").max.unwrap().deg;
    let (lo, hi) = straight_cut_band(0.5);
    assert!(lo + 90.0 <= turn && turn <= hi + 90.0, "{turn}");
    assert_eq!(op(&r, "on").max.unwrap().deg, 180.0);
}

#[test]
fn a_ramp_is_reported_apart_from_the_level_moves() {
    let l = program(&[
        "G0 X10 Y20".to_owned(),
        "G0 Z1".to_owned(),
        "G1 Z0 F300".to_owned(),
        "G1 X30 Z-2 F500".to_owned(),
        "G1 X10 F1000".to_owned(),
        "G0 Z5".to_owned(),
    ]);
    let mut inp = slab();
    // The tool may ramp at this angle (5.7°).
    inp.tools.get_mut(&1).unwrap().max_ramp_angle = Some(10.0);
    let r = run(
        &l,
        &inp,
        &[span("op", &l, "G1 Z0 F300", "G1 X10 F1000", None)],
    );
    assert!(r.pass, "{:?}", blocks(&r));
    let o = op(&r, "op");
    let ramp = o.descending_max.unwrap();
    assert_eq!(ramp.line, line_of(&l, "G1 X30 Z-2 F500"));
    assert_eq!(ramp.deg, 180.0);
    let level = o.max.unwrap();
    assert_eq!(level.line, line_of(&l, "G1 X10 F1000"));
    assert_eq!(level.deg, 180.0);
    assert!((level.axial_depth_mm - 2.0).abs() < 1e-6);
    // Along the groove the ramp left, the arc cuts shallow in front and full depth only at
    // its sides: the mean depth tells this from a slot through fresh stock.
    assert!(level.mean_axial_depth_mm < 1.5, "{level:?}");
    assert_eq!(o.cutting_moves, 2);
}

/// Arcs are measured chord by chord: a full circle of radius 5 cut into fresh stock is a slot
/// all the way round.
#[test]
fn an_arc_into_fresh_stock_reads_180_degrees() {
    let l = program(&[
        "G0 X-5 Y20".to_owned(),
        "G0 Z1".to_owned(),
        "G1 Z-2 F300".to_owned(),
        "G1 X15 F1000".to_owned(),
        "G3 X15 Y20 I5 J0".to_owned(),
        "G0 Z5".to_owned(),
    ]);
    let r = run(
        &l,
        &slab(),
        &[span(
            "arc",
            &l,
            "G3 X15 Y20 I5 J0",
            "G3 X15 Y20 I5 J0",
            None,
        )],
    );
    assert!(r.pass, "{:?}", blocks(&r));
    let o = op(&r, "arc");
    assert_eq!(o.max.unwrap().deg, 180.0);
    assert_eq!(o.cutting_moves, 1);
}

/// A ball cutter's flank starts a radius above its tip: a shallow cut engages none of it, a
/// deep slot all of it.
#[test]
fn a_ball_cutter_is_measured_on_its_cylindrical_flank() {
    let prog = |z: f64| {
        program(&[
            "G0 X-5 Y20".to_owned(),
            "G0 Z1".to_owned(),
            format!("G1 Z{} F300", f(z)),
            "G1 X45 F1000".to_owned(),
            "G0 Z5".to_owned(),
        ])
    };
    let mut inp = slab();
    inp.tools.get_mut(&1).unwrap().cutter = Cutter::Ball { d: 6.0 };
    let l = prog(-1.0);
    let r = run(
        &l,
        &inp,
        &[span("op", &l, "G1 X45 F1000", "G1 X45 F1000", None)],
    );
    let shallow = op(&r, "op");
    assert_eq!(shallow.cutting_moves, 1);
    assert_eq!(shallow.max.unwrap().deg, 0.0);
    let l = prog(-4.5);
    let r = run(
        &l,
        &inp,
        &[span("op", &l, "G1 X45 F1000", "G1 X45 F1000", None)],
    );
    let deep = op(&r, "op").max.unwrap();
    assert_eq!(deep.deg, 180.0);
    // The flank's lowest point is at −4.5 + 3 = −1.5 under the stock top at 0.
    assert!((deep.axial_depth_mm - 1.5).abs() < 1e-6, "{deep:?}");
}

/// The rule (D71): a maximum more than 5° above the operation's target
/// is the warning `engagement_over_target`, at the place of the maximum; the program still
/// passes.
#[test]
fn a_slot_in_an_operation_with_a_target_is_reported_over_it() {
    let l = slot();
    let ops = [span("slot", &l, "G1 Z-2 F300", "G1 X45", Some(60.0))];
    let r = run(&l, &slab(), &ops);
    assert!(r.pass);
    let found: Vec<_> = r.with_code(code::ENGAGEMENT_OVER_TARGET).collect();
    assert_eq!(found.len(), 1);
    let fnd = found[0];
    assert_eq!(fnd.severity, Severity::Warn);
    assert_eq!(fnd.line, line_of(&l, "G1 X20 F1000"));
    assert_eq!(fnd.value, Some(180.0));
    assert_eq!(
        fnd.limit,
        Some(60.0 + tolerances().engagement_over_target_deg)
    );
    let o = op(&r, "slot");
    assert_eq!(o.target_deg, Some(60.0));
    assert_eq!(o.limit_deg, Some(65.0));
    assert_eq!(o.moves_over_limit, 2);
}

/// Either side of the limit: a pass that reads about 53.6° is within a 50° target's 5° and
/// just past a 48° target's (limit 53°).
#[test]
fn a_pass_just_past_the_limit_is_reported_and_one_within_it_is_not() {
    let l = edge_pass(1.2);
    let reading = {
        let r = run(
            &l,
            &slab(),
            &[span("p", &l, "G1 X45 F1000", "G1 X45 F1000", None)],
        );
        op(&r, "p").max.unwrap().deg
    };
    assert!(53.0 < reading && reading < 55.0, "{reading}");
    for (target, over) in [(50.0, false), (48.0, true)] {
        let ops = [span("p", &l, "G1 X45 F1000", "G1 X45 F1000", Some(target))];
        let r = run(&l, &slab(), &ops);
        assert_eq!(
            r.count(code::ENGAGEMENT_OVER_TARGET),
            u64::from(over),
            "target {target}"
        );
        assert_eq!(op(&r, "p").moves_over_limit, u64::from(over));
    }
}

/// Asking for the engagement changes nothing else in the report, and a report without the
/// request has no engagement section.
#[test]
fn the_rest_of_the_report_does_not_depend_on_the_measurement() {
    let mut body = facing(-5.0, 45.0, -5.0, 45.0, -2.0, 4.0);
    body.extend(slot().into_iter().skip(PREAMBLE.len()).take(5));
    let l = program(&body);
    let plain = verify_sequence(&files(&l), &slab());
    assert!(plain.engagement.is_none());
    assert!(!plain.to_json().contains("engagement"));
    let mut measured = run(&l, &slab(), &[]);
    let section = measured.engagement.take().unwrap();
    assert_eq!(measured.to_json(), plain.to_json());
    assert!(section.operations.is_empty());
    assert!(section.outside_operations.unwrap().cutting_moves > 0);
}

#[test]
fn malformed_spans_are_invalid_input() {
    let l = slot();
    let s = |name: &str, file, first, last, target| OpSpan {
        name: name.to_owned(),
        file,
        first_line: first,
        last_line: last,
        target_deg: target,
    };
    let bad: Vec<Vec<OpSpan>> = vec![
        vec![s("a", 1, 1, 2, None)],
        vec![s("a", 0, 0, 2, None)],
        vec![s("a", 0, 5, 4, None)],
        vec![s("a", 0, 1, 5, None), s("b", 0, 5, 9, None)],
        vec![s("a", 0, 1, 2, Some(f64::NAN))],
        vec![s("a", 0, 1, 2, Some(0.0))],
        vec![s("a", 0, 1, 2, Some(181.0))],
        vec![s("a", 0, 1, 2, Some(40.0)), s("a", 0, 3, 4, Some(50.0))],
    ];
    for spans in bad {
        let r = run(&l, &slab(), &spans);
        assert!(!r.pass, "{spans:?}");
        assert_eq!(r.count(code::INVALID_INPUT), 1, "{spans:?}");
        assert!(r.engagement.is_none());
    }
    // Two spans of one name with one target are one operation.
    let ok = [
        s(
            "a",
            0,
            line_of(&l, "G1 X20 F1000"),
            line_of(&l, "G1 X20 F1000"),
            Some(170.0),
        ),
        s(
            "a",
            0,
            line_of(&l, "G1 X45"),
            line_of(&l, "G1 X45"),
            Some(170.0),
        ),
    ];
    let r = run(&l, &slab(), &ok);
    assert_eq!(r.engagement.as_ref().unwrap().operations.len(), 1);
    assert_eq!(op(&r, "a").cutting_moves, 2);
}

/// The measurement has its own checkpoints; a set token ends the verification without a report,
/// and an unset one changes nothing.
#[test]
fn the_measurement_is_cancellable_and_a_token_never_set_changes_nothing() {
    let l = slot();
    let ops = [span("slot", &l, "G1 Z-2 F300", "G1 X45", None)];
    let plain = run(&l, &slab(), &ops).to_json();
    let counted = Cancel::new();
    let again = verify_operations(&files(&l), &slab(), &ops, &counted)
        .unwrap()
        .0
        .to_json();
    assert_eq!(plain, again);
    let without = Cancel::new();
    pathcraft_oracle::verify_sequence_cancellable(&files(&l), &slab(), &without).unwrap();
    assert!(
        counted.checks() > without.checks(),
        "the measurement adds checkpoints"
    );
    let n = counted.checks();
    for k in [0, n / 4, n / 2, n - 1] {
        let r = verify_operations(&files(&l), &slab(), &ops, &Cancel::after(k));
        assert_eq!(r.err(), Some(Cancelled), "checkpoint {k} of {n}");
    }
}

/// Measurement, not a check (run with `--ignored --nocapture`): the engagement of every corpus
/// program on a table setup taken as one operation, and what the measurement costs. Rotary
/// setups are left out (the corpus helper builds no input for them, `corpus/mod.rs`): the parts
/// of `corpus::ROTARY_PARTS`, which `check_rotary_parts` holds to the corpus.
#[test]
#[ignore]
#[allow(clippy::disallowed_methods)]
fn engagement_of_the_corpus_programs() {
    use std::time::Instant;
    check_rotary_parts();
    for CorpusJob {
        name,
        files,
        input: inp,
        ..
    } in corpus_jobs()
    {
        let t = Instant::now();
        let plain = verify_sequence(&files, &inp);
        let t_plain = t.elapsed();
        let t = Instant::now();
        let (mut r, _) = verify_operations(&files, &inp, &[], &Cancel::never()).unwrap();
        let t_measured = t.elapsed();
        let e = r.engagement.take().unwrap();
        assert_eq!(r.to_json(), plain.to_json(), "{name}");
        let o = e.outside_operations;
        let show = |x: Option<pathcraft_oracle::EngagementAt>| match x {
            Some(x) => format!(
                "{:6.2}° {:5.2} mm deep, file {} line {}",
                x.deg, x.axial_depth_mm, x.file, x.line
            ),
            None => "none".to_owned(),
        };
        println!(
            "{name}: {} cutting moves; level {}; descending {}; {:.2} s without, {:.2} s with",
            o.as_ref().map_or(0, |o| o.cutting_moves),
            show(o.as_ref().and_then(|o| o.max)),
            show(o.as_ref().and_then(|o| o.descending_max)),
            t_plain.as_secs_f64(),
            t_measured.as_secs_f64()
        );
    }
}
