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

/// A tiny move after a full circle (`geom::difference` failed here): a pocket's material with
/// a cut whose boundary has an arc of the tool's circle around the move's start, minus the
/// move's band 3 µm long. The band's side starts tangent to that arc and leaves it by less than
/// 1.5 nm along the band; it was taken for a piece of the arc, so the curve could not close.
#[test]
fn a_short_band_starting_on_the_circle_cut_before_it() {
    let cut = Polyline::new(
        vec![
            Vertex::line(v(49.79900000000001, 7.200999999999999)),
            Vertex::arc(
                v(46.04111547588215, 7.200999999999999),
                -0.04026927720828002,
            ),
            Vertex::line(v(45.56022865521765, 7.23979283640756)),
            Vertex::arc(
                v(43.784840694573795, 7.528107913561536),
                -0.7672442700339086,
            ),
            Vertex::line(v(43.201, 13.294017435389957)),
            Vertex::arc(v(43.201, 27.999999999999986), 0.02216393293553114),
            Vertex::arc(
                v(43.172728433572615, 28.637469856713935),
                0.02216393293553114,
            ),
            Vertex::arc(
                v(43.08813572608836, 29.269934222135102),
                -0.4671447702329827,
            ),
            Vertex::line(v(46.04111547588215, 32.799)),
            Vertex::arc(v(49.799, 32.79900000000001), -0.41421356237309576),
            Vertex::line(v(52.79900000000001, 29.79899989676173)),
            Vertex::arc(
                v(52.79900000000001, 10.200999999999999),
                -0.41421356237309503,
            ),
        ],
        true,
    )
    .unwrap();
    let a = [Region::new(
        poly(&[(0.0, 0.0), (60.0, 0.0), (60.0, 40.0), (0.0, 40.0)]),
        vec![
            poly(&[(20.0, 28.0), (36.0, 28.0), (36.0, 12.0), (20.0, 12.0)]),
            cut,
        ],
    )
    .unwrap()];
    // The arc from (43.78, 7.53) to (43.20, 13.29) is the circle of radius 3 around `start`.
    let start = v(44.2657275152383, 10.489315077153975);
    let b = [capsule(
        start,
        v(44.265263932341064, 10.48646042417282),
        3.0,
    )];
    let r = diff(&a, &b);
    let removed = area(&a) - area(&r);
    // The band reaches 3 µm past the circle: a crescent of about 2·r·3 µm.
    assert!(removed > 0.0 && removed < 0.02, "{removed}");
    check_definition(&a, &b, &r, v(40.0, 6.0), v(48.0, 15.0), 60);
    assert_identities(&a, &b, "short band");
}

/// The band a disc of radius `d` sweeps along the counter-clockwise arc of radius `rho >= d`
/// around `c` from angle `t0` to `t1` (less than a half turn): the outer arc, the end's half
/// circle, the inner arc back (a point when `rho == d`) and the start's half circle.
fn arc_band(c: Vec2, rho: f64, t0: f64, t1: f64, d: f64) -> Region {
    let u = |t: f64| v(m::cos(t), m::sin(t));
    let bulge = m::tan((t1 - t0) / 4.0);
    let mut verts = vec![
        Vertex::arc(c + u(t0) * (rho + d), bulge),
        Vertex::arc(c + u(t1) * (rho + d), 1.0),
    ];
    if rho - d > 1e-9 {
        verts.push(Vertex::arc(c + u(t1) * (rho - d), -bulge));
        verts.push(Vertex::arc(c + u(t0) * (rho - d), 1.0));
    } else {
        verts.push(Vertex::arc(c, 1.0));
    }
    Region::new(Polyline::new(verts, true).unwrap(), vec![]).unwrap()
}

/// The band a disc of radius `d` sweeps along the segment `s` (a capsule, an arc band, or the
/// disc for a move without length).
fn band(s: crate::Segment, d: f64) -> Region {
    if (s.b - s.a).length() < 1e-9 {
        return disc(s.a, d);
    }
    match s.arc() {
        None => capsule(s.a, s.b, d),
        Some(g) => {
            // The same band either way along the arc: take it counter-clockwise.
            let (a, sweep) = if g.sweep > 0.0 {
                (s.a, g.sweep)
            } else {
                (s.b, -g.sweep)
            };
            let ra = a - g.center;
            let t0 = m::atan2(ra.y, ra.x);
            arc_band(g.center, g.radius, t0, t0 + sweep, d)
        }
    }
}

