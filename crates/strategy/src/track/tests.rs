use super::*;
use pathcraft_geom::Vertex;

fn v(x: f64, y: f64) -> Vec2 {
    Vec2::new(x, y)
}

/// A 20 × 10 rectangle with its corners rounded by radius 3, counter-clockwise.
fn rounded() -> Polyline {
    let b = m::tan(m::PI / 8.0); // a quarter turn
    Polyline::new(
        vec![
            Vertex::line(v(3.0, 0.0)),
            Vertex::arc(v(17.0, 0.0), b),
            Vertex::line(v(20.0, 3.0)),
            Vertex::arc(v(20.0, 7.0), b),
            Vertex::line(v(17.0, 10.0)),
            Vertex::arc(v(3.0, 10.0), b),
            Vertex::line(v(0.0, 7.0)),
            Vertex::arc(v(0.0, 3.0), b),
        ],
        true,
    )
    .unwrap()
}

/// A circle of radius `r` about the origin, counter-clockwise, as two half circles.
fn circle(r: f64) -> Polyline {
    Polyline::new(
        vec![Vertex::arc(v(r, 0.0), 1.0), Vertex::arc(v(-r, 0.0), 1.0)],
        true,
    )
    .unwrap()
}

/// The track's points with its arcs as chords within 1e-6 mm.
fn dense(t: &Track) -> Vec<Vec2> {
    let mut out: Vec<Vec2> = t.pts.first().copied().into_iter().collect();
    for (k, w) in t.pts.windows(2).enumerate() {
        match t.bends[k] {
            Bend2::Straight => out.push(w[1]),
            Bend2::Arc { center, ccw } => {
                let (r0, r1) = (w[0] - center, w[1] - center);
                let (a0, a1) = (m::atan2(r0.y, r0.x), m::atan2(r1.y, r1.x));
                let turn = if ccw { a1 - a0 } else { a0 - a1 }.rem_euclid(TAU);
                assert!(turn <= m::PI + 1e-12, "an arc of more than half a turn");
                assert!(
                    (r0.length() - r1.length()).abs() < 1e-9,
                    "arc ends off the circle"
                );
                let n = 2000;
                for i in 1..n {
                    let a = a0 + if ccw { 1.0 } else { -1.0 } * turn * i as f64 / n as f64;
                    out.push(center + v(m::cos(a), m::sin(a)) * r0.length());
                }
                out.push(w[1]);
            }
        }
    }
    out
}

fn length(t: &Track) -> f64 {
    dense(t).windows(2).map(|w| (w[1] - w[0]).length()).sum()
}

#[test]
fn a_loop_keeps_its_arcs_and_starts_in_the_middle_of_its_longest_edge() {
    let mut budget = 10_000;
    let t = Traced::new(&rounded(), Some(Side::Right), true, &mut budget).unwrap();
    // The longest straight edge is the first (y = 0): the loop starts in its middle.
    assert_eq!(t.lin[0], v(10.0, 0.0));
    assert!(budget < 10_000);
    let w = t.whole();
    assert!(w.is_closed());
    assert_eq!(w.pts[0], v(10.0, 0.0));
    // Four straight edges (the first one in two halves) and four quarter arcs.
    assert_eq!(w.pts.len(), 10);
    let arcs: Vec<_> = w
        .bends
        .iter()
        .filter(|b| matches!(b, Bend2::Arc { ccw: true, .. }))
        .collect();
    assert_eq!(arcs.len(), 4);
    let exact = 2.0 * 14.0 + 2.0 * 4.0 + 2.0 * m::PI * 3.0;
    assert!((length(&w) - exact).abs() < 1e-4, "{}", length(&w));
    // The linearisation is the polyline's own.
    let mut lin = rounded()
        .linearize_avoiding(LINEARIZE_TOL, 10_000, Some(Side::Right))
        .unwrap();
    lin.push(lin[0]);
    assert!(t.lin.iter().all(|p| lin.contains(p) || *p == v(10.0, 0.0)));
    assert_eq!(t.lin.len(), lin.len() + 1);
}

