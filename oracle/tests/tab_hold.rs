//! Parts held by their tabs (oracle.md §2, step 4b; issue #335): a part beside a declared
//! profile tab must still reach the stock's edge through material at the tab's top when the
//! program ends. The programs are written by hand, so the check is tested without the
//! generator: an outside profile of a 6 mm flat end mill around 10 mm squares in 6 mm stock,
//! cut first to the tab's top all round, then through the stock except over the tab's span.

mod common;
use common::*;
use pathcraft_geom::m;
use pathcraft_mesh::Mesh;
use pathcraft_oracle::IgnoreRegion;
use pathcraft_oracle::RegionShape;
use pathcraft_oracle::Report;
use pathcraft_oracle::VerifyInput;
use pathcraft_oracle::code;
use std::f64::consts::FRAC_PI_2;

/// The tool radius, and the tool centre's distance from the wall (0.001 mm wall margin).
const R: f64 = 3.0;
const OFF: f64 = 3.001;
/// Stock bottom and top, and the tabs' top (2 mm tabs).
const BOTTOM: f64 = -6.0;
const TOP: f64 = -4.0;
/// The tab width of issue #335: narrower than the tool.
const WIDTH: f64 = 4.0;
/// A tab wider than the tool, which bridges the slot (architecture §3, D47: the tool cuts its
/// radius into a tab from either end, so a tab no wider than the tool has no bridge).
const HELD: f64 = 8.0;

fn dist(a: [f64; 2], b: [f64; 2]) -> f64 {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    (dx * dx + dy * dy).sqrt()
}

/// One piece of a tool-centre loop.
#[derive(Clone, Copy)]
enum Piece {
    Line([f64; 2], [f64; 2]),
    /// Counter-clockwise about `c` from angle `a0` to `a1` (radians).
    Arc {
        c: [f64; 2],
        a0: f64,
        a1: f64,
    },
}

impl Piece {
    fn len(&self) -> f64 {
        match *self {
            Piece::Line(a, b) => dist(a, b),
            Piece::Arc { a0, a1, .. } => OFF * (a1 - a0),
        }
    }

    fn at(&self, s: f64) -> [f64; 2] {
        match *self {
            Piece::Line(a, b) => {
                let t = s / self.len();
                [a[0] + t * (b[0] - a[0]), a[1] + t * (b[1] - a[1])]
            }
            Piece::Arc { c, a0, .. } => {
                let a = a0 + s / OFF;
                [c[0] + OFF * m::cos(a), c[1] + OFF * m::sin(a)]
            }
        }
    }
}

/// The counter-clockwise tool-centre loop of an outside profile around the square
/// `[x0, x1] × [y0, y1]`, starting at the left end of its bottom edge.
fn square_loop(x0: f64, y0: f64, x1: f64, y1: f64) -> Vec<Piece> {
    vec![
        Piece::Line([x0, y0 - OFF], [x1, y0 - OFF]),
        Piece::Arc {
            c: [x1, y0],
            a0: -FRAC_PI_2,
            a1: 0.0,
        },
        Piece::Line([x1 + OFF, y0], [x1 + OFF, y1]),
        Piece::Arc {
            c: [x1, y1],
            a0: 0.0,
            a1: FRAC_PI_2,
        },
        Piece::Line([x1, y1 + OFF], [x0, y1 + OFF]),
        Piece::Arc {
            c: [x0, y1],
            a0: FRAC_PI_2,
            a1: 2.0 * FRAC_PI_2,
        },
        Piece::Line([x0 - OFF, y1], [x0 - OFF, y0]),
        Piece::Arc {
            c: [x0, y0],
            a0: 2.0 * FRAC_PI_2,
            a1: 3.0 * FRAC_PI_2,
        },
    ]
}

fn total(lp: &[Piece]) -> f64 {
    lp.iter().map(Piece::len).sum()
}

/// The point at arc length `s` (taken modulo the loop's length) and the piece it lies on.
fn locate(lp: &[Piece], s: f64) -> (usize, f64) {
    let l = total(lp);
    let mut s = s.rem_euclid(l);
    for (k, p) in lp.iter().enumerate() {
        if s <= p.len() {
            return (k, s);
        }
        s -= p.len();
    }
    (lp.len() - 1, lp[lp.len() - 1].len())
}

fn point(lp: &[Piece], s: f64) -> [f64; 2] {
    let (k, t) = locate(lp, s);
    lp[k].at(t)
}

/// Feed moves along the loop from arc length `from` forward to `to` (`to > from`, at most one
/// loop), starting where the tool stands at `from`.
fn moves(lp: &[Piece], from: f64, to: f64) -> Vec<String> {
    let mut out = Vec::new();
    let mut s = from;
    let mut cur = point(lp, from);
    while s < to - 1e-9 {
        let (k, t) = locate(lp, s);
        let p = lp[k];
        let left = p.len() - t;
        let step = if left < 1e-9 { p.len() } else { left };
        let (k, t) = if left < 1e-9 {
            ((k + 1) % lp.len(), 0.0)
        } else {
            (k, t)
        };
        let p = lp[k];
        let end_s = (s + step.min(p.len() - t)).min(to);
        let end = p.at(t + (end_s - s));
        match p {
            Piece::Line(..) => out.push(format!("G1 X{} Y{} F1000", f(end[0]), f(end[1]))),
            Piece::Arc { c, .. } => out.push(format!(
                "G3 X{} Y{} I{} J{} F1000",
                f(end[0]),
                f(end[1]),
                f(c[0] - cur[0]),
                f(c[1] - cur[1])
            )),
        }
        cur = end;
        s = end_s;
    }
    out
}

