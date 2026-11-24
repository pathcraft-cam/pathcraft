use super::*;
use pathcraft_geom::Vec3;

const R: f64 = 4.0;
const TOL: f64 = 1e-9;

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

fn line(a: Vec2, b: Vec2) -> Segment {
    Segment { a, b, bulge: 0.0 }
}

/// Straight moves through the points.
fn path(pts: &[Vec2]) -> Vec<Segment> {
    pts.windows(2).map(|w| line(w[0], w[1])).collect()
}

fn sampling(spacing: f64) -> Sampling {
    Sampling {
        spacing,
        max_samples: 100_000,
    }
}

fn eng(material: &[Region], c: Vec2, d: Vec2) -> Engagement {
    engagement(material, c, d, R).unwrap()
}

fn close(a: f64, b: f64, tol: f64) -> bool {
    (a - b).abs() <= tol
}

/// A tool at the end of the slot it cut, moving on along it: the front half lies on the slot's
/// end circle with the material outside, π. The material is the plate without the slot, drawn
/// as one outline with the slot's end as an arc.
#[test]
fn full_width_slot_is_pi() {
    let slot = Region::new(
        Polyline::new(
            vec![
                Vertex::line(v(-50.0, -50.0)),
                Vertex::line(v(50.0, -50.0)),
                Vertex::line(v(50.0, 50.0)),
                Vertex::line(v(-50.0, 50.0)),
                Vertex::line(v(-50.0, R)),
                // Clockwise half circle around the origin, from (0, R) to (0, −R) via (R, 0).
                Vertex::arc(v(0.0, R), -1.0),
                Vertex::line(v(0.0, -R)),
                Vertex::line(v(-50.0, -R)),
            ],
            true,
        )
        .unwrap(),
        vec![],
    )
    .unwrap();
    let e = eng(std::slice::from_ref(&slot), v(0.0, 0.0), v(1.0, 0.0));
    assert_eq!(e.angle, m::PI);
    assert_eq!(
        e.arcs,
        [EngagedArc {
            from: -m::PI / 2.0,
            to: m::PI / 2.0
        }]
    );
    // Moving back down the slot meets nothing.
    assert_eq!(
        eng(std::slice::from_ref(&slot), v(0.0, 0.0), v(-1.0, 0.0)).angle,
        0.0
    );
    // Slightly into the material, still a full slot.
    assert!(close(
        eng(&[slot], v(0.5, 0.0), v(1.0, 0.0)).angle,
        m::PI,
        TOL
    ));

    // The same by removal: a slot cut through a plate in three moves; every sample, the
    // junctions included, is a full slot.
    let plate = [rect(-50.0, -50.0, 50.0, 50.0)];
    let moves = path(&[v(-30.0, 0.0), v(-10.0, 0.0), v(5.0, 0.0), v(30.0, 0.0)]);
    let (p, left) = along_removing(&plate, &moves, R, sampling(1.0)).unwrap();
    assert!(p.samples.len() > 60);
    for s in &p.samples {
        assert!(close(s.engagement.angle, m::PI, TOL), "{s:?}");
    }
    let removed = 60.0 * 2.0 * R + m::PI * R * R;
    let area: f64 = left.iter().map(Region::area).sum();
    assert!(close(area, 100.0 * 100.0 - removed, 1e-6), "{area}");
}

