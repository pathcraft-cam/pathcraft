use super::*;
use crate::Vertex;

fn v(x: f64, y: f64) -> Vec2 {
    Vec2::new(x, y)
}

fn poly(pts: &[(f64, f64)]) -> Polyline {
    Polyline::new(
        pts.iter().map(|&(x, y)| Vertex::line(v(x, y))).collect(),
        true,
    )
    .unwrap()
}

fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Polyline {
    poly(&[(x0, y0), (x1, y0), (x1, y1), (x0, y1)])
}

fn circle(c: Vec2, r: f64) -> Polyline {
    Polyline::new(
        vec![
            Vertex::arc(c + v(r, 0.0), 1.0),
            Vertex::arc(c - v(r, 0.0), 1.0),
        ],
        true,
    )
    .unwrap()
}

fn region(outer: Polyline, holes: Vec<Polyline>) -> Region {
    Region::new(outer, holes).unwrap()
}

fn off(r: &Region, d: f64) -> Vec<Region> {
    r.offset(d, OffsetLimits::default()).unwrap()
}

fn total_area(rs: &[Region]) -> f64 {
    rs.iter().map(Region::area).sum()
}

fn close(a: f64, b: f64, tol: f64) -> bool {
    (a - b).abs() <= tol
}

#[test]
fn squares_grow_round_and_shrink_sharp() {
    let sq = region(rect(0.0, 0.0, 10.0, 10.0), vec![]);
    let g = off(&sq, 1.0);
    assert_eq!(g.len(), 1);
    assert!(
        close(total_area(&g), 100.0 + 40.0 + m::PI, 1e-9),
        "{}",
        total_area(&g)
    );
    let b = g[0].bbox();
    assert!((b.min - v(-1.0, -1.0)).length() < 1e-12 && (b.max - v(11.0, 11.0)).length() < 1e-12);
    let s = off(&sq, -1.0);
    assert_eq!(s.len(), 1);
    assert!(close(total_area(&s), 64.0, 1e-9));
    assert_eq!(s[0].outer().vertices().len(), 4);
    assert!(off(&sq, -5.5).is_empty());
    assert_eq!(off(&sq, 0.0)[0].area(), 100.0);
}

#[test]
fn circles_change_radius() {
    let c = region(circle(v(0.0, 0.0), 10.0), vec![]);
    assert!(close(total_area(&off(&c, -3.0)), 49.0 * m::PI, 1e-9));
    assert!(close(total_area(&off(&c, 2.0)), 144.0 * m::PI, 1e-9));
    assert!(off(&c, -10.5).is_empty());
}

#[test]
fn narrow_parts_vanish_or_thin() {
    let r = region(rect(0.0, 0.0, 10.0, 4.0), vec![]);
    assert!(close(total_area(&off(&r, -1.5)), 7.0, 1e-9));
    // Exactly half the width leaves nothing with area.
    assert!(off(&r, -2.0).is_empty());
}

#[test]
fn holes_grow_and_regions_split() {
    let r = region(rect(0.0, 0.0, 20.0, 20.0), vec![circle(v(10.0, 10.0), 2.0)]);
    let s = off(&r, -1.0);
    assert_eq!((s.len(), s[0].holes().len()), (1, 1));
    assert!(close(total_area(&s), 324.0 - 9.0 * m::PI, 1e-9));
    // Growing the region by 3 swallows the hole of radius 2.
    let g = off(&r, 3.0);
    assert_eq!((g.len(), g[0].holes().len()), (1, 0));
    // A dumbbell: two 10 x 10 squares joined by a bridge 2 wide; shrinking by 1.5 splits it.
    let db = region(
        poly(&[
            (0.0, 0.0),
            (10.0, 0.0),
            (10.0, 4.0),
            (15.0, 4.0),
            (15.0, 0.0),
            (25.0, 0.0),
            (25.0, 10.0),
            (15.0, 10.0),
            (15.0, 6.0),
            (10.0, 6.0),
            (10.0, 10.0),
            (0.0, 10.0),
        ]),
        vec![],
    );
    let s = off(&db, -1.5);
    assert_eq!(s.len(), 2);
    // Each 7 x 7 square keeps a rounded bump where the bridge left the reflex corners (10, 4)
    // and (10, 6): ∫₀¹ (1.5 − √(2.25 − t²)) dt per half bump, four halves in all.
    let half_bump = 1.5 - 0.5 * 1.25f64.sqrt() - 1.125 * m::atan2(2.0, 5f64.sqrt());
    assert!(
        close(total_area(&s), 98.0 + 4.0 * half_bump, 1e-9),
        "{}",
        total_area(&s)
    );
    // Two holes 2 apart merge into one when the region shrinks by 1.5.
    let two = region(
        rect(0.0, 0.0, 30.0, 20.0),
        vec![rect(5.0, 5.0, 13.0, 15.0), rect(15.0, 5.0, 25.0, 15.0)],
    );
    let s = off(&two, -1.5);
    assert_eq!((s.len(), s[0].holes().len()), (1, 1));
}

/// Dense polygons with many nearly collinear vertices (as flattened curves are) and small
/// noise: the shallow-corner case, checked against the definition like the curves above.
#[test]
fn dense_polygons_match_the_definition() {
    let mut seed = 0x5eed_0fd0_5ec0_u64;
    let mut rnd = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 11) as f64 / (1u64 << 53) as f64
    };
    let mut checked = 0;
    for case in 0..CASES_DENSE {
        let n = 50 + (rnd() * 200.0) as usize;
        let noise = [0.0, 1e-6, 1e-3, 0.05][case % 4];
        let lobes = (rnd() * 5.0) as usize;
        let verts: Vec<Vertex> = (0..n)
            .map(|i| {
                let t = 2.0 * m::PI * i as f64 / n as f64;
                let r = 10.0 + 2.0 * m::sin(lobes as f64 * t) + noise * (rnd() - 0.5);
                Vertex::line(v(r * m::cos(t), r * m::sin(t)))
            })
            .collect();
        let Ok(rs) = regions_from_loops(&[Polyline::new(verts, true).unwrap()]) else {
            continue;
        };
        let [r] = rs.as_slice() else { continue };
        for d in [-0.1 - 4.0 * rnd(), 0.1 + 4.0 * rnd()] {
            let res = r
                .offset(d, OffsetLimits::default())
                .unwrap_or_else(|e| panic!("case {case}, d {d}: {e}\n{r:?}"));
            for _ in 0..POINTS_DENSE {
                let p = v(40.0 * rnd() - 20.0, 40.0 * rnd() - 20.0);
                let dist = boundary_distance(r, p);
                if (dist - d.abs()).abs() < 1e-4 {
                    continue;
                }
                let expect = if d < 0.0 {
                    r.contains(p) && dist > -d
                } else {
                    r.contains(p) || dist < d
                };
                assert_eq!(
                    res.iter().any(|x| x.contains(p)),
                    expect,
                    "case {case}, d {d}, p {p}"
                );
                checked += 1;
            }
        }
    }
    assert!(checked > CASES_DENSE * POINTS_DENSE, "{checked}");
}

const CASES_DENSE: usize = 40;
const POINTS_DENSE: usize = 20;

/// Shortest distance from `p` to the boundaries of `r`.
fn boundary_distance(r: &Region, p: Vec2) -> f64 {
    std::iter::once(r.outer())
        .chain(r.holes())
        .flat_map(|b| b.segments())
        .map(|s| Seg::new(s).distance(p))
        .fold(f64::INFINITY, f64::min)
}

/// The offset by its definition: shrinking by d keeps the points inside more than d from the
/// boundary; growing by d adds every point within d. Checked on random curves with arcs and a
/// hole, away from the ±1e-6 band around the decision boundary.
#[test]
fn offsets_match_their_definition() {
    let mut seed = 0x0bad_5eed_1234_5678u64;
    let mut rnd = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 11) as f64 / (1u64 << 53) as f64
    };
    let mut checked = 0;
    for case in 0..60 {
        let n = 3 + (rnd() * 7.0) as usize;
        let verts: Vec<Vertex> = (0..n)
            .map(|i| {
                let t = 2.0 * m::PI * (i as f64 + 0.4 * rnd()) / n as f64;
                let r = 8.0 + 6.0 * rnd();
                Vertex::arc(v(r * m::cos(t), r * m::sin(t)), 0.5 * rnd() - 0.25)
            })
            .collect();
        let outer = Polyline::new(verts, true).unwrap();
        let holes = if case % 2 == 0 {
            vec![circle(v(rnd() - 0.5, rnd() - 0.5), 1.0 + 2.0 * rnd())]
        } else {
            vec![]
        };
        // Random holes can cross the outer curve; only valid regions are offset.
        let mut loops = vec![outer];
        loops.extend(holes);
        let Ok(rs) = regions_from_loops(&loops) else {
            continue;
        };
        let [r] = rs.as_slice() else { continue };
        for d in [-0.5 - 3.0 * rnd(), 0.5 + 3.0 * rnd()] {
            let res = r
                .offset(d, OffsetLimits::default())
                .unwrap_or_else(|e| panic!("case {case}, d {d}: {e}\n{r:?}"));
            for _ in 0..150 {
                let p = v(40.0 * rnd() - 20.0, 40.0 * rnd() - 20.0);
                let dist = boundary_distance(r, p);
                if (dist - d.abs()).abs() < 1e-4 {
                    continue;
                }
                let inside = r.contains(p);
                let expect = if d < 0.0 {
                    inside && dist > -d
                } else {
                    inside || dist < d
                };
                let got = res.iter().any(|x| x.contains(p));
                assert_eq!(got, expect, "case {case}, d {d}, p {p}, dist {dist}");
                checked += 1;
            }
        }
    }
    assert!(checked > 10_000, "{checked}");
}

#[test]
fn regions_from_nested_loops() {
    // Three nested squares and a separate circle: an outer with a hole, an island inside the
    // hole, and the circle on its own.
    let loops = [
        rect(0.0, 0.0, 30.0, 30.0).reversed(),
        rect(5.0, 5.0, 25.0, 25.0),
        rect(10.0, 10.0, 20.0, 20.0),
        circle(v(50.0, 0.0), 3.0),
    ];
    let rs = regions_from_loops(&loops).unwrap();
    assert_eq!(rs.len(), 3);
    assert!(close(rs[0].area(), 900.0 - 400.0, 1e-9));
    assert!(close(rs[1].area(), 100.0, 1e-9));
    assert!(close(rs[2].area(), 9.0 * m::PI, 1e-9));
    assert!(rs.iter().all(|r| r.outer().signed_area().unwrap() > 0.0));
    // Crossing and touching curves are errors that name them.
    let crossing = [rect(0.0, 0.0, 10.0, 10.0), rect(5.0, 5.0, 15.0, 15.0)];
    assert!(matches!(
        regions_from_loops(&crossing),
        Err(GeomError::Crossing {
            first: 0,
            second: 1,
            ..
        })
    ));
    let touching = [rect(0.0, 0.0, 10.0, 10.0), rect(10.0, 0.0, 20.0, 10.0)];
    assert!(matches!(
        regions_from_loops(&touching),
        Err(GeomError::Crossing { .. })
    ));
    let bowtie = [poly(&[(0.0, 0.0), (10.0, 10.0), (10.0, 0.0), (0.0, 10.0)])];
    assert!(matches!(
        regions_from_loops(&bowtie),
        Err(GeomError::Crossing {
            first: 0,
            second: 0,
            ..
        })
    ));
    assert!(regions_from_loops(&[]).unwrap().is_empty());
}