/// The profile of one square: a full loop at `tab_z`, then through the stock everywhere but
/// over the program's tab, which spans `[gap_from, gap_to]` of arc length (`None`: no tab).
fn square_program(lp: &[Piece], tab_z: f64, gap: Option<(f64, f64)>, floor: f64) -> Vec<String> {
    let l = total(lp);
    let (a, b) = gap.unwrap_or((0.0, 0.0));
    let p = point(lp, b);
    let mut out = vec![
        format!("G0 X{} Y{}", f(p[0]), f(p[1])),
        "G0 Z1".to_owned(),
        format!("G1 Z{} F300", f(tab_z)),
    ];
    out.extend(moves(lp, b, b + l));
    out.push(format!("G1 Z{} F300", f(floor)));
    let end = if gap.is_some() { a + l } else { b + l };
    out.extend(moves(lp, b, end));
    out.push("G1 Z1 F300".to_owned());
    out.push("G0 Z5".to_owned());
    out
}

/// The tab the job declares over `[s0, s1]` of the loop: its tool-centre span, sampled finely
/// along arcs.
fn tab_region(lp: &[Piece], s0: f64, s1: f64, top: f64) -> IgnoreRegion {
    let n = 32;
    let span = (0..=n)
        .map(|k| point(lp, s0 + (s1 - s0) * k as f64 / n as f64))
        .collect();
    IgnoreRegion {
        shape: RegionShape::Tab { span, radius: R },
        top: Some(top),
    }
}

/// Arc length at the middle of the loop's piece `k`.
fn mid_of(lp: &[Piece], k: usize) -> f64 {
    lp[..k].iter().map(Piece::len).sum::<f64>() + lp[k].len() / 2.0
}

/// Two closed boxes as one mesh.
fn two_boxes(a: Mesh, b: Mesh) -> Mesh {
    let mut verts: Vec<_> = a.vertices().to_vec();
    let base = verts.len() as u32;
    verts.extend_from_slice(b.vertices());
    let mut tris: Vec<[u32; 3]> = a.triangles().to_vec();
    tris.extend(b.triangles().iter().map(|t| t.map(|i| i + base)));
    Mesh::new(verts, tris).unwrap()
}

fn input_for(part: Mesh, lo: f64, hi: f64, tabs: Vec<IgnoreRegion>) -> VerifyInput {
    let mut inp = input(part, v(lo, lo, BOTTOM), v(hi, hi, 0.0));
    inp.expect.ignore_regions = tabs;
    inp
}

fn run(inp: &VerifyInput, body: &[String]) -> (Report, Vec<String>) {
    let lines = program(body);
    (pathcraft_oracle::verify(&text(&lines), inp), lines)
}

fn held_findings(r: &Report) -> Vec<&pathcraft_oracle::Finding> {
    r.with_code(code::PART_NOT_HELD).collect()
}

/// The single square `[0, 10]²` in stock `[-10, 20]²`, its tab declared `declared` wide on the
/// middle of its right edge (`None`: no tab declared); the program's tab is `width` wide there,
/// its top cut at `tab_z`, and the rest cut down to `floor`.
fn one_square(tab_z: f64, width: Option<f64>, floor: f64, declared: Option<f64>) -> Report {
    square_input(0.0, declared, |inp, lp, mid| {
        let gap = width.map(|w| (mid - w / 2.0, mid + w / 2.0));
        run(inp, &square_program(lp, tab_z, gap, floor)).0
    })
}

/// The input of [`one_square`] with the part's top at `part_top`, handed to `go` with the loop
/// and the arc length of the tab's middle.
fn square_input<T>(
    part_top: f64,
    declared: Option<f64>,
    go: impl FnOnce(&VerifyInput, &[Piece], f64) -> T,
) -> T {
    let lp = square_loop(0.0, 0.0, 10.0, 10.0);
    let mid = mid_of(&lp, 2);
    let tabs = declared
        .map(|w| vec![tab_region(&lp, mid - w / 2.0, mid + w / 2.0, TOP)])
        .unwrap_or_default();
    let inp = input_for(
        box_mesh(v(0.0, 0.0, BOTTOM), v(10.0, 10.0, part_top)),
        -10.0,
        20.0,
        tabs,
    );
    go(&inp, &lp, mid)
}

/// Issue #335: squares `rect(0,0,10,10)` and `rect(14.2,14.2,24.2,24.2)`, an outside profile with
/// one 4 mm wide, 2 mm high tab each, through the stock, each tab on a convex corner arc where
/// the tool pivots about the corner. Over such an arc the tool still cuts every point within its
/// radius of the corner from the stretches beside the tab, so the tab leaves no wall standing
/// and both parts are cut free. Before step 4b the program verified with nothing about them.
/// (A 4 mm tab under a 6 mm tool bridges nothing on a straight edge either:
/// `a_tab_no_wider_than_the_tool_bridges_nothing`.)
#[test]
fn a_tab_on_a_convex_corner_that_holds_no_material_is_reported() {
    let a = square_loop(0.0, 0.0, 10.0, 10.0);
    let b = square_loop(14.2, 14.2, 24.2, 24.2);
    // A's tab on its corner towards B (top right), B's on its corner towards A (bottom left).
    let (ma, mb) = (mid_of(&a, 3), mid_of(&b, 7));
    let half = WIDTH / 2.0;
    let part = two_boxes(
        box_mesh(v(0.0, 0.0, BOTTOM), v(10.0, 10.0, 0.0)),
        box_mesh(v(14.2, 14.2, BOTTOM), v(24.2, 24.2, 0.0)),
    );
    let inp = input_for(
        part,
        -10.0,
        34.2,
        vec![
            tab_region(&a, ma - half, ma + half, TOP),
            tab_region(&b, mb - half, mb + half, TOP),
        ],
    );
    let mut body = square_program(&a, TOP, Some((ma - half, ma + half)), BOTTOM);
    body.extend(square_program(
        &b,
        TOP,
        Some((mb - half, mb + half)),
        BOTTOM,
    ));
    let (r, lines) = run(&inp, &body);
    let found = held_findings(&r);
    assert_eq!(found.len(), 2, "{}", r.to_json());
    for (fnd, (cx, cy)) in found.iter().zip([(10.0, 10.0), (14.2, 14.2)]) {
        assert_eq!(fnd.severity, pathcraft_oracle::Severity::Warn);
        let at = fnd.at.unwrap();
        // Located at the part's corner beside its tab, at the part's top.
        assert!(dist([at[0], at[1]], [cx, cy]) < 0.2, "{at:?}");
        assert_eq!(fnd.limit, Some(TOP));
        // The whole square is free (100 mm², up to the boundary cells).
        assert!((fnd.value.unwrap() - 100.0).abs() < 2.0, "{:?}", fnd.value);
        // Blamed on a through cut beside the tab.
        assert!(
            fnd.line > 0 && lines[fnd.line - 1].contains("F1000"),
            "{}",
            fnd.line
        );
    }
}