/// A straight cut at radial depth a: the material is y ≥ r − a beside the tool (moving +x), so
/// the front half is engaged from angle arcsin(1 − a/r) to π/2: arccos(1 − a/r). The same in
/// any direction.
#[test]
fn radial_depth() {
    for a in [0.01, 0.5, 1.0, 2.0, 4.0, 6.0, 7.99] {
        let wall = [rect(-50.0, R - a, 50.0, 50.0)];
        let e = eng(&wall, v(0.0, 0.0), v(3.0, 0.0));
        let expect = m::acos(1.0 - a / R);
        assert!(
            close(e.angle, expect, TOL),
            "a {a}: {} vs {expect}",
            e.angle
        );
        assert_eq!(e.arcs.len(), 1);
        assert!(close(e.arcs[0].to, m::PI / 2.0, TOL));
        // Turned by 30°: the wall turned with it.
        let (s, c) = (m::sin(m::PI / 6.0), m::cos(m::PI / 6.0));
        let rot = |p: Vec2| v(c * p.x - s * p.y, s * p.x + c * p.y);
        let outer: Vec<(f64, f64)> = [
            v(-50.0, R - a),
            v(50.0, R - a),
            v(50.0, 50.0),
            v(-50.0, 50.0),
        ]
        .iter()
        .map(|&p| {
            let q = rot(p) + v(7.0, -3.0);
            (q.x, q.y)
        })
        .collect();
        let turned = [Region::new(poly(&outer), vec![]).unwrap()];
        let e = eng(&turned, v(7.0, -3.0), rot(v(1.0, 0.0)));
        assert!(
            close(e.angle, expect, 1e-9),
            "a {a}: {} vs {expect}",
            e.angle
        );
    }
    // Measured along a straight cut beside the wall with removal: the same at every sample.
    let a = 1.5;
    let wall = [rect(-50.0, R - a, 50.0, 50.0)];
    let (p, _) = along_removing(
        &wall,
        &path(&[v(-20.0, 0.0), v(20.0, 0.0)]),
        R,
        sampling(2.0),
    )
    .unwrap();
    for s in &p.samples {
        assert!(
            close(s.engagement.angle, m::acos(1.0 - a / R), TOL),
            "{s:?}"
        );
    }
}

/// An inside 90° corner of contour-parallel clearing with stepover a.
///
/// Derivation. The previous loop ran along x = −a (upwards) and turned left at (−a, −a) into
/// y = −a (leftwards); it cleared C, the points within r of it. The current loop runs a further
/// out: leg 1 along x = 0 upwards to the corner at the origin, leg 2 along y = 0 leftwards.
/// Far from the corner each leg cuts at radial depth a: β = arccos(1 − a/r). Arriving at the
/// corner (centre at the origin, moving +y) the front half is the upper half circle, angles 0 to
/// π. A point at angle θ in [0, π/2] has x, y ≥ 0 > −a, so it is outside both bands of C, and
/// its distance² to the previous corner (−a, −a) is r² + 2ar(cos θ + sin θ) + 2a² > r², so it is
/// outside C's corner disc: material. For θ in (π/2, π) the circle leaves the material where it
/// enters the band of leg y = −a, at its edge y = r − a: sin θ = 1 − a/r, θ* = π/2 + β, where
/// x = −√(2ar − a²) ≤ −a (as r ≥ a); before θ* the point stays out of the corner disc, since
/// cos θ + sin θ falls on (π/2, π) and at θ* exceeds −a/r ((r − a)² > 0). So the engagement on
/// arrival is θ* = π/2 + arccos(1 − a/r): a quarter turn more than on the straight. After the
/// turn (moving −x) the front half is θ in [π/2, 3π/2], engaged on [π/2, θ*]: β again.
#[test]
fn inside_corner_peak() {
    let plate = [rect(-60.0, -60.0, 60.0, 60.0)];
    for a in [0.5, 1.0, 2.0, 3.0] {
        let before = path(&[v(-a, -40.0), v(-a, -a), v(-40.0, -a)]);
        let (_, material) = along_removing(&plate, &before, R, sampling(5.0)).unwrap();
        let current = path(&[v(0.0, -40.0), v(0.0, 0.0), v(-40.0, 0.0)]);
        let (p, _) = along_removing(&material, &current, R, sampling(0.25)).unwrap();
        let beta = m::acos(1.0 - a / R);
        let peak = m::PI / 2.0 + beta;
        assert!(close(p.max, peak, TOL), "a {a}: {} vs {peak}", p.max);
        let at = &p.samples[p.max_at.unwrap()];
        assert_eq!((at.move_index, at.t), (0, 1.0), "a {a}");
        assert_eq!(at.centre, v(0.0, 0.0));
        // Far from the corner (and from the previous loop's ends at −40), on both legs, and
        // right after the turn: β.
        for s in &p.samples {
            let (x, y) = (s.centre.x, s.centre.y);
            let far = (y < -(a + 2.0 * R) && y > -30.0) || (x < -(2.0 * R) && x > -30.0);
            if far || (s.move_index == 1 && s.t == 0.0) {
                assert!(close(s.engagement.angle, beta, TOL), "a {a}: {s:?}");
            }
            assert!(s.engagement.angle <= peak + TOL);
        }
        // The engagement rises towards the corner on leg 1.
        let leg1: Vec<f64> = p
            .samples
            .iter()
            .filter(|s| s.move_index == 0)
            .map(|s| s.engagement.angle)
            .collect();
        assert!(leg1.windows(2).all(|w| w[1] >= w[0] - TOL), "a {a}");
    }
}