/// `a ∖ b` and `b ∖ a` succeed, and with the intersections `a ∖ (a ∖ b)` and `b ∖ (b ∖ a)`
/// (whose operands touch along every boundary they share) the areas add up:
/// |A ∖ B| + |A ∩ B| = |A|, |B ∖ A| + |A ∩ B| = |B|, and both intersections agree. Returns
/// `a ∖ b`.
fn assert_identities(a: &[Region], b: &[Region], what: &str) -> Vec<Region> {
    let lim = OffsetLimits::default();
    let ok = |r: Result<Vec<Region>, GeomError>, op: &str| {
        r.unwrap_or_else(|e| panic!("{what}: {op}: {e}\na = {a:?}\nb = {b:?}"))
    };
    let a_b = ok(difference(a, b, lim), "a - b");
    let a_and_b = ok(difference(a, &a_b, lim), "a - (a - b)");
    let b_a = ok(difference(b, a, lim), "b - a");
    let b_and_a = ok(difference(b, &b_a, lim), "b - (b - a)");
    let tol = 1e-6 * (1.0 + area(a) + area(b));
    let close = |x: f64, y: f64, rule: &str| {
        assert!((x - y).abs() <= tol, "{what}: {rule}: {x} vs {y}");
    };
    close(
        area(&a_b) + area(&a_and_b),
        area(a),
        "|A - B| + |A & B| = |A|",
    );
    close(
        area(&b_a) + area(&b_and_a),
        area(b),
        "|B - A| + |A & B| = |B|",
    );
    close(area(&a_and_b), area(&b_and_a), "A & B both ways");
    a_b
}

/// `r` moved by `d`.
fn translated(r: &Region, d: Vec2) -> Region {
    Region::new(
        r.outer().translated(d).unwrap(),
        r.holes().iter().map(|h| h.translated(d).unwrap()).collect(),
    )
    .unwrap()
}

/// The four-centre oval of half width `w` and half height `h` around the origin, with end arcs
/// of radius `r1` (r1 < h < w): the curve (counter-clockwise), the centres of its right and
/// left arcs (radius r1) and of its top and bottom arcs (radius r2 > h), and the four points
/// where the arcs join, tangent: right-top, left-top, right-bottom, left-bottom.
fn oval(w: f64, h: f64, r1: f64) -> (Polyline, [Vec2; 4], [Vec2; 4]) {
    // The top arc's centre (0, h − r2) lies r2 − r1 from the right arc's (w − r1, 0).
    let r2 = ((w - r1) * (w - r1) + h * h - r1 * r1) / (2.0 * (h - r1));
    let (right, left) = (v(w - r1, 0.0), v(r1 - w, 0.0));
    let (bottom_c, top_c) = (v(0.0, h - r2), v(0.0, r2 - h));
    // The right-top join: on the line from the top arc's centre (below) through the right one's.
    let d = right - bottom_c;
    let p = bottom_c + d * (r2 / d.length());
    let joins = [p, v(-p.x, p.y), v(p.x, -p.y), v(-p.x, -p.y)];
    let half = |c: Vec2, a: Vec2| {
        let u = a - c;
        m::atan2(u.y, u.x.abs())
    };
    let small = m::tan(half(right, p) * 2.0 / 4.0);
    let large = m::tan((m::PI / 2.0 - half(bottom_c, p)) * 2.0 / 4.0);
    let curve = Polyline::new(
        vec![
            Vertex::arc(v(p.x, -p.y), small),
            Vertex::arc(p, large),
            Vertex::arc(v(-p.x, p.y), small),
            Vertex::arc(v(-p.x, -p.y), large),
        ],
        true,
    )
    .unwrap();
    (curve, [right, left, bottom_c, top_c], joins)
}