/// The same squares with tabs wider than the tool on straight edges facing away from each
/// other hold.
#[test]
fn tabs_on_straight_edges_hold_both_parts() {
    let a = square_loop(0.0, 0.0, 10.0, 10.0);
    let b = square_loop(14.2, 14.2, 24.2, 24.2);
    let (ma, mb) = (mid_of(&a, 6), mid_of(&b, 2));
    let half = HELD / 2.0;
    let part = two_boxes(
        box_mesh(v(0.0, 0.0, BOTTOM), v(10.0, 10.0, 0.0)),
        box_mesh(v(14.2, 14.2, BOTTOM), v(24.2, 24.2, 0.0)),
    );
    let inp = input_for(
        part,
        -10.0,
        34.2,
        vec![
            tab_region(&a, ma - half, ma + half, TOP),
            tab_region(&b, mb - half, mb + half, TOP),
        ],
    );
    let mut body = square_program(&a, TOP, Some((ma - half, ma + half)), BOTTOM);
    body.extend(square_program(
        &b,
        TOP,
        Some((mb - half, mb + half)),
        BOTTOM,
    ));
    let (r, _) = run(&inp, &body);
    assert!(held_findings(&r).is_empty(), "{}", r.to_json());
}

/// A correctly held part passes, with no other block finding either.
#[test]
fn a_part_held_by_its_tab_passes() {
    let r = one_square(TOP, Some(HELD), BOTTOM, Some(HELD));
    assert!(held_findings(&r).is_empty(), "{}", r.to_json());
    assert!(blocks(&r).is_empty(), "{:?}", blocks(&r));
}

/// The tab of issue #335 on a straight edge: the stretches beside it cut a disc of the tool's
/// radius at each end, and discs 4 mm apart overlap across the slot, so what the tab leaves is
/// a piece on the part's wall and a piece on the frame's, joined by nothing. The generator
/// warns about such tabs (`tab_not_bridged`, D47); the oracle reports the part on its own.
#[test]
fn a_tab_no_wider_than_the_tool_bridges_nothing() {
    let r = one_square(TOP, Some(WIDTH), BOTTOM, Some(WIDTH));
    assert_eq!(held_findings(&r).len(), 1, "{}", r.to_json());
}

/// The boundary in height: a tab cut `tol.gouge` minus 5 µm below its top still holds; one cut
/// 5 µm past it holds nothing at the declared top.
#[test]
fn a_tab_cut_just_past_the_tolerance_below_its_top_is_reported() {
    let g = tolerances().gouge_mm;
    let inside = one_square(TOP - g + 0.005, Some(HELD), BOTTOM, Some(HELD));
    assert!(held_findings(&inside).is_empty(), "{}", inside.to_json());
    let past = one_square(TOP - g - 0.005, Some(HELD), BOTTOM, Some(HELD));
    assert_eq!(held_findings(&past).len(), 1, "{}", past.to_json());
}

/// The boundary in width: the stretches beside a tab cut a disc of the tool's radius (3 mm) at
/// each of their ends, so the bridge across the slot's middle is the program's tab width less
/// 6 mm. A 6.2 mm tab leaves 0.2 mm (four cells) and holds; a 5.9 mm one leaves none and is
/// reported, although the job declares 8 mm.
#[test]
fn a_tab_just_too_narrow_to_bridge_the_slot_is_reported() {
    let narrow = one_square(TOP, Some(6.2), BOTTOM, Some(HELD));
    assert!(held_findings(&narrow).is_empty(), "{}", narrow.to_json());
    let too_narrow = one_square(TOP, Some(5.9), BOTTOM, Some(HELD));
    assert_eq!(
        held_findings(&too_narrow).len(),
        1,
        "{}",
        too_narrow.to_json()
    );
}

/// A program that drops the declared tab altogether cuts the part free.
#[test]
fn a_dropped_tab_is_reported() {
    let r = one_square(TOP, None, BOTTOM, Some(HELD));
    let found = held_findings(&r);
    assert_eq!(found.len(), 1, "{}", r.to_json());
    let at = found[0].at.unwrap();
    // The part's edge beside the tab, at its top.
    assert!(
        (at[0] - 10.0).abs() < 0.1 && (at[1] - 5.0).abs() < 4.5,
        "{at:?}"
    );
    assert_eq!(at[2], 0.0);
}

/// Without a declared tab the job does not ask for the part to be held: cutting it free is
/// what the job wants.
#[test]
fn a_part_cut_free_without_tabs_is_not_reported() {
    let r = one_square(TOP, None, BOTTOM, None);
    assert!(held_findings(&r).is_empty(), "{}", r.to_json());
}

