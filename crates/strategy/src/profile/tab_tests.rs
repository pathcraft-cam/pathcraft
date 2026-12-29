//! Tabs are judged by the material they leave, not by the gaps in the path: the wall of each
//! part that no tool position of the lowest level reaches, measured 0.05 mm outside the part.

use super::tests::circle;
use super::tests::rect;
use super::tests::v;
use super::tests::with_tabs;
use super::*;
use crate::plan;
use pathcraft_geom::Vec3;
use pathcraft_geom::Vertex;
use pathcraft_geom::m;
use pathcraft_job::OpKind;

/// The context of `tests::ctx` on a sheet of stock that reaches well beyond every part of
/// these tests (-40, -80 to 300, 200), so that the cuts leave a frame around them.
fn ctx(curves: Vec<Polyline>) -> Context {
    let mut c = super::tests::ctx(curves);
    c.stock.min = Vec3::new(-40.0, -80.0, -21.0);
    c.stock.max = Vec3::new(300.0, 200.0, 0.0);
    c
}

/// The tool radius of `ctx`.
const R: f64 = 3.0;
/// How far outside the part the wall is measured (mm).
const OUT: f64 = 0.05;
/// The step of the measure along the wall (mm).
const STEP: f64 = 0.005;

/// The tool-centre edges of the lowest level (-6).
fn low_cuts(p: &Plan) -> Vec<(Vec2, Vec2)> {
    p.toolpath
        .chains
        .iter()
        .filter(|c| c.points.iter().all(|q| (q.z + 6.0).abs() < 1e-9))
        .flat_map(|c| {
            crate::dense(c)
                .windows(2)
                .map(|w| (w[0].xy(), w[1].xy()))
                .collect::<Vec<_>>()
        })
        .collect()
}

fn seg_distance(p: Vec2, a: Vec2, b: Vec2) -> f64 {
    let d = b - a;
    let t = ((p - a).dot(d) / d.dot(d).max(1e-300)).clamp(0.0, 1.0);
    (p - (a + d * t)).length()
}

/// The pieces of `part`'s wall, `out` mm outside it (inside when negative), that the lowest
/// level leaves standing: each piece's length, around the outline. A tool position reaches what
/// lies within `R` of it.
pub(super) fn held_pieces(p: &Plan, part: &Polyline, out: f64) -> Vec<f64> {
    let cuts = low_cuts(p);
    let grown = Region::new(part.clone(), vec![])
        .unwrap()
        .offset(out, OffsetLimits::default())
        .unwrap();
    assert_eq!(grown.len(), 1);
    let pts = grown[0].outer().linearize(1e-5, 1_000_000).unwrap();
    let n = pts.len();
    // Per sample along the grown outline: whether it stands, and the length it stands for.
    let mut stands: Vec<bool> = Vec::new();
    let mut lens: Vec<f64> = Vec::new();
    for k in 0..n {
        let (a, b) = (pts[k], pts[(k + 1) % n]);
        let len = (b - a).length();
        let m = (len / STEP).ceil().max(1.0) as usize;
        // The cuts that can reach this edge.
        let (lo, hi) = (
            v(a.x.min(b.x) - R, a.y.min(b.y) - R),
            v(a.x.max(b.x) + R, a.y.max(b.y) + R),
        );
        let near: Vec<(Vec2, Vec2)> = cuts
            .iter()
            .filter(|(c, d)| {
                c.x.max(d.x) >= lo.x
                    && c.x.min(d.x) <= hi.x
                    && c.y.max(d.y) >= lo.y
                    && c.y.min(d.y) <= hi.y
            })
            .copied()
            .collect();
        for j in 0..m {
            let q = a + (b - a) * ((j as f64 + 0.5) / m as f64);
            stands.push(!near.iter().any(|&(c, d)| seg_distance(q, c, d) <= R));
            lens.push(len / m as f64);
        }
    }
    // Runs of standing samples, around the outline (the first and the last may be one).
    let mut pieces: Vec<f64> = Vec::new();
    let mut run = 0.0;
    for (s, l) in stands.iter().zip(&lens) {
        if *s {
            run += l;
        } else if run > 0.0 {
            pieces.push(run);
            run = 0.0;
        }
    }
    if run > 0.0 {
        if stands.first() == Some(&true) && !pieces.is_empty() {
            pieces[0] += run;
        } else {
            pieces.push(run);
        }
    }
    pieces
}

/// A tab `w` wide on a straight wall keeps this much of it 0.05 mm out: its width less the
/// chords the end discs cut.
pub(super) fn straight(w: f64) -> f64 {
    w - 2.0 * (2.0 * R * OUT - OUT * OUT).sqrt()
}

fn squares(n: usize) -> Vec<Polyline> {
    (0..n)
        .map(|k| {
            let o = 14.2 * k as f64;
            rect(o, o, o + 10.0, o + 10.0)
        })
        .collect()
}

/// The reviewer's table (#332): squares corner to corner share one loop, and the middle of each
/// square's stretch of it is a corner's arc, where a tab keeps nothing. Every tab now sits on a
/// straight wall and keeps what a tab keeps there.
#[test]
fn tabs_of_diagonal_neighbours_hold_their_parts() {
    for (parts, count, width) in [
        (1, 1, 4.0),
        (2, 1, 4.0),
        (2, 1, 4.5),
        (2, 2, 4.0),
        (2, 1, 6.0),
        (2, 3, 4.0),
        (3, 1, 4.0),
        (3, 2, 4.0),
    ] {
        let parts = squares(parts);
        let p = plan(&with_tabs(count, width), &ctx(parts.clone())).unwrap();
        for (k, part) in parts.iter().enumerate() {
            let pieces = held_pieces(&p, part, OUT);
            let what = format!("{} squares, {count} x {width}, square {k}", parts.len());
            assert_eq!(pieces.len(), count as usize, "{what}: {pieces:?}");
            for l in &pieces {
                assert!((l - straight(width)).abs() < 0.03, "{what}: {pieces:?}");
            }
        }
    }
}

/// A square of its own with four tabs: the rule's places are the four corner arcs. Each tab
/// moves back onto the wall before its corner.
#[test]
fn tabs_on_the_corners_of_one_square_move_onto_its_walls() {
    let part = rect(0.0, 0.0, 10.0, 10.0);
    let p = plan(&with_tabs(4, 4.0), &ctx(vec![part.clone()])).unwrap();
    let pieces = held_pieces(&p, &part, OUT);
    assert_eq!(pieces.len(), 4, "{pieces:?}");
    for l in &pieces {
        assert!((l - straight(4.0)).abs() < 0.03, "{pieces:?}");
    }
    // Tabs near a corner: three tabs on a 30 x 6 bar; whatever the rule's places, each keeps
    // its wall.
    for (w, h, count, width) in [
        (30.0, 6.0, 3, 4.0),
        (12.0, 9.0, 2, 5.0),
        (12.0, 9.0, 3, 3.0),
        (7.0, 7.0, 4, 6.0),
        (25.0, 5.0, 4, 4.5),
    ] {
        let part = rect(0.0, 0.0, w, h);
        let p = plan(&with_tabs(count, width), &ctx(vec![part.clone()])).unwrap();
        let pieces = held_pieces(&p, &part, OUT);
        let what = format!("{w} x {h}, {count} x {width}");
        assert_eq!(pieces.len(), count as usize, "{what}: {pieces:?}");
        for l in &pieces {
            assert!((l - straight(width)).abs() < 0.03, "{what}: {pieces:?}");
        }
    }
}

/// A tab that keeps next to nothing of the wall is an error that names the region and the
/// width: a 0.5 mm square has no wall for a 4 mm tab, and a 1.2 mm tab keeps next to nothing
/// between the end discs of a 6 mm tool.
#[test]
fn tabs_that_cannot_hold_are_refused() {
    let e = plan(&with_tabs(1, 4.0), &ctx(vec![rect(0.0, 0.0, 0.5, 0.5)])).unwrap_err();
    assert_eq!(e.code, code::INVALID_VALUE);
    assert!(e.pointer.ends_with("/kind/profile/tabs/width"), "{e:?}");
    assert!(e.message.contains("region 0"), "{}", e.message);
    assert!(e.message.contains("keep only 0."), "{}", e.message);
    // A 3 mm square has no seat for a 4 mm tab either, but the tab at the rule's place keeps
    // the whole 3 mm wall under it.
    let small = rect(0.0, 0.0, 3.0, 3.0);
    let p = plan(&with_tabs(1, 4.0), &ctx(vec![small.clone()])).unwrap();
    let pieces = held_pieces(&p, &small, OUT);
    assert!(pieces.len() == 1 && pieces[0] > 2.5, "{pieces:?}");
    let e = plan(&with_tabs(2, 1.2), &ctx(vec![rect(0.0, 0.0, 40.0, 20.0)])).unwrap_err();
    assert_eq!(e.code, code::INVALID_VALUE);
    assert!(e.pointer.ends_with("/kind/profile/tabs/width"), "{e:?}");
    assert!(e.message.contains("region 0"), "{}", e.message);
    assert!(e.message.contains("keep only 0.09 mm"), "{}", e.message);
    // A disc smaller than the tool: its wall is much shorter than the loop around it.
    let e = plan(&with_tabs(1, 3.0), &ctx(vec![circle(0.0, 0.0, 1.0)])).unwrap_err();
    assert_eq!(e.code, code::INVALID_VALUE);
    assert!(e.message.contains("region 0"), "{}", e.message);
    // In a shared loop the region is named too.
    let e = plan(
        &with_tabs(1, 4.0),
        &ctx(vec![
            rect(0.0, 0.0, 10.0, 10.0),
            rect(12.0, 12.0, 15.0, 15.0),
        ]),
    )
    .unwrap_err();
    assert_eq!(e.code, code::INVALID_VALUE);
    assert!(e.message.contains("region 1"), "{}", e.message);
    // More tabs than any loop takes are refused before they are placed.
    let k = OpKind::Profile(Profile {
        isolation: None,
        side: ProfileSide::Outside,
        direction: CutDirection::Climb,
        tabs: Some(Tabs {
            count: u32::MAX,
            width: 1e-12,
            height: 2.0,
            shape: pathcraft_job::TabShape::Rect,
        }),
    });
    let e = plan(&k, &ctx(vec![rect(0.0, 0.0, 40.0, 20.0)])).unwrap_err();
    assert_eq!(e.code, code::TOO_LARGE);
}