/// `r` turned by `t` radians about the origin (bulges are unchanged by a rotation).
fn rotated(r: &Region, t: f64) -> Region {
    let (c, s) = (m::cos(t), m::sin(t));
    let turn = |p: &Polyline| {
        let verts = p
            .vertices()
            .iter()
            .map(|q| Vertex::arc(v(c * q.p.x - s * q.p.y, s * q.p.x + c * q.p.y), q.bulge))
            .collect();
        Polyline::new(verts, true).unwrap()
    };
    Region::new(turn(r.outer()), r.holes().iter().map(turn).collect()).unwrap()
}

fn xorshift(mut seed: u64) -> impl FnMut() -> f64 {
    move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 11) as f64 / (1u64 << 53) as f64
    }
}

/// Generated configurations whose boundaries touch: lattice rectangles sharing whole edges,
/// parts of edges and corners, from either side; discs tangent to a rectangle's edges from
/// inside and outside and in its corners; discs tangent to each other inside and outside, and
/// on the same circle; capsules whose sides lie on a rectangle's edges or whose caps share a
/// circle. Every case meets the area identities and matches the definition.
#[test]
fn touching_boundaries_keep_the_area_identities() {
    let mut rnd = xorshift(0x70c4_1e55_2026_1116);
    let mut lattice_rnd = xorshift(0x1a77_1ce0_2026_1116);
    let mut lattice = |n: f64| (lattice_rnd() * n).floor();
    let mut cases = 0;
    for case in 0..360 {
        let (a, b): (Vec<Region>, Vec<Region>) = match case % 6 {
            0 => {
                // Lattice rectangles (A possibly with a lattice hole).
                let (x0, y0) = (lattice(4.0), lattice(4.0));
                let (x1, y1) = (x0 + 2.0 + lattice(6.0), y0 + 2.0 + lattice(6.0));
                let a = if case % 2 == 0 && x1 - x0 >= 4.0 && y1 - y0 >= 4.0 {
                    let hole = poly(&[
                        (x0 + 1.0, y0 + 1.0),
                        (x0 + 1.0, y1 - 1.0),
                        (x1 - 1.0, y1 - 1.0),
                        (x1 - 1.0, y0 + 1.0),
                    ]);
                    regions_from_loops(&[rect(x0, y0, x1, y1).outer().clone(), hole]).unwrap()
                } else {
                    vec![rect(x0, y0, x1, y1)]
                };
                let (u0, w0) = (lattice(10.0), lattice(10.0));
                let b = rect(u0, w0, u0 + 1.0 + lattice(5.0), w0 + 1.0 + lattice(5.0));
                (a, vec![b])
            }
            1 => {
                // A disc tangent to edges of a 10 × 10 square, inside or outside, or in a
                // corner.
                let r = 0.5 + lattice(8.0) * 0.5;
                let side = if lattice(2.0) == 0.0 { r } else { -r };
                let x = r + lattice(10.0 - 2.0 * r + 1.0).min(10.0 - 2.0 * r);
                let c = match lattice(4.0) as usize {
                    0 => v(x, side),
                    1 => v(side, x),
                    2 => v(x, 10.0 - side),
                    _ => v(r, r),
                };
                (vec![rect(0.0, 0.0, 10.0, 10.0)], vec![disc(c, r)])
            }
            2 => {
                // Two discs tangent outside or inside, or a band starting on a disc's circle.
                let r1 = 1.0 + lattice(4.0);
                let r2 = 1.0 + lattice(4.0);
                let t = 2.0 * m::PI * lattice(16.0) / 16.0;
                let dir = v(m::cos(t), m::sin(t));
                let c1 = v(lattice(5.0), lattice(5.0));
                match lattice(4.0) as usize {
                    0 => (vec![disc(c1, r1)], vec![disc(c1 + dir * (r1 + r2), r2)]),
                    1 => {
                        let (big, small) = (r1.max(r2) + 1.0, r1.min(r2));
                        let inner = disc(c1 + dir * (big - small), small);
                        if lattice(2.0) == 0.0 {
                            (vec![disc(c1, big)], vec![inner])
                        } else {
                            (vec![inner], vec![disc(c1, big)])
                        }
                    }
                    2 => {
                        let len = 0.5 + lattice(3.0);
                        (vec![disc(c1, r1)], vec![capsule(c1, c1 + dir * len, r1)])
                    }
                    _ => {
                        // Moves from micrometres to a few hundredths: the band's sides leave
                        // the circle by less than the boundary tolerance.
                        let len = 1e-3 * (1.0 + lattice(30.0));
                        (vec![disc(c1, r1)], vec![capsule(c1, c1 + dir * len, r1)])
                    }
                }
            }
            3 => {
                // A capsule whose side lies on an edge of a 10 × 10 square, from inside or
                // outside, wholly or partly along it.
                let r = 0.5 + lattice(4.0) * 0.5;
                let y = if lattice(2.0) == 0.0 { r } else { -r };
                let x0 = lattice(12.0) - 1.0;
                let x1 = x0 + 0.5 + lattice(8.0);
                (
                    vec![rect(0.0, 0.0, 10.0, 10.0)],
                    vec![capsule(v(x0, y), v(x1, y), r)],
                )
            }
            4 => {
                // A disc tangent to a four-centre oval where two of its arcs join (tangent
                // there, radii r1 < r2): of a radius between them (it crosses the boundary
                // there, tangent to both arcs), equal to either, or outside the two; inside
                // or outside the oval, which is a region or a hole in a plate.
                // Sizes off the lattice, so the arcs' centres and joins carry rounding.
                let fine = |n: f64| n * 1e-3;
                let half_w = 4.0 + fine(lattice(3000.0));
                let half_h = 2.5 + fine(lattice(1000.0));
                let r1 = 0.5 + fine(lattice(1500.0));
                let (oval, centres, joins) = oval(half_w, half_h, r1);
                let k = lattice(4.0) as usize;
                let (join, small, big) = (joins[k], centres[k % 2], centres[2 + k / 2]);
                let (r_small, r_big) = ((join - small).length(), (join - big).length());
                // Radii near r1 or r2 make the circles' tangency the most ill-conditioned.
                let rho = match lattice(8.0) as usize {
                    0 => 0.5 * (r_small + r_big),
                    1 => r_small * (1.0 + fine(1.0 + lattice(100.0))),
                    2 => r_big * (1.0 - fine(1.0 + lattice(100.0))),
                    3 => r_small,
                    4 => r_big,
                    5 => 0.5 * r_small,
                    6 => r_big * (1.0 + fine(1.0 + lattice(100.0))),
                    _ => 1.5 * r_big,
                };
                let inward = (small - join) * (1.0 / r_small);
                let side = if lattice(3.0) == 0.0 { -1.0 } else { 1.0 };
                let b = vec![disc(join + inward * (side * rho), rho)];
                // The join moved along the tangent by up to 0.3 µm, as one computed from the
                // crossing of two nearly tangent circles lies: the curves still meet there
                // within the rounding, but their tangent point is elsewhere.
                let moved = join + inward.perp() * ((lattice(7.0) - 3.0) * 1e-7);
                let oval = Polyline::new(
                    oval.vertices()
                        .iter()
                        .map(|q| {
                            if q.p == join {
                                Vertex::arc(moved, q.bulge)
                            } else {
                                *q
                            }
                        })
                        .collect(),
                    true,
                )
                .unwrap();
                // Away from the origin, as a part placed on a machine is.
                let shift = v(20.0 + lattice(30.0), 10.0 + lattice(30.0));
                let oval = oval.translated(shift).unwrap();
                let b = b.iter().map(|r| translated(r, shift)).collect();
                if lattice(2.0) == 0.0 {
                    (regions_from_loops(&[oval]).unwrap(), b)
                } else {
                    let plate = rect(-12.0, -12.0, 12.0, 12.0)
                        .outer()
                        .translated(shift)
                        .unwrap();
                    (regions_from_loops(&[plate, oval]).unwrap(), b)
                }
            }
            _ => {
                // Region minus a copy of itself moved by a lattice step: shared edges, corners
                // and arcs.
                let n = 3 + lattice(4.0) as usize;
                let verts: Vec<Vertex> = (0..n)
                    .map(|i| {
                        let t = 2.0 * m::PI * i as f64 / n as f64;
                        Vertex::arc(
                            v(4.0 * m::cos(t), 4.0 * m::sin(t)),
                            0.25 * lattice(3.0) - 0.25,
                        )
                    })
                    .collect();
                let p = Polyline::new(verts, true).unwrap();
                let Ok(a) = regions_from_loops(std::slice::from_ref(&p)) else {
                    continue;
                };
                let shift = v(lattice(3.0) - 1.0, lattice(3.0) - 1.0);
                let b = regions_from_loops(&[p.translated(shift).unwrap()]).unwrap();
                (a, b)
            }
        };
        // Every other case turned by an angle off the lattice, so the touching boundaries meet
        // only up to rounding.
        let (a, b) = if case % 2 == 1 {
            let t = 2.0 * m::PI * rnd();
            let turn = |rs: &[Region]| rs.iter().map(|r| rotated(r, t)).collect::<Vec<_>>();
            (turn(&a), turn(&b))
        } else {
            (a, b)
        };
        let Some(bb) = a.iter().chain(&b).map(Region::bbox).reduce(Aabb2::union) else {
            continue;
        };
        let (lo, hi) = (bb.min - v(1.0, 1.0), bb.max + v(1.0, 1.0));
        let r = assert_identities(&a, &b, &format!("case {case}"));
        check_definition(&a, &b, &r, lo, hi, 40);
        cases += 1;
    }
    assert!(cases > 300, "{cases}");
}