/// A cut that stops above the tab's top leaves a floor that holds the part.
#[test]
fn a_floor_above_the_tab_top_holds_the_part() {
    let r = one_square(TOP, None, TOP + 0.5, Some(HELD));
    assert!(held_findings(&r).is_empty(), "{}", r.to_json());
}

/// Only parts beside a declared tab are judged: a second part, profiled without tabs and cut
/// free, is not reported, while the first one is held by its tab.
#[test]
fn only_parts_beside_a_declared_tab_are_judged() {
    let a = square_loop(0.0, 0.0, 10.0, 10.0);
    let b = square_loop(20.0, 0.0, 30.0, 10.0);
    let ma = mid_of(&a, 6);
    let half = HELD / 2.0;
    let part = two_boxes(
        box_mesh(v(0.0, 0.0, BOTTOM), v(10.0, 10.0, 0.0)),
        box_mesh(v(20.0, 0.0, BOTTOM), v(30.0, 10.0, 0.0)),
    );
    let inp = input_for(
        part,
        -10.0,
        40.0,
        vec![tab_region(&a, ma - half, ma + half, TOP)],
    );
    let mut body = square_program(&a, TOP, Some((ma - half, ma + half)), BOTTOM);
    body.extend(square_program(&b, TOP, None, BOTTOM));
    let (r, _) = run(&inp, &body);
    assert!(held_findings(&r).is_empty(), "{}", r.to_json());
}

// --- Scrap (D162, step 4c) ---------------------------------------------------------------------

/// The leftover check's slack: `scallop_max` of `common::input` plus `tol.leftover`.
fn slack() -> f64 {
    0.01 + tolerances().leftover_mm
}

fn scrap_of(r: &Report) -> Vec<&pathcraft_oracle::Finding> {
    r.with_code(code::SCRAP).collect()
}

fn leftover_of(r: &Report) -> Vec<&pathcraft_oracle::Finding> {
    r.with_code(code::UNEXPECTED_LEFTOVER).collect()
}

/// The frame outside the profile in `[-10, 20]²`: the stock less the square grown by the slot
/// (6.001 mm, its corners rounded), about 446.8 mm².
const FRAME: f64 = 900.0 - 22.002 * 22.002 + (4.0 - std::f64::consts::PI) * 6.001 * 6.001;

/// D162: the frame a through-cut profile separates from the part is scrap, an info finding with
/// its area, left out of coverage; joined to the part by a declared tab (the owner's ruler) or
/// by nothing. Before D162 it was `unexpected_leftover` and pulled coverage down.
#[test]
fn the_frame_a_through_cut_separates_is_scrap() {
    for (width, declared) in [(Some(HELD), Some(HELD)), (None, None)] {
        let r = one_square(TOP, width, BOTTOM, declared);
        assert!(leftover_of(&r).is_empty(), "{}", r.to_json());
        assert!(held_findings(&r).is_empty(), "{}", r.to_json());
        let s = scrap_of(&r);
        assert_eq!(s.len(), 1, "{}", r.to_json());
        assert_eq!(s[0].severity, pathcraft_oracle::Severity::Metric);
        let area = s[0].value.unwrap();
        assert!((area - FRAME).abs() < 3.0, "{area} against {FRAME}");
        assert_eq!(r.metrics.scrap_area_mm2, area);
        // Outside the part's slot, at the stock's top.
        let at = s[0].at.unwrap();
        assert!(
            at[0] < -3.0 || at[0] > 13.0 || at[1] < -3.0 || at[1] > 13.0,
            "{at:?}"
        );
        assert_eq!(at[2], 0.0);
        assert!(r.metrics.coverage_pct > 99.0, "{}", r.metrics.coverage_pct);
        assert!(blocks(&r).is_empty(), "{:?}", blocks(&r));
    }
}

/// The relaxed check's boundary in depth: a slot whose floor stands `slack` less 5 µm above
/// the stock's bottom cuts through, and the frame is scrap; one 5 µm past it joins the frame
/// to the part, which is leftover as before.
#[test]
fn a_floor_just_past_the_slack_above_the_bottom_keeps_the_frame_leftover() {
    let through = one_square(TOP, Some(HELD), BOTTOM + slack() - 0.005, Some(HELD));
    assert!(leftover_of(&through).is_empty(), "{}", through.to_json());
    assert_eq!(scrap_of(&through).len(), 1, "{}", through.to_json());
    let joined = one_square(TOP, Some(HELD), BOTTOM + slack() + 0.005, Some(HELD));
    assert!(scrap_of(&joined).is_empty(), "{}", joined.to_json());
    assert_eq!(joined.metrics.scrap_area_mm2, 0.0);
    let left = leftover_of(&joined);
    assert!(!left.is_empty(), "{}", joined.to_json());
    // The frame among it, at full height.
    assert!(
        left.iter().any(|f| f.value.unwrap() > 5.9),
        "{}",
        joined.to_json()
    );
}

/// A cut that does not go through leaves the frame on the part: leftover, as before D162.
#[test]
fn a_cut_that_does_not_go_through_separates_nothing() {
    let r = one_square(TOP, None, TOP + 0.5, Some(HELD));
    assert!(scrap_of(&r).is_empty(), "{}", r.to_json());
    assert!(!leftover_of(&r).is_empty(), "{}", r.to_json());
}

