use super::*;
use pathcraft_geom::Polyline;
use pathcraft_geom::Vec2;
use pathcraft_geom::Vertex;

fn diode() -> Laser {
    Laser {
        name: "5 W diode".into(),
        spot_d: 0.2,
        focus_distance: 20.0,
        power_min: 0.05,
        power_max: 0.9,
    }
}

/// A 3 mm sheet, its top at Z 0, with `curves` as the drawing.
fn ctx(curves: Vec<Polyline>) -> LaserContext {
    LaserContext {
        op_pointer: "/setups/0/operations/0".into(),
        setup_pointer: "/setups/0".into(),
        laser_id: "diode".into(),
        laser: diode(),
        tool_axis: ToolAxis::Fixed([0.0, 0.0, 1.0]),
        stock: Aabb3 {
            min: Vec3::new(-50.0, -50.0, -3.0),
            max: Vec3::new(50.0, 50.0, 0.0),
        },
        wcs_origin: Vec3::ZERO,
        focus_z: 0.0,
        safe_z: 5.0,
        planar: Some(curves),
        select: Selection::All,
        cancel: Cancel::never(),
        fixtures: vec![],
        feed: 1500.0,
        solid: None,
        z_feed: None,
    }
}

fn poly(pts: &[(f64, f64)], closed: bool) -> Polyline {
    Polyline::new(
        pts.iter()
            .map(|&(x, y)| Vertex::line(Vec2::new(x, y)))
            .collect(),
        closed,
    )
    .unwrap()
}

fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Polyline {
    poly(&[(x0, y0), (x1, y0), (x1, y1), (x0, y1)], true)
}

/// A circle of radius `r` about the origin, as two half arcs.
fn circle(r: f64) -> Polyline {
    Polyline::new(
        vec![
            Vertex::arc(Vec2::new(r, 0.0), 1.0),
            Vertex::arc(Vec2::new(-r, 0.0), 1.0),
        ],
        true,
    )
    .unwrap()
}

fn line(power: f64, passes: u32, focus_step: f64) -> OpKind {
    OpKind::LaserLine(LaserLine {
        power,
        passes,
        focus_step,
        onto: None,
    })
}

fn fill(power: f64, spacing: Option<f64>, angle: f64, overscan: f64) -> OpKind {
    OpKind::LaserFill(LaserFill {
        power,
        spacing,
        angle,
        overscan,
    })
}

#[test]
fn an_open_curve_is_burnt_on_centre_at_the_focus_height_once_per_pass() {
    let c = ctx(vec![poly(&[(0.0, 0.0), (10.0, 0.0), (10.0, 5.0)], false)]);
    let p = plan(&line(0.5, 1, 0.0), &c).unwrap();
    let chains = &p.toolpath.chains;
    assert_eq!(chains.len(), 1);
    assert_eq!(
        chains[0].points,
        vec![
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(10.0, 0.0, 0.0),
            Vec3::new(10.0, 5.0, 0.0)
        ]
    );
    assert_eq!(chains[0].power, vec![0.5, 0.5]);
    assert!(chains[0].is_laser() && chains[0].power_fits() && chains[0].bends_fit());
    assert!(p.toolpath.reorder);
    // Three passes, the focus lowered 0.5 mm after each: chains of one group.
    let p = plan(&line(0.5, 3, 0.5), &c).unwrap();
    let chains = &p.toolpath.chains;
    assert_eq!(chains.len(), 3);
    for (k, ch) in chains.iter().enumerate() {
        assert_eq!(ch.group, 0);
        assert!(ch.points.iter().all(|q| q.z == -0.5 * k as f64), "{k}");
        assert_eq!(ch.power, vec![0.5, 0.5]);
    }
}

