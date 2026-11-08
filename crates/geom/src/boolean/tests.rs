use super::*;
use crate::m;
use crate::regions_from_loops;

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

fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Region {
    Region::new(poly(&[(x0, y0), (x1, y0), (x1, y1), (x0, y1)]), vec![]).unwrap()
}

fn circle_curve(c: Vec2, r: f64) -> Polyline {
    Polyline::new(
        vec![
            Vertex::arc(c + v(r, 0.0), 1.0),
            Vertex::arc(c - v(r, 0.0), 1.0),
        ],
        true,
    )
    .unwrap()
}

fn disc(c: Vec2, r: f64) -> Region {
    Region::new(circle_curve(c, r), vec![]).unwrap()
}

/// The points within `r` of the segment from `a` to `b`: two lines and two half circles.
fn capsule(a: Vec2, b: Vec2, r: f64) -> Region {
    let d = b - a;
    let n = d.perp() * (r / d.length());
    Region::new(
        Polyline::new(
            vec![
                Vertex::line(a - n),
                Vertex::arc(b - n, 1.0),
                Vertex::line(b + n),
                Vertex::arc(a + n, 1.0),
            ],
            true,
        )
        .unwrap(),
        vec![],
    )
    .unwrap()
}

fn diff(a: &[Region], b: &[Region]) -> Vec<Region> {
    difference(a, b, OffsetLimits::default()).unwrap()
}

fn area(rs: &[Region]) -> f64 {
    rs.iter().map(Region::area).sum()
}

fn inside(rs: &[Region], p: Vec2) -> bool {
    rs.iter().any(|r| r.contains(p))
}

/// Shortest distance from `p` to the boundaries of `rs`.
fn boundary_distance(rs: &[Region], p: Vec2) -> f64 {
    rs.iter()
        .flat_map(|r| std::iter::once(r.outer()).chain(r.holes()))
        .flat_map(|b| b.segments())
        .map(|s| Seg::new(s).distance(p))
        .fold(f64::INFINITY, f64::min)
}

/// The result agrees with the definition (in `a`, not in `b`) on a grid of points away from
/// both boundaries.
fn check_definition(a: &[Region], b: &[Region], res: &[Region], lo: Vec2, hi: Vec2, n: usize) {
    let mut checked = 0;
    for i in 0..n {
        for j in 0..n {
            let p = v(
                lo.x + (hi.x - lo.x) * (i as f64 + 0.37) / n as f64,
                lo.y + (hi.y - lo.y) * (j as f64 + 0.61) / n as f64,
            );
            if boundary_distance(a, p) < 1e-4 || boundary_distance(b, p) < 1e-4 {
                continue;
            }
            let expect = inside(a, p) && !inside(b, p);
            assert_eq!(inside(res, p), expect, "at {p}");
            checked += 1;
        }
    }
    assert!(checked > n * n / 2, "{checked}");
}

#[test]
fn overlapping_squares() {
    let a = [rect(0.0, 0.0, 10.0, 10.0)];
    let b = [rect(5.0, 5.0, 15.0, 15.0)];
    let r = diff(&a, &b);
    assert_eq!(r.len(), 1);
    assert!((area(&r) - 75.0).abs() < 1e-12, "{}", area(&r));
    check_definition(&a, &b, &r, v(-1.0, -1.0), v(16.0, 16.0), 40);
}

#[test]
fn inside_outside_and_disjoint() {
    let a = [rect(0.0, 0.0, 10.0, 10.0)];
    // B inside A: a hole.
    let r = diff(&a, &[rect(2.0, 2.0, 4.0, 4.0)]);
    assert_eq!(r.len(), 1);
    assert_eq!(r[0].holes().len(), 1);
    assert!((area(&r) - 96.0).abs() < 1e-12);
    // A inside B: nothing.
    assert!(diff(&a, &[rect(-1.0, -1.0, 11.0, 11.0)]).is_empty());
    // Disjoint, and nothing to subtract: A unchanged.
    assert_eq!(diff(&a, &[rect(20.0, 0.0, 30.0, 10.0)]), a.to_vec());
    assert_eq!(diff(&a, &[]), a.to_vec());
    assert!(diff(&[], &a).is_empty());
}