/// An outside corner of the material: the quadrant x ≤ 0, y ≤ 0, cut at radial depth a by a
/// tool moving +y along x = r − a past the corner. The material on the front half (angles 0 to
/// π) is x ≤ 0, angles π − β to π, and y ≤ 0, sin θ ≤ −y₀/r for a centre at height y₀. So the
/// engagement is β until y₀ = −r·sin β, then arcsin(−y₀/r), falling to 0 at the corner's
/// height and staying 0.
#[test]
fn outside_corner() {
    let a = 1.0;
    let beta = m::acos(1.0 - a / R);
    let block = [rect(-50.0, -50.0, 0.0, 0.0)];
    let x = R - a;
    let p = along(&block, &path(&[v(x, -20.0), v(x, 10.0)]), R, sampling(0.1)).unwrap();
    assert!(close(p.max, beta, TOL));
    for s in &p.samples {
        let y0 = s.centre.y;
        let expect = if y0 >= 0.0 {
            0.0
        } else {
            beta.min(m::asin_free(-y0 / R))
        };
        assert!(
            close(s.engagement.angle, expect, 1e-9),
            "y0 {y0}: {} vs {expect}",
            s.engagement.angle
        );
        if expect > 0.0 {
            assert_eq!(s.engagement.arcs.len(), 1);
            assert!(close(s.engagement.arcs[0].to, m::PI, 1e-9));
        }
    }
}

/// arcsin through `geom::m`: atan2(x, √(1 − x²)).
mod m {
    pub use pathcraft_geom::m::*;
    pub fn asin_free(x: f64) -> f64 {
        atan2(x, (1.0 - x * x).max(0.0).sqrt())
    }
}

#[test]
fn outside_inside_and_tangent() {
    let plate = [rect(-50.0, -50.0, 50.0, 50.0)];
    let d = v(0.0, 1.0);
    // Fully outside, fully inside.
    let e = eng(&plate, v(100.0, 0.0), d);
    assert_eq!((e.angle, e.arcs.len()), (0.0, 0));
    assert_eq!(eng(&plate, v(0.0, 0.0), d).angle, m::PI);
    assert_eq!(eng(&[], v(0.0, 0.0), d).angle, 0.0);
    // A wall touching the edge from outside, at the front and at the side: nothing engaged.
    let front = [rect(-50.0, R, 50.0, 50.0)];
    assert!(eng(&front, v(0.0, 0.0), d).angle < 1e-6);
    let side = [rect(R, -50.0, 50.0, 50.0)];
    assert!(eng(&side, v(0.0, 0.0), d).angle < 1e-6);
    // The tool in a hole of its own size: the material lies all round outside its edge, π; a
    // disc of material exactly the tool's: nothing outside the edge, 0.
    let pocket = [Region::new(
        poly(&[(-50.0, -50.0), (50.0, -50.0), (50.0, 50.0), (-50.0, 50.0)]),
        vec![circle(v(3.0, 2.0), R)],
    )
    .unwrap()];
    assert!(close(eng(&pocket, v(3.0, 2.0), d).angle, m::PI, TOL));
    let own = [Region::new(circle(v(3.0, 2.0), R), vec![]).unwrap()];
    assert_eq!(eng(&own, v(3.0, 2.0), d).angle, 0.0);
}