#[test]
fn loop_crossings_lists_every_place_once() {
    // Two rectangles inside a third: the two cross at (45, 20) and (45, 30).
    let loops = [
        rect(2.0, 2.0, 98.0, 48.0),
        rect(20.0, 15.0, 45.0, 35.0),
        rect(40.0, 20.0, 70.0, 30.0),
    ];
    let c = loop_crossings(&loops, 20).unwrap();
    assert_eq!((c.total, c.more), (2, false));
    let at: Vec<_> = c.list.iter().map(|x| (x.first, x.second, x.at)).collect();
    assert_eq!(at, [(1, 2, v(45.0, 20.0)), (1, 2, v(45.0, 30.0))]);
    // The same first place as `regions_from_loops` refuses, whichever it finds first.
    assert!(matches!(
        regions_from_loops(&loops),
        Err(GeomError::Crossing {
            first: 1,
            second: 2,
            ..
        })
    ));
    // A corner on an edge is found by two neighbouring segments and counts once; the limit
    // cuts the list, not the count.
    let corner = [
        rect(0.0, 0.0, 10.0, 10.0),
        poly(&[(10.0, 5.0), (15.0, 0.0), (15.0, 10.0)]),
        poly(&[(0.0, 0.0), (10.0, 10.0), (10.0, 0.0), (0.0, 10.0)])
            .translated(v(30.0, 0.0))
            .unwrap(),
    ];
    let c = loop_crossings(&corner, 1).unwrap();
    assert_eq!(c.total, 2);
    assert_eq!(c.list.len(), 1);
    assert_eq!((c.list[0].first, c.list[0].second), (0, 1));
    assert_eq!(c.list[0].at, v(10.0, 5.0));
    let all = loop_crossings(&corner, 20).unwrap();
    assert_eq!((all.list[1].first, all.list[1].second), (2, 2));
    // Curves that keep apart have none, and an open curve is refused.
    let apart = [rect(0.0, 0.0, 10.0, 10.0), rect(2.0, 2.0, 8.0, 8.0)];
    assert_eq!(
        loop_crossings(&apart, 20).unwrap(),
        LoopCrossings::default()
    );
    let open = Polyline::new(
        vec![Vertex::line(v(0.0, 0.0)), Vertex::line(v(1.0, 0.0))],
        false,
    );
    assert!(open.is_ok_and(|o| loop_crossings(&[o], 20) == Err(GeomError::NotClosed)));
}

#[test]
fn limits_and_bad_input() {
    let sq = region(rect(0.0, 0.0, 10.0, 10.0), vec![]);
    let tiny = OffsetLimits {
        max_segments: 3,
        max_intersections: 10,
    };
    assert_eq!(
        sq.offset(1.0, tiny),
        Err(GeomError::TooComplex { limit: 3 })
    );
    for bad in [f64::NAN, f64::INFINITY] {
        assert_eq!(
            sq.offset(bad, OffsetLimits::default()),
            Err(GeomError::BadTolerance)
        );
    }
    let open = Polyline::new(
        vec![Vertex::line(v(0.0, 0.0)), Vertex::line(v(1.0, 0.0))],
        false,
    )
    .unwrap();
    assert_eq!(
        offset_loops(&[open], 1.0, OffsetLimits::default()),
        Err(GeomError::NotClosed)
    );
}

/// Never crash (AGENTS.md rule 3): random, self-crossing curves give results or errors.
#[test]
fn hostile_curves_never_panic() {
    let mut seed = 0x1357_9bdf_2468_ace0u64;
    let mut rnd = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 11) as f64 / (1u64 << 53) as f64
    };
    for _ in 0..300 {
        let n = 2 + (rnd() * 8.0) as usize;
        let verts: Vec<Vertex> = (0..n)
            .map(|_| {
                Vertex::arc(
                    v(20.0 * rnd() - 10.0, 20.0 * rnd() - 10.0),
                    2.0 * rnd() - 1.0,
                )
            })
            .collect();
        if let Ok(p) = Polyline::new(verts, true) {
            let d = 6.0 * rnd() - 3.0;
            let _ = offset_loops(std::slice::from_ref(&p), d, OffsetLimits::default());
            let _ = regions_from_loops(&[p]);
        }
    }
}

/// A rounded rectangle whose lines leave its arcs tangentially: the line–circle solve finds the
/// tangent point about 1.5e-7 mm from the shared vertex at this size (an inch drawing, 3 x 2
/// inch with 1/4 inch radii, in mm). That is not a crossing.
#[test]
fn tangent_neighbours_do_not_cross() {
    let q = 2f64.sqrt() - 1.0;
    let pts = [
        (0.25, 0.0, 0.0),
        (2.75, 0.0, q),
        (3.0, 0.25, 0.0),
        (3.0, 1.75, q),
        (2.75, 2.0, 0.0),
        (0.25, 2.0, q),
        (0.0, 1.75, 0.0),
        (0.0, 0.25, q),
    ];
    for (scale, d) in [(1.0, 0.0), (25.4, 0.0), (25.4, 12.7)] {
        let pl = Polyline::new(
            pts.iter()
                .map(|&(x, y, b)| Vertex::arc(Vec2::new(x * scale + d, y * scale + d), b))
                .collect(),
            true,
        )
        .unwrap();
        assert_eq!(regions_from_loops(&[pl]).unwrap().len(), 1, "{scale} {d}");
    }
}

/// The band of radius 3 around an arc of radius 3.001 and 4 µm, as the closed curve along it
/// and back (adaptive clearing's move at a neck): the inner raw offsets are two arcs of
/// 0.6 µm, each too short to keep, and the gap they left was wider than the stitching
/// tolerance. The stitch crosses them.
#[test]
fn a_band_along_an_arc_a_hair_wider_than_its_radius() {
    let a = v(19.99617459344682, 9.500997561781588);
    let b = v(20.00000011151008, 9.501000000000001);
    let bulge: f64 = -0.0003186870338624665;
    let d = b - a;
    let mid = (a + b) * 0.5 + v(d.y, -d.x) * (bulge / 2.0);
    let half = m::tan(m::atan(bulge) / 2.0);
    let c = Polyline::new(
        vec![
            Vertex::arc(a, half),
            Vertex::arc(mid, half),
            Vertex::arc(b, -half),
            Vertex::arc(mid, -half),
        ],
        true,
    )
    .unwrap();
    let loops = offset_loops(std::slice::from_ref(&c), 3.0, OffsetLimits::default()).unwrap();
    assert_eq!(loops.len(), 1);
    // A disc of radius 3 and a strip 6 mm wide along the arc's 3.8255 µm, up to the ends
    // moved by the stitching tolerance (about 2·r·1e-6 mm²).
    let length = 3.0010000582907295 * 0.0012747480922947892;
    let area = loops[0].signed_area().unwrap().abs();
    assert!((area - (m::PI * 9.0 + 6.0 * length)).abs() < 1e-5, "{area}");
}

/// An island exactly two offset distances from a wall: shrinking by the distance makes the two
/// offsets meet along a stretch from opposite sides, a zero-width pinch that bounds nothing.
/// The result is one region whose boundary runs round the island (the island's hole opens
/// into the outer boundary), and growing it back works. Layouts from pocket and adaptive.
#[test]
fn a_zero_width_pinch_opens_the_hole_into_the_outer_boundary() {
    // Tool diameter, outer rectangle, island; shrinking by the tool radius.
    let cases = [
        (4.0, (40.0, 11.0, 85.0, 26.0), (66.0, 19.0, 74.0, 22.0)),
        (8.0, (44.0, 35.0, 85.0, 57.0), (64.0, 45.0, 69.0, 49.0)),
        (4.0, (34.0, 17.0, 50.0, 50.0), (40.0, 36.0, 45.0, 46.0)),
        (4.0, (38.0, 5.0, 86.0, 26.0), (66.0, 16.0, 71.0, 22.0)),
    ];
    for (tool, o, i) in cases {
        let r = region(
            rect(o.0, o.1, o.2, o.3),
            vec![rect(i.0, i.1, i.2, i.3).reversed()],
        );
        let d = tool / 2.0;
        let s = off(&r, -d);
        assert_eq!(s.len(), 1, "{o:?} {i:?}");
        assert!(s[0].holes().is_empty(), "{o:?} {i:?}");
        let (w, h) = (i.2 - i.0, i.3 - i.1);
        let expect = (o.2 - o.0 - 2.0 * d) * (o.3 - o.1 - 2.0 * d)
            - (w * h + 2.0 * d * (w + h) + m::PI * d * d);
        assert!(
            close(s[0].area(), expect, 1e-6),
            "{o:?} {i:?}: {} {expect}",
            s[0].area()
        );
        for g in [0.25, 1.0, d, d + 1.0] {
            assert!(!off(&s[0], g).is_empty(), "{o:?} {i:?} grow {g}");
        }
        assert!(!off(&s[0], -0.5).is_empty(), "{o:?} {i:?}");
    }
}

/// A neck exactly twice the offset distance wide pinches to zero width: shrinking splits the
/// region into its two rooms, and each grows back.
#[test]
fn a_neck_twice_the_distance_wide_splits() {
    // Two 10 × 10 rooms joined by a neck 3 wide and 5 long.
    let db = region(
        poly(&[
            (0.0, 0.0),
            (10.0, 0.0),
            (10.0, 3.5),
            (15.0, 3.5),
            (15.0, 0.0),
            (25.0, 0.0),
            (25.0, 10.0),
            (15.0, 10.0),
            (15.0, 6.5),
            (10.0, 6.5),
            (10.0, 10.0),
            (0.0, 10.0),
        ]),
        vec![],
    );
    let s = off(&db, -1.5);
    assert_eq!(s.len(), 2);
    // Each 7 × 7 room keeps a rounded bump of the two reflex corners, out to the neck's middle.
    let bump = 2.0 * (1.5 * 1.5 - m::PI * 1.5 * 1.5 / 4.0);
    assert!(
        close(total_area(&s), 2.0 * (49.0 + bump), 1e-6),
        "{}",
        total_area(&s)
    );
    for r in &s {
        assert_eq!(off(r, 1.5).len(), 1);
    }
}

/// A lens of two arcs of radius `r` meeting at tips of `tip` radians, counter-clockwise, with
/// its first tip at `at`; with `flat` > 0 the arcs stop short of the tips and a line of that
/// length closes each (a leaf).
fn lens(at: Vec2, r: f64, tip: f64, flat: f64) -> Polyline {
    let c = 2.0 * r * m::sin(tip / 2.0);
    let b = m::tan(tip / 4.0);
    if flat == 0.0 {
        return Polyline::new(
            vec![Vertex::arc(at, b), Vertex::arc(at + v(c, 0.0), b)],
            true,
        )
        .unwrap();
    }
    let h = v(flat, 0.0);
    Polyline::new(
        vec![
            Vertex::line(at),
            Vertex::arc(at + h, b),
            Vertex::line(at + h + v(c, 0.0)),
            Vertex::arc(at + h * 2.0 + v(c, 0.0), b),
        ],
        true,
    )
    .unwrap()
}