#[test]
fn coincident_edges() {
    let a = [rect(0.0, 0.0, 10.0, 10.0)];
    // Sharing an edge from the other side: A unchanged in area.
    let r = diff(&a, &[rect(10.0, 2.0, 20.0, 8.0)]);
    assert!((area(&r) - 100.0).abs() < 1e-12, "{}", area(&r));
    // The same square: nothing left.
    assert!(diff(&a, &a).is_empty());
    // Sharing part of an edge from the same side: a notch.
    let b = [rect(4.0, 0.0, 6.0, 3.0)];
    let r = diff(&a, &b);
    assert_eq!(r.len(), 1);
    assert!(r[0].holes().is_empty());
    assert!((area(&r) - 94.0).abs() < 1e-12);
    check_definition(&a, &b, &r, v(-1.0, -1.0), v(11.0, 11.0), 40);
    // A strip across: two pieces.
    let b = [rect(4.0, -1.0, 6.0, 11.0)];
    let r = diff(&a, &b);
    assert_eq!(r.len(), 2);
    assert!((area(&r) - 80.0).abs() < 1e-12);
}

#[test]
fn arcs_stay_arcs() {
    let a = [rect(0.0, 0.0, 10.0, 10.0)];
    // A quarter disc out of a corner.
    let r = diff(&a, &[disc(v(10.0, 10.0), 4.0)]);
    assert_eq!(r.len(), 1);
    assert!(
        (area(&r) - (100.0 - 4.0 * m::PI)).abs() < 1e-9,
        "{}",
        area(&r)
    );
    assert!(r[0].outer().segments().any(|s| s.is_arc()));
    // A disc minus a disc of the same circle offset: a crescent, area by the lens formula.
    let (r1, d) = (3.0, 2.0);
    let lens = 2.0 * r1 * r1 * m::acos(d / (2.0 * r1)) - d / 2.0 * (4.0 * r1 * r1 - d * d).sqrt();
    let a = [disc(v(0.0, 0.0), r1)];
    let b = [disc(v(d, 0.0), r1)];
    let r = diff(&a, &b);
    assert!(
        (area(&r) - (m::PI * r1 * r1 - lens)).abs() < 1e-9,
        "{}",
        area(&r)
    );
    check_definition(&a, &b, &r, v(-4.0, -4.0), v(6.0, 4.0), 40);
    // Concentric discs: an annulus; the same disc: nothing.
    let r = diff(&a, &[disc(v(0.0, 0.0), 1.0)]);
    assert!((area(&r) - 8.0 * m::PI).abs() < 1e-9);
    assert!(diff(&a, &a).is_empty());
}

/// A tool's swept capsules taken one after another out of a plate, through straight runs, a
/// right-angle turn, a reversal and a slot across: every junction has the next capsule's end
/// circle on the previous one's, and the result matches the definition.
#[test]
fn capsules_in_a_row() {
    let r = 2.0;
    let path = [
        v(-5.0, 5.0),
        v(10.0, 5.0),
        v(20.0, 5.0),
        v(20.0, 15.0),
        v(12.0, 15.0),
        v(16.0, 15.0),
        v(16.0, 25.0),
        v(16.0, 35.0),
    ];
    let plate = [rect(0.0, 0.0, 30.0, 30.0)];
    let mut material = plate.to_vec();
    let mut swept: Vec<Region> = Vec::new();
    for w in path.windows(2) {
        let c = capsule(w[0], w[1], r);
        material = diff(&material, std::slice::from_ref(&c));
        swept.push(c);
    }
    check_definition(&plate, &swept, &material, v(-1.0, -1.0), v(31.0, 31.0), 120);
    // The slot from (16, 15) up through the top edge splits the plate's upper part off.
    assert!(material.len() >= 2, "{}", material.len());
}

/// A region tangent to the subtracted one along a whole edge from the same side (a tool
/// running exactly along a wall): the wall goes, the rest stays.
#[test]
fn tangent_capsule_along_a_wall() {
    let a = [rect(0.0, 0.0, 30.0, 10.0)];
    let b = [capsule(v(5.0, 2.0), v(25.0, 2.0), 2.0)];
    let r = diff(&a, &b);
    // The strip 0 ≤ y ≤ 4 and both half-disc caps lie in the plate.
    let removed = 20.0 * 4.0 + m::PI * 4.0;
    assert!((area(&r) - (300.0 - removed)).abs() < 1e-9, "{}", area(&r));
    check_definition(&a, &b, &r, v(-1.0, -1.0), v(31.0, 11.0), 60);
}