/// Leftover on the part's side of a through-cut is judged as before: the stock's top over a
/// part whose top lies `slack` plus 5 µm below it still warns, `slack` less 5 µm does not; the
/// frame is scrap either way.
#[test]
fn leftover_on_the_part_side_just_past_the_limit_still_warns() {
    let cut = |part_top: f64| {
        square_input(part_top, Some(HELD), |inp, lp, mid| {
            let gap = Some((mid - HELD / 2.0, mid + HELD / 2.0));
            run(inp, &square_program(lp, TOP, gap, BOTTOM)).0
        })
    };
    let within = cut(-(slack() - 0.005));
    assert!(leftover_of(&within).is_empty(), "{}", within.to_json());
    assert_eq!(scrap_of(&within).len(), 1, "{}", within.to_json());
    let past = cut(-(slack() + 0.005));
    let left = leftover_of(&past);
    assert_eq!(left.len(), 1, "{}", past.to_json());
    assert_eq!(left[0].severity, pathcraft_oracle::Severity::Warn);
    let at = left[0].at.unwrap();
    assert!(
        (0.0..=10.0).contains(&at[0]) && (0.0..=10.0).contains(&at[1]),
        "{at:?}"
    );
    assert_eq!(scrap_of(&past).len(), 1, "{}", past.to_json());
    assert!(
        past.metrics.coverage_pct < 90.0,
        "{}",
        past.metrics.coverage_pct
    );
}

/// A part held only by its tab is still `part_not_held` when a later operation cuts through
/// the tab, and the finding names that operation, not the profile that left the tab; the
/// frame it leaves is scrap. Without operation spans the finding names the cut's lines.
#[test]
fn a_later_cut_through_the_tab_is_named() {
    square_input(0.0, Some(HELD), |inp, lp, mid| {
        let gap = Some((mid - HELD / 2.0, mid + HELD / 2.0));
        let profile = square_program(lp, TOP, gap, BOTTOM);
        let (a, b) = (point(lp, mid - HELD / 2.0), point(lp, mid + HELD / 2.0));
        let later = [
            format!("G0 X{} Y{}", f(a[0]), f(a[1])),
            "G0 Z1".to_owned(),
            format!("G1 Z{} F300", f(BOTTOM)),
            format!("G1 X{} Y{} F1000", f(b[0]), f(b[1])),
            "G1 Z1 F300".to_owned(),
            "G0 Z5".to_owned(),
        ];
        let mut body = profile.clone();
        body.extend(later.iter().cloned());
        let lines = program(&body);
        let first = line_of(&lines, &body[0]);
        let span = |name: &str, from: usize, n: usize| pathcraft_oracle::OpSpan {
            name: name.to_owned(),
            file: 0,
            first_line: from,
            last_line: from + n - 1,
            target_deg: None,
        };
        let ops = [
            span("profile", first, profile.len()),
            span("cleanup", first + profile.len(), later.len()),
        ];
        let files = [pathcraft_oracle::ProgramFile {
            name: "program".to_owned(),
            text: text(&lines),
            tool: None,
        }];
        let r = pathcraft_oracle::verify_operations(
            &files,
            inp,
            &ops,
            &pathcraft_geom::Cancel::never(),
        )
        .unwrap()
        .0;
        let held = held_findings(&r);
        assert_eq!(held.len(), 1, "{}", r.to_json());
        assert!(
            held[0].message.contains("operation `cleanup`"),
            "{}",
            held[0].message
        );
        assert!(
            !held[0].message.contains("`profile`"),
            "{}",
            held[0].message
        );
        assert!(
            held[0]
                .detail
                .as_deref()
                .unwrap()
                .ends_with("operations=cleanup"),
            "{:?}",
            held[0].detail
        );
        assert_eq!(scrap_of(&r).len(), 1, "{}", r.to_json());

        let (r, _) = run(inp, &body);
        let held = held_findings(&r);
        assert_eq!(held.len(), 1, "{}", r.to_json());
        let cut = first + profile.len() + 3;
        assert!(
            held[0].message.ends_with(&format!("cut by line {cut}")),
            "{}",
            held[0].message
        );
    });
}

/// A bridge the job does not declare as a tab keeps the frame on the part: the program leaves
/// a tab the job does not ask for, and the frame it joins to the part is leftover, not scrap.
#[test]
fn stock_joined_to_the_part_by_an_undeclared_bridge_stays_leftover() {
    let r = one_square(TOP, Some(HELD), BOTTOM, None);
    assert!(scrap_of(&r).is_empty(), "{}", r.to_json());
    let left = leftover_of(&r);
    assert!(
        left.iter().any(|f| f.value.unwrap() > 5.9),
        "{}",
        r.to_json()
    );
}

/// A region the job declares over the frame keeps it: the frame is `ignored_leftover`, as
/// declared, not scrap.
#[test]
fn a_declared_region_over_the_frame_keeps_it_ignored() {
    let r = square_input(0.0, Some(HELD), |inp, lp, mid| {
        let mut inp = inp.clone();
        inp.expect
            .ignore_regions
            .push(IgnoreRegion::rect(-10.0, -10.0, -4.0, 20.0, None));
        let gap = Some((mid - HELD / 2.0, mid + HELD / 2.0));
        run(&inp, &square_program(lp, TOP, gap, BOTTOM)).0
    });
    assert!(leftover_of(&r).is_empty(), "{}", r.to_json());
    assert!(r.count(code::IGNORED_LEFTOVER) > 0, "{}", r.to_json());
    // The rest of the frame is still scrap, less the declared strip (its 4 × 30 mm on the
    // frame and the frame's corners beside the slot up to x = −4).
    let s = scrap_of(&r);
    assert_eq!(s.len(), 1, "{}", r.to_json());
    let a = s[0].value.unwrap();
    assert!(a > FRAME - 160.0 && a < FRAME - 120.0, "{a}");
}

// Triangular tabs (oracle.md §2, step 4d; D149, D150): the same square, its tab a triangle over
// the span, from the bottom at both ends to the tab's top at the middle. The programs are
// written by hand: through the stock around the loop from the span's end to its start, up the
// rising flank to the apex and down the falling flank to the span's end.

