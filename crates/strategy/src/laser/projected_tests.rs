//! M5.15: a laser line projected onto a 3D part, on parts generated in code.

use super::*;
use crate::laser::plan as plan_op;
use pathcraft_geom::Aabb3;
use pathcraft_geom::Cancel;
use pathcraft_geom::Polyline;
use pathcraft_geom::Vertex;
use pathcraft_job::OpKind;
use pathcraft_job::Selection;
use pathcraft_job::ToolAxis;
use pathcraft_mesh::Mesh;
use pathcraft_tool::Laser;
use std::sync::Arc;

const OP: &str = "/setups/0/operations/0";

fn v3(x: f64, y: f64, z: f64) -> Vec3 {
    Vec3::new(x, y, z)
}

fn v2(x: f64, y: f64) -> Vec2 {
    Vec2::new(x, y)
}

/// The height field `f` over `[0, 40]²` on an `n × n` grid.
fn field(n: usize, f: &dyn Fn(f64, f64) -> f64) -> Mesh {
    field_over(0.0, 40.0, n, f)
}

/// The height field `f` over `[x0, x1] × [0, 40]` on an `n × n` grid.
fn field_over(x0: f64, x1: f64, n: usize, f: &dyn Fn(f64, f64) -> f64) -> Mesh {
    let (vertices, triangles) = field_parts(x0, x1, n, f, 0);
    Mesh::new(vertices, triangles).unwrap()
}

fn field_parts(
    x0: f64,
    x1: f64,
    n: usize,
    f: &dyn Fn(f64, f64) -> f64,
    base: u32,
) -> (Vec<Vec3>, Vec<[u32; 3]>) {
    let mut vertices = Vec::new();
    let mut triangles = Vec::new();
    let id = |i: usize, j: usize| base + (i * (n + 1) + j) as u32;
    for i in 0..=n {
        for j in 0..=n {
            let x = x0 + (x1 - x0) * i as f64 / n as f64;
            let y = 40.0 * j as f64 / n as f64;
            vertices.push(v3(x, y, f(x, y)));
        }
    }
    for i in 0..n {
        for j in 0..n {
            triangles.push([id(i, j), id(i + 1, j), id(i + 1, j + 1)]);
            triangles.push([id(i, j), id(i + 1, j + 1), id(i, j + 1)]);
        }
    }
    (vertices, triangles)
}

/// The focus path's height at `x` along a chain that runs along X.
fn path_z(ch: &Chain, x: f64) -> Option<f64> {
    ch.points.windows(2).find_map(|w| {
        let (a, b) = (w[0], w[1]);
        let (lo, hi) = (a.x.min(b.x), a.x.max(b.x));
        (lo <= x && x <= hi && hi > lo).then(|| a.z + (b.z - a.z) * (x - a.x) / (b.x - a.x))
    })
}

/// A plane rising along X, `slope_deg` steep, 5 mm high at x = 0.
fn plane(slope_deg: f64) -> (Mesh, impl Fn(f64, f64) -> f64) {
    let k = m::tan(m::deg_to_rad(slope_deg));
    let f = move |x: f64, _: f64| 5.0 + k * x;
    (field(8, &f), f)
}

fn line(a: (f64, f64), b: (f64, f64)) -> Polyline {
    Polyline::new(
        vec![Vertex::line(v2(a.0, a.1)), Vertex::line(v2(b.0, b.1))],
        false,
    )
    .unwrap()
}

fn circle(c: (f64, f64), r: f64) -> Polyline {
    Polyline::new(
        vec![
            Vertex::arc(v2(c.0 + r, c.1), 1.0),
            Vertex::arc(v2(c.0 - r, c.1), 1.0),
        ],
        true,
    )
    .unwrap()
}

fn diode() -> Laser {
    Laser {
        name: "5 W diode".into(),
        spot_d: 0.2,
        focus_distance: 20.0,
        power_min: 0.05,
        power_max: 0.9,
    }
}

/// A stock around the field, up to z 40, the clearance at 45; feed 1500 mm/min and a Z axis as
/// fast (no slope limit) unless a test sets it.
fn ctx(part: Mesh, curves: Vec<Polyline>) -> LaserContext {
    LaserContext {
        op_pointer: OP.into(),
        setup_pointer: "/setups/0".into(),
        laser_id: "diode".into(),
        laser: diode(),
        tool_axis: ToolAxis::Fixed([0.0, 0.0, 1.0]),
        stock: Aabb3 {
            min: v3(-5.0, -5.0, 0.0),
            max: v3(45.0, 45.0, 40.0),
        },
        wcs_origin: Vec3::ZERO,
        focus_z: 40.0,
        safe_z: 45.0,
        planar: Some(curves),
        select: Selection::All,
        cancel: Cancel::never(),
        fixtures: vec![],
        feed: 1500.0,
        solid: Some(Arc::new(part)),
        z_feed: Some(1500.0),
    }
}