/// Ordinary corners between two arcs, turning by up to nearly a half turn, are not cusps: a
/// lens (two arcs of 5 mm meeting at 30°, the tip a left turn of 150°) grows round its tips by
/// any distance, and so do lenses and leaves of other sizes and angles, alone and as islands,
/// growing and shrinking, checked against the definition.
#[test]
fn arc_corners_near_a_half_turn_are_not_cusps() {
    let l = region(lens(v(0.0, 0.0), 5.0, m::deg_to_rad(30.0), 0.0), vec![]);
    let c = 10.0 * m::sin(m::deg_to_rad(15.0));
    // Convex: the area grows by the perimeter times d plus a disc of radius d.
    let perimeter = 2.0 * 5.0 * m::deg_to_rad(30.0);
    for d in [1.0, 2.5, 3.0, 6.0] {
        let g = off(&l, d);
        assert_eq!(g.len(), 1, "d {d}");
        let expect = l.area() + perimeter * d + m::PI * d * d;
        assert!(
            close(total_area(&g), expect, 1e-5),
            "d {d}: {} {expect}",
            total_area(&g)
        );
        assert!(g[0].contains(v(-d + 1e-3, 0.0)) && g[0].contains(v(c + d - 1e-3, 0.0)));
    }
    let mut seed = 0x001e_450f_a7c5_u64;
    let mut rnd = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 11) as f64 / (1u64 << 53) as f64
    };
    let mut checked = 0;
    for case in 0..CASES_LENS {
        let r = 1.0 + 9.0 * rnd();
        let tip = m::deg_to_rad(5.0 + 170.0 * rnd());
        let flat = if case % 3 == 0 {
            0.2 + 2.0 * rnd()
        } else {
            0.0
        };
        let shape = lens(v(0.0, 0.0), r, tip, flat);
        let r0 = if case % 2 == 0 {
            region(shape, vec![])
        } else {
            let b = shape.bbox();
            let pad = 8.0;
            region(
                rect(b.min.x - pad, b.min.y - pad, b.max.x + pad, b.max.y + pad),
                vec![shape.reversed()],
            )
        };
        let b = r0.bbox();
        for d in [
            0.05 + 0.3 * rnd(),
            -(0.05 + 0.1 * rnd()),
            0.5 + 6.0 * rnd(),
            -(0.5 + 6.0 * rnd()),
        ] {
            let res = r0.offset(d, OffsetLimits::default()).unwrap_or_else(|e| {
                panic!("case {case}, r {r}, tip {tip}, flat {flat}, d {d}: {e}")
            });
            for _ in 0..POINTS_LENS {
                let p = v(
                    b.min.x - 7.0 + (b.max.x - b.min.x + 14.0) * rnd(),
                    b.min.y - 7.0 + (b.max.y - b.min.y + 14.0) * rnd(),
                );
                let dist = boundary_distance(&r0, p);
                if (dist - d.abs()).abs() < 1e-4 {
                    continue;
                }
                let inside = r0.contains(p);
                let expect = if d < 0.0 {
                    inside && dist > -d
                } else {
                    inside || dist < d
                };
                assert_eq!(
                    res.iter().any(|x| x.contains(p)),
                    expect,
                    "case {case}, r {r}, tip {tip}, flat {flat}, d {d}, p {p}"
                );
                checked += 1;
            }
        }
    }
    assert!(checked > CASES_LENS * POINTS_LENS, "{checked}");
}

const CASES_LENS: usize = 120;
const POINTS_LENS: usize = 40;

/// Zero-width pinches on random layouts, checked against the definition of the offset: one or
/// two rectangular or round islands, each exactly twice the distance from a wall or from each
/// other, the result offset again in both directions.
#[test]
fn zero_width_pinches_match_the_definition() {
    let mut seed = 0x9e37_79b9_7f4a_7c15_u64;
    let mut rnd = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 11) as f64 / (1u64 << 53) as f64
    };
    let mut checked = 0;
    for case in 0..CASES_PINCH {
        // Distances on a quarter-millimetre grid, as layouts in whole millimetres give.
        let d = 0.25 * (2.0 + (rnd() * 14.0).floor());
        let (w, h) = (30.0 + (rnd() * 30.0).floor(), 20.0 + (rnd() * 20.0).floor());
        let outer = rect(0.0, 0.0, w, h);
        let (iw, ih) = (2.0 + (rnd() * 6.0).floor(), 2.0 + (rnd() * 6.0).floor());
        let x0 = (w / 2.0 - iw / 2.0).floor();
        let y0 = (h / 2.0 - ih / 2.0).floor();
        // The first island against a wall: which wall by the case.
        let (ix, iy) = match case % 4 {
            0 => (x0, h - 2.0 * d - ih),
            1 => (x0, 2.0 * d),
            2 => (2.0 * d, y0),
            _ => (w - 2.0 * d - iw, y0),
        };
        let round = case % 3 == 2;
        let island = |x: f64, y: f64| {
            if round {
                circle(v(x + iw / 2.0, y + iw / 2.0), iw / 2.0).reversed()
            } else {
                rect(x, y, x + iw, y + ih).reversed()
            }
        };
        let mut holes = vec![island(ix, iy)];
        // Every other case a second island beside the first, two distances away.
        if case % 2 == 1 {
            let x2 = if ix + 2.0 * iw + 2.0 * d < w - 2.0 * d - 1.0 {
                ix + iw + 2.0 * d
            } else {
                ix - iw - 2.0 * d
            };
            holes.push(island(x2, iy));
        }
        let mut loops = vec![outer];
        loops.extend(holes);
        let Ok(rs) = regions_from_loops(&loops) else {
            continue;
        };
        let [r] = rs.as_slice() else { continue };
        let shrunk = r
            .offset(-d, OffsetLimits::default())
            .unwrap_or_else(|e| panic!("case {case}, d {d}: {e}\n{r:?}"));
        let again: Vec<[f64; 2]> = shrunk
            .iter()
            .map(|_| [0.1 + 2.0 * rnd(), -(0.1 + rnd())])
            .collect();
        let mut sample = |res: &[Region], want: &dyn Fn(Vec2) -> Option<bool>, what: &str| {
            for _ in 0..POINTS_PINCH {
                let p = v((w + 8.0) * rnd() - 4.0, (h + 8.0) * rnd() - 4.0);
                let Some(expect) = want(p) else { continue };
                let got = res.iter().any(|x| x.contains(p));
                assert_eq!(got, expect, "case {case}, d {d}, {what}, p {p}\n{r:?}");
                checked += 1;
            }
        };
        let dist_r = |p: Vec2| boundary_distance(r, p);
        sample(
            &shrunk,
            &|p| {
                let dist = dist_r(p);
                ((dist - d).abs() >= 1e-4).then(|| r.contains(p) && dist > d)
            },
            "shrunk",
        );
        // Each part grown and shrunk again by a random amount.
        for (part, gs) in shrunk.iter().zip(again) {
            for g in gs {
                let res = part
                    .offset(g, OffsetLimits::default())
                    .unwrap_or_else(|e| panic!("case {case}, d {d}, then {g}: {e}\n{part:?}"));
                sample(
                    &res,
                    &|p| {
                        let dist = boundary_distance(part, p);
                        if (dist - g.abs()).abs() < 1e-4 {
                            return None;
                        }
                        let inside = part.contains(p);
                        Some(if g < 0.0 {
                            inside && dist > -g
                        } else {
                            inside || dist < g
                        })
                    },
                    "again",
                );
            }
        }
    }
    assert!(checked > CASES_PINCH * POINTS_PINCH, "{checked}");
}

const CASES_PINCH: usize = 200;
const POINTS_PINCH: usize = 60;

/// Grows the hole of `outer` by `d` and checks that the result is a valid region (its curves
/// neither cross nor touch) that offsets back.
fn grows_cleanly(outer: Polyline, hole: Polyline, d: f64) {
    let region = Region::new(outer, vec![hole]).unwrap();
    let grown = region.offset(-d, OffsetLimits::default()).unwrap();
    assert_eq!(grown.len(), 1);
    for g in &grown {
        let mut loops = vec![g.outer().clone()];
        loops.extend(g.holes().iter().cloned());
        regions_from_loops(&loops).unwrap();
        g.offset(d, OffsetLimits::default()).unwrap();
    }
}

#[test]
fn a_nearly_straight_reflex_corner_leaves_no_spike() {
    // The corner the section of a zipper-meshed hemisphere has at its rings' seam, offset
    // already (Z-level roughing, 6 mm tool): it turns by about 2e-5 rad. Grown by the radius,
    // the overlap of the two raw offsets fell short of the distance by about 1e-10 mm, was
    // kept, and pinched the hole at a point; offsetting it again failed to close a curve.
    let hole = poly(&[
        (19.747871022986217, 0.4966253642151095),
        (19.749827147126148, 0.34217535616501493),
        (19.75411443274171, 0.0038007654641418753),
        (-19.0, 0.0),
    ]);
    grows_cleanly(rect(-40.0, -40.0, 40.0, 40.0), hole, 3.0);
}

#[test]
fn reflex_corners_of_any_turn_grow_without_a_pinch() {
    // A hole whose right side bends into the hole by `turn` at its middle, grown by 3 mm: the
    // bend is a reflex corner of the grown side.
    for turn in [1e-7, 1e-6, 2e-5, 1e-4, 1e-3, 1e-2, 0.3] {
        for len in [0.05, 0.3, 4.0] {
            let bend = (19.0 - len * m::sin(turn / 2.0), 0.0);
            let hole = poly(&[
                (19.0, -len * m::cos(turn / 2.0)),
                bend,
                (19.0, len * m::cos(turn / 2.0)),
                (-19.0, 0.0),
            ]);
            grows_cleanly(rect(-40.0, -40.0, 40.0, 40.0), hole, 3.0);
        }
    }
}

#[test]
fn regions_grow_together() {
    let a = region(rect(0.0, 0.0, 10.0, 20.0), vec![]);
    let b = region(rect(14.0, 0.0, 24.0, 20.0), vec![]);
    let set = [a.clone(), b.clone()];
    // 4 mm apart: grown by 3 they are one region, by 1 they stay two, each as on its own.
    let one = offset_regions(&set, 3.0, OffsetLimits::default()).unwrap();
    assert_eq!(one.len(), 1);
    assert!(one[0].contains(v(12.0, 10.0)) && one[0].contains(v(12.0, 22.0)));
    assert!(!one[0].contains(v(12.0, 23.0)));
    let two = offset_regions(&set, 1.0, OffsetLimits::default()).unwrap();
    assert_eq!(two.len(), 2);
    assert!(close(
        total_area(&two),
        total_area(&off(&a, 1.0)) * 2.0,
        1e-9
    ));
    // Grown until they just touch (by half the gap), nothing is refused.
    let touch = offset_regions(&set, 2.0, OffsetLimits::default()).unwrap();
    assert!(close(
        total_area(&touch),
        total_area(&off(&a, 2.0)) * 2.0,
        1e-6
    ));
    assert!(
        offset_regions(&[], 1.0, OffsetLimits::default())
            .unwrap()
            .is_empty()
    );
}

/// Whether a boundary of `rs` doubles back within a short piece: a piece shorter than 1e-4 mm
/// whose neighbour turns back by more than a right angle (a needle).
fn needle(rs: &[Region]) -> Option<Vec2> {
    rs.iter()
        .flat_map(|r| std::iter::once(r.outer()).chain(r.holes()))
        .find_map(|l| {
            let segs: Vec<Seg> = l.segments().map(Seg::new).collect();
            let n = segs.len();
            (0..n).find_map(|i| {
                let (p, q) = (segs.get(i)?, segs.get((i + 1) % n)?);
                let short = (p.b - p.a).length().min((q.b - q.a).length()) < 1e-4;
                (short && p.tangents().1.dot(q.tangents().0) < 0.0).then_some(p.b)
            })
        })
}