/// Random regions with arcs and holes minus random discs and capsules match the definition.
#[test]
fn random_differences_match_the_definition() {
    let mut seed = 0x0dd5_eed5_2026_1107u64;
    let mut rnd = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 11) as f64 / (1u64 << 53) as f64
    };
    let mut cases = 0;
    for case in 0..60 {
        let n = 3 + (rnd() * 7.0) as usize;
        let verts: Vec<Vertex> = (0..n)
            .map(|i| {
                let t = 2.0 * m::PI * (i as f64 + 0.4 * rnd()) / n as f64;
                let r = 8.0 + 6.0 * rnd();
                Vertex::arc(v(r * m::cos(t), r * m::sin(t)), 0.5 * rnd() - 0.25)
            })
            .collect();
        let mut loops = vec![Polyline::new(verts, true).unwrap()];
        if case % 2 == 0 {
            loops.push(circle_curve(v(rnd() - 0.5, rnd() - 0.5), 1.0 + 2.0 * rnd()));
        }
        let Ok(a) = regions_from_loops(&loops) else {
            continue;
        };
        let p = v(24.0 * rnd() - 12.0, 24.0 * rnd() - 12.0);
        let b = if case % 3 == 0 {
            vec![disc(p, 1.0 + 5.0 * rnd())]
        } else {
            let q = v(24.0 * rnd() - 12.0, 24.0 * rnd() - 12.0);
            vec![capsule(p, q, 0.5 + 3.0 * rnd())]
        };
        let res = difference(&a, &b, OffsetLimits::default())
            .unwrap_or_else(|e| panic!("case {case}: {e}\n{a:?}\n{b:?}"));
        check_definition(&a, &b, &res, v(-15.0, -15.0), v(15.0, 15.0), 50);
        cases += 1;
    }
    assert!(cases > 40, "{cases}");
}

#[test]
fn limits() {
    let a = [rect(0.0, 0.0, 10.0, 10.0)];
    let b = [rect(5.0, 5.0, 15.0, 15.0)];
    let few = OffsetLimits {
        max_segments: 5,
        max_intersections: 100,
    };
    assert_eq!(
        difference(&a, &b, few),
        Err(GeomError::TooComplex { limit: 5 })
    );
    let no_points = OffsetLimits {
        max_segments: 100,
        max_intersections: 1,
    };
    assert_eq!(
        difference(&a, &b, no_points),
        Err(GeomError::TooComplex { limit: 1 })
    );
}

/// Random tool paths on a coarse lattice with a radius of one lattice step: capsules that touch
/// tangentially, share end circles and run along each other's sides, taken out one by one.
#[test]
fn lattice_paths_with_touching_capsules() {
    let mut seed = 0x1a77_1ce5_0000_0001u64;
    let mut rnd = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 11) as f64 / (1u64 << 53) as f64
    };
    let plate = [rect(0.0, 0.0, 20.0, 20.0)];
    for case in 0..30 {
        let mut p = v(2.0 * (rnd() * 10.0).floor(), 2.0 * (rnd() * 10.0).floor());
        let mut material = plate.to_vec();
        let mut swept = Vec::new();
        for _ in 0..12 {
            let step = 2.0 * (1.0 + (rnd() * 3.0).floor());
            let q = match (rnd() * 4.0) as usize {
                0 => p + v(step, 0.0),
                1 => p - v(step, 0.0),
                2 => p + v(0.0, step),
                _ => p - v(0.0, step),
            };
            let c = capsule(p, q, 1.0);
            material = difference(&material, std::slice::from_ref(&c), OffsetLimits::default())
                .unwrap_or_else(|e| panic!("case {case}: {e}"));
            swept.push(c);
            p = q;
        }
        check_definition(&plate, &swept, &material, v(-1.0, -1.0), v(21.0, 21.0), 60);
    }
}
