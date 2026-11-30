use super::*;
use crate::Polyline;
use crate::Segment;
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

/// A slot around the segment from (x0, y) to (x1, y) with half width `r`.
fn slot(x0: f64, x1: f64, y: f64, r: f64) -> Polyline {
    Polyline::new(
        vec![
            Vertex::line(v(x0, y - r)),
            Vertex::arc(v(x1, y - r), 1.0),
            Vertex::line(v(x1, y + r)),
            Vertex::arc(v(x0, y + r), 1.0),
        ],
        true,
    )
    .unwrap()
}

/// A rectangle with its corners rounded by radius `r`.
fn rounded(x0: f64, y0: f64, x1: f64, y1: f64, r: f64) -> Polyline {
    let b = m::tan(m::PI / 8.0);
    Polyline::new(
        vec![
            Vertex::line(v(x0 + r, y0)),
            Vertex::arc(v(x1 - r, y0), b),
            Vertex::line(v(x1, y0 + r)),
            Vertex::arc(v(x1, y1 - r), b),
            Vertex::line(v(x1 - r, y1)),
            Vertex::arc(v(x0 + r, y1), b),
            Vertex::line(v(x0, y1 - r)),
            Vertex::arc(v(x0, y0 + r), b),
        ],
        true,
    )
    .unwrap()
}

fn region(outer: Polyline, holes: Vec<Polyline>) -> Region {
    Region::new(outer, holes).unwrap()
}

fn axis(r: &Region) -> MedialAxis {
    medial_axis(r, &MedialOptions::default()).unwrap()
}

/// The distance from `p` to the region's boundary, by `isect`'s own formulas.
fn clearance(r: &Region, p: Vec2) -> f64 {
    std::iter::once(r.outer())
        .chain(r.holes())
        .flat_map(|pl| pl.segments())
        .map(|s: Segment| Seg::new(s).distance(p))
        .fold(f64::INFINITY, f64::min)
}

struct Rng(u64);

impl Rng {
    fn unit(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }

    fn range(&mut self, a: f64, b: f64) -> f64 {
        a + (b - a) * self.unit()
    }
}

fn components(a: &MedialAxis) -> usize {
    let n = a.nodes.len();
    let mut id: Vec<usize> = (0..n).collect();
    fn root(id: &mut [usize], mut i: usize) -> usize {
        while id[i] != i {
            id[i] = id[id[i]];
            i = id[i];
        }
        i
    }
    for e in &a.edges {
        let (x, y) = (root(&mut id, e.a as usize), root(&mut id, e.b as usize));
        id[x] = y;
    }
    (0..n).filter(|&i| root(&mut id, i) == i).count()
}

/// Independent loops of the graph: edges − nodes + components.
fn loops(a: &MedialAxis) -> usize {
    a.edges.len() + components(a) - a.nodes.len()
}

/// The largest `r − |m − x|` over the axis: how deep `x` lies in the union of the axis's
/// circles.
fn cover(a: &MedialAxis, x: Vec2) -> f64 {
    let mut best = f64::NEG_INFINITY;
    for nd in &a.nodes {
        best = best.max(nd.r - (nd.p - x).length());
    }
    for e in &a.edges {
        for w in e.points.windows(2) {
            let f = |t: f64| {
                let p = w[0].p + (w[1].p - w[0].p) * t;
                w[0].r + (w[1].r - w[0].r) * t - (p - x).length()
            };
            // Concave in t: ternary search.
            let (mut lo, mut hi) = (0.0, 1.0);
            for _ in 0..60 {
                let (a, b) = (lo + (hi - lo) / 3.0, hi - (hi - lo) / 3.0);
                if f(a) < f(b) {
                    lo = a;
                } else {
                    hi = b;
                }
            }
            best = best.max(f(lo)).max(f(0.0)).max(f(1.0));
        }
    }
    best
}

/// The properties every axis must have (the package's own list).
fn check(r: &Region, a: &MedialAxis, tol: f64, seed: u64) {
    let bb = r.bbox();
    let scale = bb.size().length().max(1.0);
    let eps = 4e-9 * scale;
    assert!(!a.nodes.is_empty());
    // Connected, one loop per hole.
    assert_eq!(components(a), 1, "components");
    assert_eq!(loops(a), r.holes().len(), "loops");
    for e in &a.edges {
        assert!(e.points.len() >= 2);
        let (na, nb) = (a.nodes[e.a as usize], a.nodes[e.b as usize]);
        let (first, last) = (e.points[0], e.points[e.points.len() - 1]);
        assert!((first.p - na.p).length() <= eps && (first.r - na.r).abs() <= eps);
        assert!((last.p - nb.p).length() <= eps && (last.r - nb.r).abs() <= eps);
        for (i, q) in e.points.iter().enumerate() {
            // The radius is the distance to the boundary, and the point is inside.
            let d = clearance(r, q.p);
            assert!(
                (d - q.r).abs() <= eps,
                "r {} vs clearance {d} at {}",
                q.r,
                q.p
            );
            if q.r > eps {
                assert!(r.contains(q.p), "{} is outside", q.p);
            }
            // Two boundary points realise it, except at a corner or an arc's centre.
            for f in [q.left, q.right] {
                assert!(clearance(r, f) <= eps, "foot {f} off the boundary");
                assert!(
                    ((f - q.p).length() - q.r).abs() <= eps,
                    "foot {f} of {}",
                    q.p
                );
            }
            let end = (i == 0)
                .then_some(na)
                .or((i + 1 == e.points.len()).then_some(nb));
            let special = end.is_some_and(|n| n.kind != MedialNodeKind::Inner);
            let apart = (q.left - q.right).length();
            if special {
                continue;
            }
            assert!(apart > 1e-7 * q.r, "one foot only at {}", q.p);
            // Left and right are what they say.
            if let Some(nx) = e.points.get(i + 1) {
                let dir = nx.p - q.p;
                assert!(dir.cross(q.left - q.p) > 0.0 && dir.cross(q.right - q.p) < 0.0);
            }
            // Across the axis the clearance only falls: the axis is its ridge.
            let across = (q.left - q.right) * (1.0 / apart);
            let h = (q.r / 16.0).min(1e-3);
            for side in [-1.0, 1.0] {
                let x = q.p + across * (side * h);
                let d = clearance(r, x);
                assert!(
                    d <= q.r + h * h / q.r + eps,
                    "{d} beside {} of r {}",
                    q.p,
                    q.r
                );
            }
        }
        // Between the points the straight segment stays within the tolerance.
        for w in e.points.windows(2) {
            for t in [0.25, 0.5, 0.75] {
                let p = w[0].p + (w[1].p - w[0].p) * t;
                let rr = w[0].r + (w[1].r - w[0].r) * t;
                let d = clearance(r, p);
                assert!((d - rr).abs() <= 2.0 * tol, "{d} vs {rr} at {p}");
            }
        }
    }
    for nd in &a.nodes {
        assert!((clearance(r, nd.p) - nd.r).abs() <= eps);
        if let MedialNodeKind::Corner { turn } = nd.kind {
            assert!(nd.r == 0.0 && turn > 0.0 && turn <= m::PI);
        }
    }
    // The circles of the axis cover the region: no branch is missing.
    let mut rng = Rng(seed | 1);
    let mut tried = 0;
    while tried < 300 {
        let x = v(rng.range(bb.min.x, bb.max.x), rng.range(bb.min.y, bb.max.y));
        if !r.contains(x) {
            continue;
        }
        tried += 1;
        let d = clearance(r, x);
        let c = cover(a, x);
        assert!(
            c >= d - 2.0 * tol - 1e-6,
            "{x} with clearance {d} is covered by {c}"
        );
    }
}