#[test]
fn a_closed_curves_passes_form_one_chain_joined_by_focus_steps_with_the_beam_off() {
    let c = ctx(vec![circle(5.0)]);
    let p = plan(&line(0.9, 3, 1.0), &c).unwrap();
    let chains = &p.toolpath.chains;
    assert_eq!(chains.len(), 1);
    let ch = &chains[0];
    assert!(ch.power_fits() && ch.bends_fit());
    // Every move along Z is a focus step at power 0; every other move burns on an arc.
    let mut steps = 0;
    for k in 0..ch.power.len() {
        let (a, b) = (ch.points[k], ch.points[k + 1]);
        if (a.x - b.x).abs() < 1e-12 && (a.y - b.y).abs() < 1e-12 {
            steps += 1;
            assert_eq!(ch.power[k], 0.0);
            assert_eq!(ch.bend(k), Bend::Straight);
            assert!((a.z - b.z - 1.0).abs() < 1e-12);
        } else {
            assert_eq!(ch.power[k], 0.9);
            assert!(matches!(ch.bend(k), Bend::Arc { .. }), "{k}");
            assert_eq!(a.z, b.z);
        }
    }
    assert_eq!(steps, 2);
    assert_eq!(ch.points.last().unwrap().z, -2.0);
}

#[test]
fn line_parameters_are_checked_where_they_are() {
    let c = ctx(vec![poly(&[(0.0, 0.0), (10.0, 0.0)], false)]);
    // The last focus below the sheet's bottom at Z -3.
    let e = plan(&line(0.5, 5, 1.0), &c).unwrap_err();
    assert_eq!(e.code, code::INVALID_VALUE);
    assert_eq!(
        e.pointer,
        "/setups/0/operations/0/kind/laser_line/focus_step"
    );
    assert!(plan(&line(0.5, 4, 1.0), &c).is_ok());
    // Outside the diode's range 0.05 to 0.9.
    for p in [0.0, 0.04, 0.95, f64::NAN] {
        let e = plan(&line(p, 1, 0.0), &c).unwrap_err();
        assert_eq!(
            e.pointer, "/setups/0/operations/0/kind/laser_line/power",
            "{p}"
        );
    }
    let e = plan(&line(0.5, 0, 0.0), &c).unwrap_err();
    assert_eq!(e.pointer, "/setups/0/operations/0/kind/laser_line/passes");
    // Nothing selected that has a length.
    let e = plan(&line(0.5, 1, 0.0), &ctx(vec![])).unwrap_err();
    assert_eq!(e.code, code::NOTHING_TO_CUT);
}

/// The burning moves of a fill as segments in the plane.
fn burns(ch: &Chain) -> Vec<(Vec2, Vec2)> {
    (0..ch.power.len())
        .filter(|&k| ch.power[k] > 0.0)
        .map(|k| {
            let (a, b) = (ch.points[k], ch.points[k + 1]);
            (Vec2::new(a.x, a.y), Vec2::new(b.x, b.y))
        })
        .collect()
}

fn dist(p: Vec2, (a, b): (Vec2, Vec2)) -> f64 {
    let ab = b - a;
    let t = ((p - a).dot(ab) / ab.dot(ab)).clamp(0.0, 1.0);
    (p - (a + ab * t)).length()
}

/// Every grid point inside the region (by `inside`) lies within `reach` of a burning move, and
/// every burning move's points lie in the region with its boundary (by `within`).
fn covers(
    ch: &Chain,
    inside: impl Fn(Vec2) -> bool,
    within: impl Fn(Vec2) -> bool,
    bbox: (Vec2, Vec2),
    reach: f64,
) {
    let b = burns(ch);
    let n = 80;
    for i in 0..=n {
        for j in 0..=n {
            let p = Vec2::new(
                bbox.0.x + (bbox.1.x - bbox.0.x) * i as f64 / n as f64,
                bbox.0.y + (bbox.1.y - bbox.0.y) * j as f64 / n as f64,
            );
            if !inside(p) {
                continue;
            }
            let d = b.iter().map(|&s| dist(p, s)).fold(f64::INFINITY, f64::min);
            assert!(d <= reach + 1e-9, "{p:?} is {d} from the burns");
        }
    }
    for &(a, c) in &b {
        for t in [0.0, 0.25, 0.5, 0.75, 1.0] {
            let q = a + (c - a) * t;
            assert!(within(q), "a burn runs outside the region at {q:?}");
        }
    }
}