/// A square whose bottom edge runs `line` mm along the x axis, through an arc of radius `r`
/// that leaves it turned by `turn` and sweeps by `sweep` (both radians, positive to the left),
/// then on in the arc's end direction to x = `size`.
fn square_with_arc(line: f64, r: f64, turn: f64, sweep: f64, size: f64) -> Region {
    let start = turn;
    let end = start + sweep;
    let chord = 2.0 * r * m::sin(sweep / 2.0).abs();
    let mid = start + sweep / 2.0;
    let p2 = v(line + chord * m::cos(mid), chord * m::sin(mid));
    let p3 = v(size, p2.y + (size - p2.x) * m::tan(end));
    region(
        Polyline::new(
            vec![
                Vertex::line(v(0.0, 0.0)),
                Vertex::arc(v(line, 0.0), m::tan(sweep / 4.0)),
                Vertex::line(p2),
                Vertex::line(p3),
                Vertex::line(v(size, size)),
                Vertex::line(v(0.0, size)),
            ],
            true,
        )
        .unwrap(),
        vec![],
    )
}

/// Adaptive Z-level clearing on the corpus hemisphere (`chore-offset-close-hemisphere`): the
/// material a level left, shrunk by 0.005 mm, where a line meets three short arcs of radius 4
/// (the tool's circle) at reflex corners turning by about 1e-4 rad. The raw offsets of the line
/// and the first arc overlap past their crossing by far less than any rounding tolerance, and
/// the overlap stayed as a needle 5.3e-7 mm long; growing that curve by 0.01 mm failed to close
/// it ("offsetting failed to close a curve near (13.06, 9.28)"). The level's vertices around
/// that corner, closed by a box.
#[test]
fn a_nearly_straight_corner_of_a_line_and_an_arc_is_trimmed() {
    let level = [
        (12.23925317949416, 9.95790459918817, 0.0),
        (12.641637401196013, 9.61753460798652, 0.002975095301932124),
        (12.645299048169951, 9.614474472882621, 0.002975095301932124),
        (12.648996851676554, 9.611458128299176, 0.0),
        (
            13.058706087913462,
            9.281293448333315,
            -2.6504115317671447e-5,
        ),
        (
            13.059036325507252,
            9.281027412673373,
            -4.1027986734617885e-6,
        ),
        (13.059087443287625, 9.28098622760921, -2.2401317209323862e-5),
        (13.059366534902097, 9.280761341998605, 0.0029749136693284057),
        (13.063099742265008, 9.27778939519239, 0.0029749136693284057),
        (13.06686804952004, 9.274862081497876, 0.0),
        (13.484991278024248, 8.954024379880211, 0.0029751958897849063),
        (13.488794513968669, 8.951141842523231, 0.0),
        (20.0, 8.951141842523231, 0.0),
        (20.0, 20.0, 0.0),
        (12.23925317949416, 20.0, 0.0),
    ];
    let r = region(
        Polyline::new(
            level
                .iter()
                .map(|&(x, y, b)| Vertex::arc(v(x, y), b))
                .collect(),
            true,
        )
        .unwrap(),
        vec![],
    );
    let shrunk = off(&r, -0.005);
    assert_eq!(shrunk.len(), 1);
    assert_eq!(needle(&shrunk), None);
    let grown = shrunk[0].offset(0.01, OffsetLimits::default()).unwrap();
    assert_eq!(grown.len(), 1);
    assert_eq!(needle(&grown), None);
}

/// The same job: shrinking by 4.801 mm turned a short arc of radius 4.8 inside out (its raw
/// offset a placeholder line of radius −0.001 on the far side of its centre). Every point of it
/// lies closer than the distance to the arc, but only by about 5e-10 mm, so it was kept as a
/// needle running back along the curve, and growing the result by 0.4 mm failed to close.
#[test]
fn an_arc_inverted_past_its_centre_leaves_no_needle() {
    let r = square_with_arc(10.0, 4.8, 0.0, 1.25e-3, 20.0);
    let shrunk = off(&r, -4.801);
    assert_eq!(shrunk.len(), 1);
    assert_eq!(needle(&shrunk), None);
    let grown = shrunk[0].offset(0.4, OffsetLimits::default()).unwrap();
    assert_eq!(grown.len(), 1);
    assert_eq!(needle(&grown), None);
}

/// The same job: growing by 0.01 mm turned an arc of radius 0.005, 3.2e-6 mm long, inside out;
/// without its placeholder its neighbours' raw offsets cross a hair from the corner, and the
/// piece past the crossing ended in nothing. It is dropped, and the curve closes.
#[test]
fn a_tiny_inverted_arc_between_two_lines_closes() {
    let r = square_with_arc(5.0, 0.005, 0.0, -6.4e-4, 10.0);
    let grown = off(&r, 0.01);
    assert_eq!(grown.len(), 1);
    assert_eq!(needle(&grown), None);
    assert!(close(
        total_area(&grown),
        r.area() + 0.4 + 1e-4 * m::PI,
        1e-3
    ));
}

/// A lens of two coincident arcs (zero area, as a boolean operation leaves it where two curves
/// run together; this one from the same job) bounds nothing: shrunk by more than its size, it
/// offsets without an error. Without the inverted arcs' placeholders, the raw offsets of its
/// coincident sides, exactly at the distance from each other, would not close.
#[test]
fn a_lens_of_zero_area_offsets_without_an_error() {
    let lens = Polyline::new(
        [
            (
                -2.409999999999998,
                0.01785221912916768,
                0.0005578112534497761,
            ),
            (
                -2.409999004309755,
                0.016959721956758957,
                0.0005578112534497761,
            ),
            (
                -2.4099960172439845,
                0.016067229227603865,
                -0.0005578112534497761,
            ),
            (
                -2.409999004309755,
                0.016959721956758957,
                -0.0005578112534497761,
            ),
        ]
        .iter()
        .map(|&(x, y, b)| Vertex::arc(v(x, y), b))
        .collect(),
        true,
    )
    .unwrap();
    offset_loops(std::slice::from_ref(&lens), 4.0, OffsetLimits::default()).unwrap();
}

fn piece(a: Vec2, b: Vec2, seq: usize) -> Piece {
    Piece {
        seg: Segment { a, b, bulge: 0.0 },
        seq,
        certain: true,
    }
}

fn chain_area(chain: &[Piece]) -> f64 {
    Polyline::new(
        chain
            .iter()
            .map(|p| Vertex::arc(p.seg.a, p.seg.bulge))
            .collect(),
        true,
    )
    .unwrap()
    .signed_area()
    .unwrap()
}

/// The square (0, 0)–(10, 10) as pieces, with a needle of `len` mm (out and back along the
/// bottom edge, slightly off it) at (10, 0).
fn square_with_needle(len: f64) -> Vec<Piece> {
    let tip = v(10.0 + len, 1e-9);
    vec![
        piece(v(0.0, 0.0), v(10.0, 0.0), 0),
        piece(v(10.0, 0.0), tip, 1),
        piece(tip, v(10.0, 0.0), 2),
        piece(v(10.0, 0.0), v(10.0, 10.0), 3),
        piece(v(10.0, 10.0), v(0.0, 10.0), 4),
        piece(v(0.0, 10.0), v(0.0, 0.0), 5),
    ]
}

/// What stitching drops is bounded (golden rule 2: nothing of substance goes without a
/// diagnostic): every piece `without_needles` drops is at most `NEEDLE` (4·`STITCH_EPS`) long
/// and doubles back, so the curve's area does not change; a longer piece that doubles back
/// stays.
#[test]
fn only_needles_no_longer_than_the_bound_are_dropped() {
    assert!(close(NEEDLE, 4.0 * STITCH_EPS, 0.0));
    for len in [5e-7, 2e-6, 0.999 * NEEDLE] {
        let chain = square_with_needle(len);
        let out = without_needles(chain.clone());
        assert_eq!(out.len(), 4, "{len}");
        for p in chain.iter().filter(|p| {
            !out.iter()
                .any(|q| q.seq == p.seq && (q.seg.a - p.seg.a).length() == 0.0)
        }) {
            assert!((p.seg.b - p.seg.a).length() <= NEEDLE, "{len}: {p:?}");
        }
        assert!(close(chain_area(&out), chain_area(&chain), 1e-12), "{len}");
        assert!(close(chain_area(&out), 100.0, 1e-9));
    }
    let long = square_with_needle(2.0 * NEEDLE);
    assert_eq!(without_needles(long.clone()).len(), long.len());
}

/// At a dead end, stitching backs off a tip no longer than `NEEDLE` to the crossing it
/// started at, and an open chain no longer than two needles (the fishtail left of an overlap)
/// is dropped: the square closes with its whole area, and nothing longer is dropped.
#[test]
fn dead_end_tips_and_residue_are_bounded() {
    let x = v(10.0, 0.0);
    let p0 = v(10.0 + 2e-6, 0.0);
    let p1 = v(10.0 - 2e-6, 1e-7);
    let pieces = vec![
        piece(v(0.0, 0.0), x, 0),
        // The overlap past the crossing: a tip ending in nothing, and the fishtail before it.
        piece(x, p0, 1),
        piece(p1, x, 2),
        piece(x, v(10.0, 10.0), 3),
        piece(v(10.0, 10.0), v(0.0, 10.0), 4),
        piece(v(0.0, 10.0), v(0.0, 0.0), 5),
    ];
    let out = stitch(pieces, &[]).unwrap();
    assert_eq!(out.len(), 1);
    assert!(close(out[0].signed_area().unwrap(), 100.0, 1e-9));
    // A tip longer than a needle at a dead end is still an error.
    let long = vec![
        piece(v(0.0, 0.0), x, 0),
        piece(x, v(10.0 + 2.0 * NEEDLE, 0.0), 1),
        piece(v(10.0, 10.0), v(0.0, 10.0), 4),
        piece(v(0.0, 10.0), v(0.0, 0.0), 5),
    ];
    assert!(matches!(
        stitch(long, &[]),
        Err(GeomError::OffsetFailed { .. })
    ));
}

/// [`square_with_arc`] with its arc split into `parts` arcs of equal sweep, one after another.
fn square_with_arcs(line: f64, r: f64, sweep: f64, parts: usize, size: f64) -> Region {
    let each = sweep / parts as f64;
    let chord = 2.0 * r * m::sin(each / 2.0).abs();
    let mut vs = vec![Vertex::line(v(0.0, 0.0))];
    let mut p = v(line, 0.0);
    for k in 0..parts {
        vs.push(Vertex::arc(p, m::tan(each / 4.0)));
        let dir = each * k as f64 + each / 2.0;
        p = p + v(chord * m::cos(dir), chord * m::sin(dir));
    }
    vs.push(Vertex::line(p));
    vs.push(Vertex::line(v(size, p.y + (size - p.x) * m::tan(sweep))));
    vs.push(Vertex::line(v(size, size)));
    vs.push(Vertex::line(v(0.0, size)));
    region(Polyline::new(vs, true).unwrap(), vec![])
}