fn near(a: Vec2, b: Vec2) -> bool {
    (a - b).length() <= 1e-9
}

fn kinds(a: &MedialAxis) -> (usize, usize, usize) {
    let count = |f: fn(&MedialNodeKind) -> bool| a.nodes.iter().filter(|n| f(&n.kind)).count();
    (
        count(|k| matches!(k, MedialNodeKind::Corner { .. })),
        count(|k| matches!(k, MedialNodeKind::ArcCentre)),
        count(|k| matches!(k, MedialNodeKind::Inner)),
    )
}

#[test]
fn a_rectangle_has_its_five_segments() {
    let r = region(rect(0.0, 0.0, 40.0, 20.0), vec![]);
    let a = axis(&r);
    check(&r, &a, 1e-3, 1);
    assert_eq!(kinds(&a), (4, 0, 2));
    assert_eq!(a.edges.len(), 5);
    let (j0, j1) = (v(10.0, 10.0), v(30.0, 10.0));
    for e in &a.edges {
        // Straight between two lines: exact with its two ends.
        assert_eq!(e.points.len(), 2);
        let (p, q) = (a.nodes[e.a as usize], a.nodes[e.b as usize]);
        let (inner, other) = if p.kind == MedialNodeKind::Inner {
            (p, q)
        } else {
            (q, p)
        };
        assert!(near(inner.p, j0) || near(inner.p, j1));
        assert!((inner.r - 10.0).abs() <= 1e-9);
        match other.kind {
            MedialNodeKind::Corner { turn } => {
                assert!((turn - m::PI / 2.0).abs() < 1e-12);
                let corner = v(if near(inner.p, j0) { 0.0 } else { 40.0 }, other.p.y);
                assert_eq!(other.p, corner);
                assert!(other.p.y == 0.0 || other.p.y == 20.0);
            }
            _ => assert!(near(other.p, j0) || near(other.p, j1)),
        }
    }
}

#[test]
fn a_square_has_one_centre() {
    let r = region(rect(-3.0, -3.0, 3.0, 3.0), vec![]);
    let a = axis(&r);
    check(&r, &a, 1e-3, 2);
    assert_eq!((kinds(&a), a.edges.len()), ((4, 0, 1), 4));
    let c = a
        .nodes
        .iter()
        .find(|n| n.kind == MedialNodeKind::Inner)
        .unwrap();
    assert!(near(c.p, Vec2::ZERO) && (c.r - 3.0).abs() < 1e-9);
}

#[test]
fn a_disc_is_its_centre() {
    let r = region(circle(v(3.0, -2.0), 7.5), vec![]);
    let a = axis(&r);
    assert_eq!((a.nodes.len(), a.edges.len()), (1, 0));
    let n = a.nodes[0];
    assert!(near(n.p, v(3.0, -2.0)) && (n.r - 7.5).abs() < 1e-12);
    assert_eq!(n.kind, MedialNodeKind::ArcCentre);
}

#[test]
fn an_annulus_is_the_middle_circle() {
    let c = v(1.0, 2.0);
    let r = region(circle(c, 10.0), vec![circle(c, 4.0)]);
    let a = axis(&r);
    check(&r, &a, 1e-3, 3);
    // One loop without junctions: one node, one edge from it to itself.
    assert_eq!((a.nodes.len(), a.edges.len()), (1, 1));
    assert_eq!((a.edges[0].a, a.edges[0].b), (0, 0));
    let pts = &a.edges[0].points;
    let mut length = 0.0;
    for w in pts.windows(2) {
        length += (w[1].p - w[0].p).length();
        // The chord's sagitta is within the tolerance.
        let mid = (w[0].p + w[1].p) * 0.5;
        assert!(7.0 - (mid - c).length() <= 1e-3);
    }
    for q in pts {
        assert!(((q.p - c).length() - 7.0).abs() <= 1e-9 && (q.r - 3.0).abs() <= 1e-9);
        assert!(
            ((q.left - c).length() - 4.0)
                .abs()
                .min(((q.left - c).length() - 10.0).abs())
                < 1e-9
        );
    }
    assert!((length - 14.0 * m::PI).abs() < 0.01, "{length}");
}

#[test]
fn a_slot_has_its_spine() {
    let r = region(slot(0.0, 30.0, 5.0, 2.0), vec![]);
    let a = axis(&r);
    check(&r, &a, 1e-3, 4);
    assert_eq!((kinds(&a), a.edges.len()), ((0, 2, 0), 1));
    let e = &a.edges[0];
    assert_eq!(e.points.len(), 2);
    let mut ends = [e.points[0].p, e.points[1].p];
    ends.sort_by(|a, b| a.x.total_cmp(&b.x));
    assert!(near(ends[0], v(0.0, 5.0)) && near(ends[1], v(30.0, 5.0)));
    assert!(e.points.iter().all(|q| (q.r - 2.0).abs() <= 1e-12));
}

#[test]
fn a_rounded_rectangle_ends_in_its_fillet_centres() {
    let r = region(rounded(0.0, 0.0, 30.0, 16.0, 3.0), vec![]);
    let a = axis(&r);
    check(&r, &a, 1e-3, 5);
    assert_eq!((kinds(&a), a.edges.len()), ((0, 4, 2), 5));
    for n in &a.nodes {
        if n.kind == MedialNodeKind::ArcCentre {
            assert!((n.r - 3.0).abs() < 1e-12);
            assert!((n.p.x - 3.0).abs() < 1e-12 || (n.p.x - 27.0).abs() < 1e-12);
        }
    }
}