/// Holes of radius ρ centred on the tool's edge each cut out an arc of half-angle γ with
/// ρ² = 2r²(1 − cos γ); four of them in the front half and one behind.
#[test]
fn many_arcs() {
    let rho = 0.5;
    let gamma = m::acos(1.0 - rho * rho / (2.0 * R * R));
    let c = v(1.0, 2.0);
    let d = v(1.0, 1.0);
    let base = m::PI / 4.0;
    let holes: Vec<Polyline> = [-60.0f64, -20.0, 20.0, 60.0, 180.0]
        .iter()
        .map(|deg| {
            let t = base + m::deg_to_rad(*deg);
            circle(c + v(m::cos(t), m::sin(t)) * R, rho)
        })
        .collect();
    let plate = [Region::new(
        poly(&[(-50.0, -50.0), (50.0, -50.0), (50.0, 50.0), (-50.0, 50.0)]),
        holes,
    )
    .unwrap()];
    let e = eng(&plate, c, d);
    assert!(close(e.angle, m::PI - 8.0 * gamma, TOL), "{}", e.angle);
    assert_eq!(e.arcs.len(), 5);
    assert!(close(e.arcs[0].from, base - m::PI / 2.0, TOL));
    assert!(close(e.arcs[4].to, base + m::PI / 2.0, TOL));
    for (arc, deg) in e.arcs.iter().skip(1).zip([-60.0, -20.0, 20.0, 60.0]) {
        assert!(close(arc.from, base + m::deg_to_rad(deg) + gamma, TOL));
    }
}

#[test]
fn errors() {
    let plate = [rect(-50.0, -50.0, 50.0, 50.0)];
    let d = v(1.0, 0.0);
    let c = v(0.0, 0.0);
    let nan = f64::NAN;
    assert_eq!(
        engagement(&plate, v(nan, 0.0), d, R),
        Err(EngagementError::NonFinite {
            what: "tool centre"
        })
    );
    assert_eq!(
        engagement(&plate, c, v(f64::INFINITY, 0.0), R),
        Err(EngagementError::NonFinite { what: "direction" })
    );
    for r in [0.0, -1.0, nan, f64::INFINITY] {
        assert_eq!(engagement(&plate, c, d, r), Err(EngagementError::BadRadius));
        assert_eq!(
            along(&plate, &path(&[c, d]), r, sampling(1.0)),
            Err(EngagementError::BadRadius)
        );
    }
    assert_eq!(
        engagement(&plate, c, v(0.0, 0.0), R),
        Err(EngagementError::NoDirection)
    );
    assert_eq!(
        engagement(&plate, c, v(1e-320, 0.0), R),
        Err(EngagementError::NoDirection)
    );
    let moves = path(&[v(0.0, 0.0), v(10.0, 0.0)]);
    for s in [0.0, -1.0] {
        assert_eq!(
            along(&plate, &moves, R, sampling(s)),
            Err(EngagementError::BadSpacing)
        );
    }
    assert_eq!(
        along(&plate, &moves, R, sampling(nan)),
        Err(EngagementError::NonFinite {
            what: "sample spacing"
        })
    );
    assert_eq!(
        along(&plate, &[line(v(nan, 0.0), c)], R, sampling(1.0)),
        Err(EngagementError::NonFinite { what: "move" })
    );
    // The cap: 10 mm at 1 mm is 11 samples.
    let cap = |max_samples| Sampling {
        spacing: 1.0,
        max_samples,
    };
    assert_eq!(along(&plate, &moves, R, cap(11)).unwrap().samples.len(), 11);
    assert_eq!(
        along(&plate, &moves, R, cap(10)),
        Err(EngagementError::TooManySamples { limit: 10 })
    );
    // A tiny spacing on a long move fails before anything is allocated.
    let tiny = Sampling {
        spacing: 1e-300,
        max_samples: 1000,
    };
    assert_eq!(
        along_removing(&plate, &moves, R, tiny),
        Err(EngagementError::TooManySamples { limit: 1000 })
    );
    assert_eq!(
        along(&plate, &moves, R, cap(usize::MAX))
            .unwrap()
            .samples
            .len(),
        11
    );
    assert_eq!(
        EngagementError::TooManySamples { limit: 1 }.code(),
        "too_large"
    );
    assert_eq!(EngagementError::BadRadius.code(), "invalid_value");
}