/// A tool of radius `d` taken around the offset rings of a rectangle with a lattice island, one
/// stepover apart, as a pocket's feed modulation does: every band is tangent to the walls or
/// the island where the ring lies at `d` from them, and to the bands before it; short moves and
/// plunges in between start on the circle of the move before. Every removal succeeds, keeps the
/// area identities, and the material left matches the definition.
#[test]
fn bands_along_offset_rings_come_out_one_by_one() {
    let mut rnd = xorshift(0x0ff5_e7ba_2d52_0001);
    let lim = OffsetLimits::default();
    for case in 0..6 {
        let (w, h) = (30.0 + (rnd() * 20.0).floor(), 20.0 + (rnd() * 15.0).floor());
        let (ix, iy) = (8.0 + (rnd() * 8.0).floor(), 6.0 + (rnd() * 6.0).floor());
        let (iw, ih) = (4.0 + (rnd() * 6.0).floor(), 4.0 + (rnd() * 4.0).floor());
        let island = poly(&[(ix, iy), (ix, iy + ih), (ix + iw, iy + ih), (ix + iw, iy)]);
        let region = regions_from_loops(&[rect(0.0, 0.0, w, h).outer().clone(), island])
            .unwrap()
            .remove(0);
        let d = 1.5 + (rnd() * 4.0).floor() * 0.5;
        let step = d * (0.6 + 0.4 * rnd());
        let mut material = vec![region.clone()];
        let mut swept: Vec<Region> = Vec::new();
        let mut moves = 0;
        for ring in 0..4 {
            let rings = region.offset(-(d + ring as f64 * step), lim).unwrap();
            for r in &rings {
                for b in std::iter::once(r.outer()).chain(r.holes()) {
                    for s in b.segments() {
                        let mut bands = vec![band(s, d)];
                        let k = (rnd() * 6.0) as usize;
                        if k == 0 {
                            // A plunge at the move's end.
                            bands.push(disc(s.b, d));
                        } else if k == 1 {
                            // A short move on from the end.
                            let t = 2.0 * m::PI * rnd();
                            let len = 1e-3 * (1.0 + (rnd() * 20.0).floor());
                            bands.push(capsule(s.b, s.b + v(m::cos(t), m::sin(t)) * len, d));
                        }
                        for c in bands {
                            let what = format!("case {case}, ring {ring}, move {moves}");
                            let c = std::slice::from_ref(&c);
                            material = if moves % 4 == 0 {
                                assert_identities(&material, c, &what)
                            } else {
                                difference(&material, c, lim)
                                    .unwrap_or_else(|e| panic!("{what}: {e}"))
                            };
                            swept.push(c[0].clone());
                            moves += 1;
                        }
                    }
                }
            }
        }
        assert!(moves > 20, "{moves}");
        check_definition(
            std::slice::from_ref(&region),
            &swept,
            &material,
            v(-1.0, -1.0),
            v(w + 1.0, h + 1.0),
            80,
        );
    }
}