fn kind(passes: u32, focus_step: f64, tol: f64) -> OpKind {
    OpKind::LaserLine(LaserLine {
        power: 0.4,
        passes,
        focus_step,
        onto: Some(LaserOnto {
            part: "model".into(),
            focus_tolerance: tol,
        }),
    })
}

fn has(p: &Plan, code: &str) -> Option<String> {
    p.diagnostics
        .iter()
        .find(|d| d.code == code)
        .map(|d| d.message.clone())
}

#[test]
fn the_focus_follows_a_sloped_surface_under_the_curve() {
    let (mesh, f) = plane(20.0);
    let c = ctx(mesh, vec![line((2.0, 10.0), (30.0, 25.0))]);
    let p = plan_op(&kind(1, 0.0, 0.2), &c).unwrap();
    assert!(p.diagnostics.is_empty(), "{:?}", p.diagnostics);
    assert_eq!(p.toolpath.chains.len(), 1);
    let ch = &p.toolpath.chains[0];
    for q in &ch.points {
        assert!((q.z - f(q.x, q.y)).abs() < 1e-3, "{q:?}");
    }
    let (a, b) = (ch.points[0], *ch.points.last().unwrap());
    assert!((a.xy() - v2(2.0, 10.0)).length() < 1e-9 && (b.xy() - v2(30.0, 25.0)).length() < 1e-9);
    // On a plane the straight line needs a point only every MAX_MERGE samples.
    assert!(ch.points.len() <= 3, "{:?}", ch.points);
    assert!(ch.power.iter().all(|&w| w == 0.4));
    assert!(ch.is_laser() && ch.power_fits() && ch.bends_fit());
}

#[test]
fn passes_lower_the_focus_below_the_surface_and_stay_above_the_stock_bottom() {
    let (mesh, f) = plane(10.0);
    let c = ctx(mesh.clone(), vec![line((5.0, 5.0), (35.0, 5.0))]);
    let p = plan_op(&kind(3, 0.5, 0.2), &c).unwrap();
    assert_eq!(p.toolpath.chains.len(), 3);
    for (k, ch) in p.toolpath.chains.iter().enumerate() {
        assert_eq!(ch.group, 0);
        for q in &ch.points {
            assert!((f(q.x, q.y) - k as f64 * 0.5 - q.z).abs() < 1e-3);
        }
    }
    // The lowest focus below the stock's bottom is refused at the focus step.
    let e = plan_op(&kind(3, 3.0, 0.2), &c).unwrap_err();
    assert_eq!(e.code, code::INVALID_VALUE);
    assert_eq!(e.pointer, format!("{OP}/kind/laser_line/focus_step"));
}

#[test]
fn a_closed_curve_on_the_part_is_one_chain_with_focus_steps_at_the_beam_off() {
    // A dome: a paraboloid from 12 down to 5 mm, flat beyond.
    let f = |x: f64, y: f64| {
        let r2 = (x - 20.0) * (x - 20.0) + (y - 20.0) * (y - 20.0);
        (12.0 - r2 / 60.0).max(5.0)
    };
    let c = ctx(field(40, &f), vec![circle((20.0, 20.0), 8.0)]);
    let p = plan_op(&kind(2, 0.3, 0.2), &c).unwrap();
    assert_eq!(p.toolpath.chains.len(), 1, "{:?}", p.diagnostics);
    let ch = &p.toolpath.chains[0];
    let steps: Vec<usize> = ch
        .points
        .windows(2)
        .enumerate()
        .filter(|(_, w)| w[0].xy() == w[1].xy())
        .map(|(i, _)| i)
        .collect();
    assert_eq!(steps.len(), 1);
    assert_eq!(ch.power[steps[0]], 0.0);
    assert!((ch.points[steps[0]].z - ch.points[steps[0] + 1].z - 0.3).abs() < 1e-9);
    assert!(has(&p, code::FOCUS_ERROR).is_none(), "{:?}", p.diagnostics);
}