/// A loop that starts inside an arc (a circle's longest edge is one of its tangents or
/// chords) follows the linearisation to the circle and closes the same way; with the material
/// inside the circle, nothing comes closer to the centre than the radius.
#[test]
fn a_loop_started_inside_an_arc_reaches_the_circle_along_its_edges() {
    for (avoid, inside) in [
        (Some(Side::Left), false),
        (Some(Side::Right), true),
        (None, true),
    ] {
        let mut budget = 10_000;
        let t = Traced::new(&circle(5.0), avoid, true, &mut budget).unwrap();
        let w = t.whole();
        assert!(w.is_closed());
        assert_eq!(w.pts[0], t.lin[0]);
        // A chord's middle is inside the circle: straight moves to it and back, the rest
        // arcs. A tangent's middle touches the circle: arcs all round.
        let first = if inside {
            Bend2::Straight
        } else {
            Bend2::Arc {
                center: Vec2::ZERO,
                ccw: true,
            }
        };
        assert_eq!(w.bends.first(), Some(&first));
        assert_eq!(w.bends.last(), Some(&first));
        let arcs = w
            .bends
            .iter()
            .filter(|b| matches!(b, Bend2::Arc { .. }))
            .count();
        assert!((2..=4).contains(&arcs), "{arcs} arcs: {w:?}");
        assert!(w.pts.len() <= 9, "{} points", w.pts.len());
        for p in dense(&w) {
            let r = p.length();
            if inside {
                // Chords: on the circle or inside it by at most the tolerance.
                assert!(
                    (5.0 - LINEARIZE_TOL - 1e-9..=5.0 + 1e-9).contains(&r),
                    "{r}"
                );
            } else {
                // Tangents: never inside the circle.
                assert!(
                    (5.0 - 1e-9..=5.0 + LINEARIZE_TOL + 1e-9).contains(&r),
                    "{r}"
                );
            }
        }
        assert!((length(&w) - 2.0 * m::PI * 5.0).abs() < 1e-3);
    }
}

/// Stretches between two places on the linearisation start and end exactly there; in between
/// they run on the exact curve.
#[test]
fn stretches_end_exactly_where_they_are_asked_to() {
    let mut budget = 10_000;
    let t = Traced::new(&rounded(), Some(Side::Right), true, &mut budget).unwrap();
    let total = t.length();
    for (s0, s1) in [
        (1.0, 5.0),
        (2.0, 20.0),
        (13.0, 14.0),
        (14.1, 14.9),
        (30.0, total + 3.0),
        (total - 1.0, total + 12.0),
    ] {
        let (a, b) = (t.locate(s0), t.locate(s1));
        let st = t.stretch(a, b);
        assert_eq!(st.first(), Some(a.p));
        assert_eq!(st.last(), Some(b.p));
        let along = length(&st);
        assert!(
            (along - (s1 - s0)).abs() < 5e-3, // chords are ~1e-3 short per corner
            "{s0}..{s1}: {along} along the stretch"
        );
        // Never inside the rectangle grown by less than its corner radius.
        for p in dense(&st) {
            let dx = (3.0 - p.x).max(p.x - 17.0).max(0.0);
            let dy = (3.0 - p.y).max(p.y - 7.0).max(0.0);
            let d = (dx * dx + dy * dy).sqrt();
            assert!(d <= 3.0 + 1e-9, "{p}: {d}");
        }
    }
    // A stretch inside one arc's linearisation stays on it.
    let arc_from = 14.0 / 2.0 * 2.0 - 7.0 + 7.0 + 0.3; // inside the first corner
    let (a, b) = (t.locate(arc_from), t.locate(arc_from + 0.0005));
    let st = t.stretch(a, b);
    assert_eq!(st.first(), Some(a.p));
    assert_eq!(st.last(), Some(b.p));
    assert!(st.bends.iter().all(|b| *b == Bend2::Straight));
}