/// A row of three: the middle square has two runs of the loop (its top and its bottom). Its
/// one tab is whole, on one of them, not halved over the break between them.
#[test]
fn a_tab_is_never_split_between_two_runs() {
    for parts in [
        vec![
            rect(0.0, 0.0, 10.0, 10.0),
            rect(14.0, 0.0, 24.0, 10.0),
            rect(28.0, 0.0, 38.0, 10.0),
        ],
        squares(3),
    ] {
        for count in [1, 3] {
            let p = plan(&with_tabs(count, 4.0), &ctx(parts.clone())).unwrap();
            for (k, part) in parts.iter().enumerate() {
                // The walls that face a neighbour are never cut (the tool does not pass
                // between); a tab is a piece of the size a tab keeps.
                let tabs: Vec<f64> = held_pieces(&p, part, OUT)
                    .into_iter()
                    .filter(|l| (l - straight(4.0)).abs() < 0.03)
                    .collect();
                assert_eq!(tabs.len(), count as usize, "square {k}, {count} tabs");
            }
        }
    }
}

/// A region with none of the loop around its group gets no tab, and the plan says so: a small
/// square in the notch of a larger part, closed in by a third.
#[test]
fn a_region_without_any_of_the_loop_is_named() {
    let c_part = Polyline::new(
        [
            (0.0, 0.0),
            (30.0, 0.0),
            (30.0, 30.0),
            (0.0, 30.0),
            (0.0, 20.0),
            (20.0, 20.0),
            (20.0, 10.0),
            (0.0, 10.0),
        ]
        .iter()
        .map(|&(x, y)| Vertex::line(v(x, y)))
        .collect(),
        true,
    )
    .unwrap();
    let inner = rect(3.0, 12.5, 17.5, 17.5);
    let lid = rect(-12.0, 0.0, -2.0, 30.0);
    let c = ctx(vec![c_part, inner, lid]);
    let p = plan(&with_tabs(1, 4.0), &c).unwrap();
    let named: Vec<_> = p
        .diagnostics
        .iter()
        .filter(|d| d.code == code::NO_TAB)
        .collect();
    assert_eq!(named.len(), 1, "{:?}", p.diagnostics);
    assert_eq!(named[0].severity, Severity::Warning);
    assert!(named[0].pointer.ends_with("/kind/profile/tabs"));
    assert!(
        named[0].message.contains("region 1"),
        "{}",
        named[0].message
    );
    // Without tabs nothing is said.
    let p = plan(&profile_outside(), &c).unwrap();
    assert!(p.diagnostics.iter().all(|d| d.code != code::NO_TAB));
}

fn profile_outside() -> OpKind {
    super::tests::profile(ProfileSide::Outside, CutDirection::Climb)
}

/// Knuth's MMIX linear congruential generator: deterministic layouts.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> f64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }
    fn range(&mut self, lo: f64, hi: f64) -> f64 {
        lo + (hi - lo) * self.next()
    }
}

/// One to four rectangles, most of them closer together than the tool, with one to three tabs:
/// the plan either names the tabs' width in an error, or every part keeps, per tab, at least
/// the quarter of the width the strategy promises (or more wall than that in one piece, where
/// tabs meet or a wall faces a neighbour and is never cut).
#[test]
fn random_layouts_hold_every_part() {
    let mut rng = Rng(0x5eed_7ab5);
    let (mut planned, mut refused, mut sharing) = (0, 0, 0);
    for round in 0..120 {
        let n = 1 + (rng.next() * 4.0) as usize;
        let count = 1 + (rng.next() * 3.0) as u32;
        let width = rng.range(2.5, 6.0);
        let mut parts: Vec<(f64, f64, f64, f64)> = Vec::new();
        for _ in 0..n {
            // Beside or diagonally off the last part, 0.5 to 8 mm away.
            let (w, h) = (rng.range(6.0, 22.0), rng.range(6.0, 22.0));
            let gap = rng.range(0.5, 8.0);
            let (x, y) = match parts.last() {
                None => (0.0, 0.0),
                Some(&(_, y0, x1, y1)) => {
                    if rng.next() < 0.5 {
                        (x1 + gap, y0 + rng.range(-4.0, 4.0))
                    } else {
                        (x1 + gap * 0.7, y1 + gap * 0.7)
                    }
                }
            };
            parts.push((x, y, x + w, y + h));
        }
        let outlines: Vec<Polyline> = parts
            .iter()
            .map(|&(x0, y0, x1, y1)| rect(x0, y0, x1, y1))
            .collect();
        let mut c = ctx(outlines.clone());
        c.stock.min = Vec3::new(-20.0, -20.0, -21.0);
        c.stock.max = Vec3::new(200.0, 200.0, 0.0);
        let what = format!("round {round}: {parts:?}, {count} x {width}");
        let p = match plan(&with_tabs(count, width), &c) {
            Ok(p) => p,
            Err(e) => {
                assert_eq!(e.code, code::INVALID_VALUE, "{what}: {e:?}");
                assert!(e.pointer.ends_with("/kind/profile/tabs/width"), "{what}");
                refused += 1;
                continue;
            }
        };
        planned += 1;
        let groups = p
            .toolpath
            .chains
            .iter()
            .map(|c| c.group)
            .max()
            .map_or(0, |g| g + 1);
        if groups < n {
            sharing += 1;
        }
        for (k, part) in outlines.iter().enumerate() {
            let pieces = held_pieces(&p, part, OUT);
            let least = MIN_HELD_SHARE * width - 0.05;
            let tabs: f64 = pieces
                .iter()
                .map(|l| (l / least).floor().min((l / (0.9 * width)).ceil().max(1.0)))
                .sum();
            assert!(
                pieces.iter().filter(|l| **l >= least).count() >= 1 && tabs >= f64::from(count),
                "{what}: part {k} keeps {pieces:?}"
            );
        }
    }
    assert!(
        planned >= 80 && sharing >= 30,
        "{planned} {refused} {sharing}"
    );
}

/// The strategy's promise (`tabs::MIN_HELD`).
const MIN_HELD_SHARE: f64 = 0.25;

/// The strategy's own measure agrees with the material: on a straight wall, on a round part
/// and on a corner's arc.
#[test]
fn the_held_width_is_what_the_material_shows() {
    let mut budget = MAX_POINTS;
    let grown = |part: &Polyline| {
        Region::new(part.clone(), vec![])
            .unwrap()
            .offset(R + crate::WALL_MARGIN, OffsetLimits::default())
            .unwrap()
    };
    for (part, s0, want) in [
        // The 40 x 20 plate from the middle of its long edge: on the wall, and on the corner.
        (rect(0.0, 0.0, 40.0, 20.0), 5.0, straight(4.0)),
        (rect(0.0, 0.0, 40.0, 20.0), 20.3, 0.0),
        // A disc of radius 8: the wall is 8.051 / 11.001 of the span, less the end chords.
        (circle(0.0, 0.0, 8.0), 3.0, f64::NAN),
    ] {
        let g = grown(&part);
        let path = traced(g[0].outer(), true, Some(Side::Right), &mut budget).unwrap();
        let total = path.length();
        let cuts: Vec<(Vec2, Vec2)> = tabs::lin_between(&path, s0 + 4.0, s0 + total)
            .windows(2)
            .map(|w| (w[0], w[1]))
            .collect();
        let cuts = tabs::Cuts::new(cuts, 2.0 * R).unwrap();
        let hold = tabs::Hold {
            path: &path,
            span: (s0, s0 + 4.0),
            offset: -(R - OUT),
            radius: R,
            cuts: &cuts,
            wall: None,
            enough: f64::INFINITY,
        };
        let mut work = tabs::MAX_WORK;
        let got = tabs::held(&hold, &mut work).unwrap();
        // The material: the same cut as one chain at the lowest level.
        let t = path.stretch(path.locate(s0 + 4.0), path.locate(s0 + total));
        let (points, bends) = t.lift(-6.0);
        let p = Plan {
            toolpath: Toolpath {
                axis: fixed_axis(&Default::default(), "").unwrap(),
                chains: vec![Chain {
                    points,
                    bends,
                    material_top: 0.0,
                    enters_material: true,
                    dwell: None,
                    group: 0,
                    entry_room: 0.0,
                    waste: None,
                    lead_room: [0.0; 2],
                    line_room: [0.0; 2],
                    feed_scale: Vec::new(),
                    power: Vec::new(),
                }],
                reorder: true,
                links: Vec::new(),
            },
            diagnostics: Vec::new(),
        };
        // The strategy measures 0.05 mm inside the slot, 0.051 mm outside the part.
        let seen: f64 = held_pieces(&p, &part, OUT + crate::WALL_MARGIN)
            .iter()
            .sum();
        assert!(
            (got - seen).abs() < 0.03,
            "{s0}: measured {got}, material {seen}"
        );
        if want.is_finite() {
            assert!((got - want).abs() < 0.03, "{s0}: {got} for {want}");
        } else {
            assert!(got > 1.5 && got < 2.5, "{got}");
        }
    }
}

