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
                let b = [disc(join + inward * (side * rho), rho)];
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

#[rustfmt::skip]
const LOOPS_OUTER: &[(f64, f64, f64)] = &[
    (21.0, 4.0, 0.0),
    (51.0, 4.0, 0.0),
    (51.0, 35.0, 0.0),
    (21.0, 35.0, 0.0),
];
#[rustfmt::skip]
const LOOPS_HOLE_0: &[(f64, f64, f64)] = &[
    (31.0, 20.0, -0.9999999999999999),
    (41.0, 20.0, -0.9999999999999999),
];
#[rustfmt::skip]
const LOOPS_HOLE_1: &[(f64, f64, f64)] = &[
    (31.02303503882901, 17.063657020987986, -0.09371435147503188),
    (32.95101617264939, 16.035171306162372, -0.006262528876785122),
    (33.06688025157747, 15.947705435220072, -0.006760585305269726),
    (33.19287884615809, 15.860153751433513, -0.0035595158121732168),
    (33.25951324057479, 15.816691565000175, -0.0022569158098312762),
    (33.30130958820304, 15.789347293636565, -0.0035726033715074226),
    (33.368073981436375, 15.74718925597259, -0.0023882003263643557),
    (33.41630796389411, 15.71807885252323, -0.0013965175232978648),
    (33.44447378515284, 15.701163875770137, -0.0008956347760881904),
    (33.4612714052206, 15.691305332401868, -0.0012946210513143119),
    (33.487369824261506, 15.6758432491724, -0.0024430251188134735),
    (33.53674582477214, 15.647559466037773, -0.0020700159079851325),
    (33.5756001776459, 15.625883616849718, -0.0018785746600163103),
    (33.613601127303355, 15.60497121998283, -0.0031511885184790926),
    (33.672722701616365, 15.573120766868394, -0.00363617571848646),
    (33.74644219541724, 15.535199415819058, -0.0036807101089249344),
    (33.81490185858472, 15.501323127307494, -0.003046718417264171),
    (33.87159682852297, 15.474388406789817, -0.002545442758254689),
    (33.92329613873435, 15.450370794953876, -0.003578090859612326),
    (33.98979732460569, 15.420408139495358, -0.0023036985715495267),
    (34.03269735984597, 15.402202018022104, -0.0014613757449679075),
    (34.06239608176821, 15.389448115994734, -0.003760802811392819),
    (34.13224402749591, 15.360376217102854, -0.004225971609772211),
    (34.21080683111892, 15.329731106809017, -0.0020696305061418093),
    (34.24929820388624, 15.315441991629326, -0.0025386023510676767),
    (34.300932456597124, 15.295958775481628, -0.004444922076654114),
    (34.38348770721305, 15.267151109705068, -0.0019299940365814531),
    (34.42288159477533, 15.25419140094977, -0.0016905767120996577),
    (34.45422433683665, 15.243688552772886, -0.0032923739827662108),
    (34.515296021190885, 15.224239526146906, -0.0022029565891931),
    (34.560258302364204, 15.210693177439065, -0.002457125278527086),
    (34.60578239840566, 15.197018658626867, -0.0031742614208574095),
    (34.664621210781426, 15.18043995724464, -0.002735015073909905),
    (34.715287062108715, 15.166686731207031, -0.001891160400784975),
    (34.75389630282085, 15.15670091346342, -0.002213830410913796),
    (34.79486612913751, 15.146192984256313, -0.003282563547192424),
    (34.85561044317398, 15.131469965363534, -0.0021517817763106934),
    (34.89955896191305, 15.121549997714846, -0.0023514684072533884),
    (34.94302549741724, 15.111738516108618, -0.0024133262551822546),
    (34.98765767605022, 15.102504809596102, -0.001220854394132205),
    (35.01258441368531, 15.09741548152802, -0.0026769056953851495),
    (35.06202276493759, 15.087451653177578, -0.0035203782882707673),
    (35.127047490002134, 15.075611056315296, -0.0018703489335617205),
    (35.161587190650735, 15.069772000177133, -0.0010397760396303366),
    (35.182817942081755, 15.06617478696897, -0.0024768398591635105),
    (35.228510527957916, 15.05865292176246, -0.0026636196335000427),
    (35.27765093643647, 15.051378580022849, -0.0011793334810814306),
    (35.30174044577226, 15.047980282133238, -0.0022543124420590075),
    (35.34328596581325, 15.042035368286497, -0.003396378619667116),
    (35.40588024815574, 15.034263973341549, -0.0025529107673886897),
    (35.452908741998016, 15.028929666937, -0.001495068853426627),
    (35.48044358761133, 15.026051271382105, -0.0015021208182512172),
    (35.5111190711935, 15.02284599919671, -0.002466210455225795),
    (35.556511769021505, 15.018594587814228, -0.002675229758187438),
    (35.60573317550271, 15.014419396954477, -0.0016988293306590347),
    (35.64043736528328, 15.011932300048667, -0.0017940067261922792),
    (35.673424934086256, 15.00953658487721, -0.002448314001657968),
    (35.718434898102636, 15.006855463751688, -0.001167974246091588),
    (35.7399022538846, 15.005768254013637, -0.0014331803570620364),
    (35.76917230171303, 15.004183826656948, -0.0026265029484879208),
    (35.81742339525199, 15.002235852634287, -0.0029611741420261135),
    (35.87180251160747, 15.00042156134554, -0.0018229552040320146),
    (35.90526750874552, 14.999898148394946, -0.001210103120722946),
    (35.92998403095992, 14.999376031524147, -0.002279650769762196),
    (35.97181628340623, 14.999009661475423, -0.002042429820201235),
    (36.009285894240925, 14.998933167185921, -0.001368899967912285),
    (36.03724698718386, 14.999125892452389, -0.0015676370949372674),
    (36.065995917690074, 14.999346927633159, -0.002056661217330724),
    (36.10370191239828, 15.000015527319999, -0.0015390451002008807),
    (36.13513822903568, 15.000788568229856, -0.0020084948529897916),
    (36.1719475515081, 15.001844503282342, -0.002220763207895689),
    (36.21263250537162, 15.003459552098782, -0.0017436777446652024),
    (36.24457038074233, 15.004940534273354, -0.0012968265113530268),
    (36.27105865769945, 15.006325383839835, -0.0016860016147663929),
    (36.30193192218726, 15.008042953925333, -0.0021870836802944543),
    (36.34196906410075, 15.01061841401798, -0.0014566839763848513),
    (36.37171989047852, 15.01281965645693, -0.001668457039510276),
    (36.40225514246502, 15.015102710900218, -0.0030039125790430254),
    (36.457215554448155, 15.0197152979379, -0.002547412412389753),
    (36.503790766890525, 15.024401465898146, -0.0012247714020261783),
    (36.52880555765266, 15.027013144462662, -0.0015969578133069222),
    (36.558003624098674, 15.030156340906892, -0.0025268601568683873),
    (36.60419445551578, 15.035469406263552, -0.0015575942951856893),
    (36.63264391388911, 15.039178083673043, -0.0010307532523066332),
    (36.65370084770739, 15.04182627443722, -0.002774600929045107),
    (36.70439420545555, 15.04864968262822, -0.0029714271767022956),
    (36.75864800774103, 15.056762671862526, -0.001921468302292506),
    (36.79371944012519, 15.062358647988649, -0.0008655438870831767),
    (36.811393347345, 15.065256566303425, -0.0017133988934822772),
    (36.84267866761773, 15.070361469143098, -0.002493855408306831),
    (36.88817791408084, 15.078420333360064, -0.0017890637390937153),
    (36.920811301186326, 15.08446629743786, -0.001447230098632293),
    (36.950363986936175, 15.090079095980077, -0.002048215535550025),
    (36.987721608341424, 15.09740642333907, -0.0017514659460706537),
    (37.01964601381683, 15.104028628556597, -0.001617750703000612),
    (37.05268374273976, 15.110940871138345, -0.002543833688328254),
    (37.099047907961186, 15.12112966015839, -0.0023349109070279306),
    (37.14158297859187, 15.1309647799205, -0.0013424844863110968),
    (37.166029896905094, 15.136827033613676, -0.001353634689854242),
    (37.193670267728685, 15.14345054660355, -0.00224752639292241),
    (37.23459713828197, 15.153695002720664, -0.0017513892717322787),
    (37.2664737298541, 15.161991232825976, -0.0015103596600614497),
    (37.29730247104839, 15.170118972832944, -0.0021345962538610107),
    (37.336150831947265, 15.180703974744059, -0.0011315962201653624),
    (37.35922751806478, 15.187256343133575, -0.00197162176755967),
    (37.39513276237129, 15.197275828851225, -0.0030910755944458376),
    (37.4513219286393, 15.214106458694362, -0.0012531571259413693),
    (37.4768659061619, 15.222042887955423, -0.001186147261532724),
    (37.49844026970043, 15.228682338095574, -0.0022330376437316108),
    (37.539026759034186, 15.24159128537164, -0.0014013078542297129),
    (37.5675841465259, 15.25102572437851, -0.0014968236056528315),
    (37.594790578949755, 15.259995490096832, -0.0014381217339797564),
    (37.62089182015886, 15.268957811450514, -0.0015631048069944067),
    (37.65277709158795, 15.27984593263406, -0.0026151762684091476),
    (37.70023824939925, 15.296782599459924, -0.0011589246231963374),
    (37.72383272147819, 15.305492749202655, -0.001952462561441129),
    (37.759305103569, 15.318389134314305, -0.001739964276424906),
    (37.79469523587911, 15.33212439926979, -0.001442435377244942),
    (37.82087943524455, 15.342111696745286, -0.0022587240600157907),
    (37.86685224349144, 15.360418965698006, -0.0021549682323193657),
    (37.90589775853698, 15.376312604136029, -0.0014385544379973288),
    (37.935154283041086, 15.388563849076013, -0.0016031524636432853),
    (37.9641997518837, 15.400770682755512, -0.0010655438276459474),
    (37.98585153698251, 15.410186644318458, -0.0009372491114836552),
    (38.002827542115035, 15.417501541984144, -0.002353088282909127),
    (38.04542369529063, 15.436237491887043, -0.002936951023668195),
    (38.105120816707, 15.463385111286964, -0.003965021279160753),
    (38.18570134890113, 15.501325215629262, -0.004113256317616104),
    (38.26909022111152, 15.543072123702476, -0.003050074817903629),
    (38.33087666640731, 15.57522101992797, -0.003234819486527871),
    (38.39643075143406, 15.610146620678641, -0.003359193697732193),
    (38.464337780668146, 15.64809365415552, -0.0035556957663359706),
    (38.53624155978622, 15.689310656996273, -0.003684470083538144),
    (38.61051793448511, 15.734120880730279, -0.008341879370462234),
    (38.77963654087812, 15.836914914580849, -0.02639875702758496),
    (39.329911424120404, 16.150043982926874, -0.03362970780103795),
    (39.82777887942307, 16.77862330249087, -0.007706584802582927),
    (39.939927882503056, 16.918095088067773, -0.005963118404898623),
    (40.02173236264944, 17.026430485964386, -0.006563016961938588),
    (40.1082107883792, 17.145612814189203, -0.007083474208495293),
    (40.19447833980924, 17.27511924498703, -0.005439927983103337),
    (40.25712035754838, 17.374762606064863, -0.00594799968943404),
    (40.32309031197977, 17.483601660499307, -0.006376520868730593),
    (40.38865035060108, 17.600776461693737, -0.004868508638040103),
    (40.43611073451364, 17.690315218790072, -0.005296239104285292),
    (40.48596127338072, 17.78761013875966, -0.00564865714922376),
    (40.53539036600897, 17.89166031395397, -0.004293351938771928),
    (40.571104062430905, 17.970770997351664, -0.004652622678557146),
    (40.60855341020655, 18.056411819718775, -0.0049425350152003346),
    (40.64564433373133, 18.147550388390908, -0.0037445242117673753),
    (40.67242168755813, 18.216603442330005, -0.004045611592085148),
    (40.700469989843576, 18.291142280244145, -0.0042853769234482645),
    (40.72824922209995, 18.370192451293487, -0.003238069432221658),
    (40.7482975087254, 18.42992158324061, -0.0034916707659793556),
    (40.76929402973263, 18.494281818962012, -0.12567534076488937),
    (41.994916213927915, 20.54215611833371, -0.06223430186434285),
    (41.57470187314724, 21.549089213389486, 0.030312634483146045),
    (41.34648736699528, 22.21179818249106, -0.0951977178451363),
    (39.60476465578395, 23.46652285538432, -0.0026512501086334295),
    (39.56247362027449, 23.510163869346712, -0.002744129228133617),
    (39.51746686623099, 23.555107699036373, -0.0028941391821589993),
    (39.469173322208846, 23.60248060169039, -0.0029878349301422046),
    (39.41778257151679, 23.651086639682255, -0.013674900848295072),
    (39.182842277605275, 23.878284235654668, -0.01682117087755503),
    (38.89663758842107, 24.077626693864968, -0.005322553762110867),
    (38.807249171820985, 24.139285709844664, -0.004066511270916503),
    (38.738929210893275, 24.184583644061185, -0.0044271625350398615),
    (38.66466696636794, 24.232637166178087, -0.0031210718585257973),
    (38.61208898230449, 24.264636785461022, -0.001765863135994798),
    (38.57722892543368, 24.28600153386465, -0.00312602394521321),
    (38.52470527497614, 24.31714087026721, -0.003903734697464473),
    (38.45917667732609, 24.35507260728029, -0.003606114780752005),
    (38.398518707456994, 24.38842291384178, -0.0015494602668797177),
    (38.36775159555202, 24.4049904252263, -0.001868702719779898),
    (38.336390193895056, 24.42183637520305, -0.003410817062845832),
    (38.27914759115287, 24.45180643486306, -0.0033751448516954013),
    (38.222437094163006, 24.48018080282547, -0.0013457282860118937),
    (38.19564917580124, 24.493233695138645, -0.002569172208836052),
    (38.15261565751148, 24.514449160609708, -0.003823112672243685),
    (38.08842024679865, 24.54422646308687, -0.0015448083677955173),
    (38.05762972892612, 24.55809359343622, -0.0016566421468543983),
    (38.02987371976122, 24.570656348940723, -0.00340680196331248),
    (37.972794939893774, 24.595760128301453, -0.0036077121640478945),
    (37.91232077752268, 24.62111346712494, -0.0025242679518593094),
    (37.87002384946022, 24.63828077387642, -0.0010079114437672467),
    (37.849911203681046, 24.64627185529251, -0.0019436789270365021),
    (37.81741067024725, 24.659307893975292, -0.0031096949207452857),
    (37.76535772844536, 24.6791790037718, -0.0023462548952253694),
    (37.726103712949666, 24.69374506590162, -0.001518815876175051),
    (37.70069832523735, 24.70295552921879, -0.001300535353278219),
    (37.6747468185569, 24.71230897169473, -0.0021242158397861456),
    (37.63924960251399, 24.724799377032113, -0.0020117373677042156),
    (37.605634298019176, 24.73628817733915, -0.0015151854874053644),
    (37.58032480784769, 24.744770552896743, -0.0011115128186478267),
    (37.55812742606585, 24.752103165039358, -0.0016007508027686586),
    (37.531410543214534, 24.760819902848336, -0.002130263209863708),
    (37.49586354298739, 24.77213312904124, -0.0012608071189514577),
    (37.470666099559615, 24.779873293567455, -0.0014054605882811008),
    (37.44723482948661, 24.78709829520686, -0.0019513086955780408),
    (37.41469437363337, 24.79677887539807, -0.0020967552984180082),
    (37.379753070230876, 24.80700559159973, -0.0019769408410782725),
    (37.3468047209519, 24.816268077393016, -0.0008098918400817287),
    (37.330616928421605, 24.820734330329113, -0.0009262010771266986),
    (37.31519470998789, 24.824995627694626, -0.0017869052915698521),
    (37.285445990856005, 24.83304880573878, -0.0018824471970319623),
    (37.2541081262302, 24.841241887697684, -0.001203599366442764),
    (37.23407558161484, 24.846354376524097, -0.0005181407923177671),
    (37.223718772121245, 24.84897197410796, -0.0011089342227799178),
    (37.2052763418798, 24.853641129030734, -0.0015989149177187663),
    (37.178681197315846, 24.860144327257334, -0.0013054759399221075),
    (37.1569738445194, 24.865351727380602, -0.0008802852902602037),
    (37.13937622213506, 24.869487582402435, -0.0011623012540183065),
    (37.12006071771452, 24.873996029061033, -0.0013593484849791229),
    (37.097470715091035, 24.879115210477323, -0.0014585080607571878),
    (37.07324310077319, 24.88452912537413, -0.0015361639054834381),
    (37.04772761199523, 24.890044066168446, -0.001042178115338994),
    (37.030420741218585, 24.893701800054853, -0.0008400013473068681),
    (37.01362906080847, 24.89721988332982, -0.0013283571820333754),
    (36.99158136830521, 24.90174504332126, -0.0013053590884812413),
    (36.969917958399186, 24.906062226661604, -0.0013969403586326424),
    (36.94674342173015, 24.910611944093464, -0.0008713309211564154),
    (36.93228660262037, 24.91333235693981, -0.0005463252331976579),
    (36.92136582286462, 24.91541272921946, -0.0010450851353841063),
    (36.90403453189938, 24.91862310341611, -0.0011875755528266824),
    (36.8843458430488, 24.922218830566166, -0.0010321389633908841),
    (36.86723439252343, 24.92523701353456, -0.00044837845291574867),
    (36.85826928406589, 24.926803402156825, -0.0010114836039098803),
    (36.84150908343002, 24.929731572130276, -0.0014053025957197116),
    (36.818223226162544, 24.93363229134289, -0.0010580856785217087),
    (36.80069457401505, 24.936497453413217, -0.0011314110274171139),
    (36.78195629460822, 24.939516412161268, -0.0010877908960470208),
    (36.763941626413065, 24.942316045144036, -0.0004378780487679405),
    (36.75518564334437, 24.943651586824252, -0.0008524463549441305),
    (36.74107496823555, 24.94582265627807, -0.0013434941290841713),
    (36.718835592837, 24.949087949623287, -0.001008180466109606),
    (36.702150141369415, 24.9514737721955, -0.0009389796186614308),
    (36.68661308912963, 24.95365646772534, -0.0005532290068348494),
    (36.67555017536796, 24.95516226258127, -0.0006103728309892344),
    (36.665453377045964, 24.95654201905664, -0.0008558061910128387),
    (36.651296961105075, 24.95841569616989, -0.000912551673507316),
    (36.63620483939539, 24.960385105145612, -0.0009631204685365891),
    (36.62027783064896, 24.962393768284358, -0.0010295223412179948),
    (36.60325640064077, 24.964504839672134, -0.0010849507161049582),
    (36.58532043091646, 24.966641158739495, -0.0008126701852859744),
    (36.57188775064333, 24.96820005346259, -0.0005624910974602802),
    (36.56259125454016, 24.969256715540702, -0.0004477373743678171),
    (36.55363858719605, 24.970264348653014, -0.0006842805831175443),
    (36.542331644650716, 24.97151509764546, -0.0009811785042274002),
    (36.526121073756514, 24.97326853785186, -0.0010338088711442349),
    (36.50904276631435, 24.9750363248401, -0.0007739703508759764),
    (36.496258736154125, 24.976322621180984, -0.0008298413763105757),
    (36.48255396910078, 24.977678674355168, -0.000651396106214306),
    (36.47179673945134, 24.978696039545145, -0.00031914501688515057),
    (36.4654152351438, 24.97929799151388, -0.0007696529576750688),
    (36.45270816990757, 24.980485852741218, -0.0009839631951085695),
    (36.436464024261035, 24.981927284724684, -0.0007513826038071841),
    (36.42406115891823, 24.98299421819555, -0.0006580005563147694),
    (36.413200926899066, 24.98390645618419, -0.0005070857962836007),
    (36.40483210820531, 24.98458835059917, -0.00028336028010513453),
    (36.39916604154976, 24.985044778711977, -0.00047230152379822284),
    (36.3913724640852, 24.98566803670401, -0.0006647239460759996),
    (36.38040438244229, 24.986516917915687, -0.0006590314648045255),
    (36.36953124911656, 24.9873345315806, -0.0006622487732766889),
    (36.358606050839875, 24.988131966633055, -0.0006624895283947423),
    (36.34767789733038, 24.988905587435774, -0.0006627253136710387),
    (36.336746866269735, 24.989655380416366, -0.0006599828620692476),
    (36.32586206766363, 24.99037801183052, -0.0006661551647692683),
    (36.314876478860356, 24.991083192185055, -0.0005912039773414029),
    (36.30512771742865, 24.99168620341048, -0.0002817202317046089),
    (36.29949432746367, 24.99202337342121, -0.0003911917456678198),
    (36.293044550644524, 24.992412540734836, -0.0006638290079088742),
    (36.28210029769933, 24.99304287230855, -0.0006640347749124748),
    (36.27115363524377, 24.993649301685622, -0.0006642355164725735),
    (36.26020464145237, 24.9942318176654, -0.000664431225601364),
    (36.24925339455853, 24.994790409387825, -0.0006616463396354788),
    (36.23834900883027, 24.9953226077485, -0.0005812221809056322),
    (36.228770831871046, 24.995767393497292, -0.000285147959027934),
    (36.223068942412674, 24.99602199303575, -0.0004025502210758594),
    (36.21643595309546, 24.996320053936728, -0.0006651632860773439),
    (36.205476476338866, 24.996782716190115, -0.0006653337017748206),
    (36.19451513897095, 24.997221404976386, -0.0006654990449236509),
    (36.183552019571145, 24.99763611148765, -0.0006656593099983601),
    (36.17258719676129, 24.998026827259363, -0.00066581449063692),
    (36.161620749220525, 24.99839354417003, -0.0006629871847950876),
    (36.150701789337575, 24.998734657233022, -0.0006661093447291026),
    (36.13973232825649, 24.999053222684786, -0.000669226997629903),
    (36.12871244701179, 24.999349149041244, -0.000663406223295273),
    (36.11778931994888, 24.99961852162376, -0.0006665136603609473),
    (36.10681593115517, 24.999865003649937, -0.0006636598803663335),
    (36.09589042021603, 25.00008638642625, -0.0006697358946730147),
    (36.08486578020339, 25.000285602522744, -0.0006668718707810067),
    (36.07388917451408, 25.00045994663809, -0.0006640022535213217),
    (36.06296067984354, 25.00060949799092, -0.0006670848915448198),
    (36.05198232551679, 25.000735593672648, -0.0006671837600181554),
    (36.04100321536672, 25.000837623888845, -0.0006672774887202162),
    (36.030023428502155, 25.000915584664135, -0.0006673660746013828),
    (36.01904304404952, 25.00096947236981, -0.0006674495143389763),
    (36.00806214115851, 25.000999283723907, -0.0006645482848745894),
    (35.9971298143011, 25.001004925060098, -0.0006705804280038207),
    (35.98609910085983, 25.000986427625392, -0.0006646891831983847),
    (35.97516612919632, 25.00094411792596, -0.0006677315994923649),
    (35.9641839471119, 25.000877467109376, -0.0006677892382855473),
    (35.95320164303149, 25.00078672873811, -0.0006678417156765136),
    (35.9422192961921, 25.000671901615352, -0.000667889029523919),
    (35.93123698584282, 25.00053298489188, -0.0006679311779780745),
    (35.92025479124125, 25.000369978066107, -0.0006649880573052257),
    (35.90932178828701, 25.000183650543516, -0.0006709800406170464),
    (35.89829107250922, 24.99997145550469, -0.0006650464061956037),
    (35.88735869202828, 24.999737163290582, -0.0006680479952595338),
    (35.87637775706757, 24.999477667114267, -0.0006680642700005245),
    (35.865397334592345, 24.99919408355385, -0.0006680753734160045),
    (35.85441750385113, 24.998886414195674, -0.0006651010667145229),
    (35.8434873228542, 24.998556075738584, -0.000671062266207325),
    (35.8324599423192, 24.99819858787811, -0.0006650973894553977),
    (35.8215313345581, 24.99782030374662, -0.000671048219959219),
    (35.81050569961058, 24.997414446135927, -0.0006650730522992779),
    (35.7995789815776, 24.996988228230805, -0.0006680333046822178),
    (35.78860437072107, 24.996535966055475, -0.000668008177434602),
    (35.77763090650971, 24.996059638941894, -0.0006649978116562586),
    (35.766707621777385, 24.995561418545794, -0.0006709224495663933),
    (35.755687744162415, 24.99503456950152, -0.0006649217915909306),
    (35.74476714062592, 24.994488457293798, -0.0006708358711563983),
    (35.733750118870525, 24.99391329728736, -0.4306180862419737),
    (31.393414794896785, 29.099057337975662, -0.04147885575451126),
    (31.449811328637963, 29.777710385847584, -0.010857363255505709),
    (31.44509333423303, 29.994956420898436, -0.35266273301639955),
    (35.38341272723026, 34.884198090186196, -0.06011267807161791),
    (36.3348515324161, 34.998999999999995, -0.0),
    (36.44913691333459, 34.998999999999995, 0.0),
    (36.60151742122591, 34.998999999999995, 0.0),
    (36.80469143174766, 34.998999999999995, 0.0),
    (36.9401407720955, 34.998999999999995, 0.0),
    (37.120739892559286, 34.998999999999995, 0.0),
    (37.361538719844326, 34.998999999999995, 0.0),
    (37.52207127136769, 34.998999999999995, 0.0),
    (37.736114673398845, 34.998999999999995, 0.0),
    (37.878810274752944, 34.998999999999995, 0.0),
    (38.06907107655841, 34.998999999999995, 0.0),
    (38.322752145632364, 34.998999999999995, 0.0),
    (38.49187285834834, 34.998999999999995, 0.0),
    (38.71736714196963, 34.998999999999995, 0.0),
    (39.018026186798025, 34.998999999999995, 0.0),
    (39.21846555001695, 34.998999999999995, 0.0),
    (39.48571803430885, 34.998999999999995, 0.0),
    (39.842054680031396, 34.998999999999995, 0.0),
    (40.31717020766145, 34.998999999999995, 0.0),
    (40.63391389274815, 34.998999999999995, 0.0),
    (41.056238806197086, 34.998999999999995, 0.0),
    (41.619338690795665, 34.998999999999995, 0.0),
    (41.99473861386139, 34.998999999999995, 0.0),
    (45.33446460997172, 34.998999999999995, -0.0002866887564133825),
    (45.34095672143391, 34.998999999999995, 0.0),
    (45.63112564190805, 34.998999999999995, -0.0002979943398100653),
    (45.637520214949156, 34.998999999999995, 0.0),
    (46.076126522911, 34.998999999999995, -0.000316560234214391),
    (46.08235612212361, 34.998999999999995, 0.0),
    (46.24314615241947, 34.998999999999995, -0.00030924791104797926),
    (46.24902546699616, 34.998999999999995, 0.0),
    (46.49339304655288, 34.998999999999995, -0.0003286194794176749),
    (46.49931167680535, 34.998999999999995, 0.0),
    (46.599, 34.99900000000001, -0.198912367379658),
    (49.71026983722078, 33.71026983722086, -0.198912367379658),
    (50.998999999999995, 30.599, 0.0),
    (50.998999999999995, 30.496353334167658, 0.0),
    (50.998999999999995, 30.246086718790515, 0.0),
    (50.998999999999995, 30.079242308539083, 0.0),
    (50.998999999999995, 29.634323881201933, 0.0),
    (50.998999999999995, 29.3377115963105, 0.0),
    (50.998999999999995, 28.942228549788588, 0.0),
    (50.998999999999995, 28.678573185440648, 0.0),
    (50.998999999999995, 28.67329907154507, -0.00014148424690301191),
    (50.9990009538869, 28.669928071221424, -0.00014148424691404085),
    (50.998999999999995, 28.666557070897518, 0.0),
    (50.998999999999995, 28.148696163216034, -0.0001435757706343909),
    (50.99900094858, 28.14539275074413, -0.00014357577082339096),
    (50.998999999999995, 28.142089338267876, 0.0),
    (50.998999999999995, 27.97549221384614, 0.0),
    (50.998999999999995, 27.76061434611354, -0.0001400266824502871),
    (50.99900087983204, 27.75747268763807, -0.00014002668187833474),
    (50.998999999999995, 27.754331029175432, 0.0),
    (50.998999999999995, 27.565902465070632, -0.00012865953887462975),
    (50.99900079223235, 27.562823671437375, -0.00012865953883112486),
    (50.998999999999995, 27.55974487780516, 0.0),
    (50.998999999999995, 27.344180559520154, -0.00013915707875416088),
    (50.999000914459195, 27.340894851048652, -0.00013915707860550386),
    (50.998999999999995, 27.33760914258066, 0.0),
    (50.998999999999995, 27.014023115353503, -0.00014107403777922377),
    (50.99900092168006, 27.01075646168387, -0.00014107403769146641),
    (50.998999999999995, 27.007489808016267, 0.0),
    (50.998999999999995, 26.607918872890167, -0.0008471085142441298),
    (50.99890814779734, 26.553704044691937, -0.0014349046198559763),
    (50.99900087596134, 26.521392498755993, -0.005606666308959757),
    (50.99758524681336, 26.395151291406965, -0.0010978146241958067),
    (50.99649668095894, 26.324899673425378, -0.007531560313677731),
    (50.99900087200914, 26.158662605861434, -0.012270685793668462),
    (50.992354973435084, 25.887899503674713, -0.012443812164862506),
    (50.99900095632434, 25.620901188327597, -0.06323470230925093),
    (50.82869433522515, 24.27966273734139, -0.008953330449417953),
    (50.73518188565036, 23.71437798145164, -0.045493066986202535),
    (49.95242754228383, 20.9162580238499, -0.07528998193691323),
    (49.36349789226308, 19.8731829839717, -0.15939727415008967),
    (50.21407065671287, 17.27288178996855, 0.0),
    (50.21407065671287, 17.118654457659233, 0.0),
    (50.21407065671287, 16.958790934579497, 0.0),
    (50.21407065671287, 16.852215252526335, 0.0),
    (50.21407065671287, 16.71011434312213, 0.0),
    (50.21407065671287, 16.520646463916513, 0.0),
    (50.21407065671287, 16.394334544446103, 0.0),
    (50.21407065671287, 16.225918651818887, 0.0),
    (50.21407065671287, 16.001364128315934, 0.0),
    (50.21407065671287, 15.851661112647301, 0.0),
    (50.21407065671287, 15.652057091755788, 0.0),
    (50.21407065671287, 15.385918397233771, 0.0),
    (50.21407065671287, 15.20849260088576, 0.0),
    (50.21407065671287, 14.971924872421747, 0.0),
    (50.21407065671287, 14.656501234469728, 0.0),
    (50.21407065671287, 14.44621880916838, 0.0),
    (50.21407065671287, 14.165842242099918, 0.0),
    (50.21407065671287, 13.79200681934197, 0.0),
    (50.21407065671287, 13.617768281894358, -0.07477236747890666),
    (50.812999920519864, 11.936716113290547, -0.06409658356850526),
    (50.99900098579167, 10.491733452860494, -0.21845973753402503),
    (49.01448167024861, 6.166431149143082, -0.00726960023665494),
    (48.92534049393368, 6.074659506066317, -0.198912367379658),
    (45.81407065671287, 4.78592934328713, 0.0),
    (45.2931968762183, 4.78592934328713, 0.0),
    (44.924393140475445, 4.78592934328713, 0.0),
    (44.67852398331354, 4.78592934328713, 0.0),
    (44.350698440431, 4.78592934328713, 0.0),
    (44.13214807850931, 4.78592934328713, 0.0),
    (43.84074759594705, 4.78592934328713, 0.0),
    (43.646480607572215, 4.78592934328713, 0.0),
    (43.38745795640576, 4.78592934328713, 0.0),
    (43.214776188961466, 4.78592934328713, 0.0),
    (42.98453383236906, 4.78592934328713, 0.0),
    (42.677544023579195, 4.78592934328713, 0.0),
    (42.47288415105261, 4.78592934328713, 0.0),
    (42.200004321017175, 4.78592934328713, 0.0),
    (42.01808443432688, 4.78592934328713, 0.0),
    (41.775524585406494, 4.78592934328713, 0.0),
    (41.613818019459565, 4.78592934328713, 0.0),
    (41.39820926486367, 4.78592934328713, 0.0),
    (41.25447009513306, 4.78592934328713, 0.0),
    (41.0628178688256, 4.78592934328713, 0.0),
    (40.93504971795395, 4.78592934328713, 0.0),
    (40.76469218345842, 4.78592934328713, 0.0),
    (40.53754880413105, 4.78592934328713, 0.0),
    (40.38611988457947, 4.78592934328713, 0.0),
    (40.1842146585107, 4.78592934328713, 0.0),
    (40.04961117446485, 4.78592934328713, 0.0),
    (39.87013986240372, 4.78592934328713, 0.0),
    (39.75049232102963, 4.78592934328713, 0.0),
    (39.59096226586418, 4.78592934328713, 0.0),
    (39.37825552564358, 4.78592934328713, 0.0),
    (39.23645103216318, 4.78592934328713, 0.0),
    (39.047378374189314, 4.78592934328713, 0.0),
    (38.79528149689082, 4.78592934328713, 0.0),
    (38.62721691202516, 4.78592934328713, 0.0),
    (38.403130798870954, 4.78592934328713, 0.0),
    (38.104349314665335, 4.78592934328713, 0.0),
    (37.90516165852826, 4.78592934328713, 0.0),
    (37.63957811701215, 4.78592934328713, 0.0),
    (37.28546672832401, 4.78592934328713, 0.0),
    (37.04939246919859, 4.78592934328713, 0.0),
    (36.734626790364686, 4.78592934328713, 0.0),
    (36.52478300447542, 4.78592934328713, 0.0),
    (36.244991289956396, 4.78592934328713, 0.0),
    (36.05846348027705, 4.78592934328713, 0.0),
    (35.80975973403791, 4.78592934328713, 0.0),
    (35.47815473905241, 4.78592934328713, 0.0),
    (35.2570847423954, 4.78592934328713, 0.0),
    (34.96232474685272, 4.78592934328713, 0.0),
    (34.569311419462494, 4.78592934328713, 0.0),
    (34.307302534535665, 4.78592934328713, 0.0),
    (33.95795735463324, 4.78592934328713, 0.0),
    (33.72506056803162, 4.78592934328713, 0.0),
    (33.41453151922946, 4.78592934328713, 0.0),
    (33.00049278749325, 4.78592934328713, 0.0),
    (32.724466966335775, 4.78592934328713, 0.0),
    (32.35643253812581, 4.78592934328713, 0.0),
    (31.865719967179185, 4.78592934328713, 0.0),
    (31.53857825321477, 4.78592934328713, 0.0),
    (31.14416511411439, 4.78592934328713, -0.10414211191986841),
    (28.77279890689301, 4.085684200585962, -0.22280229689485984),
    (23.876316766803445, 5.440840593130679, -0.05826241566174726),
    (23.074659506066297, 6.074659506066332, -0.12759382052511029),
    (21.954579268558355, 7.979415130733938, -0.1434997461748974),
    (21.005638658211023, 11.217747887292713, -0.0036167416921826863),
    (21.006266521167454, 11.304546281663047, -0.010594025460535271),
    (21.000999026963406, 11.553125211127224, -0.005361377154332687),
    (21.002348323088295, 11.678956438943338, -0.005405828744528523),
    (21.00099916367904, 11.803740264564665, -0.008115051065889197),
    (21.00403927438245, 11.991041026760195, -0.008214219173280331),
    (21.000999045815444, 12.176087430339404, -0.006165175247582306),
    (21.00271178054946, 12.314986128693157, -0.0062196461010216334),
    (21.0009991446551, 12.452660331931007, -0.0005128646271091111),
    (21.00101079054173, 12.464014091724538, -0.0004964688656652926),
    (21.00099902175019, 12.475866585862414, -0.003912827251655466),
    (21.001730019598327, 12.569275597989574, -0.004089675726057625),
    (21.000999022207324, 12.658645173196708, -0.001333500477523741),
    (21.00107674303436, 12.687786778370159, -0.0012838460813115145),
    (21.00099918059274, 12.717993792631592, -0.007690602564755658),
    (21.00378207257362, 12.898911176040805, -0.0077724167808802345),
    (21.000999093329963, 13.07792956897101, -0.005828936376209014),
    (21.00256439985202, 13.21219534555485, -0.005873793795525615),
    (21.000999023366685, 13.345441636798546, -0.004405655633859151),
    (21.001879698262755, 13.445387918979133, -0.004429799863996278),
    (21.00099921248508, 13.544768085896411, -0.00664605719170993),
    (21.00298101767885, 13.693857809330716, -0.006700348251874862),
    (21.000999066538306, 13.841750283498218, -0.0050259216142089),
    (21.002114250893467, 13.952690750872152, -0.005055148025336159),
    (21.000999218099142, 14.062974791478528, -0.0075851851821768755),
    (21.0035095115063, 14.228438713390243, -0.007649669920836775),
    (21.000999196954048, 14.392509038059263, -0.005738431013307057),
    (21.00241190138064, 14.515596507747302, -0.005773449746473644),
    (21.000999172589253, 14.637939453760941, -0.004330734764959455),
    (21.0017940933697, 14.729714396656105, -0.004350191746252223),
    (21.000999044884175, 14.821093522711793, -0.006527100395276693),
    (21.002788813273952, 14.958190551393631, -0.006568735389718508),
    (21.000999027078393, 15.094419891073928, -0.004927818347289293),
    (21.002006337633937, 15.196623952144664, -0.004950291964992819),
    (21.00099905839411, 15.298360835865664, -0.0034919838985132457),
    (21.00150029573043, 15.370129669690025, -0.0035048959494770934),
    (21.00099910157578, 15.441627940260522, -0.00022290700735212035),
    (21.001001128856114, 15.446175307922484, -0.0002241311564638639),
    (21.000999077513903, 15.4507515170941, -0.005590524978154709),
    (21.002275256926602, 15.564885657627633, -0.005617093790903235),
    (21.00099918447239, 15.67847039017788, -0.004213749583311703),
    (21.001717311729163, 15.763681256619975, -0.004228638596018553),
    (21.000999061286606, 15.848606650802566, -0.003172030182458497),
    (21.001403223937576, 15.912313261573267, -0.003179800575592408),
    (21.00099910310398, 15.975857615671723, -0.004771119814004693),
    (21.001908893041254, 16.071198883828707, -0.0047882408366624165),
    (21.000999161101305, 16.16619317435493, -0.0026851238930258566),
    (21.001285251827507, 16.21946607253748, -0.002663033865444265),
    (21.000999214177316, 16.273170913733562, -0.000880637154880349),
    (21.001030494362734, 16.290930873658713, -0.0008919857734497409),
    (21.000999086781235, 16.308536287020658, -0.005403661576566918),
    (21.002151664588087, 16.415181025570615, -0.005423839277957561),
    (21.000999104869223, 16.52142733503536, -0.0016130172183931265),
    (21.001101046390946, 16.553026891236982, -0.0015922895485702073),
    (21.000999226746195, 16.58499952670781, -0.0023990838669711847),
    (21.00123036698197, 16.63317185377951, -0.0024354352211765663),
    (21.000999209137316, 16.680628766525682, -0.0030601429325684223),
    (21.001364161276175, 16.740258125238334, -0.0030663963112583666),
    (21.00099912174084, 16.799780128575858, -0.0004879240322191697),
    (21.00100836437396, 16.80925151173279, -0.00048063091028720207),
    (21.000999117546048, 16.818870978125947, -0.00401453529090365),
    (21.00164421620979, 16.89921505536895, -0.004087784792597188),
    (21.000999070931723, 16.97812509227498, -0.0004151374578474837),
    (21.00100572488402, 16.9861392464107, -0.0004074775153355973),
    (21.000999094959344, 16.99427457084582, -0.003296277368700157),
    (21.001432944857434, 17.060082926089166, -0.003299164461658888),
    (21.000999137332713, 17.125827269542008, -0.004954729639375635),
    (21.001977539045832, 17.22455896281395, -0.004961759754783171),
    (21.000999082265963, 17.32315630927373, -0.0037257110123238945),
    (21.00155077573184, 17.397193963568036, -0.003729544827881906),
    (21.000999100279305, 17.4711530932288, -0.002799587884060391),
    (21.001309960736386, 17.526671625513345, -0.0028019929229682917),
    (21.000999054475912, 17.582150677038822, -0.004207342906909627),
    (21.001700029689705, 17.66545299168549, -0.0042118036096773165),
    (21.000999223024426, 17.748647069378972, -0.0031622509792565744),
    (21.001394281508173, 17.811111202653308, -0.003165025120156566),
    (21.000999230809004, 17.873519355321527, -0.0047527111386506124),
    (21.00189001075725, 17.967230060757835, -0.00475965368081),
    (21.00099900523227, 18.060827767610252, -0.0035739115143748547),
    (21.001501377738368, 18.131110158115884, -0.0035768300583585984),
    (21.00099919193013, 18.20130910176446, -0.0026852330376692006),
    (21.00128222464396, 18.254010425831897, -0.0026871539752727357),
    (21.000999213326722, 18.30667009406756, -0.004034579291877032),
    (21.00163719373371, 18.385732863181417, -0.0040394209991004475),
    (21.000999126794802, 18.464711574209655, -0.0030321400382476607),
    (21.001358654780866, 18.523997206811472, -0.0030352435781353187),
    (21.000999002582468, 18.583242680159948, -0.00455754930209037),
    (21.001809867167545, 18.672199232097697, -0.004563235244064648),
    (21.000999053517564, 18.7610393557105, -0.0034262924646923337),
    (21.001456175479746, 18.827746532712997, -0.00342944270678902),
    (21.000999091718885, 18.89438686237342, -0.0025743327307501656),
    (21.00125665414339, 18.944411615295675, -0.0025760482718431674),
    (21.00099912036988, 18.994397492370602, -0.003867839666724161),
    (21.0015796921115, 19.06944753401948, -0.003871893995657393),
    (21.000999163346368, 19.144413437366378, -0.002906485120754167),
    (21.00132629209949, 19.200688624758875, -0.002909239085008277),
    (21.000999076951935, 19.256925387800656, -0.004368322392084763),
    (21.001736802315904, 19.34136412884388, -0.0043733581213085265),
    (21.00099918461388, 19.425693330077184, -0.00328338566084114),
    (21.001414953791283, 19.489006741612698, -0.003286794416523226),
    (21.000999087420144, 19.552269274315748, -0.0024671818435938408),
    (21.00123341053867, 19.59975699655551, -0.0024683355145379685),
    (21.00099919246504, 19.6472012449635, -0.0037062776953147845),
    (21.001527250060306, 19.71843853275068, -0.003709995016818893),
    (21.000999231405586, 19.78959919262258, -0.0027845441803985684),
    (21.001296682834845, 19.84300993126486, -0.0027876939232871984),
    (21.00099902335739, 19.896397636741778, -0.004185088726027179),
    (21.00166988106592, 19.976544797577755, -0.004189866837481165),
    (21.000999067165502, 20.05659532785824, -0.003145556127506693),
    (21.00137716408934, 20.116694904439623, -0.003148442106359427),
    (21.000999040708184, 20.17674359203931, -0.002363193622333939),
    (21.001212072529288, 20.221816206778986, -0.0023645408461035714),
    (21.0009990801786, 20.26685479433139, -0.003549881920081042),
    (21.00147913638721, 20.334469741801666, -0.003553637564283196),
    (21.00099902075742, 20.402021589456947, -0.0026674624821908695),
    (21.001269541772498, 20.45272878628426, -0.0026693855520734783),
    (21.000999035504936, 20.5033966899574, -0.004008026004478407),
    (21.00160886442796, 20.579471436713938, -0.004012460878056561),
    (21.000999057626206, 20.655459340708077, -0.0030124398421936807),
    (21.00134278451707, 20.712510068626568, -0.003014652517835721),
    (21.000999133530563, 20.769506332927364, -0.002262753209159487),
    (21.001192740460915, 20.81228738794782, -0.0022642031766461363),
    (21.000999131145427, 20.855041572935548, -0.0033988186070497213),
    (21.00143539160461, 20.919219081351653, -0.0034025362612232248),
    (21.000999008940926, 20.98334442463527, -0.002553885735381211),
    (21.001244858412875, 21.031476544454552, -0.0025555749423181433),
    (21.000999035914347, 21.07957157172262, -0.0038370682153356602),
    (21.001553197364274, 21.1517820798316, -0.003841059072627707),
    (21.000999076374484, 21.22391229235364, -0.0028838513381816326),
    (21.001311435326794, 21.27806840477355, -0.0028854956898911386),
    (21.000999225346387, 21.332167841139462, -0.0021653198286581627),
    (21.00117503923814, 21.372765323577827, -0.002167773761545459),
    (21.00099904050831, 21.413359481947438, -0.0032534964570717475),
    (21.001395480252008, 21.4742840215189, -0.0032561430252944722),
    (21.000999119131603, 21.535146968097074, -0.0024438205100348284),
    (21.001222387261105, 21.580826835986063, -0.0024461473213197396),
    (21.000999000158867, 21.626487570240464, -0.0036722860815095125),
    (21.001502453668987, 21.695034343222233, -0.003675421751312158),
    (21.00099917758017, 21.763498498393215, -0.002759282634197404),
    (21.001282831918637, 21.814898122214444, -0.0027613480064746306),
    (21.000999192019346, 21.86625668619523, -0.002072262787717551),
    (21.001158933455883, 21.904799276331474, -0.002073781864994828),
    (21.000999143535328, 21.94332532289046, -0.003112591750733254),
    (21.001359110694647, 22.001149107810168, -0.003115624451095015),
    (21.0009990708093, 22.0589282779333, -0.0023383709370107995),
    (21.00120188152569, 22.10229385441606, -0.0023398770490483485),
    (21.000999075578175, 22.145630498371716, -0.0017561548861023295),
    (21.001113316663734, 22.178156312049325, -0.001756535949147313),
    (21.000999138468238, 22.210657167856798, -0.000659251259162476),
    (21.001015221700307, 22.222855267483666, -0.0006588894402157155),
    (21.00099916205201, 22.235042168913708, -0.744015720161418),
    (29.485373357555794, 24.78053218545119, -0.1773799522248649),
    (30.306083145805477, 22.154275324944905, 0.0),
    (30.318478367834057, 22.066264755819798, 0.0),
    (30.329801480967312, 21.985866548443795, 0.0),
    (30.344898965145006, 21.878668938609007, 0.0),
    (30.365028944048568, 21.73573879216278, 0.0),
    (30.3784489299843, 21.64045202786514, 0.0),
    (30.39634224456525, 21.51340300880181, 0.0),
    (30.40827112095257, 21.428703662759474, 0.0),
    (30.42417628946896, 21.31577120136987, 0.0),
    (30.445383180824187, 21.165194586183507, 0.0),
    (30.459521108394302, 21.06481017605951, 0.0),
    (30.47837167848784, 20.93096429589385, 0.0),
    (30.490938725216836, 20.84173370911693, 0.0),
    (30.50769478752219, 20.722759593414203, 0.0),
    (30.53003620392934, 20.56412743914383, 0.0),
    (30.544930481534074, 20.45837266963043, 0.0),
    (30.564789518340415, 20.31736631027908, 0.0),
    (30.578028876211327, 20.223362070711392, 0.0),
    (30.595681353372495, 20.09802308462144, 0.0),
    (30.61921798958744, 19.930904436501162, 0.0),
    (30.634909080397364, 19.819492004421235, 0.0),
    (30.65583053481065, 19.67094209498099, 0.0),
    (30.669778171086133, 19.57190882202108, 0.0),
    (30.688375019453495, 19.439864458074233, 0.0),
    (30.71317081727663, 19.263805306145148, 0.0),
    (30.729701349158702, 19.146432538192556, 0.0),
    (30.75174205833481, 18.989935514255684, 0.0),
    (30.766435864452237, 18.8856041649643, 0.0),
    (30.786027605942103, 18.746495699242693, 0.0),
    (30.8121499279286, 18.561017744947147, 0.0),
    (30.829564809252958, 18.43736577541663, 0.0),
    (30.852784651018734, 18.272496482709464, 0.0),
    (30.868264545529247, 18.162583620904712, 0.0),
    (30.888904404876605, 18.01603313849835, 0.0),
    (30.91642421733976, 17.820632495289793, 0.0),
    (30.93477075898187, 17.690365399817388, 0.0),
    (30.959232814504652, 17.516675939187664, 0.0),
    (30.99184888853506, 17.285089991681225, 0.0),
];
#[rustfmt::skip]
const LOOPS_DISC: &[(f64, f64, f64)] = &[
    (41.336655168967006, 29.997196363449095, 1.0),
    (31.3330478958652, 29.997196363449095, 1.0),
];

