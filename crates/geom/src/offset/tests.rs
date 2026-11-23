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