fn tabbed(side: ProfileSide, count: u32, width: f64) -> OpKind {
    OpKind::Profile(Profile {
        isolation: None,
        side,
        direction: CutDirection::Climb,
        tabs: Some(Tabs {
            count,
            width,
            height: 2.0,
            shape: pathcraft_job::TabShape::Rect,
        }),
    })
}

/// An inside profile's tabs keep the wall around the region; a profile on a curve has material
/// on both sides, and a tab around a sharp corner of the curve keeps none of the inner one.
#[test]
fn inside_and_on_tabs_are_measured_too() {
    let part = rect(0.0, 0.0, 40.0, 20.0);
    let p = plan(
        &tabbed(ProfileSide::Inside, 2, 4.0),
        &ctx(vec![part.clone()]),
    )
    .unwrap();
    // The wall of the cut, 0.05 mm inside the region; the four corners the round tool leaves
    // stand as well.
    let pieces = held_pieces(&p, &part, -OUT);
    let tabs: Vec<&f64> = pieces
        .iter()
        .filter(|l| (**l - straight(4.0)).abs() < 0.03)
        .collect();
    assert_eq!((pieces.len(), tabs.len()), (6, 2), "{pieces:?}");
    // On the curve: two tabs in the middle of the short sides hold on both sides.
    let p = plan(&tabbed(ProfileSide::On, 2, 4.0), &ctx(vec![part.clone()])).unwrap();
    let low = p
        .toolpath
        .chains
        .iter()
        .filter(|c| c.points[0].z == -6.0)
        .count();
    assert_eq!(low, 2);
    // Four tabs on a square: the rule's places are its corners, where the tool on either side
    // of a 4 mm tab would cut the whole inner wall. The tabs move off the corners by what
    // the tool takes beside them, and keep their wall on both sides.
    let square = rect(0.0, 0.0, 20.0, 20.0);
    let p = plan(&tabbed(ProfileSide::On, 4, 4.0), &ctx(vec![square.clone()])).unwrap();
    for out in [R - OUT, -(R - OUT)] {
        let pieces = held_pieces(&p, &square, out);
        assert_eq!(pieces.len(), 4, "{out}: {pieces:?}");
        assert!(
            pieces.iter().all(|l| (l - straight(4.0)).abs() < 0.03),
            "{out}: {pieces:?}"
        );
    }
}

/// A width that is no length is an error, not a panic or a plan without tabs.
#[test]
fn a_tab_width_that_is_no_length_is_refused() {
    for width in [f64::NAN, -1.0, 0.0, f64::INFINITY] {
        let e = plan(&with_tabs(2, width), &ctx(vec![rect(0.0, 0.0, 40.0, 20.0)])).unwrap_err();
        assert_eq!(e.code, code::INVALID_VALUE, "{width}");
        assert!(e.pointer.ends_with("/kind/profile/tabs/width"), "{width}");
    }
}

/// A sheet of parts, each with tabs, is measured without running into the cap on the work: the
/// cuts near a tab are found in a grid, not among every edge of the sheet.
#[test]
fn a_sheet_of_tabbed_parts_is_measured_within_the_caps() {
    let parts: Vec<Polyline> = (0..144)
        .map(|k| {
            let (x, y) = (20.0 * (k % 12) as f64, 20.0 * (k / 12) as f64);
            if k % 2 == 0 {
                rect(x, y, x + 10.0, y + 10.0)
            } else {
                circle(x + 5.0, y + 5.0, 5.0)
            }
        })
        .collect();
    let mut c = ctx(parts);
    c.stock.min = Vec3::new(-20.0, -20.0, -21.0);
    c.stock.max = Vec3::new(260.0, 260.0, 0.0);
    let p = plan(&with_tabs(4, 3.0), &c).unwrap();
    // Four stretches per part at the lowest level.
    let low = p
        .toolpath
        .chains
        .iter()
        .filter(|c| c.points[0].z == -6.0)
        .count();
    assert_eq!(low, 144 * 4);
}

/// Whether a tab of the plan was reported as not reaching across the cut.
fn unbridged(p: &Plan) -> bool {
    p.diagnostics
        .iter()
        .any(|d| d.code == code::TAB_NOT_BRIDGED && d.severity == Severity::Warning)
}

/// The material of the lowest level as a raster (cells of 0.15 mm): what no tool position
/// reaches, flooded from the stock around the cut. `joined(p)`: whether the uncut material at
/// `p` is connected to that stock.
struct Flood {
    min: Vec2,
    nx: usize,
    ny: usize,
    /// Per cell: reached from the stock through uncut material.
    reached: Vec<bool>,
}

const CELL: f64 = 0.15;

impl Flood {
    fn new(p: &Plan) -> Flood {
        let cuts = low_cuts(p);
        let (mut lo, mut hi) = (
            v(f64::INFINITY, f64::INFINITY),
            v(f64::NEG_INFINITY, f64::NEG_INFINITY),
        );
        for &(a, b) in &cuts {
            for q in [a, b] {
                lo = v(lo.x.min(q.x), lo.y.min(q.y));
                hi = v(hi.x.max(q.x), hi.y.max(q.y));
            }
        }
        // A band of stock around everything the tool reaches.
        let pad = R + 2.0;
        let min = v(lo.x - pad, lo.y - pad);
        let nx = ((hi.x + pad - min.x) / CELL).ceil() as usize;
        let ny = ((hi.y + pad - min.y) / CELL).ceil() as usize;
        let mut cut = vec![false; nx * ny];
        // Discs along the path, 0.1 mm apart.
        let reach = (R / CELL).ceil() as isize + 1;
        let mut stamp = |q: Vec2| {
            let (cx, cy) = (
                ((q.x - min.x) / CELL) as isize,
                ((q.y - min.y) / CELL) as isize,
            );
            for iy in (cy - reach).max(0)..=(cy + reach).min(ny as isize - 1) {
                for ix in (cx - reach).max(0)..=(cx + reach).min(nx as isize - 1) {
                    let c = v(
                        min.x + (ix as f64 + 0.5) * CELL,
                        min.y + (iy as f64 + 0.5) * CELL,
                    );
                    if (c - q).length() <= R {
                        cut[iy as usize * nx + ix as usize] = true;
                    }
                }
            }
        };
        for &(a, b) in &cuts {
            let len = (b - a).length();
            let m = (len / 0.1).ceil().max(1.0) as usize;
            for j in 0..=m {
                stamp(a + (b - a) * (j as f64 / m as f64));
            }
        }
        // From the corner of the band, through uncut cells.
        let mut reached = vec![false; nx * ny];
        let mut stack = vec![0usize];
        reached[0] = true;
        while let Some(k) = stack.pop() {
            let (ix, iy) = (k % nx, k / nx);
            let mut go = |jx: usize, jy: usize| {
                let j = jy * nx + jx;
                if !cut[j] && !reached[j] {
                    reached[j] = true;
                    stack.push(j);
                }
            };
            if ix > 0 {
                go(ix - 1, iy);
            }
            if ix + 1 < nx {
                go(ix + 1, iy);
            }
            if iy > 0 {
                go(ix, iy - 1);
            }
            if iy + 1 < ny {
                go(ix, iy + 1);
            }
        }
        Flood {
            min,
            nx,
            ny,
            reached,
        }
    }

    fn joined(&self, q: Vec2) -> bool {
        let (ix, iy) = (
            ((q.x - self.min.x) / CELL) as usize,
            ((q.y - self.min.y) / CELL) as usize,
        );
        assert!(ix < self.nx && iy < self.ny);
        self.reached[iy * self.nx + ix]
    }
}