/// A loop's disc (adaptive clearing around a round island, 8 mm tool) against a cut whose
/// boundary is made of the arcs of earlier loops a hair from the disc's circle: it runs within
/// 0.1 µm of the circle for a stretch, crossing it back and forth. An end of one of its arcs
/// 0.11 µm inside the circle split nothing, and the pieces around it did not join; ends within
/// the boundary tolerance of the other curve now split it.
#[test]
fn a_loop_disc_along_the_arcs_of_earlier_loops() {
    let curve = |vs: &[(f64, f64, f64)]| {
        Polyline::new(
            vs.iter()
                .map(|&(x, y, b)| Vertex::arc(v(x, y), b))
                .collect(),
            true,
        )
        .unwrap()
    };
    let holes = [LOOPS_HOLE_0, LOOPS_HOLE_1]
        .iter()
        .map(|h| curve(h))
        .collect();
    let a = [Region::new(curve(LOOPS_OUTER), holes).unwrap()];
    let b = [Region::new(curve(LOOPS_DISC), vec![]).unwrap()];
    let r = assert_identities(&a, &b, "loop disc along loops");
    check_definition(&a, &b, &r, v(30.0, 23.0), v(43.0, 36.0), 60);
}

fn curve(pts: &[(f64, f64, f64)]) -> Polyline {
    Polyline::new(
        pts.iter()
            .map(|&(x, y, b)| Vertex::arc(v(x, y), b))
            .collect(),
        true,
    )
    .unwrap()
}