/// The triangular tab the job declares over `[s0, s1]` of the loop.
fn triangle_region(lp: &[Piece], s0: f64, s1: f64) -> IgnoreRegion {
    let span = match tab_region(lp, s0, s1, TOP).shape {
        RegionShape::Tab { span, .. } => span,
        _ => unreachable!(),
    };
    IgnoreRegion {
        shape: RegionShape::TriangleTab {
            span,
            radius: R,
            base: BOTTOM,
        },
        top: Some(TOP),
    }
}

/// The profile with a triangular tab `width` wide about `mid` on a straight piece of the loop:
/// its apex at `apex`, and its falling flank `low` below the line from the tab's top to the
/// bottom at the span's end (0: the triangle itself).
fn triangle_program(lp: &[Piece], mid: f64, width: f64, apex: f64, low: f64) -> Vec<String> {
    let l = total(lp);
    let (s0, s1) = (mid - width / 2.0, mid + width / 2.0);
    let (m, b) = (point(lp, mid), point(lp, s1));
    // Where the lowered flank reaches the bottom.
    let foot = point(lp, mid + width / 2.0 * (1.0 - low / (TOP - BOTTOM)));
    let mut out = vec![
        format!("G0 X{} Y{}", f(b[0]), f(b[1])),
        "G0 Z1".to_owned(),
        format!("G1 Z{} F300", f(BOTTOM)),
    ];
    out.extend(moves(lp, s1, s0 + l));
    out.push(format!("G1 X{} Y{} Z{} F1000", f(m[0]), f(m[1]), f(apex)));
    if low > 0.0 {
        out.push(format!("G1 Z{} F300", f(apex - low)));
    }
    out.push(format!(
        "G1 X{} Y{} Z{} F1000",
        f(foot[0]),
        f(foot[1]),
        f(BOTTOM)
    ));
    out.push(format!("G1 X{} Y{} F1000", f(b[0]), f(b[1])));
    out.push("G1 Z1 F300".to_owned());
    out.push("G0 Z5".to_owned());
    out
}

/// The single square with a declared triangular tab `declared` wide on the middle of its right
/// edge, handed to `go` with the loop and the arc length of the tab's middle.
fn triangle_input<T>(declared: f64, go: impl FnOnce(&VerifyInput, &[Piece], f64) -> T) -> T {
    square_input(0.0, None, |inp, lp, mid| {
        let mut inp = inp.clone();
        inp.expect.ignore_regions = vec![triangle_region(
            lp,
            mid - declared / 2.0,
            mid + declared / 2.0,
        )];
        go(&inp, lp, mid)
    })
}

fn tab_gouges(r: &Report) -> Vec<&pathcraft_oracle::Finding> {
    r.with_code(code::GOUGE)
        .filter(|f| f.detail.as_deref() == Some("triangular tab"))
        .collect()
}

/// The material of a triangular tab is what the flat end mill leaves with its tip on the
/// triangle: at a point it stands at the triangle's lowest height over the span within the
/// tool's radius. On the tool-centre line that is 3 mm along the span towards the nearer end
/// (8 mm wide and 2 mm high: 0.5 mm per mm); at the slot's edge, where the tool reaches no
/// farther along the span, it is the triangle itself.
#[test]
fn a_triangular_tabs_material_is_what_the_flat_end_mill_leaves() {
    let lp = square_loop(0.0, 0.0, 10.0, 10.0);
    let mid = mid_of(&lp, 2);
    let tab = triangle_region(&lp, mid - 4.0, mid + 4.0);
    let x = 10.0 + OFF;
    let near = |a: Option<f64>, b: f64| (a.unwrap() - b).abs() < 1e-9;
    // The apex on the centre line: 3 mm down either flank.
    assert!(near(tab.tab_surface(x, 5.0), TOP - 1.5));
    // 0.5 mm before the apex: 3.5 mm down the rising flank.
    assert!(near(tab.tab_surface(x, 4.5), TOP - 1.75));
    // Within the radius of the span's end the stretch beside the tab cuts to the bottom.
    assert_eq!(tab.tab_surface(x, 3.9), None);
    assert!(near(tab.tab_surface(x, 4.0 + 1e-9), BOTTOM));
    // Just inside the slot's edge (1 nm; the tool still reaches 0.08 µm along the span): the
    // triangle's own height there.
    let edge = |a: Option<f64>, b: f64| (a.unwrap() - b).abs() < 1e-4;
    assert!(edge(tab.tab_surface(x + R - 1e-9, 5.0), TOP));
    assert!(edge(tab.tab_surface(x - R + 1e-9, 6.0), TOP - 0.5));
    // Outside the slot, and at a rectangular tab: no triangle.
    assert_eq!(tab.tab_surface(x + R + 0.01, 5.0), None);
    assert_eq!(
        tab_region(&lp, mid - 4.0, mid + 4.0, TOP).tab_surface(x, 5.0),
        None
    );
}

/// A correct triangular tab: nothing blocks, its material is ignored leftover, and it holds
/// the part although it nowhere stands at its top across the slot.
#[test]
fn a_correct_triangular_tab_passes_and_holds_its_part() {
    let r = triangle_input(HELD, |inp, lp, mid| {
        run(inp, &triangle_program(lp, mid, HELD, TOP, 0.0)).0
    });
    assert!(blocks(&r).is_empty(), "{:?}", blocks(&r));
    assert!(held_findings(&r).is_empty(), "{}", r.to_json());
    assert!(r.metrics.ignored_leftover_area_mm2 > 0.0, "{}", r.to_json());
    // The frame beyond the slot is scrap; nothing else is left over.
    assert!(leftover_of(&r).is_empty(), "{}", r.to_json());
}