/// A tab narrower than the tool keeps a piece of the wall but no bridge: the end discs meet
/// across it and the part is free. The plan says so in a warning (the meaning of `width` is
/// D76); a tab wide enough to bridge has none, and its part is joined to the stock.
#[test]
fn a_tab_that_does_not_bridge_the_cut_is_warned_about() {
    let part = rect(0.0, 0.0, 40.0, 20.0);
    for (width, bridges) in [(4.0, false), (5.9, false), (6.2, true), (7.0, true)] {
        let p = plan(&with_tabs(2, width), &ctx(vec![part.clone()])).unwrap();
        assert_eq!(Flood::new(&p).joined(v(20.0, 10.0)), bridges, "{width}");
        // Under half a millimetre of bridge is warned about as well.
        assert_eq!(unbridged(&p), width < 6.5, "{width}");
        assert_eq!(p.diagnostics.len(), usize::from(width < 6.5), "{width}");
    }
    let p = plan(&with_tabs(2, 4.0), &ctx(vec![part])).unwrap();
    let d: Vec<_> = p
        .diagnostics
        .iter()
        .filter(|d| d.code == code::TAB_NOT_BRIDGED)
        .collect();
    assert_eq!(d.len(), 1, "one warning for the part");
    assert!(d[0].pointer.ends_with("/kind/profile/tabs/width"));
    for text in ["region 0", "at least 0.5 mm", "7 mm"] {
        // No decision ID in what the user reads (M2l.12).
        assert!(!d[0].message.contains("D76"), "{}", d[0].message);
        assert!(d[0].message.contains(text), "{}", d[0].message);
    }
    // The reviewer's case: diagonal squares, one 4 mm tab each, both free of the stock.
    let p = plan(&with_tabs(1, 4.0), &ctx(squares(2))).unwrap();
    assert!(unbridged(&p));
    let f = Flood::new(&p);
    assert!(!f.joined(v(5.0, 5.0)) && !f.joined(v(19.2, 19.2)));
    let p = plan(&with_tabs(1, 7.0), &ctx(squares(2))).unwrap();
    assert!(!unbridged(&p));
    let f = Flood::new(&p);
    assert!(f.joined(v(5.0, 5.0)) && f.joined(v(19.2, 19.2)));
}

/// A sharp corner of the loop on the stock's side frees a tab as a corner of the part does:
/// the tool on either side of the corner cuts the stock's wall away. Tabs keep off such
/// corners by what the tool takes beside them.
#[test]
fn tabs_keep_off_the_corners_of_the_loop_on_the_stock_side() {
    // An L (29.3 x 16.0, arms 7.0 wide): its one tab would sit in the inside corner.
    let l = Polyline::new(
        [
            (0.0, 0.0),
            (29.3, 0.0),
            (29.3, 7.0),
            (7.0, 7.0),
            (7.0, 16.0),
            (0.0, 16.0),
        ]
        .iter()
        .map(|&(x, y)| Vertex::line(v(x, y)))
        .collect(),
        true,
    )
    .unwrap();
    for count in [1, 2, 3] {
        let p = plan(&with_tabs(count, 6.844), &ctx(vec![l.clone()])).unwrap();
        assert!(!unbridged(&p), "{count}");
        assert!(Flood::new(&p).joined(v(3.5, 3.5)), "{count}");
    }
    // Inside profiles: the slug is what comes free, and the loop's corners are on its side.
    for (w, h, count, width) in [
        (30.0, 30.0, 4, 7.0),
        (40.0, 20.0, 4, 7.5),
        (40.0, 20.0, 2, 8.0),
    ] {
        let p = plan(
            &tabbed(ProfileSide::Inside, count, width),
            &ctx(vec![rect(0.0, 0.0, w, h)]),
        )
        .unwrap();
        assert!(!unbridged(&p), "{w} x {h}, {count} x {width}");
        assert!(Flood::new(&p).joined(v(w / 2.0, h / 2.0)), "{w} x {h}");
    }
    // Narrower than the tool, the slug is free and the plan says so.
    let p = plan(
        &tabbed(ProfileSide::Inside, 4, 5.5),
        &ctx(vec![rect(0.0, 0.0, 40.0, 20.0)]),
    )
    .unwrap();
    assert!(unbridged(&p));
    assert!(!Flood::new(&p).joined(v(20.0, 10.0)));
}

/// A closed polygon of `n` corners on the ellipse with half axes `a` and `b`.
fn polygon(n: usize, a: f64, b: f64) -> Polyline {
    Polyline::new(
        (0..n)
            .map(|k| {
                let t = 2.0 * m::PI * k as f64 / n as f64;
                Vertex::line(v(a * m::cos(t), b * m::sin(t)))
            })
            .collect(),
        true,
    )
    .unwrap()
}

/// A curve drawn as a polygon (DXF and SVG curves are) takes tabs like the curve: its slight
/// corners are no barriers.
#[test]
fn polygons_that_stand_for_curves_take_tabs() {
    for n in [24, 48, 96, 360] {
        for (count, width) in [(2, 7.0), (4, 4.0), (3, 2.5)] {
            let part = polygon(n, 20.0, 12.0);
            let p = plan(&with_tabs(count, width), &ctx(vec![part.clone()]));
            let p = p.unwrap_or_else(|e| panic!("{n} corners, {count} x {width}: {}", e.message));
            let pieces = held_pieces(&p, &part, OUT);
            assert_eq!(pieces.len(), count as usize, "{n}: {pieces:?}");
            assert_eq!(unbridged(&p), width < 6.5);
            assert_eq!(
                Flood::new(&p).joined(v(0.0, 0.0)),
                width > 6.5,
                "{n}, {width}"
            );
        }
    }
    // A 720-gon of radius 10 is a disc.
    let p = plan(&with_tabs(3, 7.0), &ctx(vec![polygon(720, 10.0, 10.0)])).unwrap();
    assert!(!unbridged(&p));
    assert!(Flood::new(&p).joined(v(0.0, 0.0)));
}

/// Many narrow tabs: where a tab finds no place ahead of the one before it, it takes the
/// place behind and the tabs before it move back. Every tab keeps its piece of the wall.
#[test]
fn crowded_tabs_make_room_for_one_another() {
    let part = rect(0.0, 0.0, 40.0, 20.0);
    for count in [20, 26, 31, 33, 40] {
        let p = plan(&with_tabs(count, 2.0), &ctx(vec![part.clone()]));
        let p = p.unwrap_or_else(|e| panic!("{count} tabs: {}", e.message));
        // Tabs pushed against one another stand as one piece, as wide as they are together.
        let pieces = held_pieces(&p, &part, OUT);
        let mut tabs = 0;
        for l in &pieces {
            let k = ((l - straight(2.0)) / 2.0).round();
            assert!(
                (l - straight(2.0) - 2.0 * k).abs() < 0.03,
                "{count}: {pieces:?}"
            );
            tabs += 1 + k as u32;
        }
        assert_eq!(tabs, count, "{count}: {pieces:?}");
    }
    // More than the walls take is still an error.
    let e = plan(&with_tabs(64, 2.0), &ctx(vec![part])).unwrap_err();
    assert_eq!(e.code, code::INVALID_VALUE);
    assert!(e.pointer.ends_with("/kind/profile/tabs/width"), "{e:?}");
}

/// Random layouts, outside and inside, judged by connection: a plan without the warning joins
/// every part (inside: the slug) to the stock; tabs narrower than the tool are always warned
/// about.
#[test]
fn random_layouts_without_a_warning_join_every_part_to_the_stock() {
    let mut rng = Rng(0xb21d_6e00);
    let (mut joined, mut warned, mut refused) = (0, 0, 0);
    for round in 0..60 {
        let n = 1 + (rng.next() * 3.0) as usize;
        let count = 1 + (rng.next() * 3.0) as u32;
        let width = rng.range(4.5, 10.0);
        let inside = rng.next() < 0.3;
        let mut parts: Vec<(f64, f64, f64, f64)> = Vec::new();
        for _ in 0..if inside { 1 } else { n } {
            let (w, h) = (rng.range(14.0, 30.0), rng.range(14.0, 30.0));
            let gap = rng.range(1.0, 9.0);
            let (x, y) = match parts.last() {
                None => (0.0, 0.0),
                Some(&(_, y0, x1, y1)) => {
                    if rng.next() < 0.5 {
                        (x1 + gap, y0 + rng.range(-4.0, 4.0))
                    } else {
                        (x1 + gap * 0.7, y1 + gap * 0.7)
                    }
                }
            };
            parts.push((x, y, x + w, y + h));
        }
        let outlines: Vec<Polyline> = parts
            .iter()
            .map(|&(x0, y0, x1, y1)| rect(x0, y0, x1, y1))
            .collect();
        let mut c = ctx(outlines);
        c.stock.min = Vec3::new(-20.0, -20.0, -21.0);
        c.stock.max = Vec3::new(200.0, 200.0, 0.0);
        let side = if inside {
            ProfileSide::Inside
        } else {
            ProfileSide::Outside
        };
        let what = format!("round {round}: {parts:?}, {count} x {width}, inside {inside}");
        let p = match plan(&tabbed(side, count, width), &c) {
            Ok(p) => p,
            Err(e) => {
                assert_eq!(e.code, code::INVALID_VALUE, "{what}: {e:?}");
                refused += 1;
                continue;
            }
        };
        if unbridged(&p) {
            warned += 1;
            continue;
        }
        let f = Flood::new(&p);
        for &(x0, y0, x1, y1) in &parts {
            assert!(f.joined(v(0.5 * (x0 + x1), 0.5 * (y0 + y1))), "{what}");
        }
        joined += 1;
    }
    assert!(joined >= 20 && warned >= 10, "{joined} {warned} {refused}");
}