fn chain(points: &[(f64, f64, f64)], bends: Vec<Bend>) -> Chain {
    Chain {
        points: points.iter().map(|&(x, y, z)| Vec3::new(x, y, z)).collect(),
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
    }
}

/// A chain: a plunge (no samples, listed as skipped), a line and a quarter arc, projected
/// along +Z; the same as the polyline through the same points.
#[test]
fn chains_and_polylines() {
    let c = chain(
        &[
            (0.0, 0.0, 5.0),
            (0.0, 0.0, -1.0),
            (10.0, 0.0, -1.0),
            (20.0, 10.0, -1.0),
        ],
        vec![
            Bend::Straight,
            Bend::Straight,
            Bend::Arc {
                center: Vec3::new(10.0, 10.0, 0.0),
                ccw: true,
            },
        ],
    );
    let moves = chain_moves(&c, UnitVec3::Z).unwrap();
    assert_eq!(moves.len(), 3);
    assert_eq!(moves[0].b, moves[0].a);
    assert!(close(moves[2].bulge, m::tan(m::PI / 8.0), 1e-15));
    let pl = Polyline::new(
        vec![
            Vertex::line(v(0.0, 0.0)),
            Vertex::arc(v(10.0, 0.0), m::tan(m::PI / 8.0)),
            Vertex::line(v(20.0, 10.0)),
        ],
        false,
    )
    .unwrap();
    let material = [rect(-50.0, 2.0, 50.0, 50.0)];
    let p = along(&material, &moves, R, sampling(0.5)).unwrap();
    let q = along(
        &material,
        &pl.segments().collect::<Vec<_>>(),
        R,
        sampling(0.5),
    )
    .unwrap();
    assert_eq!(p.skipped, [0]);
    assert_eq!(p.samples.len(), q.samples.len());
    for (s, t) in p.samples.iter().zip(&q.samples) {
        assert_eq!(s.move_index, t.move_index + 1);
        assert!(close(s.engagement.angle, t.engagement.angle, 1e-12));
    }
    let last = p.samples.last().unwrap();
    assert!(close(last.distance, 10.0 + 10.0 * m::PI / 2.0, 1e-9));
    assert!((last.direction - v(0.0, 1.0)).length() < 1e-12);
    assert_eq!(last.centre, v(20.0, 10.0));
    // At the arc's start (centre (10, 0), moving +x) the material y ≥ 2 is at radial depth
    // r − 2 = 2: arccos(1 − 2/4) = π/3.
    let first_arc = p.samples.iter().find(|s| s.move_index == 2).unwrap();
    assert!(close(first_arc.engagement.angle, m::PI / 3.0, TOL));

    // Errors: another axis, bends that do not fit, an arc around its own end point.
    assert_eq!(
        chain_moves(&c, UnitVec3::X),
        Err(EngagementError::UnsupportedAxis)
    );
    let bad = chain(&[(0.0, 0.0, 0.0), (1.0, 0.0, 0.0)], vec![Bend::Straight; 3]);
    assert!(matches!(
        chain_moves(&bad, UnitVec3::Z),
        Err(EngagementError::BadChain { .. })
    ));
    let around = chain(
        &[(0.0, 0.0, 0.0), (1.0, 0.0, 0.0)],
        vec![Bend::Arc {
            center: Vec3::new(1.0, 0.0, 0.0),
            ccw: false,
        }],
    );
    assert!(matches!(
        chain_moves(&around, UnitVec3::Z),
        Err(EngagementError::BadChain { .. })
    ));
    let nan = chain(&[(0.0, f64::NAN, 0.0), (1.0, 0.0, 0.0)], vec![]);
    assert!(matches!(
        chain_moves(&nan, UnitVec3::Z),
        Err(EngagementError::NonFinite { .. })
    ));
}