#[test]
fn curves_that_leave_the_part_end_at_its_edge_with_a_warning() {
    let (mesh, _) = plane(0.0);
    // From outside the field (x < 0) across it and out beyond x = 40.
    let c = ctx(mesh, vec![line((-3.0, 10.0), (43.0, 10.0))]);
    let p = plan_op(&kind(1, 0.0, 0.2), &c).unwrap();
    let w = has(&p, crate::dropcutter::OFF_PART).expect("off_part");
    assert!(w.contains("the first at (-3, 10)"), "{w}");
    // As a length (M2m.15): the curve runs 3 mm off the part at each end.
    assert!(w.contains("leave part `model` along 6 mm"), "{w}");
    assert_eq!(p.toolpath.chains.len(), 1);
    let ch = &p.toolpath.chains[0];
    // The needle finds the part's edge within its radius.
    assert!(
        ch.points[0].x.abs() <= NEEDLE / 2.0 + 1e-6,
        "{:?}",
        ch.points[0]
    );
    assert!((ch.points.last().unwrap().x - 40.0).abs() <= NEEDLE / 2.0 + 1e-6);
    // A closed curve across the edge: its last run goes on into its first.
    let (mesh, _) = plane(0.0);
    let c = ctx(mesh, vec![circle((38.0, 20.0), 5.0)]);
    let p = plan_op(&kind(1, 0.0, 0.2), &c).unwrap();
    assert!(has(&p, crate::dropcutter::OFF_PART).is_some());
    assert_eq!(p.toolpath.chains.len(), 1);
    // Curves that never meet the part are nothing to burn.
    let (mesh, _) = plane(0.0);
    let c = ctx(mesh, vec![line((50.0, 1.0), (60.0, 1.0))]);
    let e = plan_op(&kind(1, 0.0, 0.2), &c).unwrap_err();
    assert_eq!(e.code, code::NOTHING_TO_CUT);
    assert_eq!(e.pointer, format!("{OP}/geometry"));
}

#[test]
fn a_slope_the_z_axis_cannot_follow_holds_the_focus_above_it_or_is_refused() {
    // 45° along the line at 1500 mm/min needs about 1061 mm/min along Z; the axis gives 300.
    let (mesh, f) = plane(45.0);
    let mut c = ctx(mesh, vec![line((2.0, 20.0), (30.0, 20.0))]);
    c.z_feed = Some(300.0);
    // Beyond the 0.2 mm tolerance: refused (D159), at the feed, with the cause and the ways
    // out.
    let e = plan_op(&kind(1, 0.0, 0.2), &c).unwrap_err();
    assert_eq!(e.code, code::FOCUS_ERROR);
    assert_eq!(e.pointer, format!("{OP}/feeds/cut"));
    // The first place as a detail, for the app's *Locate*.
    assert!(
        e.details
            .iter()
            .any(|d| d.code == code::FOCUS_ERROR && d.at.is_some()),
        "{:?}",
        e.details
    );
    for part in [
        "tolerance 0.2 mm",
        "max_feed 300 mm/min",
        "beam feed 1500 mm/min",
        "faster Z axis",
        "lower the beam feed",
    ] {
        assert!(e.message.contains(part), "{part}: {}", e.message);
    }
    // Within a wide tolerance: the focus held above the slope, with the warning.
    let p = plan_op(&kind(1, 0.0, 50.0), &c).unwrap();
    let w = has(&p, code::FOCUS_SLOPE).expect("focus_slope");
    assert!(w.contains("45.0°") && w.contains("300 mm/min"), "{w}");
    assert!(has(&p, code::FOCUS_ERROR).is_none());
    let ch = &p.toolpath.chains[0];
    for w in ch.points.windows(2) {
        let (a, b) = (w[0], w[1]);
        let l = (b.xy() - a.xy()).length();
        assert!((b.z - a.z).abs() <= max_rise(l, 1500.0, 300.0) + 1e-12);
        // Never below the surface.
        assert!(a.z >= f(a.x, a.y) - 1e-6);
    }
    // Without a known Z feed the focus follows the surface, and an info says so.
    let (mesh, f) = plane(45.0);
    let mut c = ctx(mesh, vec![line((2.0, 20.0), (30.0, 20.0))]);
    c.z_feed = None;
    let p = plan_op(&kind(1, 0.0, 0.2), &c).unwrap();
    let d = p
        .diagnostics
        .iter()
        .find(|d| d.code == code::FOCUS_SLOPE)
        .unwrap();
    assert_eq!(d.severity, Severity::Info);
    for q in &p.toolpath.chains[0].points {
        assert!((q.z - f(q.x, q.y)).abs() < 1e-3);
    }
}