/// From adaptive clearing of a pocket with an island a tool diameter from a wall (8 mm tool):
/// the cut so far has two segments about 1e-6 mm long, left by earlier moves, and the next
/// move's band starts between their ends.
#[test]
fn a_band_starting_on_micrometre_segments_of_a_cut() {
    let cut = curve(&[
        (57.682293474072125, 45.52110812079375, -0.35819040870422436),
        (60.90728385125731, 41.5969062803497, -0.3066495175937529),
        (58.39323929684043, 37.88315663696475, -0.08005222507903745),
        (
            57.121942202351896,
            37.163980756191904,
            -3.824334116053764e-8,
        ),
        (57.12194096654516, 37.16398029799473, -3.136684073590248e-8),
        (57.12193995294764, 37.163979922185774, -0.044410983851669826),
        (55.753577836306626, 36.79073305376383, -0.044410992198101414),
        (54.3408074871654, 36.665, 0.0),
        (53.665, 36.665, -0.41421356237309503),
        (49.665, 40.665, -0.2831499534993499),
        (51.86385004132322, 44.236534519833, -0.14308527656706949),
        (53.93011051957413, 45.772695626505005, -0.19891235050773812),
        (57.44118347250838, 45.640460630924, -0.01465418565855943),
    ]);
    let island = poly(&[(64.0, 49.0), (69.0, 49.0), (69.0, 45.0), (64.0, 45.0)]);
    let outer = poly(&[(44.0, 35.0), (85.0, 35.0), (85.0, 57.0), (44.0, 57.0)]);
    let a = [Region::new(outer, vec![island, cut]).unwrap()];
    let b = [Region::new(
        curve(&[
            (57.1219402028817, 37.163980014853166, 0.1989123673796605),
            (59.75793681179502, 39.60862814873701, 0.1989123673796605),
            (59.893240616058, 43.201186499168664, 0.7138195631198958),
            (52.32948092986243, 43.01856334117144, 0.7138195631198767),
        ]),
        vec![],
    )
    .unwrap()];
    let res = difference(&a, &b, OffsetLimits::default()).unwrap();
    check_definition(&a, &b, &res, v(44.0, 35.0), v(85.0, 57.0), 300);
}