#[test]
fn an_l_shape_has_a_parabola_around_its_reflex_corner() {
    let r = region(
        poly(&[
            (0.0, 0.0),
            (30.0, 0.0),
            (30.0, 10.0),
            (12.0, 10.0),
            (12.0, 25.0),
            (0.0, 25.0),
        ]),
        vec![],
    );
    let a = axis(&r);
    check(&r, &a, 1e-3, 6);
    // Five convex corners; the reflex one has no branch.
    assert_eq!(kinds(&a).0, 5);
    assert!(a.nodes.iter().all(|n| !near(n.p, v(12.0, 10.0))));
    // Some edge has the reflex vertex as a foot along a curved (sampled) stretch.
    let curved = a.edges.iter().any(|e| {
        e.points.len() > 2
            && e.points
                .iter()
                .any(|q| q.left == v(12.0, 10.0) || q.right == v(12.0, 10.0))
    });
    assert!(curved);
}

/// Regions of every kind the package names, from a seeded generator.
fn generated(kind: usize, rng: &mut Rng) -> Region {
    let (w, h) = (rng.range(20.0, 60.0), rng.range(15.0, 40.0));
    match kind {
        0 => region(rect(0.0, 0.0, w, h), vec![]),
        1 => {
            let (a, b) = (rng.range(0.3, 0.7) * w, rng.range(0.3, 0.7) * h);
            region(
                poly(&[(0.0, 0.0), (w, 0.0), (w, b), (a, b), (a, h), (0.0, h)]),
                vec![],
            )
        }
        2 => {
            // Round holes.
            let r1 = rng.range(0.08, 0.2) * h;
            let r2 = rng.range(0.08, 0.2) * h;
            let c1 = v(rng.range(0.2, 0.3) * w, rng.range(0.3, 0.7) * h);
            let c2 = v(rng.range(0.65, 0.75) * w, rng.range(0.3, 0.7) * h);
            region(rect(0.0, 0.0, w, h), vec![circle(c1, r1), circle(c2, r2)])
        }
        3 => {
            // A rectangular hole, turned by a random angle.
            let (c, ang) = (v(0.5 * w, 0.5 * h), rng.range(0.0, m::PI));
            let (hw, hh) = (rng.range(0.1, 0.2) * w, rng.range(0.1, 0.2) * h);
            let (s, co) = (m::sin(ang), m::cos(ang));
            let pts: Vec<(f64, f64)> = [(-hw, -hh), (hw, -hh), (hw, hh), (-hw, hh)]
                .iter()
                .map(|&(x, y)| (c.x + x * co - y * s, c.y + x * s + y * co))
                .collect();
            region(rect(0.0, 0.0, w, h), vec![poly(&pts)])
        }
        4 => region(slot(0.0, w, 0.0, rng.range(1.0, 6.0)), vec![]),
        5 => {
            // A star.
            let n = 5 + (rng.unit() * 4.0) as usize;
            let (ro, ri) = (h, rng.range(0.35, 0.6) * h);
            let pts: Vec<(f64, f64)> = (0..2 * n)
                .map(|k| {
                    let a = k as f64 * m::PI / n as f64 + 0.1;
                    let r = if k % 2 == 0 { ro } else { ri };
                    (r * m::cos(a), r * m::sin(a))
                })
                .collect();
            region(poly(&pts), vec![])
        }
        6 => region(rounded(0.0, 0.0, w, h, rng.range(0.05, 0.45) * h), vec![]),
        7 => {
            // A disc with an off-centre round hole: the axis is an ellipse.
            let ro = h;
            let ri = rng.range(0.15, 0.3) * h;
            let c = v(rng.range(-0.4, 0.4) * h, rng.range(-0.4, 0.4) * h);
            region(circle(Vec2::ZERO, ro), vec![circle(c, ri)])
        }
        8 => {
            // A rectangle with an arc bulging out of one side and one biting into another.
            let out = rng.range(0.1, 0.9);
            let bite = -rng.range(0.1, 0.6);
            region(
                Polyline::new(
                    vec![
                        Vertex::line(v(0.0, 0.0)),
                        Vertex::arc(v(w, 0.0), out),
                        Vertex::line(v(w, h)),
                        Vertex::arc(v(0.0, h), bite),
                    ],
                    true,
                )
                .unwrap(),
                vec![],
            )
        }
        9 => {
            // A slot-shaped hole and a round one in a rounded rectangle.
            let hole = slot(0.2 * w, 0.45 * w, 0.5 * h, rng.range(0.04, 0.1) * h);
            let c = circle(
                v(0.82 * w, rng.range(0.3, 0.7) * h),
                rng.range(0.04, 0.1) * w,
            );
            region(rounded(0.0, 0.0, w, h, 0.1 * h), vec![hole, c])
        }
        10 => {
            // A jagged outline: random radii around a centre, with a round hole.
            let n = 8 + (rng.unit() * 30.0) as usize;
            let pts: Vec<(f64, f64)> = (0..n)
                .map(|k| {
                    let a = (k as f64 + rng.range(0.2, 0.8)) * 2.0 * m::PI / n as f64;
                    let r = rng.range(0.45, 1.0) * h;
                    (r * m::cos(a), r * m::sin(a))
                })
                .collect();
            region(
                poly(&pts),
                vec![circle(Vec2::ZERO, rng.range(0.05, 0.3) * h)],
            )
        }
        _ => {
            // A random convex polygon with extra collinear vertices on its sides.
            let n = 5 + (rng.unit() * 6.0) as usize;
            let mut pts = Vec::new();
            for k in 0..n {
                let a = (k as f64 + rng.range(0.1, 0.9)) * 2.0 * m::PI / n as f64;
                pts.push((h * m::cos(a), 0.7 * h * m::sin(a)));
            }
            let mut all = Vec::new();
            for k in 0..n {
                let (p, q) = (pts[k], pts[(k + 1) % n]);
                all.push(p);
                all.push((0.5 * (p.0 + q.0), 0.5 * (p.1 + q.1)));
            }
            region(poly(&all), vec![])
        }
    }
}

#[test]
fn generated_regions_have_the_axis_properties() {
    let mut rng = Rng(0x5eed_ed1a_1a15_u64);
    let (mut nodes, mut edges, mut points) = (0, 0, 0);
    for round in 0..96 {
        let r = generated(round % 12, &mut rng);
        let a = medial_axis(&r, &MedialOptions::default())
            .unwrap_or_else(|e| panic!("round {round}: {e}"));
        check(&r, &a, 1e-3, round as u64 + 100);
        nodes += a.nodes.len();
        edges += a.edges.len();
        points += a.edges.iter().map(|e| e.points.len()).sum::<usize>();
    }
    println!("96 regions: {nodes} nodes, {edges} edges, {points} points");
}