/// Two regions of a set touching at a point of an edge that the other set's boundary runs
/// along: the edge is split there on both sides, so the shared stretch pairs up piece by piece.
#[test]
fn regions_touching_at_a_point_of_a_shared_edge() {
    for apex in [5.0, 3.3, 8.0] {
        let a = vec![
            rect(0.0, 0.0, 10.0, 10.0),
            Region::new(poly(&[(apex, 10.0), (9.0, 15.0), (1.0, 15.0)]), vec![]).unwrap(),
        ];
        for (x0, x1) in [(0.0, 10.0), (-1.0, 11.0), (2.0, 9.0), (apex, 12.0)] {
            // A band above the edge (over the touching point), and one below it.
            for (y0, y1) in [(10.0, 12.0), (8.0, 10.0)] {
                let b = [rect(x0, y0, x1, y1)];
                let what = format!("apex {apex}, band {x0}..{x1} × {y0}..{y1}");
                let r = assert_identities(&a, &b, &what);
                check_definition(&a, &b, &r, v(-2.0, -1.0), v(12.0, 16.0), 50);
            }
        }
    }
}

/// A disc minus a disc tangent to it inside leaves a crescent whose boundary touches itself at
/// the tangent point; the disc minus that crescent touches it along the whole outer circle and
/// at that point, where the circles' two crossings computed with rounding lay 1 µm apart (one
/// touching point now, `isect`). This turned case is one the generated test met.
#[test]
fn a_disc_minus_its_crescent() {
    let circle = |p: Vec2, q: Vec2| {
        Region::new(
            Polyline::new(vec![Vertex::arc(p, 1.0), Vertex::arc(q, 1.0)], true).unwrap(),
            vec![],
        )
        .unwrap()
    };
    let a = [circle(
        v(-6.21953257708845, -3.6493032927581552),
        v(3.76400754475065, -4.222824552720629),
    )];
    let b = [circle(
        v(-5.967675534151991, -4.37204423358703),
        v(2.0191565633192883, -4.8308612415570105),
    )];
    let r = assert_identities(&a, &b, "crescent");
    check_definition(&a, &b, &r, v(-7.0, -9.0), v(4.0, 2.0), 50);
}