/// The region swept along arcs (wider and tighter than the tool, both turning directions) and
/// along a move without length is the set of points within r of the move.
#[test]
fn swept_regions_match_their_definition() {
    let cases = [
        Segment {
            a: v(10.0, 0.0),
            b: v(0.0, 10.0),
            bulge: m::tan(m::PI / 8.0),
        },
        Segment {
            a: v(0.0, 10.0),
            b: v(10.0, 0.0),
            bulge: -m::tan(m::PI / 8.0),
        },
        Segment {
            a: v(2.0, 0.0),
            b: v(-2.0, 0.0),
            bulge: 1.0,
        },
        Segment {
            a: v(1.0, 0.0),
            b: v(0.0, 1.0),
            bulge: m::tan(3.0 * m::PI / 8.0),
        },
        line(v(3.0, 3.0), v(-4.0, 1.0)),
        line(v(3.0, 3.0), v(3.0, 3.0)),
    ];
    for s in cases {
        let sw = swept(&s, R).unwrap();
        let mut checked = 0;
        for i in 0..80 {
            for j in 0..80 {
                let p = v(
                    -10.0 + 25.0 * i as f64 / 80.0,
                    -10.0 + 25.0 * j as f64 / 80.0,
                );
                let dist = distance_to_move(&s, p);
                if (dist - R).abs() < 1e-6 {
                    continue;
                }
                assert_eq!(
                    sw.iter().any(|r| r.contains(p)),
                    dist < R,
                    "{s:?} at {p}, {dist}"
                );
                checked += 1;
            }
        }
        assert!(checked > 6000);
    }
}

/// Distance from `p` to a line or arc move, by dense sampling of the arc (test only).
fn distance_to_move(s: &Segment, p: Vec2) -> f64 {
    match s.arc() {
        None => {
            let d = s.b - s.a;
            let dd = d.dot(d);
            if dd == 0.0 {
                return (p - s.a).length();
            }
            let t = ((p - s.a).dot(d) / dd).clamp(0.0, 1.0);
            (p - (s.a + d * t)).length()
        }
        Some(g) => {
            let r0 = s.a - g.center;
            let rp = p - g.center;
            let ang = m::atan2(r0.cross(rp), r0.dot(rp));
            let turn = 2.0 * m::PI;
            let along = if g.sweep > 0.0 { ang } else { -ang }.rem_euclid(turn);
            if along <= g.sweep.abs() {
                (rp.length() - g.radius).abs()
            } else {
                (p - s.a).length().min((p - s.b).length())
            }
        }
    }
}

/// Removing along a path with arcs leaves exactly the material outside every swept move, and
/// an arc measured with removal reads the same as without on its first move.
#[test]
fn removal_along_arcs() {
    let plate = [rect(-30.0, -30.0, 30.0, 30.0)];
    let moves = vec![
        line(v(-20.0, -10.0), v(0.0, -10.0)),
        Segment {
            a: v(0.0, -10.0),
            b: v(0.0, 10.0),
            bulge: 1.0,
        },
        line(v(0.0, 10.0), v(-20.0, 10.0)),
        Segment {
            a: v(-20.0, 10.0),
            b: v(-20.0, 0.0),
            bulge: -1.0,
        },
    ];
    let (p, left) = along_removing(&plate, &moves, R, sampling(1.0)).unwrap();
    for i in 0..60 {
        for j in 0..60 {
            let q = v(-29.5 + i as f64, -29.5 + j as f64);
            let dist = moves
                .iter()
                .map(|s| distance_to_move(s, q))
                .fold(f64::INFINITY, f64::min);
            if (dist - R).abs() < 1e-6 {
                continue;
            }
            assert_eq!(left.iter().any(|r| r.contains(q)), dist > R, "at {q}");
        }
    }
    // Through solid material the first three moves read a full slot. The last arc starts by
    // turning back over the third move's slot: nothing in front at its start.
    for s in p.samples.iter().filter(|s| s.move_index < 3) {
        assert!(close(s.engagement.angle, m::PI, TOL), "{s:?}");
    }
    let back = p.samples.iter().find(|s| s.move_index == 3).unwrap();
    assert!((back.direction - v(1.0, 0.0)).length() < 1e-12);
    assert_eq!(back.engagement.angle, 0.0);
    assert!(p.samples.iter().all(|s| s.engagement.angle <= m::PI + TOL));
}

