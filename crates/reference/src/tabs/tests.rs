use super::*;
use pathcraft_geom::Vertex;
use pathcraft_job::Selection;

fn v(x: f64, y: f64) -> Vec2 {
    Vec2::new(x, y)
}

fn closed(pts: &[(f64, f64)]) -> Polyline {
    Polyline::new(
        pts.iter().map(|&(x, y)| Vertex::line(v(x, y))).collect(),
        true,
    )
    .unwrap()
}

/// A full circle of two half arcs, counter-clockwise.
fn circle(c: Vec2, r: f64) -> Polyline {
    Polyline::new(
        vec![
            Vertex::arc(c + v(r, 0.0), 1.0),
            Vertex::arc(c + v(-r, 0.0), 1.0),
        ],
        true,
    )
    .unwrap()
}

fn polyline_length(p: &[Vec2]) -> f64 {
    p.windows(2).map(|w| (w[1] - w[0]).length()).sum()
}

/// The point halfway along a span: the tab's centre.
fn centre(p: &[Vec2]) -> Vec2 {
    let half = polyline_length(p) / 2.0;
    let mut acc = 0.0;
    for w in p.windows(2) {
        let l = (w[1] - w[0]).length();
        if acc + l >= half {
            return w[0] + (w[1] - w[0]) * ((half - acc) / l);
        }
        acc += l;
    }
    *p.last().unwrap()
}

fn close(a: Vec2, b: Vec2, tol: f64) -> bool {
    (a - b).length() <= tol
}

fn signed_area(p: &[Vec2]) -> f64 {
    let n = p.len();
    (0..n)
        .map(|k| {
            let (a, b) = (p[k], p[(k + 1) % n]);
            a.x * b.y - b.x * a.y
        })
        .sum::<f64>()
        / 2.0
}

fn loops(
    curves: &[Polyline],
    side: ProfileSide,
    direction: CutDirection,
    off: f64,
) -> Vec<Vec<Vec2>> {
    tool_loops(curves, &Selection::All, side, direction, off, "/op").unwrap()
}

#[test]
fn tabs_are_centred_at_k_plus_a_half_l_over_n_and_width_long() {
    // A 10 mm square loop starting at (0, 5): L = 40.
    let pts = [
        v(0.0, 5.0),
        v(0.0, 10.0),
        v(10.0, 10.0),
        v(10.0, 0.0),
        v(0.0, 0.0),
    ];
    let spans = place(&pts, 2, 3.0).unwrap();
    assert_eq!(spans.len(), 2);
    // Centres at 10 and 30 along the loop: (5, 10) and (5, 0).
    assert!(close(centre(&spans[0]), v(5.0, 10.0), 1e-12));
    assert!(close(centre(&spans[1]), v(5.0, 0.0), 1e-12));
    for s in &spans {
        assert!((polyline_length(s) - 3.0).abs() < 1e-12);
    }
    assert_eq!(spans[0], vec![v(3.5, 10.0), v(6.5, 10.0)]);
    // Too wide for the loop: L / n = 20.
    assert!(place(&pts, 2, 20.0).is_none());
    assert!(place(&pts, 2, f64::NAN).is_none());
}

#[test]
fn a_square_on_its_curve_starts_on_the_first_of_its_equal_edges_in_the_cut_direction() {
    // Drawn counter-clockwise from (0, 0); every edge is 10 mm long.
    let sq = [closed(&[
        (0.0, 0.0),
        (10.0, 0.0),
        (10.0, 10.0),
        (0.0, 10.0),
    ])];
    // Climb runs clockwise (`Polyline::reversed`: v3, v2, v1, v0), so the first edge is
    // (0,10) → (10,10).
    let climb = loops(&sq, ProfileSide::On, CutDirection::Climb, 0.0);
    assert_eq!(climb.len(), 1);
    assert_eq!(climb[0][0], v(5.0, 10.0));
    assert!(signed_area(&climb[0]) < 0.0);
    // Four tabs 2 mm wide: centred on the corners, in clockwise order, each bent round its corner.
    let spans = place(&climb[0], 4, 2.0).unwrap();
    let want = [v(10.0, 10.0), v(10.0, 0.0), v(0.0, 0.0), v(0.0, 10.0)];
    for (s, w) in spans.iter().zip(want) {
        assert!(close(centre(s), w, 1e-12), "{s:?}");
    }
    assert_eq!(spans[0], vec![v(9.0, 10.0), v(10.0, 10.0), v(10.0, 9.0)]);

    // Conventional runs counter-clockwise from the middle of (0,0) → (10,0).
    let conv = loops(&sq, ProfileSide::On, CutDirection::Conventional, 0.0);
    assert_eq!(conv[0][0], v(5.0, 0.0));
    assert!(signed_area(&conv[0]) > 0.0);
    let spans = place(&conv[0], 4, 2.0).unwrap();
    let want = [v(10.0, 0.0), v(10.0, 10.0), v(0.0, 10.0), v(0.0, 0.0)];
    for (s, w) in spans.iter().zip(want) {
        assert!(close(centre(s), w, 1e-12), "{s:?}");
    }
}