/// Adaptive clearing's loop disc (radius 4.5) at the place where the cut it enters has two arcs
/// joining tangent (radii 3 and 6, from earlier loops and passes): the disc is tangent to both
/// there and crosses the boundary at the join. The join came from a crossing of nearly tangent
/// circles, so the tangent point computed for the disc and either arc lies 0.12 µm from it, too
/// far to count as the arc's end; the disc was not split there and its piece in the material
/// was dropped. The join lies on the disc within the rounding, which `isect` reports now.
#[test]
fn a_loop_disc_tangent_where_two_arcs_join() {
    let cut = Polyline::new(
        vec![
            Vertex::arc(
                v(58.45079386394342, 22.4328480402265),
                -0.034876716253766045,
            ),
            Vertex::arc(
                v(57.632992878074816, 22.25924471394854),
                -0.034876716253766045,
            ),
            Vertex::line(v(56.799, 22.201)),
            Vertex::line(v(56.53849368735698, 22.201)),
            Vertex::line(v(55.8070214460206, 22.201)),
            Vertex::line(v(54.83172512423876, 22.201)),
            Vertex::arc(v(48.48150721144996, 22.201), -0.0653822808109102),
            Vertex::arc(
                v(45.38312053448402, 22.607898603048454),
                -0.05693433412585306,
            ),
            Vertex::arc(
                v(42.84830445896738, 23.605386438274437),
                -0.13166209631606499,
            ),
            Vertex::arc(v(40.15835931288071, 25.15835931288072), -0.198912367379658),
            Vertex::line(v(38.401, 29.401000000000003)),
            Vertex::arc(v(38.401, 30.598999999999993), -0.09889936728038376),
            Vertex::arc(
                v(38.86144080143614, 32.90405615671428),
                -0.021973126113413906,
            ),
            Vertex::arc(v(38.844076115696126, 33.299), -0.105577608686177),
            Vertex::arc(
                v(39.23655641691138, 35.13701031664549),
                -0.27036588339108086,
            ),
            Vertex::arc(
                v(41.18386870353112, 37.44976820731533),
                -0.04288462429445669,
            ),
            Vertex::arc(v(42.17742995865747, 37.7110473924408), -0.04288463470290174),
            Vertex::line(v(43.201, 37.799)),
            Vertex::line(v(43.344076115696126, 37.799)),
            Vertex::line(v(44.12519417809976, 37.799)),
            Vertex::line(v(45.16668492797129, 37.799)),
            Vertex::arc(
                v(56.79899999114355, 37.79900000000001),
                -0.12223509903951485,
            ),
            Vertex::arc(
                v(59.604351457227324, 37.10277252375046),
                -0.12223510521378256,
            ),
            Vertex::arc(
                v(61.75864876277615, 35.1756675745024),
                -0.057925252309664894,
            ),
            Vertex::arc(
                v(62.40095313775727, 33.94798135441146),
                -0.057925252309664894,
            ),
            Vertex::arc(v(62.74452272577147, 32.60569662183325), -0.0168588249463465),
            Vertex::arc(v(62.78536518562602, 32.20326702066415), -0.0168588249463465),
            Vertex::line(v(62.799, 31.799000000000003)),
            Vertex::line(v(62.799, 31.27780392384895)),
            Vertex::line(v(62.799, 30.66062422022138)),
            Vertex::line(v(62.799, 29.837717948717952)),
            Vertex::arc(
                v(62.79899999999999, 28.200999853999026),
                -0.16290550254334907,
            ),
            Vertex::arc(
                v(61.59017747446599, 24.589266564629987),
                -0.16290550878816454,
            ),
        ],
        true,
    )
    .unwrap();
    let a = [Region::new(rect(30.0, 15.0, 70.0, 45.0).outer().clone(), vec![cut]).unwrap()];
    let b = [Region::new(
        Polyline::new(
            vec![
                Vertex::arc(v(47.19671711717504, 33.21169203087217), 1.0),
                Vertex::arc(v(38.19671711717504, 33.21169203087217), 1.0),
            ],
            true,
        )
        .unwrap(),
        vec![],
    )
    .unwrap()];
    let r = assert_identities(&a, &b, "loop disc");
    check_definition(&a, &b, &r, v(37.0, 28.0), v(48.0, 39.0), 60);
}