/// The measure scales with the tool: a 0.1 mm cutter's tabs are judged as a 6 mm cutter's
/// sixty times as wide, not refused for the 0.05 mm the measure stands off the wall.
#[test]
fn tabs_of_a_tiny_tool_are_measured_in_proportion() {
    let mut c = ctx(vec![rect(0.0, 0.0, 4.0, 2.0)]);
    c.tool = super::tests::tool(0.1);
    // 4 mm with a 6 mm tool is 0.0667 mm here: wall enough, no bridge.
    let p = plan(&with_tabs(2, 4.0 / 60.0), &c).unwrap();
    assert!(unbridged(&p));
    let p = plan(&with_tabs(2, 0.2), &c).unwrap();
    assert!(!unbridged(&p));
    // 1.2 mm with a 6 mm tool keeps next to nothing, and so does 0.02 mm here.
    let e = plan(&with_tabs(2, 0.02), &c).unwrap_err();
    assert_eq!(e.code, code::INVALID_VALUE);
}

/// A rectangle whose outline starts at its upper right corner.
fn rect_from_upper_right(x0: f64, y0: f64, x1: f64, y1: f64) -> Polyline {
    Polyline::new(
        vec![
            Vertex::line(v(x1, y1)),
            Vertex::line(v(x0, y1)),
            Vertex::line(v(x0, y0)),
            Vertex::line(v(x1, y0)),
        ],
        true,
    )
    .unwrap()
}

/// The pieces named in the plan's warning that something is not joined to the stock.
fn free(p: &Plan) -> String {
    p.diagnostics
        .iter()
        .filter(|d| d.code == code::TAB_NOT_BRIDGED)
        .map(|d| d.message.clone())
        .collect()
}

fn wide(c: Context) -> Context {
    c
}

/// Two parts whose one tab each face one another across the stock between their cuts hold
/// only each other: each tab bridges its own slot, and the pair is an island. The plan names
/// both parts (review of #336 at 5834f0c, case 1).
#[test]
fn tabs_that_face_each_other_join_nothing() {
    for gap in [6.5, 8.0, 10.0, 11.5] {
        for width in [7.0, 9.0] {
            let parts = vec![
                rect(0.0, -30.0, 30.0, 50.0),
                rect_from_upper_right(30.0 + gap, -30.0, 60.0 + gap, 50.0),
            ];
            let p = plan(&with_tabs(1, width), &wide(ctx(parts))).unwrap();
            let f = Flood::new(&p);
            let what = format!("gap {gap}, width {width}");
            assert!(
                !f.joined(v(15.0, 10.0)) && !f.joined(v(45.0 + gap, 10.0)),
                "{what}"
            );
            let said = free(&p);
            assert!(said.contains("region 0, region 1"), "{what}: {said}");
        }
    }
    // With two tabs each, the outer ones hold both parts.
    let parts = vec![
        rect(0.0, -30.0, 30.0, 50.0),
        rect_from_upper_right(38.0, -30.0, 68.0, 50.0),
    ];
    let p = plan(&with_tabs(2, 7.0), &wide(ctx(parts))).unwrap();
    assert!(!unbridged(&p), "{}", free(&p));
    let f = Flood::new(&p);
    assert!(f.joined(v(15.0, 10.0)) && f.joined(v(53.0, 10.0)));
}

/// A neighbour's cut that takes the stock just behind a tab, or leaves a land thinner than the
/// least bridge there, frees the part although the tab bridges its own slot (review of #336 at
/// 5834f0c, case 2).
#[test]
fn a_tab_whose_stock_a_neighbouring_cut_takes_joins_nothing() {
    for gap in [11.9, 11.98, 12.0, 12.01, 12.1, 12.3] {
        let parts = vec![
            rect(0.0, 0.0, 30.0, 20.0),
            rect_from_upper_right(30.0 + gap, -30.0, 60.0 + gap, 50.0),
        ];
        let p = plan(&with_tabs(1, 8.0), &wide(ctx(parts))).unwrap();
        let said = free(&p);
        assert!(said.contains("region 1"), "gap {gap}: {said}");
    }
    // Far enough apart for a land wider than the least bridge and the raster's doubt, the
    // second part is held by its tab.
    let parts = vec![
        rect(0.0, 0.0, 30.0, 20.0),
        rect_from_upper_right(43.5, -30.0, 73.5, 50.0),
    ];
    let p = plan(&with_tabs(1, 8.0), &wide(ctx(parts))).unwrap();
    assert!(!free(&p).contains("region 1"), "{}", free(&p));
    assert!(Flood::new(&p).joined(v(58.5, 10.0)));
    // A disc in another part's hole, with a ring of land 0.116 mm wide between their cuts:
    // the disc's tabs reach the ring, which holds nothing.
    let m = crate::WALL_MARGIN;
    let parts = vec![
        rect(0.0, 0.0, 80.0, 80.0),
        circle(40.0, 40.0, 20.116 + 2.0 * m),
        circle(40.0, 40.0, 8.0),
    ];
    let p = plan(&with_tabs(2, 8.0), &wide(ctx(parts.clone()))).unwrap();
    let said = free(&p);
    assert!(said.contains("region 1"), "{said}");
    // The plate is not named (the ring, thinner than a cell, may or may not be).
    assert!(!said.contains("free: region 0"), "{said}");
    // With room for a real land between the cuts, the disc is held through the plate when
    // the tabs of the hole's loop and the disc's line up, and named when they do not.
    let p = plan(
        &with_tabs(2, 8.0),
        &wide(ctx(vec![
            rect(0.0, 0.0, 80.0, 80.0),
            circle(40.0, 40.0, 24.0),
            circle(40.0, 40.0, 8.0),
        ])),
    )
    .unwrap();
    let f = Flood::new(&p);
    assert_eq!(
        f.joined(v(40.0, 40.0)),
        !free(&p).contains("region 1"),
        "{}",
        free(&p)
    );
}

/// Polygons that stand for curves, three on one shared loop and a neighbour beside them: no
/// part is cut free without the plan saying so (the review's fuzz hit this on ellipses).
#[test]
fn shared_loops_of_polygons_beside_a_neighbour_are_judged_as_a_whole() {
    let moved = |p: Polyline, dx: f64, dy: f64| {
        Polyline::new(
            p.vertices()
                .iter()
                .map(|q| Vertex::line(v(q.p.x + dx, q.p.y + dy)))
                .collect(),
            true,
        )
        .unwrap()
    };
    for (width, count, gap) in [(7.0, 1, 6.8), (9.0, 1, 8.0), (7.0, 2, 7.5), (8.0, 3, 10.0)] {
        let centres = [(0.0, 0.0), (33.0, 2.0), (66.0, -1.0), (0.0, 24.0 + gap)];
        let parts: Vec<Polyline> = centres
            .iter()
            .map(|&(x, y)| moved(polygon(48, 15.0, 12.0), x, y))
            .collect();
        let p = plan(&with_tabs(count, width), &wide(ctx(parts))).unwrap();
        let f = Flood::new(&p);
        let said = free(&p);
        for (k, &(x, y)) in centres.iter().enumerate() {
            let named = said.contains(&format!("region {k}"));
            assert!(
                f.joined(v(x, y)) || named,
                "{width} x {count}, gap {gap}: part {k} is free and not named: {said}"
            );
        }
    }
}

/// Random rows of parts one or two tool diameters apart, their cuts meeting and their tabs
/// often facing: a part that is free of the stock (by the flood fill) is always named.
#[test]
fn random_layouts_never_lose_a_part_without_a_word() {
    let mut rng = Rng(0x10ad_f00d);
    let (mut clean, mut named) = (0, 0);
    for round in 0..80 {
        let n = 2 + (rng.next() * 3.0) as usize;
        let count = 1 + (rng.next() * 3.0) as u32;
        let width = rng.range(6.6, 10.0);
        let mut parts: Vec<(f64, f64, f64, f64)> = Vec::new();
        for _ in 0..n {
            let (w, h) = (rng.range(14.0, 40.0), rng.range(14.0, 60.0));
            // Around a tool diameter or two apart: separate loops whose cuts meet.
            let gap = rng.range(5.0, 13.0);
            let (x, y) = match parts.last() {
                None => (0.0, 0.0),
                Some(&(_, y0, x1, _)) => (x1 + gap, y0 + rng.range(-20.0, 5.0)),
            };
            parts.push((x, y, x + w, y + h));
        }
        let outlines: Vec<Polyline> = parts
            .iter()
            .enumerate()
            .map(|(k, &(x0, y0, x1, y1))| {
                if k % 2 == 0 {
                    rect(x0, y0, x1, y1)
                } else {
                    rect_from_upper_right(x0, y0, x1, y1)
                }
            })
            .collect();
        let mut c = ctx(outlines);
        c.stock.min = Vec3::new(-40.0, -80.0, -21.0);
        c.stock.max = Vec3::new(300.0, 200.0, 0.0);
        let what = format!("round {round}: {parts:?}, {count} x {width}");
        let Ok(p) = plan(&with_tabs(count, width), &c) else {
            continue;
        };
        let f = Flood::new(&p);
        let said = free(&p);
        for (k, &(x0, y0, x1, y1)) in parts.iter().enumerate() {
            let named = said.contains(&format!("region {k}"));
            assert!(
                f.joined(v(0.5 * (x0 + x1), 0.5 * (y0 + y1))) || named,
                "{what}: part {k} is free and not named: {said}"
            );
        }
        if said.is_empty() {
            clean += 1;
        } else {
            named += 1;
        }
    }
    assert!(clean >= 10 && named >= 10, "{clean} {named}");
}