#[test]
fn a_step_in_the_surface_out_of_focus_is_refused() {
    // A 4 mm step at x = 20 (a nearly vertical wall over one grid cell).
    let f = |x: f64, _: f64| if x < 20.0 { 5.0 } else { 9.0 };
    let mut c = ctx(field(200, &f), vec![line((5.0, 10.0), (35.0, 10.0))]);
    c.z_feed = Some(500.0);
    let e = plan_op(&kind(1, 0.0, 0.1), &c).unwrap_err();
    assert_eq!(e.code, code::FOCUS_ERROR);
    assert!(e.message.contains("tolerance 0.1 mm"), "{}", e.message);
    // The Z axis at 500 mm/min holds the focus above the 4 mm step: the feed's cause.
    assert_eq!(e.pointer, format!("{OP}/feeds/cut"));
    let p = plan_op(&kind(1, 0.0, 10.0), &c).unwrap();
    // At the samples (every 0.1 mm from x = 5) the focus is never below the surface; between
    // them it may cut the wall only within one spacing of it.
    let ch = &p.toolpath.chains[0];
    for i in 0..=300 {
        let x = 5.0 + 0.1 * i as f64;
        if (x - 20.0).abs() < 0.1 + 1e-9 {
            continue;
        }
        let z = path_z(ch, x).unwrap();
        assert!(z >= f(x, 10.0) - 1e-9, "{x}: {z}");
    }
    // The wide tolerance: the lift, no focus error.
    assert!(has(&p, code::FOCUS_SLOPE).is_some());
    assert!(has(&p, code::FOCUS_ERROR).is_none());
}

/// The cause named is the one at the first place out of focus. A low step at x = 10 that the
/// Z axis follows from one sample to the next, but whose wall lies between them, comes first;
/// a 6 mm step at x = 30 that the axis cannot follow comes later. The error names the step,
/// with the focus tolerance and its advice, not the feed.
#[test]
fn the_first_place_out_of_focus_names_the_cause() {
    // Nearly the beam feed: the axis rises `rise` over a 0.1 mm move.
    let z_feed = 1499.9;
    let rise = max_rise(0.1, 1500.0, z_feed);
    assert!(rise > 0.3 && rise < 6.0, "{rise}");
    let low = 0.8 * rise;
    // A grid of 0.08 mm: the first wall rises from x = 10 to 10.08, between the samples at
    // 10 and 10.1, so half way between them the surface lies `low / 8` above the path.
    let f = move |x: f64, _: f64| {
        if x < 10.03 {
            5.0
        } else if x < 30.03 {
            5.0 + low
        } else {
            11.0 + low
        }
    };
    let mut c = ctx(field(500, &f), vec![line((5.0, 10.0), (35.0, 10.0))]);
    c.z_feed = Some(z_feed);
    let tol = low / 16.0;
    let e = plan_op(&kind(1, 0.0, tol), &c).unwrap_err();
    assert_eq!(e.code, code::FOCUS_ERROR);
    assert_eq!(
        e.pointer,
        format!("{OP}/kind/laser_line/onto/focus_tolerance")
    );
    assert!(e.message.contains("step or ridge"), "{}", e.message);
    // The first place is at the first wall.
    let at = e.details.iter().find_map(|d| d.at).unwrap();
    assert!((at.x - 10.05).abs() < 0.06, "{at:?}: {}", e.message);
}