/// The disc of a 0.375 mm loop of adaptive clearing (radius 3.375) in a star, against the cut
/// its entry left: the cut's boundary meets the disc's circle where two of its arcs join.
#[test]
fn a_loop_disc_in_a_star() {
    let outer = Polyline::new(
        vec![
            Vertex::line(v(30.0, 56.0)),
            Vertex::line(v(22.946576972490323, 39.70820393249937)),
            Vertex::line(v(5.272530576326009, 38.03444185374863)),
            Vertex::line(v(18.587321804458156, 26.291796067500634)),
            Vertex::line(v(14.717583440395696, 8.965558146251368)),
            Vertex::line(v(29.999999999999996, 18.0)),
            Vertex::line(v(45.2824165596043, 8.965558146251364)),
            Vertex::line(v(41.412678195541844, 26.291796067500627)),
            Vertex::line(v(54.727469423673995, 38.034441853748625)),
            Vertex::line(v(37.05342302750968, 39.708203932499366)),
        ],
        true,
    )
    .unwrap();
    let cut = Polyline::new(
        vec![
            Vertex::arc(
                v(22.720559732578923, 31.479276698491862),
                -0.16907174206088618,
            ),
            Vertex::arc(
                v(23.369004080250097, 33.342120227616185),
                -0.08209276167389244,
            ),
            Vertex::arc(
                v(23.84338880349149, 34.197957801583335),
                -0.04450334261530008,
            ),
            Vertex::arc(
                v(24.576906842044416, 34.97141836279509),
                -0.044503350484455396,
            ),
            Vertex::arc(
                v(25.43571973466958, 35.60286968185782),
                0.020819394594583887,
            ),
            Vertex::arc(
                v(25.76853396874651, 35.824113342505264),
                0.020819394594583887,
            ),
            Vertex::arc(
                v(26.08179444819389, 36.072270437502105),
                -0.6418084659046107,
            ),
            Vertex::arc(
                v(31.040897224096938, 33.80028533335882),
                -0.21816890684723547,
            ),
            Vertex::arc(
                v(29.99999987232397, 31.528300119122203),
                -0.020819390690767953,
            ),
            Vertex::arc(
                v(29.295245482501333, 30.970011376255567),
                -0.020819394594583887,
            ),
            Vertex::arc(v(28.54650010814916, 30.47227074333473), -0.8419797336278395),
        ],
        true,
    )
    .unwrap();
    let a = [Region::new(outer, vec![cut]).unwrap()];
    let b = [Region::new(
        Polyline::new(
            vec![
                Vertex::arc(v(29.86388886115633, 32.10225876667987), 1.0),
                Vertex::arc(v(23.11388886115633, 32.10225876667987), 1.0),
            ],
            true,
        )
        .unwrap(),
        vec![],
    )
    .unwrap()];
    let r = assert_identities(&a, &b, "star");
    check_definition(&a, &b, &r, v(20.0, 26.0), v(33.0, 39.0), 60);
}