/// Several arcs in a row, each inverted past its centre, between two lines (as the material a
/// level of the corpus hemisphere left has them, at stepover 0.15 and step-down 0.5: runs of
/// arcs a few µm long, of radius 3.6, shrunk by the tool's radius of 4). No corner cut spans a
/// run; its raw offsets stay for the distance test, and the result is that of the same arc in
/// one piece.
#[test]
fn a_run_of_inverted_arcs_between_two_lines_closes() {
    let one = off(&square_with_arcs(5.0, 0.5, -2e-3, 1, 10.0), 1.0);
    for parts in [2, 3, 7] {
        let r = square_with_arcs(5.0, 0.5, -2e-3, parts, 10.0);
        let grown = off(&r, 1.0);
        assert_eq!(grown.len(), 1, "{parts} arcs");
        assert_eq!(needle(&grown), None, "{parts} arcs");
        assert!(
            close(total_area(&grown), total_area(&one), 1e-9),
            "{parts} arcs: {} against {}",
            total_area(&grown),
            total_area(&one)
        );
    }
}

/// A sliver hole the material of a level of the corpus hemisphere had (stepover 0.15,
/// step-down 0.5, z = -14.5; reduced from the level's 1951 vertices to the three that still
/// failed), grown by the tool's radius. At its tip, an arc 0.33 µm long of radius 3.6 is
/// inverted past its centre, and its neighbours turn back on each other there, so no corner cut
/// spans it. Its raw offset stays for the distance test: dropped, it left a gap, and offsetting
/// failed to close the curve. The result is the one the distance test alone gives.
#[test]
fn an_inverted_arc_at_a_sharp_corner_is_kept_for_the_distance_test() {
    let hole = Polyline::new(
        vec![
            Vertex::arc(
                v(5.186875227282169, 34.56516592276591),
                2.2955376036395984e-5,
            ),
            Vertex::arc(
                v(5.186986905617152, 34.565476555691426),
                -4.213357114934465e-6,
            ),
            Vertex::arc(
                v(5.3704013514440625, 35.07511917545726),
                -0.0014874906858385114,
            ),
        ],
        true,
    )
    .unwrap();
    let grown = offset_loops(&[hole], 4.0, OffsetLimits::default()).unwrap();
    assert_eq!(grown.len(), 1);
    let area = grown[0].signed_area().unwrap();
    assert!(close(area, -54.6014114985499, 1e-9), "{area}");
}

/// Review of the corner cuts: a short arc between two corners whose cuts overlap on it keeps
/// nothing, and its neighbours ended on a piece that was not there. Both cuts are dropped and
/// the pieces left to the distance test, which closes the curve as before the cuts. The areas
/// are those the distance test alone gives.
#[test]
fn cuts_that_overlap_on_a_short_segment_are_dropped() {
    let pts = [
        (0.0, 0.0, 0.0),
        (10.0, 0.0, -1.5000000001125e-5),
        (
            10.000029999999922,
            2.0999999979700005e-9,
            -1.5000000001125e-5,
        ),
        (10.000059999999737, 5.399999990820001e-9, 0.0),
        (20.000059997999735, -0.00019999459998667568, 0.0),
        (20.000059997999735, 12.000200005399988, 0.0),
        (0.0, 12.000200005399988, 0.0),
    ];
    let r = region(
        Polyline::new(
            pts.iter()
                .map(|&(x, y, b)| Vertex::arc(v(x, y), b))
                .collect(),
            true,
        )
        .unwrap(),
        vec![],
    );
    let shrunk = off(&r, -1.0);
    assert!(close(total_area(&shrunk), 180.00501003879623, 1e-9));
    // An arc of radius 8 and 1e-4 mm between two left turns of 1e-4, shrunk by 1.
    let corner = |sweep: f64| {
        let (r, len, turn) = (8.0, 1e-4, 1e-4);
        let sw = sweep * len / r;
        let p1 = v(10.0, 0.0);
        let mid = turn + sw / 2.0;
        let chord = 2.0 * r * m::sin(sw.abs() / 2.0);
        let p2 = p1 + v(chord * m::cos(mid), chord * m::sin(mid));
        let dir = turn + sw + turn;
        let p3 = p2 + v(10.0 * m::cos(dir), 10.0 * m::sin(dir));
        region(
            Polyline::new(
                vec![
                    Vertex::line(v(0.0, 0.0)),
                    Vertex::arc(p1, m::tan(sw / 4.0)),
                    Vertex::line(p2),
                    Vertex::line(p3),
                    Vertex::line(v(p3.x, 12.0)),
                    Vertex::line(v(0.0, 12.0)),
                ],
                true,
            )
            .unwrap(),
            vec![],
        )
    };
    assert!(close(
        total_area(&off(&corner(1.0), -1.0)),
        179.9923911936534,
        1e-9
    ));
    assert!(close(
        total_area(&off(&corner(-1.0), -1.0)),
        179.99340424981068,
        1e-9
    ));
}

/// The points `from`..`to` split into `k` equal pieces (both ends included, `to` last).
fn split(from: Vec2, to: Vec2, k: usize) -> Vec<Vec2> {
    (1..=k)
        .map(|i| from + (to - from) * (i as f64 / k as f64))
        .collect()
}

/// Review of the needle rule: an acute corner made of short pieces is a corner, not a needle.
/// A triangle with a 20° tip whose sides near the tip are 300 pieces of 3.9e-6 mm loses
/// nothing; through `offset`, a wedge with a finely split tip shrinks as the plain wedge does.
#[test]
fn an_acute_corner_of_short_pieces_is_not_worn_away() {
    let tip = v(10.0, 0.0);
    let half = m::deg_to_rad(10.0);
    let (ca, sa) = (m::cos(half), m::sin(half));
    let near = 300.0 * 3.9e-6;
    let a = tip + v(-ca * near, -sa * near);
    let b = tip + v(-ca * near, sa * near);
    let (fa, fb) = (
        tip + v(-ca * 10.0, -sa * 10.0),
        tip + v(-ca * 10.0, sa * 10.0),
    );
    let mut pts = vec![fa];
    pts.extend(split(fa, a, 1));
    pts.extend(split(a, tip, 300));
    pts.extend(split(tip, b, 300));
    pts.extend(split(b, fb, 1));
    let chain: Vec<Piece> = (0..pts.len())
        .map(|i| piece(pts[i], pts[(i + 1) % pts.len()], i))
        .filter(|p| (p.seg.b - p.seg.a).length() > 0.0)
        .collect();
    let out = without_needles(chain.clone());
    assert_eq!(out.len(), chain.len());
    // Through `offset`: the wedge with its tip split into pieces of 3.9e-6 mm, and plain.
    let wedge = |fine: bool| {
        let mut vs = vec![Vertex::line(fa)];
        if fine {
            vs.extend(split(a, tip, 300).into_iter().map(Vertex::line));
            vs.extend(split(tip, b, 300).into_iter().map(Vertex::line));
        } else {
            vs.push(Vertex::line(tip));
        }
        vs.push(Vertex::line(fb));
        region(Polyline::new(vs, true).unwrap(), vec![])
    };
    for d in [-1e-3, -0.05] {
        let (fine, plain) = (off(&wedge(true), d), off(&wedge(false), d));
        assert!(close(total_area(&fine), total_area(&plain), 1e-9), "{d}");
    }
}

/// Review of the dead-end back-off: the tips stitching backs off in one chain total at most
/// `NEEDLE`. A dead-end run of 30 pieces of 3e-6 mm is an error, not a curve that closes
/// without it; a single such tip still closes.
#[test]
fn backing_off_dead_ends_is_bounded() {
    let x = v(10.0, 0.0);
    let square = |tips: usize| {
        let mut pieces = vec![piece(v(0.0, 0.0), x, 0)];
        let mut at = x;
        for k in 0..tips {
            let next = at + v(3e-6, 1e-9 * k as f64);
            pieces.push(piece(at, next, 1 + k));
            at = next;
        }
        let n = pieces.len();
        pieces.push(piece(x, v(10.0, 10.0), n + 100));
        pieces.push(piece(v(10.0, 10.0), v(0.0, 10.0), n + 101));
        pieces.push(piece(v(0.0, 10.0), v(0.0, 0.0), n + 102));
        pieces
    };
    let one = stitch(square(1), &[]).unwrap();
    assert_eq!(one.len(), 1);
    assert!(close(one[0].signed_area().unwrap(), 100.0, 1e-9));
    assert!(matches!(
        stitch(square(30), &[]),
        Err(GeomError::OffsetFailed { .. })
    ));
}

/// Review: a run of tiny arcs inverted past their centres (radius 0.5–4, 5 µm each) left a
/// piece shorter than a segment can be in the offset's one curve, and the curve was left out
/// without a word: the offset of a 10 mm square came back empty (the first case also on main).
/// Such a piece goes, and a curve that bounds an area and still cannot be built is an error.
/// Both come back whole, at the area of the square grown or shrunk.
#[test]
fn a_curve_of_the_offset_is_never_left_out_silently() {
    let square = |run: &[(f64, f64, f64)]| {
        let mut vs = vec![Vertex::line(v(0.0, 0.0))];
        vs.extend(run.iter().map(|&(x, y, b)| Vertex::arc(v(x, y), b)));
        vs.push(Vertex::line(v(10.0, 10.0)));
        vs.push(Vertex::line(v(0.0, 10.0)));
        region(Polyline::new(vs, true).unwrap(), vec![])
    };
    let grown = square(&[
        (5.0, 0.0, -6.275071127932927e-7),
        (5.000005, -6.275071127928809e-12, -3.1924161046717923e-7),
        (5.00001, -2.2017629488437618e-11, -5.570368290793577e-7),
        (
            5.000014999999999,
            -4.652297224433502e-11,
            -4.6299344976470157e-7,
        ),
        (
            5.000019999999999,
            -8.122861778849164e-11,
            -4.518644413478054e-7,
        ),
        (5.000024999999999, -1.250828422434881e-10, 0.0),
        (10.0, -4.837275208904954e-5, 0.0),
    ]);
    let d = 3.490886261960897;
    let g = off(&grown, d);
    assert_eq!(g.len(), 1);
    assert!(close(
        total_area(&g),
        100.0 + 40.0 * d + m::PI * d * d,
        1e-3
    ));
    let shrunk = square(&[
        (5.0, 0.0, 5.322662476092415e-7),
        (5.000005, 5.322662476089903e-12, 4.7187956259174274e-7),
        (5.00001, 2.0686783054164348e-11, 4.325156249070587e-7),
        (
            5.000014999999999,
            4.5094855507152654e-11,
            3.289487050810536e-7,
        ),
        (
            5.000019999999999,
            7.711757125990046e-11,
            5.828731144907047e-7,
        ),
        (
            5.000024999999999,
            1.1825850520811275e-10,
            8.505646293673284e-7,
        ),
        (5.000029999999999, 1.7373381659421128e-10, 0.0),
        (10.0, 6.398074753249732e-5, 0.0),
    ]);
    let d = 2.5193166745214297;
    let s = off(&shrunk, -d);
    assert_eq!(s.len(), 1);
    assert!(close(
        total_area(&s),
        (10.0 - 2.0 * d) * (10.0 - 2.0 * d),
        1e-3
    ));
}