#[test]
fn bad_inputs_are_errors_at_their_fields() {
    let (mesh, _) = plane(0.0);
    let base = ctx(mesh, vec![line((5.0, 5.0), (35.0, 5.0))]);
    let at = |f: &str| format!("{OP}{f}");
    let e = plan_op(&kind(1, 0.0, 0.0), &base).unwrap_err();
    assert_eq!(
        (e.code, e.pointer),
        (
            code::INVALID_VALUE,
            at("/kind/laser_line/onto/focus_tolerance")
        )
    );
    let mut c = base.clone();
    c.solid = None;
    let e = plan_op(&kind(1, 0.0, 0.2), &c).unwrap_err();
    assert_eq!(
        (e.code, e.pointer),
        (code::INVALID_VALUE, at("/kind/laser_line/onto/part"))
    );
    let mut c = base.clone();
    c.feed = 0.0;
    let e = plan_op(&kind(1, 0.0, 0.2), &c).unwrap_err();
    assert_eq!((e.code, e.pointer), (code::INVALID_VALUE, at("/feeds/cut")));
    let mut c = base.clone();
    c.z_feed = Some(f64::NAN);
    let e = plan_op(&kind(1, 0.0, 0.2), &c).unwrap_err();
    assert_eq!(
        (e.code, e.pointer.as_str()),
        (code::INVALID_VALUE, "/machine")
    );
    // A surface at or above the clearance height.
    let mut c = base.clone();
    c.safe_z = 4.0;
    let e = plan_op(&kind(1, 0.0, 0.2), &c).unwrap_err();
    assert_eq!(
        (e.code, e.pointer),
        (code::INVALID_VALUE, at("/kind/laser_line/onto/part"))
    );
    // A tilted tool axis is not silently treated as +Z.
    let mut c = base;
    c.tool_axis = ToolAxis::Fixed([0.0, 1.0, 1.0]);
    let e = plan_op(&kind(1, 0.0, 0.2), &c).unwrap_err();
    assert_eq!(e.code, code::UNSUPPORTED_AXIS_MODE);
}

#[test]
fn the_rise_bound_holds_the_feed_check_with_the_rounding() {
    let (feed, fz) = (1500.0, 300.0);
    let s = FEED_MARGIN * fz / feed;
    for l in [0.0, 0.001, 0.01, 0.1, 1.0, 10.0] {
        let d = max_rise(l, feed, fz);
        assert!(d >= 0.0);
        if d > 0.0 {
            let len = (l * l + d * d).sqrt();
            let lhs = d + 2.0 * ROUND;
            let rhs = s * (len - 2.0 * ROUND * 3f64.sqrt());
            assert!(lhs <= rhs + 1e-12, "{l}: {lhs} {rhs}");
        }
    }
    // Long moves approach the slope tan(asin(s)).
    let k = max_rise(1000.0, feed, fz) / 1000.0;
    assert!((k - s / (1.0 - s * s).sqrt()).abs() < 1e-4);
    // A Z axis as fast as the feed bounds nothing.
    assert_eq!(max_rise(1.0, 1000.0, 1000.0 / FEED_MARGIN), f64::INFINITY);
    // The two passes: the least heights above the samples within the bounds.
    let mut z = vec![0.0, 0.0, 5.0, 0.0, 0.0];
    envelope(&mut z, &[1.0, 1.0, 2.0, 2.0]);
    assert_eq!(z, vec![3.0, 4.0, 5.0, 3.0, 1.0]);
}

#[test]
fn the_slope_held_does_not_shrink_with_the_spot() {
    // B1 of #526's review: the feed check's rounding is counted once per kept move, so the
    // slope the focus keeps is about SLOPE_SHARE of the ideal whatever the sample spacing.
    let (feed, fz) = (1500.0, 800.0);
    let s = FEED_MARGIN * fz / feed;
    let ideal = s / (1.0 - s * s).sqrt();
    assert!((slope_limit(feed, fz) - SLOPE_SHARE * ideal).abs() < 1e-12);
    for spot in [0.01, 0.02, 0.05, 0.1, 0.2] {
        // A 20° plane, below the ideal 32.2° and SLOPE_SHARE of it.
        let (mesh, f) = plane(20.0);
        let mut c = ctx(mesh, vec![line((2.0, 20.0), (30.0, 20.0))]);
        c.laser.spot_d = spot;
        c.z_feed = Some(fz);
        let p = plan_op(&kind(1, 0.0, 0.05), &c).unwrap();
        assert!(
            has(&p, code::FOCUS_SLOPE).is_none(),
            "{spot}: {:?}",
            p.diagnostics
        );
        assert!(
            has(&p, code::FOCUS_ERROR).is_none(),
            "{spot}: {:?}",
            p.diagnostics
        );
        let ch = &p.toolpath.chains[0];
        for w in ch.points.windows(2) {
            let (a, b) = (w[0], w[1]);
            let l = (b.xy() - a.xy()).length();
            assert!((b.z - a.z).abs() <= max_rise(l, feed, fz) + 1e-12, "{spot}");
        }
        for q in &ch.points {
            assert!((q.z - f(q.x, q.y)).abs() < 0.05, "{spot}: {q:?}");
        }
    }
}

