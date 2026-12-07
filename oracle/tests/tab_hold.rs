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
    let lp = square_loop(0.0, 0.0, 10.0, 10.0);
    let mid = mid_of(&lp, 2);
    let tabs = declared
        .map(|w| vec![tab_region(&lp, mid - w / 2.0, mid + w / 2.0, TOP)])
        .unwrap_or_default();
    let inp = input_for(
        box_mesh(v(0.0, 0.0, BOTTOM), v(10.0, 10.0, 0.0)),
        -10.0,
        20.0,
        tabs,
    );
    let gap = width.map(|w| (mid - w / 2.0, mid + w / 2.0));
    run(&inp, &square_program(&lp, tab_z, gap, floor)).0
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