/// The narrowed difference (indices and tests only near `b`'s box) gives the same bits as the
/// one that indexes and tests everything, on material cut move by move along random walks of
/// lines and arcs (each move from the end of the last, now and then back along the wall or a
/// jump), and on the cut-away part (`a ∖ (a ∖ b)`), whose operands share boundaries.
#[test]
fn narrowed_differences_match_the_full_computation() {
    let lim = OffsetLimits::default();
    let same = |a: &[Region], b: &[Region], what: &str| -> Option<Vec<Region>> {
        let narrow = difference_in(a, b, lim, true);
        let full = difference_in(a, b, lim, false);
        assert_eq!(format!("{narrow:?}"), format!("{full:?}"), "{what}");
        narrow.ok()
    };
    let mut steps = 0;
    for seed in 1..=6u64 {
        let mut rnd = xorshift(0x5eed_d1ff_0000_0000 ^ seed.wrapping_mul(0x9e37_79b9_7f4a_7c15));
        let island = if seed % 2 == 0 {
            circle_curve(v(30.0, 20.0), 4.0 + 3.0 * rnd())
        } else {
            poly(&[(25.0, 17.0), (25.0, 23.0), (35.0, 23.0), (35.0, 17.0)])
        };
        let outer = poly(&[(0.0, 0.0), (60.0, 0.0), (60.0, 40.0), (0.0, 40.0)]);
        let mut material = vec![Region::new(outer, vec![island]).unwrap()];
        let r = 1.5 + 2.5 * rnd();
        let mut p = v(10.0 + 40.0 * rnd(), 5.0 + 30.0 * rnd());
        for i in 0..120 {
            let q = if i % 17 == 16 {
                v(5.0 + 50.0 * rnd(), 5.0 + 30.0 * rnd())
            } else if i % 11 == 10 {
                // Along the wall: the band's side on the boundary.
                v(p.x, r)
            } else {
                let t = 2.0 * m::PI * rnd();
                let l = 0.3 + 4.0 * rnd();
                p + v(m::cos(t), m::sin(t)) * l
            };
            if !(r..=60.0 - r).contains(&q.x) || !(r..=40.0 - r).contains(&q.y) {
                continue;
            }
            let bulge = if rnd() < 0.5 { 0.0 } else { 1.2 * rnd() - 0.6 };
            let b = [band(crate::Segment { a: p, b: q, bulge }, r)];
            let what = format!("seed {seed} move {i}");
            if let Some(next) = same(&material, &b, &what) {
                same(&material, &next, &format!("{what}, the cut-away part"));
                same(&b, &material, &format!("{what}, swapped"));
                material = next;
                steps += 1;
            }
            p = q;
        }
    }
    assert!(steps > 400, "{steps}");
}