/// The stock is what there is: a cut that takes all of it around a part leaves the part's
/// tabs nothing to join it to, however wide they are, and the plan says so. With stock left
/// around the cut, the same tabs hold.
#[test]
fn a_cut_that_leaves_no_stock_around_a_part_is_reported() {
    let part = rect(0.0, 0.0, 40.0, 20.0);
    // 1.5 mm of stock around the plate, a 6 mm tool: the cut takes the whole rim.
    let mut c = ctx(vec![part.clone()]);
    c.stock.min = Vec3::new(-1.5, -1.5, -21.0);
    c.stock.max = Vec3::new(41.5, 21.5, 0.0);
    let p = plan(&with_tabs(2, 9.0), &c).unwrap();
    let said = free(&p);
    assert!(
        said.contains("the cut leaves no stock around region 0"),
        "{said}"
    );
    // 6.4 mm around it: a rim 0.4 mm wide, less than the least land.
    c.stock.min = Vec3::new(-6.4, -6.4, -21.0);
    c.stock.max = Vec3::new(46.4, 26.4, 0.0);
    let p = plan(&with_tabs(2, 9.0), &c).unwrap();
    assert!(free(&p).contains("region 0"), "{}", free(&p));
    // 8 mm around it: a rim of 2 mm, and the tabs join the plate to it.
    c.stock.min = Vec3::new(-8.0, -8.0, -21.0);
    c.stock.max = Vec3::new(48.0, 28.0, 0.0);
    let p = plan(&with_tabs(2, 9.0), &c).unwrap();
    assert!(!unbridged(&p), "{}", free(&p));
    // A part at the stock's edge on one side only is held by the stock on the others when
    // its tabs are there, and named when its only tab faces the edge.
    c.stock.min = Vec3::new(-20.0, -1.0, -21.0);
    c.stock.max = Vec3::new(60.0, 40.0, 0.0);
    let p = plan(&with_tabs(2, 9.0), &c).unwrap();
    assert!(!unbridged(&p), "{}", free(&p));
    // What a tab leaves in the slot is no frame: two parts side by side with the stock
    // ending at their far walls hold only each other.
    let pair = vec![rect(0.0, 0.0, 20.0, 20.0), rect(28.0, 0.0, 48.0, 20.0)];
    let mut c = ctx(pair);
    c.stock.min = Vec3::new(-1.0, -1.0, -21.0);
    c.stock.max = Vec3::new(49.0, 21.0, 0.0);
    let p = plan(&with_tabs(4, 8.0), &c).unwrap();
    let said = free(&p);
    assert!(
        said.contains("no stock around region 0, region 1"),
        "{said}"
    );
}

/// Whether the uncut material of the lowest level at `from` is connected to the material at
/// `to` within the stock box `lo..hi`, on a raster of 0.1 mm: the tests' own flood fill, with
/// the stock as it is.
fn connected(p: &Plan, lo: Vec2, hi: Vec2, from: Vec2, to: Vec2) -> bool {
    let cell = 0.1;
    let cuts = low_cuts(p);
    let nx = ((hi.x - lo.x) / cell).floor() as usize;
    let ny = ((hi.y - lo.y) / cell).floor() as usize;
    let mut cut = vec![false; nx * ny];
    let reach = (R / cell).ceil() as isize + 1;
    for &(a, b) in &cuts {
        let m = ((b - a).length() / 0.05).ceil().max(1.0) as usize;
        for j in 0..=m {
            let q = a + (b - a) * (j as f64 / m as f64);
            let (cx, cy) = (
                ((q.x - lo.x) / cell).floor() as isize,
                ((q.y - lo.y) / cell).floor() as isize,
            );
            for iy in (cy - reach).max(0)..=(cy + reach).min(ny as isize - 1) {
                for ix in (cx - reach).max(0)..=(cx + reach).min(nx as isize - 1) {
                    let c = v(
                        lo.x + (ix as f64 + 0.5) * cell,
                        lo.y + (iy as f64 + 0.5) * cell,
                    );
                    if (c - q).length() <= R {
                        cut[iy as usize * nx + ix as usize] = true;
                    }
                }
            }
        }
    }
    let at = |q: Vec2| {
        let (ix, iy) = (
            ((q.x - lo.x) / cell).floor() as usize,
            ((q.y - lo.y) / cell).floor() as usize,
        );
        assert!(ix < nx && iy < ny, "{q:?} is outside the stock");
        iy * nx + ix
    };
    let (start, goal) = (at(from), at(to));
    assert!(!cut[start] && !cut[goal]);
    let mut seen = vec![false; nx * ny];
    let mut stack = vec![start];
    seen[start] = true;
    while let Some(k) = stack.pop() {
        if k == goal {
            return true;
        }
        let (ix, iy) = (k % nx, k / nx);
        let mut go = |j: usize| {
            if !cut[j] && !seen[j] {
                seen[j] = true;
                stack.push(j);
            }
        };
        if ix > 0 {
            go(k - 1);
        }
        if ix + 1 < nx {
            go(k + 1);
        }
        if iy > 0 {
            go(k - nx);
        }
        if iy + 1 < ny {
            go(k + nx);
        }
    }
    false
}

fn on_stock(curves: Vec<Polyline>, lo: Vec2, hi: Vec2) -> Context {
    let mut c = ctx(curves);
    c.stock.min = Vec3::new(lo.x, lo.y, -21.0);
    c.stock.max = Vec3::new(hi.x, hi.y, 0.0);
    c
}

fn polyline(points: &[(f64, f64)]) -> Polyline {
    Polyline::new(
        points.iter().map(|&(x, y)| Vertex::line(v(x, y))).collect(),
        true,
    )
    .unwrap()
}

/// Loose scrap is no frame, even where it touches the stock's edge: a part that hangs only on
/// the web between two parts, or on a strip the cut has separated from the stock, is named
/// (third review of #336, at a329dad, case 1).
#[test]
fn a_part_that_hangs_on_loose_scrap_is_named() {
    // Two parts with a 1 mm web between their cuts; the stock ends 3 mm (or 0) above and
    // below them, so the web reaches the stock's edge but not the stock on either side.
    for gap in [12.6, 13.0, 14.0, 15.0] {
        for margin in [0.0, 3.0] {
            for count in [1, 3] {
                let parts = vec![
                    rect(0.0, 0.0, 20.0, 20.0),
                    rect(20.0 + gap, 0.0, 40.0 + gap, 20.0),
                ];
                let (lo, hi) = (v(-20.0, -margin), v(60.0 + gap, 20.0 + margin));
                let p = plan(&with_tabs(count, 9.0), &on_stock(parts, lo, hi)).unwrap();
                let said = free(&p);
                let what = format!("gap {gap}, margin {margin}, {count} tabs: {said}");
                // The stock on the left, beyond the first part's cut, is the frame's.
                let frame = v(-15.0, 10.0);
                for (k, centre) in [v(10.0, 10.0), v(30.0 + gap, 10.0)].iter().enumerate() {
                    let held = connected(&p, lo, hi, *centre, frame)
                        || connected(&p, lo, hi, *centre, v(55.0 + gap, 10.0));
                    assert!(
                        held || said.contains(&format!("region {k}")),
                        "part {k}: {what}"
                    );
                }
            }
        }
    }
    // The reviewer's case: region 0 hangs only on the web.
    let parts = vec![rect(0.0, 0.0, 20.0, 20.0), rect(33.0, 0.0, 53.0, 20.0)];
    let (lo, hi) = (v(-20.0, -3.0), v(73.0, 23.0));
    let p = plan(&with_tabs(1, 9.0), &on_stock(parts, lo, hi)).unwrap();
    let said = free(&p);
    let held = |c: Vec2| {
        connected(&p, lo, hi, c, v(-15.0, 10.0)) || connected(&p, lo, hi, c, v(68.0, 10.0))
    };
    assert!(
        !held(v(10.0, 10.0)) || !held(v(43.0, 10.0)),
        "one of them hangs on the web"
    );
    for (k, c) in [v(10.0, 10.0), v(43.0, 10.0)].iter().enumerate() {
        assert_eq!(
            !held(*c),
            said.contains(&format!("region {k}")),
            "{k}: {said}"
        );
    }
    // A shared loop on stock exactly as high as the parts: the tabs above and below lie
    // outside the stock, and the web between the parts is all that is left.
    let parts = vec![rect(0.0, 0.0, 20.0, 20.0), rect(21.0, 0.0, 41.0, 20.0)];
    let p = plan(
        &with_tabs(2, 9.0),
        &on_stock(parts, v(-20.0, 0.0), v(61.0, 20.0)),
    )
    .unwrap();
    let said = free(&p);
    for k in 0..2 {
        let centre = v(10.0 + 21.0 * k as f64, 10.0);
        let held = connected(&p, v(-20.0, 0.0), v(61.0, 20.0), centre, v(-15.0, 10.0))
            || connected(&p, v(-20.0, 0.0), v(61.0, 20.0), centre, v(56.0, 10.0));
        assert!(
            held || said.contains(&format!("region {k}")),
            "part {k}: {said}"
        );
    }
}