/// Re-review: a piece shorter than a segment can be goes from a curve, and the vertex left
/// carries the next piece's bulge, not the dropped piece's. A 10×10 square whose right side is
/// a half circle out (bulge 1), reached through a stub backed off at a dead end or a line
/// 5e-10 mm long, has the half circle's area; a 5e-10 mm arc before a straight side leaves it
/// straight.
#[test]
fn a_dropped_short_piece_keeps_the_next_pieces_bulge() {
    let seg = |a: Vec2, b: Vec2, bulge: f64, seq: usize| Piece {
        seg: Segment { a, b, bulge },
        seq,
        certain: true,
    };
    let square = |right: Vec<Piece>| {
        let mut pieces = vec![seg(v(0.0, 0.0), v(10.0, 0.0), 0.0, 0)];
        pieces.extend(right);
        pieces.push(seg(v(10.0, 10.0), v(0.0, 10.0), 0.0, 10));
        pieces.push(seg(v(0.0, 10.0), v(0.0, 0.0), 0.0, 11));
        let out = stitch(pieces, &[]).unwrap();
        assert_eq!(out.len(), 1);
        out[0].signed_area().unwrap()
    };
    let half = 100.0 + 12.5 * m::PI;
    let stub = square(vec![
        seg(v(10.0, 0.0), v(10.0, -5e-7), 0.0, 1),
        seg(v(10.0 + 3e-10, 0.0), v(10.0, 10.0), 1.0, 2),
    ]);
    assert!(close(stub, half, 1e-6), "{stub}");
    let line = square(vec![
        seg(v(10.0, 0.0), v(10.0 + 5e-10, 0.0), 0.0, 1),
        seg(v(10.0 + 5e-10, 0.0), v(10.0, 10.0), 1.0, 2),
    ]);
    assert!(close(line, half, 1e-6), "{line}");
    let arc = square(vec![
        seg(v(10.0, 0.0), v(10.0, 5e-10), 0.5, 1),
        seg(v(10.0, 5e-10), v(10.0, 10.0), 0.0, 2),
    ]);
    assert!(close(arc, 100.0, 1e-6), "{arc}");
}

/// A deterministic stream of numbers in [0, 1).
fn stream(mut seed: u64) -> impl FnMut() -> f64 {
    move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 11) as f64 / (1u64 << 53) as f64
    }
}

/// Inputs that pinch or leave spurs, each with the offsets applied one after another: dumbbells
/// shrunk to their neck's half-width (a pinch) and just around it; edges made of runs of arcs a
/// few µm long and of about the tool's radius, shrunk and grown back by it (as the levels of
/// the corpus hemisphere); and random curves of lines and arcs opened by random distances. Every
/// input is turned and moved at random, which changes how it rounds.
fn pinched_cases() -> Vec<(Vec<Polyline>, Vec<f64>)> {
    let mut rnd = stream(0x5b1e_5b1e_2026_1206);
    let mut cases = Vec::new();
    let place = |pts: Vec<Vertex>, rnd: &mut dyn FnMut() -> f64| {
        let (a, o) = (
            2.0 * m::PI * rnd(),
            v(40.0 * rnd() - 20.0, 40.0 * rnd() - 20.0),
        );
        let (c, s) = (m::cos(a), m::sin(a));
        let moved: Vec<Vertex> = pts
            .into_iter()
            .map(|x| Vertex::arc(v(c * x.p.x - s * x.p.y, s * x.p.x + c * x.p.y) + o, x.bulge))
            .collect();
        Polyline::new(moved, true).ok()
    };
    // Dumbbells: two circles of radius r joined by a neck of half-width h.
    for _ in 0..60 {
        let (r, h, c) = (2.0 + 3.0 * rnd(), 0.1 + 0.8 * rnd(), 6.0 + 4.0 * rnd());
        let x = (r * r - h * h).sqrt();
        let sweep = 2.0 * m::PI - 2.0 * m::atan2(h, x);
        let pts = vec![
            Vertex::line(v(-c + x, -h)),
            Vertex::arc(v(c - x, -h), m::tan(sweep / 4.0)),
            Vertex::line(v(c - x, h)),
            Vertex::arc(v(-c + x, h), m::tan(sweep / 4.0)),
        ];
        let Some(l) = place(pts, &mut rnd) else {
            continue;
        };
        for d in [h, h * (1.0 + 1e-12), h * (1.0 - 1e-12), h + 1e-7, h - 1e-7] {
            cases.push((vec![l.clone()], vec![d, -d]));
        }
    }
    // Runs of short arcs of about the tool's radius between two lines, both ways round.
    for k in 0..80 {
        let mut pts = vec![Vertex::line(v(-10.0, -10.0))];
        let mut p = v(-6.0, -10.0);
        let mut dir = 0.0;
        for _ in 0..(2 + (rnd() * 12.0) as usize) {
            let rho = 3.5 + 0.2 * rnd();
            let scale = [1e-6, 3e-6, 1e-5, 3e-5, 1e-4][(rnd() * 5.0) as usize % 5];
            let len = scale * (0.5 + rnd());
            let sweep = if rnd() < 0.7 { 1.0 } else { -1.0 } * len / rho;
            pts.push(Vertex::arc(p, m::tan(sweep / 4.0)));
            let mid = dir + sweep / 2.0;
            let chord = 2.0 * rho * m::sin(sweep.abs() / 2.0);
            p = p + v(chord * m::cos(mid), chord * m::sin(mid));
            dir += sweep;
            if rnd() < 0.3 {
                pts.push(Vertex::line(p));
                p = p + v(1e-3 * rnd() * m::cos(dir), 1e-3 * rnd() * m::sin(dir));
            }
        }
        pts.push(Vertex::line(p));
        pts.push(Vertex::line(v(10.0, -10.0)));
        pts.push(Vertex::line(v(10.0, 10.0)));
        pts.push(Vertex::line(v(-10.0, 10.0)));
        if k % 2 == 1 {
            pts.reverse();
            // Reversed, each arc's bulge belongs to the vertex before it.
            let bulges: Vec<f64> = pts.iter().map(|x| -x.bulge).collect();
            let n = pts.len();
            for (i, x) in pts.iter_mut().enumerate() {
                x.bulge = bulges[(i + n - 1) % n];
            }
        }
        let Some(l) = place(pts, &mut rnd) else {
            continue;
        };
        cases.push((vec![l.clone()], vec![4.0, -4.0]));
        cases.push((vec![l], vec![-4.0, 4.0]));
    }
    // Random curves of lines and arcs, opened and closed by random distances.
    for _ in 0..80 {
        let n = 3 + (rnd() * 9.0) as usize;
        let pts: Vec<Vertex> = (0..n)
            .map(|i| {
                let t = 2.0 * m::PI * (i as f64 + 0.4 * rnd()) / n as f64;
                let r = 4.0 + 8.0 * rnd();
                Vertex::arc(v(r * m::cos(t), r * m::sin(t)), 0.6 * rnd() - 0.3)
            })
            .collect();
        let Some(l) = place(pts, &mut rnd) else {
            continue;
        };
        let d = 0.2 + 4.0 * rnd();
        cases.push((vec![l.clone()], vec![d, -d]));
        cases.push((vec![l], vec![-d, d]));
    }
    cases
}

/// Squares whose bottom side has a run of 4 to 11 arcs of radius 0.5–4, 5 µm each, all turning
/// one way, with an offset distance of 0.5–6 either way.
fn arc_run_cases() -> Vec<(Vec<Polyline>, Vec<f64>)> {
    let mut rnd = stream(0x1234_5678_9abc_def1);
    let mut cases = Vec::new();
    for _ in 0..3000 {
        let mut vs = vec![Vertex::line(v(0.0, 0.0))];
        let mut p = v(5.0, 0.0);
        let mut dir = 0.0;
        let k = 4 + (rnd() * 8.0) as usize;
        let sgn = if rnd() < 0.5 { -1.0 } else { 1.0 };
        for _ in 0..k {
            let r = 0.5 + 3.5 * rnd();
            let sw = sgn * 5e-6 / r;
            vs.push(Vertex::arc(p, m::tan(sw / 4.0)));
            let mid = dir + sw / 2.0;
            let chord = 2.0 * r * m::sin(sw.abs() / 2.0);
            p = p + v(chord * m::cos(mid), chord * m::sin(mid));
            dir += sw;
        }
        vs.push(Vertex::line(p));
        vs.push(Vertex::line(v(10.0, p.y + (10.0 - p.x) * m::tan(dir))));
        vs.push(Vertex::line(v(10.0, 10.0)));
        vs.push(Vertex::line(v(0.0, 10.0)));
        let d = (0.5 + 5.5 * rnd()) * if rnd() < 0.5 { -1.0 } else { 1.0 };
        if let Ok(l) = Polyline::new(vs, true) {
            cases.push((vec![l], vec![-d]));
        }
    }
    cases
}

/// Every case of [`pinched_cases`] and [`arc_run_cases`], one line per offset step: its loops'
/// areas, or the error. Run it in two checkouts and compare the lines to see where they differ:
/// `cargo test --release -p pathcraft-geom offset_cases_for_comparison -- --ignored --nocapture`.
#[test]
#[ignore = "prints results to compare with another checkout"]
fn offset_cases_for_comparison() {
    for (name, cases) in [("pinched", pinched_cases()), ("arc-run", arc_run_cases())] {
        for (case, (loops, dls)) in cases.into_iter().enumerate() {
            let mut cur = Some(loops);
            for (step, &dl) in dls.iter().enumerate() {
                let Some(l) = cur.take() else { break };
                match offset_loops(&l, dl, OffsetLimits::default()) {
                    Ok(r) => {
                        let mut a: Vec<f64> = r.iter().filter_map(Polyline::signed_area).collect();
                        a.sort_by(f64::total_cmp);
                        let valid = crate::regions_from_loops(&r).is_ok();
                        println!("CMP {name} {case} {step} ok {a:?}");
                        println!("VAL {name} {case} {step} {valid}");
                        cur = Some(r);
                    }
                    Err(e) => println!("CMP {name} {case} {step} err {e}"),
                }
            }
        }
    }
}

/// Every point sampled along `loops` (21 per segment) lies at `d` from the boundary of `r`,
/// within `tol`.
fn on_the_offset(r: &Region, loops: &[Polyline], d: f64, tol: f64) {
    for l in loops {
        for s in l.segments() {
            let sg = Seg::new(s);
            for t in 0..=20 {
                let p = sg.at(t as f64 / 20.0);
                let e = boundary_distance(r, p) - d;
                assert!(e.abs() <= tol, "{p:?}: {e:e}");
            }
        }
    }
}

/// The material a level of the corpus hemisphere left (stepover 0.15, step-down 0.5), shrunk
/// by the tool's radius and reduced to the four vertices that still failed to grow back by it:
/// a triangle whose acute corner carries an arc 3.9e-5 mm long of radius 3.9925, the trace of
/// the tool's circle. Grown by 4 it is inverted past its centre, at a corner where no cut
/// applies; the joins about its two ends meet where their circles cross. Main fails here too.
fn hemisphere_triangle(split: bool) -> Region {
    let a = v(8.57861124706669, 2.8118526119415566);
    let b = v(8.578627157327567, 2.8118171687720532);
    let bulge = -2.4326993732413343e-6;
    let mut vs = Vec::new();
    if split {
        // The same arc as two arcs in a row, meeting at its middle.
        let mid = Seg::new(Segment { a, b, bulge }).at(0.5);
        let half = m::tan(4.0 * m::atan(bulge) / 8.0);
        vs.push(Vertex::arc(a, half));
        vs.push(Vertex::arc(mid, half));
    } else {
        vs.push(Vertex::arc(a, bulge));
    }
    vs.push(Vertex::arc(b, -9.75887412130175e-8));
    vs.push(Vertex::line(v(13.492850328709782, -8.135741788104177)));
    vs.push(Vertex::line(v(24.440461114750356, -3.2214953528391934)));
    region(Polyline::new(vs, true).unwrap(), vec![])
}