/// A polygon standing for a circle of radius `r`, `n` sides.
fn ngon(c: Vec2, r: f64, n: usize) -> Polyline {
    let pts: Vec<(f64, f64)> = (0..n)
        .map(|k| {
            let a = k as f64 * 2.0 * m::PI / n as f64;
            (c.x + r * m::cos(a), c.y + r * m::sin(a))
        })
        .collect();
    poly(&pts)
}

#[test]
fn corners_keep_their_branches_and_smooth_vertices_lose_them() {
    // Every corner of a 12-gon turns by 30°: twelve branches into one centre.
    let r = region(ngon(Vec2::ZERO, 10.0, 12), vec![]);
    let a = axis(&r);
    check(&r, &a, 1e-3, 7);
    assert_eq!((kinds(&a), a.edges.len()), ((12, 0, 1), 12));
    for n in &a.nodes {
        if let MedialNodeKind::Corner { turn } = n.kind {
            assert!((turn - m::PI / 6.0).abs() < 1e-12);
        }
    }
    // A rectangle whose top side has a vertex pushed out: a turn of 2e-3 rad is a corner
    // with its branch, one of 5e-4 rad (below the default 1e-3) is smooth.
    let bent = |turn: f64| {
        let lift = 20.0 * m::tan(turn / 2.0);
        region(
            poly(&[
                (0.0, 0.0),
                (40.0, 0.0),
                (40.0, 20.0),
                (20.0, 20.0 + lift),
                (0.0, 20.0),
            ]),
            vec![],
        )
    };
    let sharp = axis(&bent(2e-3));
    check(&bent(2e-3), &sharp, 1e-3, 8);
    assert_eq!(kinds(&sharp).0, 5);
    let top = sharp
        .nodes
        .iter()
        .find(|n| (n.p.x - 20.0).abs() < 1e-9 && n.p.y > 20.0)
        .unwrap();
    assert!(matches!(top.kind, MedialNodeKind::Corner { turn } if (turn - 2e-3).abs() < 1e-9));
    let smooth = axis(&bent(5e-4));
    check(&bent(5e-4), &smooth, 1e-3, 9);
    assert_eq!((kinds(&smooth), smooth.edges.len()), ((4, 0, 2), 5));
    // The option moves the line.
    let all = MedialOptions {
        min_corner_turn: 1e-4,
        ..MedialOptions::default()
    };
    assert_eq!(kinds(&medial_axis(&bent(5e-4), &all).unwrap()).0, 5);
    // A circle drawn as 7200 sides (turns of 8.7e-4 rad): every branch is dropped and the
    // axis is the centre, as for the disc.
    let fine = axis(&region(ngon(Vec2::ZERO, 10.0, 7200), vec![]));
    assert_eq!((fine.nodes.len(), fine.edges.len()), (1, 0));
    assert!(fine.nodes[0].p.length() < 1e-7 && (fine.nodes[0].r - 10.0).abs() < 1e-5);
}

#[test]
fn sharp_and_degenerate_shapes() {
    // A needle: a 2° corner.
    let needle = region(poly(&[(0.0, 0.0), (60.0, -1.0), (60.0, 1.0)]), vec![]);
    let a = axis(&needle);
    check(&needle, &a, 1e-3, 10);
    assert_eq!((kinds(&a), a.edges.len()), ((3, 0, 1), 3));
    // A thin triangle with corners of 1.1° and 4.7°: the circumcentres of the corners'
    // triangles lie far outside it (it was reported unresolved before they were handled).
    let thin = region(
        poly(&[
            (-9.927978866728475, 6.2696062037313105),
            (-4.839630889194936, 1.9956825093669508),
            (17.749398240591233, -13.313287613838757),
        ]),
        vec![],
    );
    let a = axis(&thin);
    check(&thin, &a, 1e-3, 17);
    assert_eq!((kinds(&a), a.edges.len()), ((3, 0, 1), 3));
    // A lens of two arcs: two cusp-like corners, one straight spine.
    let lens = region(
        Polyline::new(
            vec![
                Vertex::arc(v(-10.0, 0.0), 0.3),
                Vertex::arc(v(10.0, 0.0), 0.3),
            ],
            true,
        )
        .unwrap(),
        vec![],
    );
    let a = axis(&lens);
    check(&lens, &a, 1e-3, 11);
    assert_eq!((kinds(&a), a.edges.len()), ((2, 0, 0), 1));
    assert!(a.edges[0].points.iter().all(|q| q.p.y.abs() < 1e-9));
    // Tiny fillets (radius 1e-3 on a 30 mm part) still end the branches in their centres.
    let tiny = region(rounded(0.0, 0.0, 30.0, 16.0, 1e-3), vec![]);
    let a = axis(&tiny);
    check(&tiny, &a, 1e-3, 12);
    assert_eq!(kinds(&a), (0, 4, 2));
    // A long thin strip.
    let strip = region(rect(0.0, 0.0, 500.0, 0.05), vec![]);
    let a = axis(&strip);
    check(&strip, &a, 1e-3, 13);
    assert_eq!((kinds(&a), a.edges.len()), ((4, 0, 2), 5));
    // A hole 1e-4 from the outer arc.
    let close = region(
        circle(Vec2::ZERO, 10.0),
        vec![circle(v(6.0, 0.0), 4.0 - 1e-4)],
    );
    let a = axis(&close);
    check(&close, &a, 1e-3, 14);
    // Far from the origin.
    let far = region(
        rect(1e6, 1e6, 1e6 + 40.0, 1e6 + 20.0),
        vec![circle(v(1e6 + 20.0, 1e6 + 10.0), 4.0)],
    );
    let opts = MedialOptions {
        tolerance: 0.5,
        ..MedialOptions::default()
    };
    let a = medial_axis(&far, &opts).unwrap();
    assert_eq!((components(&a), loops(&a)), (1, 1));
}