#[test]
fn simplification_keeps_the_focus_at_or_above_the_surface_at_the_samples() {
    // S1 of #526's review: on a convex dome a wide tolerance once let the chord sink a quarter of
    // it below the surface.
    let f = |x: f64, y: f64| {
        let r2 = (x - 20.0) * (x - 20.0) + (y - 20.0) * (y - 20.0);
        (12.0 - r2 / 60.0).max(5.0)
    };
    let c = ctx(field(200, &f), vec![line((5.0, 20.0), (35.0, 20.0))]);
    let p = plan_op(&kind(1, 0.0, 2.0), &c).unwrap();
    let ch = &p.toolpath.chains[0];
    // The samples lie every 0.1 mm from x = 5 (spot 0.2); the mesh is within 0.001 of f.
    for i in 0..=300 {
        let x = 5.0 + 0.1 * i as f64;
        let z = path_z(ch, x).unwrap();
        assert!(z >= f(x, 20.0) - 0.001, "{x}: {z} {}", f(x, 20.0));
    }
}

#[test]
fn a_gap_narrower_than_the_spacing_is_said() {
    // S2 of #526's review: two flat fields 0.06 mm apart; the samples every 0.1 mm land on
    // either side, the point half-way between them in the gap.
    let flat = |_: f64, _: f64| 5.0;
    let (mut v, mut t) = field_parts(0.0, 20.0, 20, &flat, 0);
    let (v2, t2) = field_parts(20.06, 40.0, 20, &flat, v.len() as u32);
    v.extend(v2);
    t.extend(t2);
    let c = ctx(
        Mesh::new(v, t).unwrap(),
        vec![line((1.0, 10.0), (39.0, 10.0))],
    );
    let p = plan_op(&kind(1, 0.0, 0.2), &c).unwrap();
    let w = has(&p, crate::dropcutter::OFF_PART).expect("off_part");
    assert!(w.contains("gaps narrower than the sample spacing"), "{w}");
    assert!(w.contains("(20.05, 10)"), "{w}");
}

#[test]
fn too_much_and_too_little_are_said() {
    let (mesh, _) = plane(0.0);
    // More samples than the budget: refused before any is taken.
    let c = ctx(mesh.clone(), vec![line((-1.0e6, 1.0), (1.0e6, 1.0))]);
    let e = plan_op(&kind(1, 0.0, 0.2), &c).unwrap_err();
    assert_eq!(
        (e.code, e.pointer.as_str()),
        (code::TOO_LARGE, "/setups/0/operations/0/geometry")
    );
    // More pass points than the output allows.
    let c = ctx(mesh.clone(), vec![line((5.0, 5.0), (35.0, 5.0))]);
    let e = plan_op(&kind(u32::MAX, 0.0, 0.2), &c).unwrap_err();
    assert_eq!(
        (e.code, e.pointer.as_str()),
        (
            code::TOO_LARGE,
            "/setups/0/operations/0/kind/laser_line/passes"
        )
    );
    // A curve of no length beside one that is burnt.
    let dot = Polyline::new(
        vec![Vertex::line(v2(9.0, 9.0)), Vertex::line(v2(9.0, 9.0))],
        false,
    );
    if let Ok(dot) = dot {
        let c = ctx(mesh, vec![dot, line((5.0, 5.0), (35.0, 5.0))]);
        let p = plan_op(&kind(1, 0.0, 0.2), &c).unwrap();
        let w = has(&p, code::UNREACHABLE).expect("unreachable");
        assert!(w.contains("contour 1 has no length"), "{w}");
    }
}

#[test]
fn the_sampling_checks_the_cancellation_token_as_it_goes() {
    // S3 of #526's review: a fine spot gives about 10 000 samples, so the token is checked
    // inside the sampling, not only once per curve.
    let (mesh, _) = plane(10.0);
    let mut c = ctx(mesh, vec![line((1.0, 1.0), (39.0, 39.0))]);
    c.laser.spot_d = 0.01;
    let token = Cancel::new();
    c.cancel = token.clone();
    plan_op(&kind(1, 0.0, 0.2), &c).unwrap();
    assert!(token.checks() >= 4, "{}", token.checks());
    // Set at the second checkpoint (the first inside the sampling): nothing is kept.
    c.cancel = Cancel::after(1);
    let e = plan_op(&kind(1, 0.0, 0.2), &c).unwrap_err();
    assert_eq!(e.code, code::CANCELLED);
}