/// The boundary of D150: a flank cut `tol.gouge` less 5 µm below the triangle passes, one cut
/// 5 µm past it is a blocking gouge at the move that cut it, with its depth.
#[test]
fn a_flank_cut_just_past_the_tolerance_too_low_is_a_gouge() {
    let g = tolerances().gouge_mm;
    let cut = |low: f64| {
        triangle_input(HELD, |inp, lp, mid| {
            run(inp, &triangle_program(lp, mid, HELD, TOP, low))
        })
    };
    let (inside, _) = cut(g - 0.005);
    assert!(tab_gouges(&inside).is_empty(), "{}", inside.to_json());
    assert!(blocks(&inside).is_empty(), "{:?}", blocks(&inside));

    let (past, lines) = cut(g + 0.005);
    let found = tab_gouges(&past);
    assert_eq!(found.len(), 1, "{}", past.to_json());
    let gouge = found[0];
    assert_eq!(gouge.severity, pathcraft_oracle::Severity::Block);
    assert!(
        (gouge.value.unwrap() - (g + 0.005)).abs() < 1e-5,
        "{:?}",
        gouge.value
    );
    assert_eq!(gouge.limit, Some(g));
    // The falling flank's move, on the falling side of the apex.
    let flank = lines
        .iter()
        .rposition(|l| l.contains(" Z-6.000 F1000"))
        .unwrap()
        + 1;
    assert_eq!(gouge.line, flank, "{}", past.to_json());
    assert!(gouge.at.unwrap()[1] > 5.0, "{:?}", gouge.at);
    assert!(!past.pass, "{}", past.to_json());
}

/// A tab the program leaves rectangular under a declared triangle is material above the
/// triangle: judged as at a rectangular tab, excused up to the tab's top and holding the part.
#[test]
fn a_tab_left_rectangular_is_judged_as_a_rectangular_tab() {
    let rect = |tab_z: f64| {
        triangle_input(HELD, |inp, lp, mid| {
            let gap = Some((mid - HELD / 2.0, mid + HELD / 2.0));
            run(inp, &square_program(lp, tab_z, gap, BOTTOM)).0
        })
    };
    let r = rect(TOP);
    assert!(blocks(&r).is_empty(), "{:?}", blocks(&r));
    assert!(held_findings(&r).is_empty(), "{}", r.to_json());
    assert!(leftover_of(&r).is_empty(), "{}", r.to_json());
    // The same area a declared rectangular tab excuses.
    let as_rect = one_square(TOP, Some(HELD), BOTTOM, Some(HELD));
    assert_eq!(
        r.metrics.ignored_leftover_area_mm2,
        as_rect.metrics.ignored_leftover_area_mm2
    );
    // Above the tab's top it is unexpected leftover, as at a rectangular tab.
    let high = rect(TOP + slack() + 0.005);
    assert_eq!(leftover_of(&high).len(), 1, "{}", high.to_json());
}

/// A dropped triangular tab is both: every cut through it gouges it, and the part is free.
#[test]
fn a_dropped_triangular_tab_is_a_gouge_and_frees_the_part() {
    let r = triangle_input(HELD, |inp, lp, _| {
        run(inp, &square_program(lp, TOP, None, BOTTOM)).0
    });
    let found = tab_gouges(&r);
    assert!(!found.is_empty(), "{}", r.to_json());
    // The deepest cut is the triangle's highest material: its top, at the slot's edge.
    let deepest = found.iter().filter_map(|f| f.value).fold(0.0, f64::max);
    assert!(deepest > 1.5 && deepest <= TOP - BOTTOM, "{deepest}");
    assert_eq!(held_findings(&r).len(), 1, "{}", r.to_json());
}

/// A triangular tab no wider than the tool leaves no material on the tool-centre line (the
/// tool reaches the bottom at one of its ends from everywhere), so it bridges nothing: a
/// correct program gouges nothing and the part is reported, as with a rectangular tab.
#[test]
fn a_triangular_tab_no_wider_than_the_tool_bridges_nothing() {
    let r = triangle_input(WIDTH, |inp, lp, mid| {
        run(inp, &triangle_program(lp, mid, WIDTH, TOP, 0.0)).0
    });
    assert!(tab_gouges(&r).is_empty(), "{}", r.to_json());
    assert_eq!(held_findings(&r).len(), 1, "{}", r.to_json());
}

/// A triangular tab holds only where it stands as its triangle says: an apex cut 0.5 mm low
/// lowers both flanks past the tolerance, so the tab is gouged and holds nothing.
#[test]
fn a_triangular_tab_cut_low_all_over_does_not_hold() {
    let r = triangle_input(HELD, |inp, lp, mid| {
        run(inp, &triangle_program(lp, mid, HELD, TOP - 0.5, 0.0)).0
    });
    assert!(!tab_gouges(&r).is_empty(), "{}", r.to_json());
    assert_eq!(held_findings(&r).len(), 1, "{}", r.to_json());
}

/// A triangular tab needs a base below its top.
#[test]
fn a_triangular_tab_without_height_is_invalid_input() {
    let lp = square_loop(0.0, 0.0, 10.0, 10.0);
    let mid = mid_of(&lp, 2);
    for (base, top) in [(TOP, Some(TOP)), (f64::NAN, Some(TOP)), (BOTTOM, None)] {
        let mut tab = triangle_region(&lp, mid - 4.0, mid + 4.0);
        tab.top = top;
        if let RegionShape::TriangleTab { base: b, .. } = &mut tab.shape {
            *b = base;
        }
        let inp = input_for(
            box_mesh(v(0.0, 0.0, BOTTOM), v(10.0, 10.0, 0.0)),
            -10.0,
            20.0,
            vec![tab],
        );
        let (r, _) = run(&inp, &square_program(&lp, TOP, None, BOTTOM));
        assert_eq!(
            r.with_code(code::INVALID_INPUT).count(),
            1,
            "{}",
            r.to_json()
        );
    }
}