#[test]
fn bad_input_is_an_error_with_a_place() {
    let unresolved = |r: &Region, why: UnresolvedCause| {
        let e = medial_axis(r, &MedialOptions::default());
        match e {
            Err(MedialAxisError::Unresolved { at, cause }) if cause == why => at,
            other => panic!("{other:?}"),
        }
    };
    use UnresolvedCause::*;
    // A hole touching the outer boundary.
    let at = unresolved(
        &region(rect(0.0, 0.0, 20.0, 20.0), vec![circle(v(16.0, 10.0), 4.0)]),
        SelfContact,
    );
    assert!(near(at, v(20.0, 10.0)), "{at}");
    // Two holes touching each other at a vertex.
    let at = unresolved(
        &region(
            rect(0.0, 0.0, 40.0, 20.0),
            vec![rect(5.0, 5.0, 10.0, 10.0), rect(10.0, 10.0, 15.0, 15.0)],
        ),
        SelfContact,
    );
    assert!(near(at, v(10.0, 10.0)), "{at}");
    // A hole outside the outer boundary, one inside another, and two crossing.
    let at = unresolved(
        &region(
            rect(0.0, 0.0, 20.0, 20.0),
            vec![rect(30.0, 5.0, 35.0, 10.0)],
        ),
        MisplacedHole,
    );
    assert!(
        [30.0, 35.0].contains(&at.x) && [5.0, 10.0].contains(&at.y),
        "{at}"
    );
    let at = unresolved(
        &region(
            rect(0.0, 0.0, 20.0, 20.0),
            vec![rect(5.0, 5.0, 15.0, 15.0), rect(8.0, 8.0, 12.0, 12.0)],
        ),
        MisplacedHole,
    );
    assert!(
        [8.0, 12.0].contains(&at.x) && [8.0, 12.0].contains(&at.y),
        "{at}"
    );
    let at = unresolved(
        &region(
            rect(0.0, 0.0, 40.0, 20.0),
            vec![rect(5.0, 5.0, 15.0, 15.0), rect(10.0, 8.0, 25.0, 12.0)],
        ),
        SelfContact,
    );
    assert!(
        (at.x - 15.0).abs() < 1e-9 || (at.x - 10.0).abs() < 1e-9,
        "{at}"
    );
    // A boundary crossing itself.
    let crossing = region(
        poly(&[
            (0.0, 0.0),
            (20.0, 0.0),
            (20.0, 10.0),
            (5.0, -5.0),
            (0.0, 10.0),
        ]),
        vec![],
    );
    let at = unresolved(&crossing, SelfContact);
    assert!(at.y.abs() < 1e-9, "{at}");
    let text = medial_axis(&crossing, &MedialOptions::default())
        .unwrap_err()
        .to_string();
    assert!(
        text.ends_with("the boundary touches or crosses itself there"),
        "{text}"
    );
    // Two holes 2e-8 mm apart, less than the spacing: their sides' ends meet the other hole
    // within `isect`'s tolerance, whichever way the region is turned, and the tangent joins
    // of a rounded rectangle or a slot around them are no contact (the meeting points
    // computed for such joins are not always the vertices).
    for (k, outer) in [
        rect(0.0, 0.0, 40.0, 20.0),
        rounded(0.0, 0.0, 40.0, 20.0, 3.0),
        slot(10.0, 30.0, 10.0, 10.0),
    ]
    .into_iter()
    .enumerate()
    {
        for ang in [0.0, 0.4, 1.9] {
            let (sn, cs) = (m::sin(ang), m::cos(ang));
            let turned = |pl: &Polyline| {
                Polyline::new(
                    pl.vertices()
                        .iter()
                        .map(|q| {
                            Vertex::arc(
                                v(q.p.x * cs - q.p.y * sn, q.p.x * sn + q.p.y * cs),
                                q.bulge,
                            )
                        })
                        .collect(),
                    true,
                )
                .unwrap()
            };
            let holes = [
                rect(15.0, 5.0, 20.0, 15.0),
                rect(20.0 + 2e-8, 5.0, 25.0, 15.0),
            ];
            let r = region(turned(&outer), holes.iter().map(turned).collect());
            assert!(!simple(&r));
            let at = unresolved(&r, SelfContact);
            // Back in the unturned frame: an end of the gap.
            let back = v(at.x * cs + at.y * sn, -at.x * sn + at.y * cs);
            assert!(
                (back.x - 20.0).abs() < 1e-6
                    && [5.0, 15.0].iter().any(|y| (back.y - y).abs() < 1e-6),
                "outer {k}, angle {ang}: {back}"
            );
        }
    }
    // A valid region that is not resolved (open: the axis turns around the centre of the first
    // arc, which ends in a corner of 3.7°) is reported as a limit of the sampling too.
    let shallow = region(
        Polyline::new(
            vec![
                Vertex::arc(v(1.812723625816691, 10.132610325813843), 0.642603327520165),
                Vertex::line(v(-7.630547567321795, 10.102268454853327)),
                Vertex::line(v(-18.411752944876984, -18.41195783684133)),
                Vertex::line(v(-7.590001803743821, -9.613183979920352)),
                Vertex::arc(
                    v(-10.621651169213106, -7.595007041004877),
                    -0.34133223381831035,
                ),
                Vertex::line(v(4.104250607315684, -14.755539897454009)),
            ],
            true,
        )
        .unwrap(),
        vec![],
    );
    assert!(simple(&shallow));
    unresolved(&shallow, Resolution);
    let text = medial_axis(&shallow, &MedialOptions::default())
        .unwrap_err()
        .to_string();
    assert!(text.contains("does not touch or cross itself"), "{text}");
    // Options and ranges.
    let sq = region(rect(0.0, 0.0, 20.0, 20.0), vec![]);
    for (tolerance, min_corner_turn) in [
        (0.0, 1e-3),
        (f64::NAN, 1e-3),
        (1e-12, 1e-3),
        (1e-3, 0.0),
        (1e-3, 4.0),
    ] {
        let o = MedialOptions {
            tolerance,
            min_corner_turn,
            ..MedialOptions::default()
        };
        assert_eq!(
            medial_axis(&sq, &o),
            Err(MedialAxisError::Geom(GeomError::BadTolerance))
        );
    }
    let huge = region(rect(0.0, 0.0, 1e10, 20.0), vec![]);
    assert_eq!(
        medial_axis(&huge, &MedialOptions::default()),
        Err(MedialAxisError::OutOfRange)
    );
}

