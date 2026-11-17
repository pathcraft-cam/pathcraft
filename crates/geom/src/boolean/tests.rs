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
    for case in 0..300 {
        let (a, b): (Vec<Region>, Vec<Region>) = match case % 5 {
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
        let (a, b, lo, hi) = if case % 2 == 1 {
            let t = 2.0 * m::PI * rnd();
            let turn = |rs: &[Region]| rs.iter().map(|r| rotated(r, t)).collect::<Vec<_>>();
            (turn(&a), turn(&b), v(-24.0, -24.0), v(24.0, 24.0))
        } else {
            (a, b, v(-6.0, -6.0), v(16.0, 16.0))
        };
        let r = assert_identities(&a, &b, &format!("case {case}"));
        check_definition(&a, &b, &r, lo, hi, 40);
        cases += 1;
    }
    assert!(cases > 250, "{cases}");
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