/// A region whose boundary has a long run of segments shorter than `STITCH_EPS` (a notch 6e-4
/// mm wide and 4e-4 mm deep, its two sides cut into 1000 segments of 5e-7 mm each): every one
/// is dropped, and the gap is far wider than the short pieces a chain may cross. The difference
/// is an error or keeps the notch, never a boundary moved across it.
#[test]
fn a_long_run_of_segments_shorter_than_the_stitching_tolerance_is_not_bridged() {
    let n = 1000;
    let (x0, w, depth) = (5.0, 6e-4, 4e-4);
    let mut pts = vec![(0.0, 0.0), (10.0, 0.0), (10.0, 10.0)];
    let run = |pts: &mut Vec<(f64, f64)>, from: (f64, f64), to: (f64, f64)| {
        for i in 0..n {
            let t = i as f64 / n as f64;
            pts.push((from.0 + (to.0 - from.0) * t, from.1 + (to.1 - from.1) * t));
        }
    };
    let apex = (x0 + w / 2.0, 10.0 - depth);
    run(&mut pts, (x0 + w, 10.0), apex);
    run(&mut pts, apex, (x0, 10.0));
    pts.push((0.0, 10.0));
    let a = [Region::new(poly(&pts), vec![]).unwrap()];
    let b = [disc(v(2.0, 2.0), 1.0)];
    match difference(&a, &b, OffsetLimits::default()) {
        Err(e) => assert!(matches!(e, GeomError::BooleanFailed { .. }), "{e:?}"),
        Ok(res) => {
            // Inside the notch, half-way down: outside `a`, so outside the result.
            assert!(!inside(&res, v(apex.0, 10.0 - depth / 2.0)));
            assert!(boundary_distance(&res, v(apex.0, apex.1)) < 1e-9);
            assert!((area(&res) - (area(&a) - m::PI)).abs() < 1e-9);
        }
    }
}