#[test]
fn work_is_bounded_and_cancellable() {
    let r = region(ngon(Vec2::ZERO, 20.0, 90), vec![circle(v(3.0, 0.0), 5.0)]);
    let limits = |max_samples, max_points| MedialOptions {
        limits: MedialLimits {
            max_samples,
            max_points,
        },
        ..MedialOptions::default()
    };
    assert_eq!(
        medial_axis(&r, &limits(50, 1000)),
        Err(MedialAxisError::Geom(GeomError::TooComplex { limit: 50 }))
    );
    assert_eq!(
        medial_axis(&r, &limits(100_000, 10)),
        Err(MedialAxisError::Geom(GeomError::TooComplex { limit: 10 }))
    );
    // Cancelled at any checkpoint; uncancelled, the token changes nothing.
    let plain = axis(&r);
    let token = Cancel::new();
    assert_eq!(
        medial_axis_cancellable(&r, &MedialOptions::default(), &token).as_ref(),
        Ok(&plain)
    );
    let checks = token.checks();
    assert!(checks > 20, "{checks}");
    for at in [0, 1, checks / 3, checks / 2, checks - 1] {
        let got = medial_axis_cancellable(&r, &MedialOptions::default(), &Cancel::after(at));
        assert_eq!(got, Err(MedialAxisError::Cancelled), "checkpoint {at}");
    }
    // The same input gives the same bits.
    assert_eq!(format!("{:?}", axis(&r)), format!("{plain:?}"));
}

#[test]
fn the_tolerance_bounds_the_sampling() {
    // A disc with an off-centre hole: the axis is an ellipse with foci at the two centres.
    let (c, ro, ri) = (v(4.0, 0.0), 20.0, 5.0);
    let r = region(circle(Vec2::ZERO, ro), vec![circle(c, ri)]);
    let on_ellipse = |p: Vec2| (p.length() + (p - c).length() - (ro + ri)).abs();
    let mut counts = Vec::new();
    for tol in [1e-1, 1e-2, 1e-3, 1e-4] {
        let o = MedialOptions {
            tolerance: tol,
            ..MedialOptions::default()
        };
        let a = medial_axis(&r, &o).unwrap();
        check(&r, &a, tol, 15);
        let pts = &a.edges[0].points;
        let mut worst: f64 = 0.0;
        for w in pts.windows(2) {
            assert!(on_ellipse(w[0].p) < 1e-9);
            for k in 1..16 {
                let t = k as f64 / 16.0;
                let p = w[0].p + (w[1].p - w[0].p) * t;
                let rr = w[0].r + (w[1].r - w[0].r) * t;
                // |PF₁| + |PF₂| changes by up to twice the distance from the ellipse.
                worst = worst
                    .max(on_ellipse(p) / 2.0)
                    .max((clearance(&r, p) - rr).abs());
            }
        }
        assert!(worst <= tol, "{worst} for {tol}");
        // Not wastefully fine either: the worst chord uses a fair part of the tolerance.
        assert!(worst >= tol / 50.0, "{worst} for {tol}");
        counts.push(pts.len());
    }
    assert!(counts.windows(2).all(|w| w[0] < w[1]), "{counts:?}");
    println!("ellipse points per tolerance: {counts:?}");
}

/// A gear-like outline of `teeth` teeth with a ring of round holes: a representative part.
fn gear(teeth: usize, holes: usize) -> Region {
    let mut pts = Vec::new();
    for k in 0..teeth {
        let a = |f: f64| (k as f64 + f) * 2.0 * m::PI / teeth as f64;
        for (f, r) in [(0.0, 40.0), (0.2, 46.0), (0.5, 46.0), (0.7, 40.0)] {
            pts.push((r * m::cos(a(f)), r * m::sin(a(f))));
        }
    }
    let ring = (0..holes)
        .map(|k| {
            let a = k as f64 * 2.0 * m::PI / holes as f64;
            circle(v(24.0 * m::cos(a), 24.0 * m::sin(a)), 5.0)
        })
        .chain([circle(Vec2::ZERO, 8.0)])
        .collect();
    region(poly(&pts), ring)
}

#[test]
fn a_gear_with_holes() {
    let r = gear(24, 6);
    let a = axis(&r);
    check(&r, &a, 1e-3, 16);
    assert_eq!(loops(&a), 7);
    assert_eq!(kinds(&a).0, 48);
}

/// Run with `--ignored --nocapture` for the runtimes in the commit message.
#[test]
#[ignore = "a measurement, not a check"]
#[allow(clippy::disallowed_methods)]
fn measure() {
    for (name, r) in [
        ("gear 24 teeth, 7 holes", gear(24, 6)),
        ("gear 240 teeth, 13 holes", gear(240, 12)),
        (
            "3600-gon with a hole",
            region(ngon(Vec2::ZERO, 30.0, 3600), vec![circle(v(5.0, 0.0), 8.0)]),
        ),
        (
            "rounded rectangle",
            region(rounded(0.0, 0.0, 30.0, 16.0, 3.0), vec![]),
        ),
    ] {
        let els = r.outer().segments().count()
            + r.holes()
                .iter()
                .map(|h| h.segments().count())
                .sum::<usize>();
        let token = Cancel::new();
        let t = std::time::Instant::now();
        let a = medial_axis_cancellable(&r, &MedialOptions::default(), &token).unwrap();
        let dt = t.elapsed();
        let pts: usize = a.edges.iter().map(|e| e.points.len()).sum();
        println!(
            "{name}: {els} elements -> {} nodes, {} edges, {pts} points, {} checks, {dt:?}",
            a.nodes.len(),
            a.edges.len(),
            token.checks()
        );
    }
}

/// Whether no two boundary segments meet except neighbours at their shared vertex, and every
/// hole lies inside the outer boundary and outside the other holes.
fn simple(r: &Region) -> bool {
    let loops: Vec<&Polyline> = std::iter::once(r.outer()).chain(r.holes()).collect();
    let segs: Vec<(usize, Seg)> = loops
        .iter()
        .enumerate()
        .flat_map(|(i, pl)| pl.segments().map(move |s| (i, Seg::new(s))))
        .collect();
    for (i, (li, s)) in segs.iter().enumerate() {
        for (lj, t) in segs.iter().skip(i + 1) {
            for (p, _, _) in crate::isect::intersections(s, t) {
                // The meeting point of an arc and its neighbour is computed, not copied; for a
                // tangent join it is tenths of a micrometre from the vertex.
                let at = |q: Vec2| (p - q).length() <= 1e-6 * r.bbox().size().length().max(1.0);
                let shared = li == lj && ((s.b == t.a && at(s.b)) || (t.b == s.a && at(t.b)));
                if !shared {
                    return false;
                }
            }
        }
    }
    r.holes().iter().enumerate().all(|(i, h)| {
        let p = h.vertices()[0].p;
        r.outer().contains(p)
            && r.holes()
                .iter()
                .enumerate()
                .all(|(j, o)| i == j || !o.contains(p))
    })
}