/// A band (adaptive clearing, 8 mm tool) whose side runs along the top of the cut before it:
/// that cut's boundary there is the circle of the previous band's end, tangent to the side,
/// and arcs that rise to it within 0.1 µm. The side was split at an arc's end lying 0.09 µm
/// off it, and its piece, tilted by as much, read as inside the cut; split points now lie on
/// the segment they split.
#[test]
fn a_band_along_the_tangent_top_of_a_cut() {
    let a: Vec<Region> = vec![
        Region::new(
            Polyline::new(
                vec![
                    Vertex::line(v(4.62, 23.818)),
                    Vertex::line(v(35.039, 23.818)),
                    Vertex::line(v(35.039, 48.657000000000004)),
                    Vertex::line(v(4.62, 48.657000000000004)),
                ],
                true,
            )
            .unwrap(),
            vec![
                Polyline::new(
                    vec![
                        Vertex::arc(
                            v(21.268884249214025, 41.01084833622954),
                            -5.876630212687731e-6,
                        ),
                        Vertex::arc(
                            v(21.26897827529513, 41.01084835700341),
                            -0.0005699730079276957,
                        ),
                        Vertex::arc(
                            v(21.278097836509087, 41.01083986886097),
                            -0.41371844692989446,
                        ),
                        Vertex::arc(
                            v(27.267953487012818, 35.010848444519326),
                            -0.42801561774064745,
                        ),
                        Vertex::arc(
                            v(20.986703487012818, 29.017443866360097),
                            -0.019539303939207848,
                        ),
                        Vertex::arc(
                            v(20.517953487012846, 29.013778847624522),
                            -0.01823547612402543,
                        ),
                        Vertex::arc(
                            v(20.080453487012818, 29.016059040378426),
                            -0.42647434139255774,
                        ),
                        Vertex::arc(
                            v(13.830453487012818, 35.010848444519326),
                            -0.11414404181971094,
                        ),
                        Vertex::arc(
                            v(14.439855792366668, 37.64551284335187),
                            -0.3682777535534552,
                        ),
                        Vertex::line(v(18.389184988680206, 41.010848444519326)),
                        Vertex::line(v(19.830453487012818, 41.010848444519326)),
                        Vertex::line(v(20.330453487012818, 41.010848444519326)),
                        Vertex::line(v(20.705453487012818, 41.010848444519326)),
                        Vertex::arc(
                            v(21.267953487012818, 41.010848444519326),
                            -5.817263816595405e-5,
                        ),
                    ],
                    true,
                )
                .unwrap(),
            ],
        )
        .unwrap(),
    ];
    let b: Vec<Region> = vec![
        Region::new(
            Polyline::new(
                vec![
                    Vertex::line(v(21.267953487012818, 33.010848444519326)),
                    Vertex::arc(v(21.689828487012818, 33.010848444519326), 1.0),
                    Vertex::line(v(21.689828487012818, 41.010848444519326)),
                    Vertex::arc(v(21.267953487012818, 41.010848444519326), 1.0),
                ],
                true,
            )
            .unwrap(),
            vec![],
        )
        .unwrap(),
    ];
    let r = assert_identities(&a, &b, "band along a tangent");
    check_definition(&a, &b, &r, v(16.0, 32.0), v(27.0, 42.0), 60);
}