/// The square inside a circular profile with one triangular tab `width` long about angle 0: the
/// tool centre runs on a circle of radius 13.001 mm about the square's middle, the flanks are
/// helical arcs, the falling one `low` below the triangle. The declared span is a polygon of
/// 33 points on a circle `off` larger (0: on the tool's circle, up to 0.6 µm inside its arc).
fn arc_tab(width: f64, off: f64, low: f64) -> Report {
    let (c, rp) = ([5.0, 5.0], 10.0 + OFF);
    let on = |r: f64, a: f64| [c[0] + r * m::cos(a), c[1] + r * m::sin(a)];
    let at = |a: f64| on(rp, a);
    let half = width / 2.0 / rp;
    let span: Vec<[f64; 2]> = (0..=32)
        .map(|k| on(rp + off, -half + 2.0 * half * f64::from(k) / 32.0))
        .collect();
    let tab = IgnoreRegion {
        shape: RegionShape::TriangleTab {
            span,
            radius: R,
            base: BOTTOM,
        },
        top: Some(TOP),
    };
    let inp = input_for(
        box_mesh(v(0.0, 0.0, BOTTOM), v(10.0, 10.0, 0.0)),
        -10.0,
        20.0,
        vec![tab],
    );
    let arc = |from: [f64; 2], to: [f64; 2], z: f64| {
        format!(
            "G3 X{} Y{} Z{} I{} J{} F1000",
            f(to[0]),
            f(to[1]),
            f(z),
            f(c[0] - from[0]),
            f(c[1] - from[1])
        )
    };
    let (s, e, top) = (at(-half), at(half), at(0.0));
    let far = at(std::f64::consts::PI);
    let body = vec![
        format!("G0 X{} Y{}", f(e[0]), f(e[1])),
        "G0 Z1".to_owned(),
        format!("G1 Z{} F300", f(BOTTOM)),
        arc(e, far, BOTTOM),
        arc(far, s, BOTTOM),
        arc(s, top, TOP),
        format!("G1 Z{} F300", f(TOP - low)),
        arc(top, e, BOTTOM - low),
        "G1 Z1 F300".to_owned(),
        "G0 Z5".to_owned(),
    ];
    run(&inp, &body).0
}

/// A triangular tab on an arc. The oracle sweeps the arc as chords within 2.5 µm of it, and
/// the declared span is a polygon of its own. At the slot's edges the tab's material falls off
/// steeply towards the span, where such a distance would read as hundredths of a millimetre of
/// depth, more the steeper the flank: a cell within `tol.gouge` of the material's surface
/// across the span is no gouge and holds. A flank cut past the tolerance is still one.
#[test]
fn a_triangular_tab_on_an_arc_passes_and_a_flank_cut_too_low_there_is_a_gouge() {
    let g = tolerances().gouge_mm;
    let r = arc_tab(HELD, 0.0, 0.0);
    assert!(blocks(&r).is_empty(), "{:?}", blocks(&r));
    assert!(held_findings(&r).is_empty(), "{}", r.to_json());

    let past = arc_tab(HELD, 0.0, g + 0.005);
    let found = tab_gouges(&past);
    assert_eq!(found.len(), 1, "{}", past.to_json());
    // Its depth along Z at the deepest cell, which at the slot's edge includes the polygon's
    // and the sweep's distance from the arc.
    let depth = found[0].value.unwrap();
    assert!(depth > g + 0.004 && depth < g + 0.02, "{depth}");
}

/// The flank of corpus job 54 (found with M2k.3's generator): a slope of 1 in 3 (2 mm over
/// half of 12 mm) on helical arcs, the declared span a polygon up to 4 µm off the tool's
/// circle on either side, as a reference's and a generator's own polygons of one arc may lie.
/// A correct flank is no gouge; one cut 0.02 mm low is.
#[test]
fn a_correct_flank_at_one_in_three_is_no_gouge_and_one_cut_low_is() {
    for off in [0.0, 0.004, -0.004] {
        let r = arc_tab(12.0, off, 0.0);
        assert!(blocks(&r).is_empty(), "{off}: {:?}", blocks(&r));
        assert!(held_findings(&r).is_empty(), "{off}: {}", r.to_json());
        let low = arc_tab(12.0, off, 0.02);
        assert_eq!(tab_gouges(&low).len(), 1, "{off}: {}", low.to_json());
    }
}

/// The allowance across the span is `tol.gouge` and no more: with the declared span 12 µm off
/// the tool's circle, to either side, a correctly cut flank lies deeper than that below the
/// material the region states at the slot's edge, where the material falls off steeply. Both
/// flanks (the program's two climbing and descending arcs, lines 13 and 15) are blocking
/// gouges, each with its depth along Z at its deepest cell.
#[test]
fn a_span_just_past_the_tolerance_off_the_path_is_a_gouge() {
    let g = tolerances().gouge_mm;
    for (off, depth) in [(0.012, 0.082), (-0.012, 0.055)] {
        assert!(f64::abs(off) > g && f64::abs(off) < g + 0.005, "{off}");
        let r = arc_tab(12.0, off, 0.0);
        let found = tab_gouges(&r);
        for line in [13, 15] {
            let flank: Vec<_> = found.iter().filter(|x| x.line == line).collect();
            assert_eq!(flank.len(), 1, "{off}, line {line}: {}", r.to_json());
            assert_eq!(flank[0].severity, pathcraft_oracle::Severity::Block);
            assert_eq!(flank[0].limit, Some(g));
            let value = flank[0].value.unwrap();
            assert!((value - depth).abs() < 0.005, "{off}, line {line}: {value}");
            assert!(
                (r.metrics.max_gouge_mm - value).abs() < 1e-9,
                "{off}: {value}"
            );
        }
    }
}