#[test]
fn arbitrary_boundaries_give_an_axis_or_an_error() {
    // Random vertices and bulges: most outlines cross themselves, and the holes land anywhere.
    let mut rng = Rng(0x0bad_cafe_f00d_u64);
    let (mut good, mut bad) = (0, 0);
    for round in 0..1200 {
        let ring = |rng: &mut Rng, c: Vec2, size: f64| {
            let n = 3 + (rng.unit() * 6.0) as usize;
            let vs = (0..n)
                .map(|_| {
                    let p = c + v(rng.range(-size, size), rng.range(-size, size));
                    let bulge = if rng.unit() < 0.3 {
                        rng.range(-1.2, 1.2)
                    } else {
                        0.0
                    };
                    Vertex::arc(p, bulge)
                })
                .collect();
            Polyline::new(vs, true).ok()
        };
        let Some(outer) = ring(&mut rng, Vec2::ZERO, 20.0) else {
            continue;
        };
        let mut holes = Vec::new();
        if round % 3 == 0 {
            let c = v(rng.range(-10.0, 10.0), rng.range(-10.0, 10.0));
            holes.extend(ring(&mut rng, c, 4.0));
        }
        let Ok(r) = Region::new(outer, holes) else {
            continue;
        };
        match medial_axis(&r, &MedialOptions::default()) {
            Ok(a) => {
                good += 1;
                check(&r, &a, 1e-3, round);
            }
            Err(MedialAxisError::Unresolved { at, cause }) => {
                bad += 1;
                assert!(at.is_finite());
                assert!(
                    !simple(&r),
                    "round {round}: a valid region is unresolved at {at}"
                );
                // The message names what is wrong with the boundary.
                assert!(
                    matches!(
                        cause,
                        UnresolvedCause::SelfContact | UnresolvedCause::MisplacedHole
                    ),
                    "round {round}: {cause:?} at {at}"
                );
            }
            Err(e) => panic!("round {round}: {e}"),
        }
    }
    println!("arbitrary boundaries: {good} axes, {bad} errors");
    assert!(good >= 20 && bad >= 20, "{good} {bad}");
}

/// The union of two discs of radius `r` whose centres are `d` apart (`d < 2r`): two arcs of
/// more than a semicircle that meet in two reflex vertices.
fn two_discs(r: f64, d: f64) -> Region {
    let h = (r * r - 0.25 * d * d).sqrt();
    let sweep = 2.0 * m::PI - 2.0 * m::atan2(h, 0.5 * d);
    let b = m::tan(0.25 * sweep);
    region(
        Polyline::new(
            vec![
                Vertex::arc(v(0.5 * d, -h), b),
                Vertex::arc(v(0.5 * d, h), b),
            ],
            true,
        )
        .unwrap(),
        vec![],
    )
}

/// A disc of radius `r` around the origin with a slot of half width `w` leaving it at angle
/// `ang`, to `len` from the centre, with a square end.
fn keyhole(r: f64, w: f64, len: f64, ang: f64) -> Region {
    let x0 = (r * r - w * w).sqrt();
    let sweep = 2.0 * m::PI - 2.0 * m::atan2(w, x0);
    let (s, c) = (m::sin(ang), m::cos(ang));
    let t = |x: f64, y: f64| v(x * c - y * s, x * s + y * c);
    region(
        Polyline::new(
            vec![
                Vertex::line(t(x0, -w)),
                Vertex::line(t(len, -w)),
                Vertex::line(t(len, w)),
                Vertex::arc(t(x0, w), m::tan(0.25 * sweep)),
            ],
            true,
        )
        .unwrap(),
        vec![],
    )
}

/// Two discs of radius `r` around (0, 0) and (d, 0) joined by a bar of half width `w`.
fn dumbbell(r: f64, w: f64, d: f64) -> Region {
    let x0 = (r * r - w * w).sqrt();
    let sweep = 2.0 * m::PI - 2.0 * m::atan2(w, x0);
    let b = m::tan(0.25 * sweep);
    region(
        Polyline::new(
            vec![
                Vertex::line(v(x0, -w)),
                Vertex::arc(v(d - x0, -w), b),
                Vertex::line(v(d - x0, w)),
                Vertex::arc(v(x0, w), b),
            ],
            true,
        )
        .unwrap(),
        vec![],
    )
}

/// A `w`×`h` rectangle whose top side carries a bump of bulge `b` from `x1` back to `x0`.
fn bump(w: f64, h: f64, x0: f64, x1: f64, b: f64) -> Region {
    region(
        Polyline::new(
            vec![
                Vertex::line(v(0.0, 0.0)),
                Vertex::line(v(w, 0.0)),
                Vertex::line(v(w, h)),
                Vertex::arc(v(x1, h), b),
                Vertex::line(v(x0, h)),
                Vertex::line(v(0.0, h)),
            ],
            true,
        )
        .unwrap(),
        vec![],
    )
}

fn checked(name: &str, r: &Region, seed: u64) -> MedialAxis {
    let a = medial_axis(r, &MedialOptions::default()).unwrap_or_else(|e| panic!("{name}: {e}"));
    check(r, &a, 1e-3, seed);
    a
}