/// Parts with a notch towards the stock's edge, or in the stock's corner: what stays in the
/// notch is cut off from the stock, and a tab that reaches only that holds nothing.
#[test]
fn a_part_that_hangs_on_what_is_left_in_its_notch_is_named() {
    // A U whose notch opens towards the stock's upper edge.
    let u = polyline(&[
        (0.0, 0.0),
        (40.0, 0.0),
        (40.0, 30.0),
        (30.0, 30.0),
        (30.0, 10.0),
        (10.0, 10.0),
        (10.0, 30.0),
        (0.0, 30.0),
    ]);
    // An L in the stock's upper right corner.
    let l = polyline(&[
        (0.0, 0.0),
        (40.0, 0.0),
        (40.0, 10.0),
        (10.0, 10.0),
        (10.0, 40.0),
        (0.0, 40.0),
    ]);
    let mut judged = 0;
    for (part, centre, top, right) in [(&u, v(5.0, 5.0), 30.0, 40.0), (&l, v(5.0, 5.0), 40.0, 40.0)]
    {
        for margin in [0.0, 2.0, 4.0, 6.0] {
            for count in [1, 2, 3] {
                for width in [7.5, 9.0] {
                    let (lo, hi) = (v(-25.0, -25.0), v(right + 25.0, top + margin));
                    let hi = if std::ptr::eq(part, &l) {
                        v(right + margin, top + margin)
                    } else {
                        hi
                    };
                    let c = on_stock(vec![part.clone()], lo, hi);
                    let Ok(p) = plan(&with_tabs(count, width), &c) else {
                        continue;
                    };
                    let said = free(&p);
                    let held = connected(&p, lo, hi, centre, v(-20.0, -20.0));
                    assert!(
                        held || said.contains("region 0"),
                        "margin {margin}, {count} x {width}: free and not named: {said}"
                    );
                    judged += 1;
                }
            }
        }
    }
    assert!(judged >= 40, "{judged}");
}

/// The allowance left on a part is the part's: where it reaches the stock's edge it is no
/// stock to hold the part by (third review of #336, case 2).
#[test]
fn the_allowance_on_a_part_is_not_stock() {
    for (allowance, margin) in [(1.0, 0.5), (0.5, 0.4), (0.3, 0.32)] {
        let mut c = on_stock(
            vec![rect(0.0, 0.0, 40.0, 20.0)],
            v(-margin, -30.0),
            v(70.0, 50.0),
        );
        c.heights.allowance_xy = Some(allowance);
        // Tabs narrower than the tool: nothing bridges, whatever the edge.
        let p = plan(&with_tabs(2, 5.0), &c).unwrap();
        assert!(
            free(&p).contains("region 0"),
            "{allowance}, {margin}: {}",
            free(&p)
        );
        // Wide tabs away from that edge hold the part by the stock on the other sides.
        let p = plan(&with_tabs(1, 9.0), &c).unwrap();
        let held = connected(
            &p,
            v(-margin, -30.0),
            v(70.0, 50.0),
            v(20.0, 10.0),
            v(65.0, 45.0),
        );
        assert_eq!(
            held,
            !free(&p).contains("region 0"),
            "{allowance}: {}",
            free(&p)
        );
    }
}

/// What a cut would drop is judged even when it is thin: a strip narrower than the least land
/// is named, and a ring the cut takes entirely is not.
#[test]
fn thin_pieces_are_named_and_pieces_cut_away_are_not() {
    // An inside profile of a 12.6 mm wide slot: the 6 mm tool leaves a strip 0.6 mm wide less
    // the margins, wider than nothing and narrower than land.
    let p = plan(
        &tabbed(ProfileSide::Inside, 1, 9.0),
        &ctx(vec![rect(0.0, 0.0, 60.0, 12.3)]),
    )
    .unwrap();
    assert!(
        free(&p).contains("region 0"),
        "said: {} {:?}",
        free(&p),
        p.diagnostics
    );
    // A plate with a hole only 12 mm larger than the disc in it: the two cuts take the whole
    // ring between them, and no piece of it is named.
    let m = crate::WALL_MARGIN;
    let p = plan(
        &with_tabs(2, 9.0),
        &ctx(vec![
            rect(0.0, 0.0, 80.0, 80.0),
            circle(40.0, 40.0, 20.0 + 2.0 * m),
            circle(40.0, 40.0, 8.0),
        ]),
    )
    .unwrap();
    assert!(!free(&p).contains("hole"), "{}", free(&p));
}

/// A cut too large for cells no larger than the least land is not judged on a coarser raster:
/// the plan says that it could not be checked.
#[test]
fn a_cut_too_large_to_judge_is_said_to_be() {
    let mut c = ctx(vec![rect(0.0, 0.0, 250.0, 150.0)]);
    c.tool = super::tests::tool(0.1);
    let p = plan(&with_tabs(2, 1.0), &c).unwrap();
    let said = free(&p);
    assert!(said.contains("too large to check"), "{said}");
}

/// Leads do not go with tabs: a lead at a tab's end would cut into the tab. The plan is
/// refused with the tabs as the reason; without leads asked for, the stretches beside tabs
/// still report no room for one.
#[test]
fn leads_on_a_profile_with_tabs_are_refused_for_the_tabs() {
    let mut c = ctx(vec![rect(0.0, 0.0, 40.0, 20.0)]);
    let p = plan(&with_tabs(2, 9.0), &c).unwrap();
    for ch in &p.toolpath.chains {
        if ch.points[0].z < -4.0 - 1e-9 {
            assert_eq!((ch.lead_room, ch.line_room), ([0.0; 2], [0.0; 2]));
        }
    }
    c.wants_leads = true;
    let e = plan(&with_tabs(2, 9.0), &c).unwrap_err();
    assert_eq!(e.code, code::UNSUPPORTED);
    assert!(e.pointer.ends_with("/linking"), "{e:?}");
    assert!(e.message.contains("tab"), "{}", e.message);
    // Without tabs the leads have their rooms.
    let p = plan(
        &super::tests::profile(ProfileSide::Outside, CutDirection::Climb),
        &c,
    )
    .unwrap();
    assert!(p.toolpath.chains.iter().all(|ch| ch.lead_room[0] > 1.0));
}

/// A 40 x 30 U whose notch, `notch` wide and 20 deep, opens upwards.
fn u_part(notch: f64) -> Polyline {
    let (a, b) = (20.0 - notch / 2.0, 20.0 + notch / 2.0);
    polyline(&[
        (0.0, 0.0),
        (40.0, 0.0),
        (40.0, 30.0),
        (b, 30.0),
        (b, 10.0),
        (a, 10.0),
        (a, 30.0),
        (0.0, 30.0),
    ])
}

/// On tight stock nothing the cut encloses is stock: not the fill of a notch narrower than the
/// tool, not the fillets the tool leaves in a notch's corners, not the web between two parts
/// on one loop, not what the tabs leave in the slot (final review of #336, at bda0d97).
#[test]
fn what_the_cut_encloses_is_no_stock_to_hold_by() {
    let mut judged = 0;
    // A U with a notch of 5 mm (the 6 mm tool does not enter it) and of 8 mm (it enters and
    // leaves two fillets), the stock 0 to 4 mm larger all round: the cut takes all of it.
    for notch in [5.0, 8.0] {
        for margin in [0.0, 2.0, 4.0] {
            for count in 1..=4 {
                let c = on_stock(
                    vec![u_part(notch)],
                    v(-margin, -margin),
                    v(40.0 + margin, 30.0 + margin),
                );
                let Ok(p) = plan(&with_tabs(count, 9.0), &c) else {
                    continue;
                };
                let said = free(&p);
                assert!(
                    said.contains("no stock around region 0"),
                    "notch {notch}, margin {margin}, {count} tabs: {said}"
                );
                judged += 1;
            }
        }
    }
    // Two squares on one loop (1, 3 and 5.5 mm apart), the stock 4 mm larger all round, or
    // exactly as high with 3 mm at the sides: the web between them is all that is left.
    for gap in [1.0, 3.0, 5.5] {
        for (side, above) in [(4.0, 4.0), (3.0, 0.0)] {
            let parts = vec![
                rect(0.0, 0.0, 20.0, 20.0),
                rect(20.0 + gap, 0.0, 40.0 + gap, 20.0),
            ];
            let c = on_stock(parts, v(-side, -above), v(40.0 + gap + side, 20.0 + above));
            let Ok(p) = plan(&with_tabs(2, 9.0), &c) else {
                continue;
            };
            let said = free(&p);
            assert!(
                said.contains("no stock around region 0, region 1"),
                "gap {gap}, {side} / {above}: {said}"
            );
            judged += 1;
        }
    }
    assert!(judged >= 20, "{judged}");
}