#[test]
fn hostile_input_never_panics() {
    let plate = [rect(-50.0, -50.0, 50.0, 50.0)];
    for c in [v(1e300, 1e300), v(-1e308, 0.0), v(1e-300, 0.0)] {
        let _ = engagement(&plate, c, v(1.0, 1.0), 1e300);
        let _ = engagement(&plate, c, v(1e300, -1e300), 1e-300);
        let _ = along(&plate, &[line(c, v(0.0, 0.0))], 1.0, sampling(1e200));
        let _ = along_removing(&plate, &[line(c, v(0.0, 0.0))], 1.0, sampling(1e200));
        let _ = swept(&line(c, v(0.0, 0.0)), 1e300);
    }
    let huge = Segment {
        a: v(0.0, 0.0),
        b: v(1.0, 0.0),
        bulge: 1e300,
    };
    let _ = along(&plate, &[huge], 1.0, sampling(0.5));
    let _ = swept(&huge, 1.0);
}

/// The engagement as it is defined, without the prepared boundary: every boundary segment is
/// met with the circle, every piece classified with `Region::contains`.
fn plain(material: &[Region], c: Vec2, dir: Vec2, r: f64) -> Engagement {
    let nrm = dir.perp();
    let half = m::PI / 2.0;
    let mut cuts = vec![-half, half];
    for region in material {
        for b in std::iter::once(region.outer()).chain(region.holes()) {
            for s in b.segments() {
                let mut pts = Vec::new();
                meet(&s, s.arc(), c, r, &mut pts);
                for p in pts {
                    let w = p - c;
                    let phi = m::atan2(w.dot(nrm), w.dot(dir));
                    if phi > -half && phi < half {
                        cuts.push(phi);
                    }
                }
            }
        }
    }
    cuts.sort_by(f64::total_cmp);
    let base = m::atan2(dir.y, dir.x);
    let mut arcs: Vec<EngagedArc> = Vec::new();
    let mut angle = 0.0;
    for w in cuts.windows(2) {
        let (p0, p1) = (w[0], w[1]);
        if p1 - p0 <= MIN_PIECE {
            continue;
        }
        let mid = 0.5 * (p0 + p1);
        let probe = c + (dir * m::cos(mid) + nrm * m::sin(mid)) * (r + OUTSIDE);
        if !material.iter().any(|reg| reg.contains(probe)) {
            continue;
        }
        angle += p1 - p0;
        match arcs.last_mut() {
            Some(last) if last.to >= base + p0 - 2.0 * MIN_PIECE => last.to = base + p1,
            _ => arcs.push(EngagedArc {
                from: base + p0,
                to: base + p1,
            }),
        }
    }
    Engagement { angle, arcs }
}

/// A plate with a round hole and a square one, a second plate beside it, and what a tool of
/// 1.5 mm leaves of them after a few straight and curved moves: boundaries of lines and arcs
/// of every size, in several regions.
fn cut_plates() -> Vec<Region> {
    let plate = Region::new(
        poly(&[(0.0, 0.0), (40.0, 0.0), (40.0, 30.0), (0.0, 30.0)]),
        vec![
            circle(v(12.0, 14.0), 5.0),
            poly(&[(24.0, 8.0), (32.0, 8.0), (32.0, 16.0), (24.0, 16.0)]),
        ],
    )
    .unwrap();
    let mut material = vec![plate, rect(44.0, 2.0, 52.0, 28.0)];
    let moves = [
        line(v(-3.0, 24.0), v(43.0, 21.0)),
        Segment {
            a: v(5.0, 5.0),
            b: v(9.0, 5.0),
            bulge: 1.0,
        },
        Segment {
            a: v(30.0, 27.0),
            b: v(36.0, 21.0),
            bulge: -0.4,
        },
        line(v(36.0, 3.0), v(48.0, 9.0)),
        Segment {
            a: v(18.0, 20.0),
            b: v(18.0, 20.5),
            bulge: 1.0,
        },
    ];
    for s in &moves {
        material = remove_swept(&material, s, 1.5).unwrap();
    }
    assert!(material.len() >= 3, "{} regions", material.len());
    material
}