/// Arcs of a semicircle or more between reflex vertices: the arc's far end is as near to the
/// points between its centre and its chord as the vertex is. All of these were reported as
/// unresolved ("the boundary touches or crosses itself").
#[test]
fn arcs_of_a_semicircle_or_more_between_reflex_vertices() {
    // A 20×6 rectangle with a semicircular bump: a branch from the bump's centre down to the
    // spine, between the bump's two vertices.
    let r = bump(20.0, 6.0, 8.0, 12.0, 1.0);
    let a = checked("semicircular bump", &r, 21);
    assert_eq!((kinds(&a), a.edges.len()), ((4, 1, 3), 7));
    let centre = a
        .nodes
        .iter()
        .find(|n| n.kind == MedialNodeKind::ArcCentre)
        .unwrap();
    assert!(near(centre.p, v(10.0, 6.0)) && (centre.r - 2.0).abs() < 1e-9);
    // The stem runs from the centre to where the bottom side is as near as the two vertices:
    // 4 + (6 − y)² = y², y = 10/3.
    assert!(a.nodes.iter().any(|n| near(n.p, v(10.0, 10.0 / 3.0))));
    // More than a semicircle, and the bump's own smaller neighbours.
    for (i, b) in [0.3, 0.9, 0.99, 1.01, 1.3, 2.0].into_iter().enumerate() {
        checked("bump", &bump(20.0, 6.0, 8.0, 12.0, b), 30 + i as u64);
    }
    // Two overlapping discs: the axis is the segment between their centres, between the two
    // vertices.
    let r = two_discs(5.0, 6.0);
    let a = checked("two discs", &r, 22);
    assert_eq!((kinds(&a), a.edges.len()), ((0, 2, 0), 1));
    assert!(a.edges[0].points.iter().all(|q| q.p.y.abs() < 1e-9));
    let waist = a.edges[0]
        .points
        .iter()
        .map(|q| q.r)
        .fold(f64::INFINITY, f64::min);
    assert!((waist - 4.0).abs() < 1e-3, "{waist}");
    // The same from two vertices with bulge 1.2, and with the discs nearly apart and nearly
    // one.
    let arcs = region(
        Polyline::new(
            vec![
                Vertex::arc(v(0.0, 0.0), 1.2),
                Vertex::arc(v(10.0, 0.0), 1.2),
            ],
            true,
        )
        .unwrap(),
        vec![],
    );
    let a = checked("two arcs of bulge 1.2", &arcs, 23);
    assert_eq!((kinds(&a), a.edges.len()), ((0, 2, 0), 1));
    checked("two discs nearly apart", &two_discs(5.0, 9.9), 24);
    checked("two discs nearly one", &two_discs(5.0, 0.5), 25);
    // A keyhole: from the disc's centre through the throat into the slot.
    for (i, ang) in [0.0, 0.7, 2.0, -1.3].into_iter().enumerate() {
        let r = keyhole(5.0, 1.0, 12.0, ang);
        let a = checked("keyhole", &r, 40 + i as u64);
        assert_eq!((kinds(&a), a.edges.len()), ((2, 1, 1), 3), "angle {ang}");
        let centre = a
            .nodes
            .iter()
            .find(|n| n.kind == MedialNodeKind::ArcCentre)
            .unwrap();
        assert!(near(centre.p, Vec2::ZERO) && (centre.r - 5.0).abs() < 1e-9);
    }
    // A dumbbell: one edge from centre to centre through the bar.
    let r = dumbbell(5.0, 1.0, 20.0);
    let a = checked("dumbbell", &r, 26);
    assert_eq!((kinds(&a), a.edges.len()), ((0, 2, 0), 1));
    let bar = a.edges[0]
        .points
        .iter()
        .filter(|q| (q.r - 1.0).abs() < 1e-9)
        .count();
    assert!(bar >= 2);
}

#[test]
fn generated_discs_slots_and_bumps_have_the_axis_properties() {
    let mut rng = Rng(0x00d1_5c5a_11d5_1075_u64);
    let (mut nodes, mut edges, mut points) = (0, 0, 0);
    for round in 0..120 {
        let (name, r) = match round % 4 {
            0 => {
                // A disc with a slot leaving it at any angle, from a hair's width to nearly
                // the disc's own.
                let rad = rng.range(2.0, 20.0);
                let w = rng.range(0.02, 0.95) * rad;
                let len = rad * rng.range(1.2, 4.0);
                let ang = rng.range(-m::PI, m::PI);
                ("keyhole", keyhole(rad, w, len, ang))
            }
            1 => {
                // Two overlapping discs, from nearly one to nearly apart.
                let rad = rng.range(1.0, 30.0);
                ("two discs", two_discs(rad, rng.range(0.02, 1.98) * rad))
            }
            2 => {
                // A rectangle with a bump of bulge 0.3 to 1.0 (to a semicircle).
                let (w, h) = (rng.range(20.0, 60.0), rng.range(4.0, 30.0));
                let x0 = rng.range(0.05, 0.6) * w;
                let x1 = x0 + rng.range(0.05, 0.35) * w;
                ("bump", bump(w, h, x0, x1, rng.range(0.3, 1.0)))
            }
            _ => {
                let rad = rng.range(2.0, 10.0);
                let w = rng.range(0.05, 0.9) * rad;
                ("dumbbell", dumbbell(rad, w, rad * rng.range(2.2, 6.0)))
            }
        };
        let a = medial_axis(&r, &MedialOptions::default())
            .unwrap_or_else(|e| panic!("round {round}, {name} {:?}: {e}", r.outer().vertices()));
        check(&r, &a, 1e-3, round as u64 + 500);
        nodes += a.nodes.len();
        edges += a.edges.len();
        points += a.edges.iter().map(|e| e.points.len()).sum::<usize>();
    }
    println!("120 regions: {nodes} nodes, {edges} edges, {points} points");
}

/// A star around the origin with a small polygon hole somewhere near its middle: the hole's
/// sides are shorter than the first spacing, so they have no samples but their vertices.
fn holed_star(rng: &mut Rng) -> Region {
    let n = 5 + (rng.unit() * 4.0) as usize;
    let ro = rng.range(10.0, 40.0);
    let ri = rng.range(0.4, 0.7) * ro;
    let turn = rng.range(0.0, m::PI);
    let pts: Vec<(f64, f64)> = (0..2 * n)
        .map(|k| {
            let a = k as f64 * m::PI / n as f64 + turn;
            let r = if k % 2 == 0 { ro } else { ri };
            (r * m::cos(a), r * m::sin(a))
        })
        .collect();
    let sides = 3 + (rng.unit() * 5.0) as usize;
    let c = v(rng.range(-0.15, 0.15) * ri, rng.range(-0.15, 0.15) * ri);
    let rh = rng.range(0.01, 0.2) * ri;
    let start = rng.range(0.0, m::PI);
    let hole: Vec<(f64, f64)> = (0..sides)
        .map(|k| {
            let a = start + (k as f64 + rng.range(-0.3, 0.3)) * 2.0 * m::PI / sides as f64;
            let r = rh * rng.range(0.6, 1.0);
            (c.x + r * m::cos(a), c.y + r * m::sin(a))
        })
        .collect();
    region(poly(&pts), vec![poly(&hole)])
}

#[test]
fn stars_with_small_polygon_holes_have_the_axis_properties() {
    let mut rng = Rng(0x0057_a50b_01e5_u64);
    let (mut nodes, mut edges, mut points) = (0, 0, 0);
    for round in 0..60 {
        let r = holed_star(&mut rng);
        let a = medial_axis(&r, &MedialOptions::default())
            .unwrap_or_else(|e| panic!("round {round}: {e}"));
        check(&r, &a, 1e-3, round as u64 + 900);
        nodes += a.nodes.len();
        edges += a.edges.len();
        points += a.edges.iter().map(|e| e.points.len()).sum::<usize>();
    }
    println!("60 holed stars: {nodes} nodes, {edges} edges, {points} points");
}