/// With stock on some sides only, a part is held when land joins it to that stock, and named
/// when all it reaches is a strip or a stub the cut has separated: a star with a tip on the
/// stock's edge, an L in the stock's corner with a narrow strip beyond its cut, a U whose
/// notch opens onto the stock's edge.
#[test]
fn parts_at_the_stock_edge_are_held_by_the_stock_that_is_there_or_named() {
    let star = Polyline::new(
        (0..10)
            .map(|k| {
                let t = m::PI / 2.0 + 2.0 * m::PI * k as f64 / 10.0;
                let r = if k % 2 == 0 { 30.0 } else { 14.0 };
                Vertex::line(v(r * m::cos(t), r * m::sin(t)))
            })
            .collect(),
        true,
    )
    .unwrap();
    let l = polyline(&[
        (0.0, 0.0),
        (40.0, 0.0),
        (40.0, 10.0),
        (10.0, 10.0),
        (10.0, 40.0),
        (0.0, 40.0),
    ]);
    // Each: the part, the stock box, a point of the part and a point of the stock far from it.
    let cases: Vec<(&str, Polyline, Vec2, Vec2, Vec2, Vec2)> = vec![
        (
            "star",
            star,
            v(-60.0, -60.0),
            v(60.0, 30.0),
            v(0.0, 0.0),
            v(-55.0, -55.0),
        ),
        (
            "l",
            l,
            v(-30.0, -30.0),
            v(47.4, 47.4),
            v(5.0, 5.0),
            v(-25.0, -25.0),
        ),
        (
            "u5",
            u_part(5.0),
            v(-30.0, -30.0),
            v(70.0, 30.0),
            v(5.0, 5.0),
            v(-25.0, -25.0),
        ),
        (
            "u8",
            u_part(8.0),
            v(-30.0, -30.0),
            v(70.0, 30.0),
            v(5.0, 5.0),
            v(-25.0, -25.0),
        ),
        (
            "u20",
            u_part(20.0),
            v(-30.0, -30.0),
            v(70.0, 33.0),
            v(5.0, 5.0),
            v(-25.0, -25.0),
        ),
    ];
    let (mut held_count, mut named_count) = (0, 0);
    for (name, part, lo, hi, inside, frame) in &cases {
        for count in 1..=4 {
            for width in [7.5, 9.0, 11.8] {
                let c = on_stock(vec![part.clone()], *lo, *hi);
                let Ok(p) = plan(&with_tabs(count, width), &c) else {
                    continue;
                };
                let said = free(&p);
                let held = connected(&p, *lo, *hi, *inside, *frame);
                assert!(
                    held || said.contains("region 0"),
                    "{name}, {count} x {width}: free and not named: {said}"
                );
                if held {
                    held_count += 1;
                }
                if said.contains("region 0") {
                    named_count += 1;
                }
            }
        }
    }
    assert!(
        held_count >= 20 && named_count >= 3,
        "{held_count} {named_count}"
    );
}

/// What is left inside a part's hole is judged: the slug of the hole, and scrap between the
/// hole's cut and the cut around a part in it (review of #336 at 693c3a6, case 1).
#[test]
fn what_is_left_in_a_hole_is_judged() {
    // A crescent 0.6 mm wide between the cut inside the hole and the cut around the disc:
    // too thin to be held, and free.
    let plate = rect(-30.0, -30.0, 30.0, 30.0);
    for width in [7.0, 10.0] {
        let c = on_stock(
            vec![plate.clone(), circle(0.0, 0.0, 18.5), circle(1.0, 0.5, 7.0)],
            v(-50.0, -50.0),
            v(50.0, 50.0),
        );
        let p = plan(&with_tabs(1, width), &c).unwrap();
        let said = free(&p);
        assert!(
            said.contains("the piece inside a hole of region 0"),
            "{width}: {said}"
        );
    }
    // A hole, round or square, with tabs narrower than the tool: its slug is free, and named
    // beside the plate.
    for size in [9.0, 12.0, 15.0] {
        for round in [true, false] {
            for width in [4.0, 5.8] {
                let hole = if round {
                    circle(0.0, 0.0, size)
                } else {
                    rect(-size, -size, size, size)
                };
                let c = on_stock(vec![plate.clone(), hole], v(-50.0, -50.0), v(50.0, 50.0));
                let Ok(p) = plan(&with_tabs(2, width), &c) else {
                    continue;
                };
                let said = free(&p);
                let what = format!("{size}, round {round}, {width}: {said}");
                assert!(
                    said.contains("the piece inside a hole of region 0"),
                    "{what}"
                );
                assert!(said.contains("free: region 0"), "{what}");
            }
        }
    }
    // With tabs that bridge, plate and slug are held.
    let c = on_stock(
        vec![plate, rect(-15.0, -15.0, 15.0, 15.0)],
        v(-50.0, -50.0),
        v(50.0, 50.0),
    );
    let p = plan(&with_tabs(2, 9.0), &c).unwrap();
    assert!(!unbridged(&p), "{}", free(&p));
}

/// A tab needs stock: tabs whose top is not above the stock's underside are refused, and tabs
/// the stock makes thinner than asked for are reported (case 2).
#[test]
fn tabs_below_the_stock_are_refused_and_thin_ones_reported() {
    let mut c = ctx(vec![rect(0.0, 0.0, 40.0, 20.0)]);
    c.stock.min.z = -6.0;
    // Bottom -8, tabs 2 mm high: their top is the stock's underside.
    c.heights.bottom = Some(-8.0);
    let e = plan(&with_tabs(2, 9.0), &c).unwrap_err();
    assert_eq!(e.code, code::INVALID_VALUE);
    assert!(e.pointer.ends_with("/kind/profile/tabs/height"), "{e:?}");
    assert!(e.message.contains("underside"), "{}", e.message);
    // Bottom -7: the tabs are 1 mm thick.
    c.heights.bottom = Some(-7.0);
    let p = plan(&with_tabs(2, 9.0), &c).unwrap();
    let d: Vec<_> = p
        .diagnostics
        .iter()
        .filter(|d| d.pointer.ends_with("/kind/profile/tabs/height"))
        .collect();
    assert_eq!(d.len(), 1, "{:?}", p.diagnostics);
    assert_eq!(d[0].severity, Severity::Warning);
    assert!(
        d[0].message.contains("1 mm thick, not 2 mm"),
        "{}",
        d[0].message
    );
    // Bottom on the stock's underside: whole tabs, nothing to say.
    c.heights.bottom = Some(-6.0);
    let p = plan(&with_tabs(2, 9.0), &c).unwrap();
    assert!(p.diagnostics.is_empty(), "{:?}", p.diagnostics);
}

/// Tabs on an open curve are refused, not dropped: there is nothing for them to hold (case
/// 3). A tab too narrow is reported before leads that cannot go with tabs.
#[test]
fn tabs_on_an_open_curve_are_refused() {
    let open = Polyline::new(
        vec![Vertex::line(v(0.0, 0.0)), Vertex::line(v(40.0, 0.0))],
        false,
    )
    .unwrap();
    for leads in [false, true] {
        let mut c = ctx(vec![open.clone()]);
        c.wants_leads = leads;
        let e = plan(&tabbed(ProfileSide::On, 2, 9.0), &c).unwrap_err();
        assert_eq!(e.code, code::UNSUPPORTED, "{e:?}");
        assert!(e.pointer.ends_with("/kind/profile/tabs"), "{e:?}");
        assert!(e.message.contains("contour 1 is open"), "{}", e.message);
    }
    // Without tabs the open curve is cut.
    let c = ctx(vec![open]);
    assert!(
        plan(
            &super::tests::profile(ProfileSide::On, CutDirection::Climb),
            &c
        )
        .is_ok()
    );
    let mut c = ctx(vec![rect(0.0, 0.0, 40.0, 20.0)]);
    c.wants_leads = true;
    let e = plan(&with_tabs(2, 1.2), &c).unwrap_err();
    assert!(e.pointer.ends_with("/kind/profile/tabs/width"), "{e:?}");
}

/// Triangular tabs (D149) are refused by name until the profile cuts them (M2k.3), never cut as
/// rectangles.
#[test]
fn triangular_tabs_are_refused_until_they_are_cut() {
    let mut k = with_tabs(2, 8.0);
    if let OpKind::Profile(p) = &mut k {
        p.tabs = p.tabs.map(|t| Tabs {
            shape: pathcraft_job::TabShape::Triangle,
            ..t
        });
    }
    let e = plan(&k, &ctx(vec![rect(0.0, 0.0, 40.0, 20.0)])).unwrap_err();
    assert_eq!(e.code, code::UNSUPPORTED);
    assert!(
        e.pointer.ends_with("/kind/profile/tabs/shape"),
        "{}",
        e.pointer
    );
}