/// The hemisphere triangle grows by the tool's radius: every point of the result at the
/// distance, the same with one inverted arc at the corner or two in a row.
#[test]
fn inverted_arcs_at_a_sharp_corner_join_where_their_end_circles_cross() {
    for split in [false, true] {
        let r = hemisphere_triangle(split);
        let grown = off(&r, 4.0);
        assert_eq!(grown.len(), 1, "split {split}");
        let loops: Vec<Polyline> = grown.iter().map(|g| g.outer().clone()).collect();
        // Within `STITCH_EPS`: stitching ends each piece where the next one starts, which may
        // be that far off, and an arc keeps its bulge (two arcs in a row leave the join about
        // the corner 7.8e-7 mm out).
        on_the_offset(&r, &loops, 4.0, STITCH_EPS);
        // The area the construction gives for the arc in one piece, less the step back it
        // leaves at the corner's join (a piece 4.45e-6 mm long that the next one runs back over,
        // `back_step`): dropping it moves the curve by 2e-10 mm on average along its 50 mm, and
        // the area by 1.07e-8 mm². Split, within what stitching may move the curve
        // (`STITCH_EPS` along its 50 mm).
        let tol = if split { 50.0 * STITCH_EPS } else { 2e-8 };
        let area = total_area(&grown);
        assert!(
            close(area, 286.14749828909396, tol),
            "split {split}: {area}"
        );
    }
}

/// Where the circles of the distance about an inverted arc's ends cross, and an error where
/// numbers break the reason they always do (a chord of zero length, or one of twice the
/// distance or more).
#[test]
fn end_circles_cross_on_the_offset_side_or_not_at_all() {
    let (a, b) = (v(0.0, 0.0), v(1.0, 0.0));
    let h = (16.0f64 - 0.25).sqrt();
    let x = end_circles_cross(a, b, 4.0).unwrap();
    assert!((x - v(0.5, h)).length() < 1e-12);
    let x = end_circles_cross(a, b, -4.0).unwrap();
    assert!((x - v(0.5, -h)).length() < 1e-12);
    assert!(end_circles_cross(a, v(8.0, 0.0), 4.0).is_err());
    assert!(end_circles_cross(a, v(10.0, 0.0), 4.0).is_err());
    assert!(end_circles_cross(a, a, 4.0).is_err());
    // A distance whose square overflows still gives the crossing.
    let x = end_circles_cross(a, b, 1e200).unwrap();
    assert!((x.x - 0.5).abs() < 1e-12 && close(x.y, 1e200, 1e185));
}

/// A sliver hole the material of a level of the corpus hemisphere had (stepover 0.15, step-down
/// 0.5, z = -14.5; reduced to the four vertices that still failed). Grown by the tool's radius,
/// it kept a spur 1.15e-5 mm long that turned back twice, and shrinking the curve back failed.
/// Now it shrinks back to the hole it was.
#[test]
fn the_hemisphere_sliver_hole_grows_and_shrinks_back() {
    let hole = Polyline::new(
        vec![
            Vertex::line(v(4.33220895451158, 31.383556435611812)),
            Vertex::arc(
                v(4.436062839203392, 31.889897698788552),
                1.4552543773514945e-7,
            ),
            Vertex::arc(
                v(4.436063377230487, 31.889900321971464),
                2.900515521653175e-7,
            ),
            Vertex::arc(
                v(4.436813736004962, 31.89355876154885),
                -0.0014875858831980156,
            ),
        ],
        true,
    )
    .unwrap();
    let area = hole.signed_area().unwrap();
    let grown = offset_loops(&[hole], 4.0, OffsetLimits::default()).unwrap();
    assert_eq!(grown.len(), 1);
    let back = offset_loops(&grown, -4.0, OffsetLimits::default()).unwrap();
    assert_eq!(back.len(), 1);
    assert!(close(back[0].signed_area().unwrap(), area, 1e-12));
}

/// The cases of the comparison with main ([`offset_cases_for_comparison`]) that failed with
/// the offset before this change where main closed them (main, on an invalid curve it left one
/// step earlier): shrunk and grown back by the tool's radius over runs of short arcs, and one
/// square with a run of arcs, shrunk. Every step closes, into valid regions.
#[test]
fn the_cases_main_closed_close_into_valid_regions() {
    let pinched = pinched_cases();
    let runs = arc_run_cases();
    let picked = [336, 350, 355, 400, 411, 449]
        .iter()
        .map(|&k| (format!("pinched {k}"), pinched[k].clone()))
        .chain(std::iter::once((
            "arc-run 2978".to_owned(),
            runs[2978].clone(),
        )));
    for (name, (loops, dls)) in picked {
        let mut cur = loops;
        for &dl in &dls {
            cur = offset_loops(&cur, dl, OffsetLimits::default())
                .unwrap_or_else(|e| panic!("{name}, {dl}: {e}"));
            assert!(regions_from_loops(&cur).is_ok(), "{name}, {dl}");
        }
    }
}

/// The square (0, 0)–(10, 10) as pieces, with `extra` pieces leaving its bottom side at (5, 0)
/// and coming back there before the side goes on.
fn square_with(extra: &[Vec2]) -> Vec<Piece> {
    let mut chain = vec![piece(v(0.0, 0.0), v(5.0, 0.0), 0)];
    let mut at = v(5.0, 0.0);
    for (k, &p) in extra.iter().chain([v(5.0, 0.0)].iter()).enumerate() {
        chain.push(piece(at, p, 1 + k));
        at = p;
    }
    let n = chain.len();
    chain.push(piece(v(5.0, 0.0), v(10.0, 0.0), n));
    chain.push(piece(v(10.0, 0.0), v(10.0, 10.0), n + 1));
    chain.push(piece(v(10.0, 10.0), v(0.0, 10.0), n + 2));
    chain.push(piece(v(0.0, 10.0), v(0.0, 0.0), n + 3));
    chain
}

/// A spur that turns back more than once is dropped whole when it reaches no further than
/// `SPUR` (5e-4 mm), and the square keeps its area; one reaching just past it stays. A fold
/// that comes back onto the side it left is dropped too, and the side ends where it came back.
#[test]
fn spurs_within_the_bound_are_dropped_whole() {
    assert!(close(SPUR, 5e-4, 0.0));
    for reach in [1e-6, 1e-4, 0.99 * SPUR] {
        let zig = [v(5.0, reach), v(5.0, reach / 2.0), v(5.0, reach)];
        let out = without_spurs(square_with(&zig));
        assert_eq!(out.len(), 5, "{reach}");
        assert!(close(chain_area(&out), 100.0, 1e-9), "{reach}");
    }
    let far = square_with(&[v(5.0, 1.01 * SPUR)]);
    assert_eq!(without_spurs(far.clone()).len(), far.len());
    // Along the bottom side: on 1e-4 mm past (5, 0), back to (5 − 1e-4, 0), on again.
    let fold = vec![
        piece(v(0.0, 0.0), v(5.0, 0.0), 0),
        piece(v(5.0, 0.0), v(5.0001, 0.0), 1),
        piece(v(5.0001, 0.0), v(4.9999, 0.0), 2),
        piece(v(4.9999, 0.0), v(10.0, 0.0), 3),
        piece(v(10.0, 0.0), v(10.0, 10.0), 4),
        piece(v(10.0, 10.0), v(0.0, 10.0), 5),
        piece(v(0.0, 10.0), v(0.0, 0.0), 6),
    ];
    let out = without_spurs(fold);
    assert_eq!(out.len(), 5);
    assert!(close(chain_area(&out), 100.0, 1e-9));
}

/// A thin feature with an area is never a spur: a slot 1e-3 mm wide, and a tooth 8e-4 mm wide
/// within the reach of the bound.
#[test]
fn thin_features_with_an_area_are_kept() {
    let slot = square_with(&[v(5.0 - 5e-4, 4e-4), v(5.0 + 5e-4, 4e-4)]);
    assert_eq!(without_spurs(slot.clone()).len(), slot.len());
    let tooth = square_with(&[v(5.0 - 4e-4, 2e-4), v(5.0 + 4e-4, 2e-4)]);
    assert_eq!(without_spurs(tooth.clone()).len(), tooth.len());
}

/// The offsets of the comparison's cases ([`pinched_cases`], [`arc_run_cases`]) are valid
/// regions (no curve crosses or touches itself or another), step after step, or an error: one
/// stays known, a curve that crosses itself at a point between vertices. Main gives 1,096
/// offsets on these cases that are not valid regions, without an error. The list may only
/// shrink.
#[test]
fn offsets_of_the_comparison_cases_are_valid_regions() {
    let known = [("pinched", 358, 0)];
    let mut invalid = Vec::new();
    for (name, cases) in [("pinched", pinched_cases()), ("arc-run", arc_run_cases())] {
        for (case, (loops, dls)) in cases.into_iter().enumerate() {
            let mut cur = loops;
            for (step, &dl) in dls.iter().enumerate() {
                let Ok(r) = offset_loops(&cur, dl, OffsetLimits::default()) else {
                    break;
                };
                if regions_from_loops(&r).is_err() {
                    invalid.push((name, case, step));
                }
                cur = r;
            }
        }
    }
    for i in &invalid {
        assert!(known.contains(i), "{i:?} is not a valid region");
    }
}

/// The square (0, 0)–(10, 10) as pieces, with a spike up from (5, 0): `k` pieces up the line
/// x = 5 − w/2 to `len` mm, and `k` back down x = 5 + w/2 (0 for a spike that runs back on
/// itself).
fn square_with_spike(len: f64, k: usize, w: f64) -> Vec<Piece> {
    let mut chain = vec![piece(v(0.0, 0.0), v(5.0, 0.0), 0)];
    let up = |j: usize| v(5.0 - w / 2.0, len * j as f64 / k as f64);
    let down = |j: usize| v(5.0 + w / 2.0, len * j as f64 / k as f64);
    let mut at = v(5.0, 0.0);
    for j in 1..=k {
        chain.push(piece(at, up(j), chain.len()));
        at = up(j);
    }
    for j in (0..k).rev() {
        let next = if j == 0 { v(5.0, 0.0) } else { down(j) };
        chain.push(piece(at, next, chain.len()));
        at = next;
    }
    for (a, b) in [
        (v(5.0, 0.0), v(10.0, 0.0)),
        (v(10.0, 0.0), v(10.0, 10.0)),
        (v(10.0, 10.0), v(0.0, 10.0)),
        (v(0.0, 10.0), v(0.0, 0.0)),
    ] {
        chain.push(piece(a, b, chain.len()));
    }
    chain
}

/// Re-review: what spurs drop about one place stays within `SPUR` of one point, run after run.
/// A zero-area sliver 1 mm long made of 2e-4 mm pieces (1e-12 to 2e-9 mm wide), a spike 0.05 mm
/// long in 400 pieces, and one just past the bound are not worn away run by run until nothing is
/// left: a spike goes whole or not at all, and one that stays runs back along itself, so the
/// curve is an error, never left as it is. A spike within the bound in many pieces still goes,
/// and the square keeps its area.
#[test]
fn spikes_past_the_bound_are_reported_not_worn_away() {
    for w in [1e-12, 1e-10, 2e-9] {
        let sliver = square_with_spike(1.0, 5000, w);
        assert!(
            matches!(stitch(sliver, &[]), Err(GeomError::OffsetFailed { .. })),
            "{w}"
        );
    }
    for (len, k) in [(0.05, 400), (1.1 * SPUR, 55)] {
        assert!(
            matches!(
                stitch(square_with_spike(len, k, 0.0), &[]),
                Err(GeomError::OffsetFailed { .. })
            ),
            "{len}"
        );
    }
    let within = stitch(square_with_spike(0.9 * SPUR, 40, 0.0), &[]).unwrap();
    assert_eq!(within.len(), 1);
    assert!(close(within[0].signed_area().unwrap(), 100.0, 1e-9));
}