/// Pocket rings start on their first vertex and can be entered anywhere: round from a point
/// of an edge, back to it.
#[test]
fn a_ring_can_be_cut_round_from_any_point() {
    let mut budget = 10_000;
    let t = Traced::new(&circle(4.0), Some(Side::Right), false, &mut budget).unwrap();
    assert_eq!(t.lin[0], v(4.0, 0.0));
    let w = t.whole();
    // Two half circles, each split into two arcs of a quarter... or kept at a half.
    assert_eq!(w.pts[0], v(4.0, 0.0));
    assert!(w.bends.iter().all(|b| matches!(b, Bend2::Arc { .. })));
    assert!((length(&w) - 2.0 * m::PI * 4.0).abs() < 1e-4);
    let e = t.lin.len() / 3;
    let q = (t.lin[e] + t.lin[e + 1]) * 0.5;
    let r = t.round_from(q, e);
    assert!(r.is_closed());
    assert_eq!(r.pts[0], q);
    assert!((length(&r) - 2.0 * m::PI * 4.0).abs() < 1e-3);
    // Rotated to another of its points, a closed track stays the same path.
    let k = r.pts.len() / 2;
    let rot = r.rotated(k);
    assert_eq!(rot.pts[0], r.pts[k]);
    assert!(rot.is_closed());
    assert!((length(&rot) - length(&r)).abs() < 1e-9);
}

/// Arcs too small (or too large) for the posts stay linearised.
#[test]
fn tiny_arcs_stay_linearised() {
    let mut budget = 10_000;
    let t = Traced::new(&circle(0.04), Some(Side::Left), false, &mut budget).unwrap();
    let w = t.whole();
    assert!(w.bends.iter().all(|b| *b == Bend2::Straight));
    assert_eq!(w.pts, t.lin);
    // Outward polygons: never inside the circle.
    assert!(dense(&w).iter().all(|p| p.length() >= 0.04 - 1e-12));
}

#[test]
fn arc_moves_never_read_as_full_turns() {
    // Three quarters of a circle in one move are split in two.
    let mut t = Track::at(v(1.0, 0.0));
    t.arc_to(v(0.0, -1.0), Vec2::ZERO, true, 1.5 * m::PI);
    assert_eq!(t.pts.len(), 3);
    assert!((t.pts[1] - v(m::cos(0.75 * m::PI), m::sin(0.75 * m::PI))).length() < 1e-12);
    // A turn by nothing that rounding puts just past the start is no arc.
    let mut t = Track::at(v(1.0, 0.0));
    t.arc_to(v(1.0, -1e-13), Vec2::ZERO, true, 0.5);
    assert!(t.bends.iter().all(|b| *b == Bend2::Straight));
    // An arc a hair long is a straight move.
    let mut t = Track::at(v(1.0, 0.0));
    t.arc_to(v(m::cos(1e-7), m::sin(1e-7)), Vec2::ZERO, true, 0.5);
    assert_eq!(t.bends, [Bend2::Straight]);
    // Directions at both ends follow the arc's tangent.
    let mut t = Track::at(v(1.0, 0.0));
    t.arc_to(v(0.0, 1.0), Vec2::ZERO, true, m::PI);
    assert!((t.start_direction() - v(0.0, 1.0)).length() < 1e-12);
    assert!((t.end_direction() - v(-1.0, 0.0)).length() < 1e-12);
    let (pts, bends) = t.lift(-2.0);
    assert_eq!(pts[1], Vec3::new(0.0, 1.0, -2.0));
    assert_eq!(
        bends,
        [Bend::Arc {
            center: Vec3::new(0.0, 0.0, -2.0),
            ccw: true
        }]
    );
}
