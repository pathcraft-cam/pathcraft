//! Tabs are judged by the material they leave, not by the gaps in the path: the wall of each
//! part that no tool position of the lowest level reaches, measured 0.05 mm outside the part.

use super::tests::circle;
use super::tests::ctx;
use super::tests::rect;
use super::tests::v;
use super::tests::with_tabs;
use super::*;
use crate::plan;
use pathcraft_geom::Vec3;
use pathcraft_geom::Vertex;
use pathcraft_job::OpKind;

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

/// A tab that fits on no wall is an error that names the region and the width: a 3 mm square
/// has no wall for a 4 mm tab, and a 1.2 mm tab keeps next to nothing between the end discs of
/// a 6 mm tool.
#[test]
fn tabs_that_cannot_hold_are_refused() {
    let e = plan(&with_tabs(1, 4.0), &ctx(vec![rect(0.0, 0.0, 3.0, 3.0)])).unwrap_err();
    assert_eq!(e.code, code::INVALID_VALUE);
    assert!(e.pointer.ends_with("/kind/profile/tabs/width"), "{e:?}");
    assert!(e.message.contains("region 0"), "{}", e.message);
    assert!(e.message.contains("3.000 mm"), "{}", e.message);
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
        side: ProfileSide::Outside,
        direction: CutDirection::Climb,
        tabs: Some(Tabs {
            count: u32::MAX,
            width: 1e-12,
            height: 2.0,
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
            side: Side::Right,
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
        side,
        direction: CutDirection::Climb,
        tabs: Some(Tabs {
            count,
            width,
            height: 2.0,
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
    // of a 4 mm tab cuts the whole inner wall.
    let square = rect(0.0, 0.0, 20.0, 20.0);
    let e = plan(&tabbed(ProfileSide::On, 4, 4.0), &ctx(vec![square.clone()])).unwrap_err();
    assert_eq!(e.code, code::INVALID_VALUE);
    assert!(e.pointer.ends_with("/kind/profile/tabs/width"), "{e:?}");
    assert!(e.message.contains("curve 0"), "{}", e.message);
    // Wide enough to reach past the corner on both sides, they hold.
    assert!(plan(&tabbed(ProfileSide::On, 4, 12.0), &ctx(vec![square])).is_ok());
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