/// The region of `pts` (x, y, bulge) shrunk by `d` and grown back by `d`: the areas of both.
fn opening(pts: &[(f64, f64, f64)], d: f64) -> (f64, f64) {
    let outer = Polyline::new(
        pts.iter()
            .map(|&(x, y, b)| Vertex::arc(v(x, y), b))
            .collect(),
        true,
    )
    .unwrap();
    let r = region(outer, vec![]);
    let shrunk = off(&r, -d);
    assert!(!shrunk.is_empty());
    let grown: Vec<Region> = shrunk.iter().flat_map(|s| off(s, d)).collect();
    (total_area(&shrunk), total_area(&grown))
}

/// A differential check of shrinking then growing back by the tool's radius (about 4), on
/// polygons whose corners carry runs of arcs of radius 3.5 to 3.7, 1e-6 to 1e-4 mm long (the
/// pattern of the corpus hemisphere's levels), reduced to the vertices that still failed. Every
/// arc of the run is inverted past its centre, and the run sits at a corner the offset opens a
/// gap at, so no corner cut spans it and its raw offsets stay for the distance test. They left a
/// needle 6.3 µm long; `without_needles` cut its 1.9 µm tip, and the 4.4 µm left (past the
/// bound) was a step back along the side, which growing the shrunk region could not close
/// ("offsetting failed to close a curve near (5.49, 7.60)"). Before the needle rules the whole
/// polygon grew back, through the whole needle (main succeeded where they failed). The step
/// goes; the areas are those of the region without it.
#[test]
fn a_needle_cut_part_of_the_way_leaves_no_step_back() {
    let pts = [
        (10.38010893662967, 7.007968768829453, 0.0),
        (5.491846621794642, 7.6018543557274, 2.370664742046894e-6),
        (5.491812917649025, 7.60185867330346, 5.29453386783975e-6),
        (5.491737644208746, 7.60186831482577, 1.017418093849068e-7),
        (5.491736197723222, 7.601868500085379, 6.285641143465276e-7),
        (5.491727261288258, 7.601869644612043, 5.941122198305526e-6),
        (5.491641796091005, 7.601880589344314, 8.944665653523277e-7),
        (
            0.27137774725795344,
            10.80646330253858,
            1.9023363517350004e-7,
        ),
        (0.5708836719515511, -7.197752643194331, 0.0),
        (9.23257780719102, -6.798080782282988, 0.0),
    ];
    let (shrunk, grown) = opening(&pts, 3.7871645248100645);
    assert!(close(shrunk, 12.588318694449876, 1e-9), "{shrunk}");
    assert!(close(grown, 124.983745453, 1e-6), "{grown}");
    // An opening never adds to the region (its area is 143.711).
    assert!(grown < 143.711);
}

/// The same check, a case where the shrunk region (before the needle rules: an empty offset,
/// silently) carried a step back 5.4 µm long after the bounded needle cut, between a side and a
/// run of inverted arcs ("offsetting failed to close a curve near (2.35, -9.46)").
#[test]
fn a_step_back_after_a_run_of_inverted_arcs_goes() {
    let pts = [
        (-3.9641800997946492, 6.045074379992266, 0.0),
        (-3.5977890257637837, -12.231599621147232, 0.0),
        (2.3535983761831485, -9.455971707005693, 5.392538693956582e-6),
        (
            2.3536737070168976,
            -9.455950477980275,
            2.1267532002190413e-7,
        ),
        (2.353679575199662, -9.455948824190692, 5.527225846354812e-7),
        (2.353689574746486, -9.455946006062673, 1.5407155104714675e-6),
        (
            2.3537110975928464,
            -9.455939940269301,
            3.5856548448028393e-6,
        ),
        (2.3537611868369677, -9.455925823040989, 2.853296535998342e-7),
        (2.353765172696206, -9.455924699627083, 0.0),
        (7.498794783631651, -10.128651320823055, 0.0),
        (11.118450372186457, -6.174252465046934, 0.0),
    ];
    let (shrunk, grown) = opening(&pts, 4.0);
    assert!(close(shrunk, 5.882026060097153, 1e-9), "{shrunk}");
    assert!(close(grown, 106.201233151, 1e-6), "{grown}");
    assert!(grown < 144.584);
}

/// The 20×10 rectangle as pieces, its bottom side running to (10, 0), back by `back` mm along
/// itself (`bulge`, its end 1e-9 off the side), and on from there to (20, 0).
fn rectangle_with_step(back: f64, bulge: f64) -> Vec<Piece> {
    let end = v(10.0 - back, 1e-9);
    vec![
        piece(v(0.0, 0.0), v(10.0, 0.0), 0),
        Piece {
            seg: Segment {
                a: v(10.0, 0.0),
                b: end,
                bulge,
            },
            seq: 1,
            certain: true,
        },
        piece(end, v(20.0, 0.0), 2),
        piece(v(20.0, 0.0), v(20.0, 10.0), 3),
        piece(v(20.0, 10.0), v(0.0, 10.0), 4),
        piece(v(0.0, 10.0), v(0.0, 0.0), 5),
    ]
}

/// A step back goes whatever its length: the side before it ends where the next piece starts,
/// and the curve covers the same points. One that bulges off the side (its middle more than 2·`STITCH_EPS`
/// away) stays, and so does a needle past the bound that the next piece does not run over.
#[test]
fn a_step_back_goes_whatever_its_length() {
    for back in [1.5 * NEEDLE, 1e-5, 1e-3, 1.0] {
        let out = without_needles(rectangle_with_step(back, 0.0));
        assert_eq!(out.len(), 5, "{back}");
        assert!(
            (out[0].seg.b - v(10.0 - back, 1e-9)).length() <= 1e-12,
            "{back}: {:?}",
            out[0]
        );
        assert!(close(chain_area(&out), 200.0, 1e-6), "{back}");
    }
    // The piece after the step starting 5e-7 from where the step ended: the side before it ends
    // where that piece starts, so the curve keeps its vertex.
    let mut gap = rectangle_with_step(1e-3, 0.0);
    let start = v(10.0 - 1e-3 + 5e-7, 0.0);
    gap[2].seg.a = start;
    let out = without_needles(gap);
    assert_eq!(out.len(), 5);
    assert_eq!(out[0].seg.b, start);
    // A 1 mm arc whose middle lies 0.01 mm off the side.
    let bulged = rectangle_with_step(1.0, 0.02);
    assert_eq!(without_needles(bulged.clone()).len(), bulged.len());
    let long = square_with_needle(2.0 * NEEDLE);
    assert_eq!(without_needles(long.clone()).len(), long.len());
}

/// The piece before a step ends where the step ended, on its own circle: a part of an arc, a
/// part past a half turn of a longer arc, and a line where the step ended within rounding
/// before the piece's start (not the rest of the circle).
#[test]
fn a_piece_cut_short_keeps_its_circle() {
    // A quarter circle of radius 1 about the origin, cut at 30°.
    let quarter = Segment {
        a: v(1.0, 0.0),
        b: v(0.0, 1.0),
        bulge: m::tan(m::PI / 8.0),
    };
    let to = v(m::cos(m::PI / 6.0), m::sin(m::PI / 6.0));
    let cut = ending_at(quarter, to);
    assert!(close(cut.bulge, m::tan(m::PI / 24.0), 1e-12), "{cut:?}");
    // Three quarters of the circle, clockwise, cut after 200°.
    let most = Segment {
        a: v(1.0, 0.0),
        b: v(0.0, 1.0),
        bulge: -m::tan(3.0 * m::PI / 8.0),
    };
    let ang = -200f64.to_radians();
    let cut = ending_at(most, v(m::cos(ang), m::sin(ang)));
    assert!(close(cut.bulge, m::tan(ang / 4.0), 1e-12), "{cut:?}");
    // 1e-9 before the quarter's start.
    let cut = ending_at(quarter, v(1.0, -1e-9));
    assert_eq!(cut.bulge, 0.0);
    // A half circle, counter-clockwise, run on 1e-9 rad past its end (where the angle to the
    // point flips sign): still a half circle, not a line.
    let half = Segment {
        a: v(1.0, 0.0),
        b: v(-1.0, 0.0),
        bulge: 1.0,
    };
    let past = m::PI + 1e-9;
    let cut = ending_at(half, v(m::cos(past), m::sin(past)));
    assert!(close(cut.bulge, m::tan(past / 4.0), 1e-12), "{cut:?}");
}

/// A differential check against main of shrinking by 4 and growing back, reduced to the vertices
/// that still failed: a run of two arcs 6e-6 mm long at a corner. Shrunk, the corner's join to
/// the crossing of their end circles ended 9.6e-8 mm short of where the next piece started (a
/// bridge left out between them), and kept its bulge on the longer chord: its radius came out
/// 1.5e-5 under the distance, and growing back by 4 took it for an arc inverted past its
/// centre and failed to close the curve near (-7.29, 3.63). The join runs to the next piece on
/// its own circle; the areas are main's.
#[test]
fn an_arc_cut_short_by_a_bridge_keeps_its_radius() {
    let pts = [
        (0.7255555204755806, 12.003000429705413, 0.0),
        (-5.240573592074243, 9.631789495460266, 0.0),
        (-7.293875873385344, 3.631626392293674, 4.031358830864006e-7),
        (
            -7.293877815012347,
            3.6316208322526773,
            1.3861558489722592e-7,
        ),
        (-7.293878482625772, 3.631618920468937, 0.0),
        (-8.718588935325545, 1.1898806481447204, 0.0),
        (3.6130234171625335, -8.783905645021555, 0.0),
    ];
    let (shrunk, grown) = opening(&pts, 4.0);
    assert!(close(shrunk, 3.925098004134971, 1e-9), "{shrunk}");
    assert!(close(grown, 97.395361032, 1e-6), "{grown}");
    // Every arc of the shrunk region has the radius its piece had: the joins about the
    // corner are circles of the distance.
    let outer = Polyline::new(
        pts.iter()
            .map(|&(x, y, b)| Vertex::arc(v(x, y), b))
            .collect(),
        true,
    )
    .unwrap();
    for r in off(&region(outer, vec![]), -4.0) {
        for s in r.outer().segments() {
            if let Some(g) = s.arc() {
                assert!(
                    (g.radius - 4.0).abs() <= 1e-9 || (g.radius - 4.0).abs() > 1e-3,
                    "{s:?}: radius {}",
                    g.radius
                );
            }
        }
    }
}

/// Comparison case pinched 407, grown back by 4 after shrinking by 4: the grown curve kept a
/// spur 2.3e-4 mm long enclosing 2.4e-13 mm² (its sides part by rounding), past the old area
/// rule of ROUNDING per mm, and crossed itself near (-4.7967, -22.7377); it came back as a
/// region without an error. Within `SPUR_WIDTH` it goes, and the result is a valid region; a
/// spike that stays is an error (`spike_tip`).
#[test]
fn a_spur_whose_sides_part_by_rounding_goes() {
    let (loops, dls) = pinched_cases().into_iter().nth(407).unwrap();
    let mut cur = loops;
    for &dl in &dls[..2] {
        cur = offset_loops(&cur, dl, OffsetLimits::default()).unwrap();
        assert!(regions_from_loops(&cur).is_ok(), "{dl}");
    }
}