#[test]
fn an_outside_rectangle_puts_two_tabs_on_its_short_sides_in_either_direction() {
    // The 90 × 60 outline of corpus part 15, 6 mm tool: the loop is offset by 3.001 mm with
    // rounded corners; its longest edges are the two 90 mm sides (a tie).
    let off = 3.001;
    let rect = [closed(&[
        (0.0, 0.0),
        (90.0, 0.0),
        (90.0, 60.0),
        (0.0, 60.0),
    ])];
    for (dir, clockwise) in [
        (CutDirection::Climb, true),
        (CutDirection::Conventional, false),
    ] {
        let ls = loops(&rect, ProfileSide::Outside, dir, off);
        assert_eq!(ls.len(), 1);
        let l = &ls[0];
        assert_eq!(signed_area(l) < 0.0, clockwise, "{dir:?}");
        // Starts in the middle of a 90 mm side.
        assert!(
            close(l[0], v(45.0, -off), 1e-9) || close(l[0], v(45.0, 60.0 + off), 1e-9),
            "{:?}",
            l[0]
        );
        let spans = place(l, 2, 6.0).unwrap();
        let mut cs: Vec<Vec2> = spans.iter().map(|s| centre(s)).collect();
        cs.sort_by(|a, b| a.x.total_cmp(&b.x));
        // The arcs are polygons within 0.002 mm, so L differs from the true length by less
        // than a hundredth of a millimetre; the centres land in the middle of the short sides.
        assert!(close(cs[0], v(-off, 30.0), 0.01), "{cs:?}");
        assert!(close(cs[1], v(90.0 + off, 30.0), 0.01), "{cs:?}");
        for s in &spans {
            assert!((polyline_length(s) - 6.0).abs() < 1e-9);
            // On a straight side: the span is a straight 6 mm segment.
            assert!(s.iter().all(|p| (p.x - s[0].x).abs() < 1e-9));
        }
        // One tab: opposite the start, on the other 90 mm side.
        let one = place(l, 1, 6.0).unwrap();
        assert!(close(
            centre(&one[0]),
            v(90.0 - l[0].x, 60.0 - l[0].y),
            0.01
        ));
    }
}

#[test]
fn tabs_on_a_circle_are_evenly_spaced_on_its_tool_centre_circle() {
    let c = v(20.0, 10.0);
    let drawn = [circle(c, 10.0)];
    // `on`: the circle itself; `inside`: the hole's region shrunk by 3.001 mm; `outside`: grown.
    for (side, r) in [
        (ProfileSide::On, 10.0),
        (ProfileSide::Inside, 10.0 - 3.001),
        (ProfileSide::Outside, 10.0 + 3.001),
    ] {
        let off = if side == ProfileSide::On { 0.0 } else { 3.001 };
        let ls = loops(&drawn, side, CutDirection::Climb, off);
        assert_eq!(ls.len(), 1, "{side:?}");
        let spans = place(&ls[0], 3, 4.0).unwrap();
        let cs: Vec<Vec2> = spans.iter().map(|s| centre(s)).collect();
        for (k, s) in spans.iter().enumerate() {
            assert!((polyline_length(s) - 4.0).abs() < 1e-9);
            assert!(
                ((cs[k] - c).length() - r).abs() <= PATH_TOL + 1e-9,
                "{side:?}: {:?}",
                cs[k]
            );
            // 120° apart: chord 2·r·sin 60° = r·√3, within the arc tolerance.
            let next = cs[(k + 1) % 3];
            let chord = (next - cs[k]).length();
            assert!(
                (chord - r * 3f64.sqrt()).abs() < 0.01,
                "{side:?}: {chord} vs {}",
                r * 3f64.sqrt()
            );
        }
    }
}

#[test]
fn open_curves_get_no_tabs() {
    let open = [Polyline::new(
        vec![Vertex::line(v(0.0, 0.0)), Vertex::line(v(10.0, 0.0))],
        false,
    )
    .unwrap()];
    assert!(loops(&open, ProfileSide::On, CutDirection::Climb, 0.0).is_empty());
}