/// Adaptive Z-level clearing on the corpus hemisphere: the tool's circle (radius 4) lay nearly on
/// an arc of the material (the same radius, centres 8.8e-7 mm apart), and both met the next arc
/// of the material at a shallow angle. That arc's end lay within `END_SNAP` of the circle, and
/// its computed crossing with the circle came out 1.2e-6 mm along from it: two meeting points
/// for one contact, pieces between them just longer than the stitching tolerance, and a boundary
/// that could not be closed. The crossing is that end now (`isect`'s `runs_together`). The
/// numbers are the failing level's, the rest of its boundary replaced by straight lines.
#[test]
fn a_circle_nearly_on_an_arc_meeting_the_next_at_a_shallow_angle_closes() {
    let vert = |x: f64, y: f64, bulge: f64| Vertex { p: v(x, y), bulge };
    let outer = Polyline::new(
        vec![
            vert(15.950000000000003, 46.800000000000004, -0.07042621236706449),
            vert(15.635695054723858, 44.57961905840614, -0.33092574777909567),
            vert(14.772255559259579, 39.88618099300693, 0.0),
            vert(25.0, 39.88618099300693, 0.0),
            vert(25.0, 46.800000000000004, 0.0),
        ],
        true,
    )
    .unwrap();
    let a = [Region::new(outer, vec![]).unwrap()];
    let circle = Polyline::new(
        vec![
            vert(14.772255548617071, 39.88618098309839, 0.9999999999999999),
            vert(9.320909694977614, 45.741334984831305, 0.9999999999999999),
        ],
        true,
    )
    .unwrap();
    let b = [Region::new(circle, vec![]).unwrap()];
    let res = difference(&a, &b, OffsetLimits::default()).unwrap();
    // What the circle covers of `a` is gone, the rest stays.
    assert_difference_on_grid(&a, &b, &res, v(9.0, 39.0), v(26.0, 47.5));
}