#[test]
fn a_fill_burns_rows_back_and_forth_with_overscan_at_the_beam_off() {
    let c = ctx(vec![rect(0.0, 0.0, 10.0, 5.0)]);
    let p = plan(&fill(0.4, Some(1.0), 0.0, 2.0), &c).unwrap();
    assert!(!p.toolpath.reorder);
    let chains = &p.toolpath.chains;
    assert_eq!(chains.len(), 1);
    let ch = &chains[0];
    assert!(ch.power_fits() && ch.bends_fit());
    // Five rows centred on the rectangle's height: 0.5, 1.5, …, 4.5.
    let rows: Vec<f64> = burns(ch).iter().map(|s| s.0.y).collect();
    assert_eq!(rows, vec![0.5, 1.5, 2.5, 3.5, 4.5]);
    // The first row runs from 2 mm before the region to 2 mm past it, then the next comes back.
    let flat: Vec<(f64, f64, f64)> = ch.points.iter().map(|q| (q.x, q.y, q.z)).collect();
    assert_eq!(
        &flat[..6],
        &[
            (-2.0, 0.5, 0.0),
            (0.0, 0.5, 0.0),
            (10.0, 0.5, 0.0),
            (12.0, 0.5, 0.0),
            (12.0, 1.5, 0.0),
            (10.0, 1.5, 0.0)
        ]
    );
    assert_eq!(&ch.power[..5], &[0.0, 0.4, 0.0, 0.0, 0.0]);
    assert_eq!(ch.power[5], 0.4);
    assert!(p.diagnostics.iter().any(|d| d.code == code::FILL_GAPS));
}

#[test]
fn the_default_spacing_is_the_spot_and_burns_the_whole_region() {
    // A square with a square hole; the default spacing (half the 0.2 mm spot) and no warning.
    let c = ctx(vec![rect(0.0, 0.0, 8.0, 6.0), rect(3.0, 2.0, 5.0, 4.0)]);
    let p = plan(&fill(0.3, None, 0.0, 1.0), &c).unwrap();
    assert!(p.diagnostics.is_empty(), "{:?}", p.diagnostics);
    let ch = &p.toolpath.chains[0];
    let inside = |q: Vec2| {
        (0.0..=8.0).contains(&q.x)
            && (0.0..=6.0).contains(&q.y)
            && !(q.x > 3.0 && q.x < 5.0 && q.y > 2.0 && q.y < 4.0)
    };
    covers(
        ch,
        inside,
        inside,
        (Vec2::new(0.0, 0.0), Vec2::new(8.0, 6.0)),
        0.05,
    );
    // The rows through the hole cross it at power 0.
    let through = (0..ch.power.len()).any(|k| {
        let (a, b) = (ch.points[k], ch.points[k + 1]);
        ch.power[k] == 0.0
            && a.y == b.y
            && a.y > 2.0
            && a.y < 4.0
            && a.x.min(b.x) <= 3.0 + 1e-9
            && a.x.max(b.x) >= 5.0 - 1e-9
    });
    assert!(through);
}

#[test]
fn a_turned_fill_covers_a_circle() {
    let c = ctx(vec![circle(3.0)]);
    for angle in [0.0, 30.0, 90.0, 135.0] {
        let p = plan(&fill(0.3, Some(0.15), angle, 0.5), &c).unwrap();
        let ch = &p.toolpath.chains[0];
        // Every burn runs along the angle.
        let (s, co) = m::sin_cos_deg(angle);
        for (a, b) in burns(ch) {
            let d = b - a;
            assert!(
                (d.x * s - d.y * co).abs() < 1e-9 * d.length().max(1.0),
                "{angle}"
            );
        }
        covers(
            ch,
            |q| q.length() <= 3.0 - 1e-6,
            |q| q.length() <= 3.0 + 1e-9,
            (Vec2::new(-3.0, -3.0), Vec2::new(3.0, 3.0)),
            // Near the circle's caps a point may lie beyond the nearer row's end: up to a
            // whole spacing from the burns (module docs).
            0.15,
        );
    }
}