/// The prepared boundary leaves out only what cannot count: a point is in the material
/// exactly when a region contains it, on rows through the boundary's vertices too, and a
/// measurement reads bit for bit what meeting every segment and asking every region reads.
#[test]
fn prepared_material_reads_what_the_regions_read() {
    let material = cut_plates();
    let prepared = Prepared::new(&material);
    let mut scratch = Scratch::default();
    let mut rows: Vec<f64> = (0..=140).map(|k| -2.0 + 0.25 * f64::from(k)).collect();
    for region in &material {
        for b in std::iter::once(region.outer()).chain(region.holes()) {
            rows.extend(b.vertices().iter().map(|vx| vx.p.y));
        }
    }
    let (mut inside, mut outside) = (0, 0);
    for &y in &rows {
        for k in 0..=450 {
            let p = v(-2.0 + 0.125 * f64::from(k) + 1e-3, y);
            let want = material.iter().any(|reg| reg.contains(p));
            assert_eq!(prepared.contains(p, &mut scratch), want, "{p}");
            if want {
                inside += 1;
            } else {
                outside += 1;
            }
        }
    }
    assert!(
        inside > 10_000 && outside > 10_000,
        "{inside} in, {outside} out"
    );

    let mut cutting = 0;
    for r in [0.4, 1.5, 3.0] {
        for i in 0..=56 {
            for j in 0..=34 {
                let c = v(-1.0 + f64::from(i), -1.0 + f64::from(j) * 0.97);
                let turn = 0.7 * f64::from(i + 3 * j);
                let dir = v(m::cos(turn), m::sin(turn));
                let got = measure(&prepared, &mut scratch, c, dir, r);
                assert_eq!(got, plain(&material, c, dir, r), "{c} {dir} {r}");
                cutting += usize::from(got.angle > 0.0 && got.angle < m::PI);
            }
        }
    }
    assert!(cutting > 1000, "{cutting} positions cut");

    // Along a path, on the regions and on what was prepared from them.
    let moves = [
        line(v(-3.0, 10.0), v(55.0, 12.0)),
        Segment {
            a: v(55.0, 12.0),
            b: v(20.0, 26.0),
            bulge: 0.6,
        },
    ];
    let on = along_on(&prepared, &moves, 1.5, sampling(0.1)).unwrap();
    assert_eq!(on, along(&material, &moves, 1.5, sampling(0.1)).unwrap());
    for s in &on.samples {
        assert_eq!(s.engagement, plain(&material, s.centre, s.direction, 1.5));
    }
    assert_eq!(
        engagement_on(&prepared, v(20.0, 3.0), v(0.0, 2.0), 1.5).unwrap(),
        engagement(&material, v(20.0, 3.0), v(0.0, 2.0), 1.5).unwrap()
    );
}

/// No material, a point far outside it and a NaN are no reason to panic: nothing is engaged.
#[test]
fn prepared_material_without_boundary_or_with_far_points() {
    let empty = Prepared::new(&[]);
    let mut scratch = Scratch::default();
    assert!(!empty.contains(v(1.0, 2.0), &mut scratch));
    assert_eq!(
        measure(&empty, &mut scratch, v(0.0, 0.0), v(1.0, 0.0), R).angle,
        0.0
    );
    let plate = [rect(0.0, 0.0, 10.0, 10.0)];
    let prepared = Prepared::new(&plate);
    for p in [
        v(5.0, 1e300),
        v(5.0, -1e300),
        v(1e300, 5.0),
        v(f64::NAN, f64::NAN),
    ] {
        assert!(!prepared.contains(p, &mut scratch), "{p}");
    }
    assert!(prepared.contains(v(-1e300, 5.0), &mut scratch) == plate[0].contains(v(-1e300, 5.0)));
    assert_eq!(
        measure(&prepared, &mut scratch, v(1e300, 5.0), v(1.0, 0.0), R).angle,
        0.0
    );
    assert_eq!(eng(&plate, v(5.0, 5.0), v(1.0, 0.0)).angle, m::PI);
}