/// The number of points of a 400 × 400 grid over `lo`..`hi` where `res` disagrees with `a`
/// less `b`, asserted to be none.
fn assert_difference_on_grid(a: &[Region], b: &[Region], res: &[Region], lo: Vec2, hi: Vec2) {
    let n = 400;
    let mut wrong = 0;
    for i in 0..n {
        for j in 0..n {
            let p = v(
                lo.x + (hi.x - lo.x) * (i as f64 + 0.5) / n as f64,
                lo.y + (hi.y - lo.y) * (j as f64 + 0.5) / n as f64,
            );
            let want = inside(a, p) && !inside(b, p);
            if inside(res, p) != want {
                wrong += 1;
            }
        }
    }
    assert_eq!(wrong, 0, "{wrong} of {} grid points", n * n);
}

/// A crossing a little past the end of a corner arc of 2 µm radius is real, though the curves
/// run within `END_SNAP` of each other between the end and the crossing: they part just past
/// it (`isect`'s `runs_together` looks past the crossing too). A rectangle with such corners
/// less a circle over one of them.
#[test]
fn a_crossing_just_past_a_micrometre_corner_arc_is_kept() {
    let vert = |x: f64, y: f64, bulge: f64| Vertex { p: v(x, y), bulge };
    let (r, k) = (2e-6, 0.41421356237309503);
    let rounded = Polyline::new(
        vec![
            vert(r, 0.0, 0.0),
            vert(10.0 - r, 0.0, k),
            vert(10.0, r, 0.0),
            vert(10.0, 6.0 - r, k),
            vert(10.0 - r, 6.0, 0.0),
            vert(r, 6.0, k),
            vert(0.0, 6.0 - r, 0.0),
            vert(0.0, r, k),
        ],
        true,
    )
    .unwrap();
    let a = [Region::new(rounded, vec![]).unwrap()];
    let circle = Polyline::new(
        vec![
            vert(10.178652679275778, 5.953995948950588, 1.0),
            vert(9.39907557539027, 3.666320743926846, 1.0),
        ],
        true,
    )
    .unwrap();
    let b = [Region::new(circle, vec![]).unwrap()];
    let res = difference(&a, &b, OffsetLimits::default()).unwrap();
    assert!((area(&res) - 57.2037).abs() < 1e-4, "{}", area(&res));
    assert_difference_on_grid(&a, &b, &res, v(-0.5, -0.5), v(10.5, 6.5));
}