#[test]
fn open_curves_are_not_filled_without_a_word() {
    let c = ctx(vec![
        rect(0.0, 0.0, 4.0, 4.0),
        poly(&[(10.0, 0.0), (12.0, 0.0)], false),
    ]);
    let p = plan(&fill(0.3, None, 0.0, 1.0), &c).unwrap();
    let d: Vec<&str> = p.diagnostics.iter().map(|d| d.code).collect();
    assert_eq!(d, vec![code::NOT_FILLED]);
    // Selected by index, an open curve is the selection's error.
    let mut c = c;
    c.select = Selection::Curves(vec![1]);
    assert_eq!(
        plan(&fill(0.3, None, 0.0, 1.0), &c).unwrap_err().code,
        code::INVALID_VALUE
    );
    // Only open curves: nothing to fill.
    let c = ctx(vec![poly(&[(10.0, 0.0), (12.0, 0.0)], false)]);
    assert_eq!(
        plan(&fill(0.3, None, 0.0, 1.0), &c).unwrap_err().code,
        code::NOTHING_TO_CUT
    );
}

#[test]
fn fill_parameters_are_checked_where_they_are() {
    let c = ctx(vec![rect(0.0, 0.0, 4.0, 4.0)]);
    let at = |e: StrategyError| e.pointer;
    assert_eq!(
        at(plan(&fill(0.3, Some(0.0), 0.0, 1.0), &c).unwrap_err()),
        "/setups/0/operations/0/kind/laser_fill/spacing"
    );
    assert_eq!(
        at(plan(&fill(0.3, None, 0.0, -1.0), &c).unwrap_err()),
        "/setups/0/operations/0/kind/laser_fill/overscan"
    );
    assert_eq!(
        at(plan(&fill(0.3, None, f64::NAN, 1.0), &c).unwrap_err()),
        "/setups/0/operations/0/kind/laser_fill/angle"
    );
    assert_eq!(
        at(plan(&fill(1.0, None, 0.0, 1.0), &c).unwrap_err()),
        "/setups/0/operations/0/kind/laser_fill/power"
    );
    // Rows beyond the cap: a too_large error, never a coarser fill.
    let big = ctx(vec![rect(0.0, 0.0, 10.0, 1000.0)]);
    assert_eq!(
        plan(&fill(0.3, Some(0.001), 0.0, 1.0), &big)
            .unwrap_err()
            .code,
        code::TOO_LARGE
    );
}

#[test]
fn laser_and_spindle_kinds_are_planned_by_their_own_planner() {
    let c = ctx(vec![rect(0.0, 0.0, 4.0, 4.0)]);
    let e = plan(&OpKind::Engrave(Default::default()), &c).unwrap_err();
    assert_eq!(e.code, code::UNSUPPORTED);
}

#[test]
fn the_default_spacing_reaches_every_point_of_a_curved_region_within_half_the_spot() {
    let c = ctx(vec![circle(3.0)]);
    for angle in [0.0, 17.0, 60.0] {
        let p = plan(&fill(0.3, None, angle, 0.5), &c).unwrap();
        assert!(p.diagnostics.is_empty());
        covers(
            &p.toolpath.chains[0],
            |q| q.length() <= 3.0 - 1e-6,
            |q| q.length() <= 3.0 + 1e-9,
            (Vec2::new(-3.0, -3.0), Vec2::new(3.0, 3.0)),
            0.1,
        );
    }
}

/// An indexed laser operation is `unsupported_axis_mode` (M6.11): a laser's context is never
/// resolved in an operation frame, so it is never burnt as +Z.
#[test]
fn an_indexed_laser_operation_is_unsupported() {
    let mut c = ctx(vec![rect(-10.0, -10.0, 10.0, 10.0)]);
    c.tool_axis = ToolAxis::Indexed {
        joints: [("A".to_owned(), 90.0)].into(),
    };
    let e = laser_axis(&c).unwrap_err();
    assert_eq!(
        (e.code, e.pointer.as_str()),
        (
            code::UNSUPPORTED_AXIS_MODE,
            "/setups/0/operations/0/tool_axis/indexed"
        )
    );
}
