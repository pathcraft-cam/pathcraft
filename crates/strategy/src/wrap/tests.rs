//! Tests of wrapping: the map against D145 and the machine's chain, a wrapped slot, a pocket
//! across the seam and one all the way round, a ring of holes, the chords within the tolerance,
//! and the refusals (the footprint naming the largest tool, the kinds and regions not wrapped).

use super::*;
use pathcraft_geom::Polyline;
use pathcraft_geom::Vec2;
use pathcraft_geom::Vertex;
use serde_json::Value;
use serde_json::json;
use std::collections::BTreeMap;

const MACHINE: &str = include_str!("../../../../machines/generic-grbl-300x300.json");
/// The stock's radius, the default wrap radius.
const R: f64 = 15.0;
const TOL: f64 = 0.01;

fn machine_json() -> Value {
    let mut m: Value = serde_json::from_str(MACHINE).unwrap();
    m.as_object_mut().unwrap().remove("$schema");
    m["id"] = json!("router-4");
    m["axes"].as_array_mut().unwrap().push(json!({
        "kind": "rotary", "name": "A", "dir": [1, 0, 0], "pivot": [0, 150, -40],
        "range": "continuous", "max_feed": 7200, "max_accel": 3600
    }));
    m["kinematics"]["part_side"] = json!(["A"]);
    m
}

/// A rotary setup on cylinder stock of radius 15 along X from 0 to 100, the WCS origin on the
/// axis, and one operation of `kind` with a Ø`d` flat tool, wrapped about A, 1 mm deep.
fn job(kind: Value, d: f64) -> Job {
    let v = json!({
        "schema": "pathcraft.job/1",
        "machine": { "inline": machine_json() },
        "tools": [{ "id": "t", "tool": {
            "number": 1, "name": "flat", "cutter": { "kind": "flat", "d": d }, "flute_length": 20,
            "shank_d": d, "stickout": 30, "gauge_length": 70, "flutes": 2, "center_cutting": true } }],
        "parts": [
            { "id": "d", "source": { "path": "d.dxf", "sha256": "0".repeat(64), "format": "dxf" } }
        ],
        "setups": [{
            "id": "s",
            "stock": { "shape": { "cylinder": {
                "axis": [1, 0, 0], "center": [50, 0, 0], "radius": R, "length": 100 } },
                "material": "aluminium" },
            "wcs": { "register": "G54", "origin": { "explicit": [0, 0, 0] } },
            "workholding": { "rotary": { "joint": "A" } },
            "clearance": { "cylinder": {} },
            "operations": [{ "id": "op", "tool": "t", "kind": kind,
                             "tool_axis": { "wrapped": { "joint": "A" } },
                             "geometry": { "part": "d" },
                             "feeds": { "rpm": 18000, "cut": 1000, "plunge": 300 },
                             "heights": { "bottom": -1 } }]
        }]
    });
    Job::from_json(&v.to_string(), &BTreeMap::new()).unwrap()
}

fn bbox(_: &str) -> Option<Aabb3> {
    Some(Aabb3 {
        min: Vec3::new(0.0, -50.0, 0.0),
        max: Vec3::new(100.0, 50.0, 0.0),
    })
}

/// The operation's unrolled context with `curves` as its drawing, its cylinder, and the setup's
/// kinematic chain.
fn context(j: &Job, curves: Vec<Polyline>) -> (Context, Wrap, pathcraft_kin::Chain) {
    let none = BTreeMap::new();
    let m = j.resolve_machine(&none).unwrap();
    let (mut c, w) = unrolled_context(j, m, 0, 0, &bbox).unwrap();
    c.planar = Some(curves);
    let s = &j.setups[0];
    let chain = m.setup_chain(&s.workholding, None).unwrap();
    (c, w, chain)
}

fn line(a: (f64, f64), b: (f64, f64)) -> Polyline {
    Polyline::new(
        vec![
            Vertex::line(Vec2::new(a.0, a.1)),
            Vertex::line(Vec2::new(b.0, b.1)),
        ],
        false,
    )
    .unwrap()
}

fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Polyline {
    Polyline::new(
        [(x0, y0), (x1, y0), (x1, y1), (x0, y1)]
            .map(|(x, y)| Vertex::line(Vec2::new(x, y)))
            .to_vec(),
        true,
    )
    .unwrap()
}

fn circle(cx: f64, cy: f64, r: f64) -> Polyline {
    Polyline::new(
        vec![
            Vertex {
                p: Vec2::new(cx - r, cy),
                bulge: 1.0,
            },
            Vertex {
                p: Vec2::new(cx + r, cy),
                bulge: 1.0,
            },
        ],
        true,
    )
    .unwrap()
}

fn plan(j: &Job, curves: Vec<Polyline>) -> (WrappedPlan, Wrap, pathcraft_kin::Chain) {
    let (c, w, chain) = context(j, curves);
    let kind = j.setups[0].operations[0].kind.clone();
    (plan_wrapped(&kind, &c, &w, TOL).unwrap(), w, chain)
}

/// Every chain passes the pose chain's check on the machine's chain, and every point lies
/// radial: its tip on the line through the axis along its tool axis, the hint's angle giving
/// that axis.
fn assert_radial(p: &WrappedPlan, chain: &pathcraft_kin::Chain) {
    p.toolpath.check(chain).unwrap();
    for c in &p.toolpath.chains {
        for pt in &c.points {
            let u = pt.pose.axis.get();
            let across = Vec3::new(0.0, pt.pose.p.y, pt.pose.p.z);
            assert!((across - u * across.dot(u)).length() < 1e-9, "{pt:?}");
            let a = pt.hint[0].deg;
            let (s, co) = m::sin_cos_deg(a);
            assert!((u - Vec3::new(0.0, s, co)).length() < 1e-9, "{pt:?}");
        }
    }
}

/// D145: σ = 0 is the top, the point at σ is under the tool when A stands at σ/r_w (at A +90°
/// the tool axis is workpiece +Y), and heights are radial.
#[test]
fn the_map_is_d145s() {
    let j = job(json!({ "engrave": {} }), 3.0);
    let (_, w, _) = context(&j, vec![]);
    assert_eq!(w.radius, R);
    let quarter = m::PI / 2.0 * R;
    let at = |x: f64, s: f64, h: f64| w.pose_at(Vec3::new(x, s, h)).unwrap();
    let top = at(10.0, 0.0, 0.0);
    assert!((top.pose.p - Vec3::new(10.0, 0.0, R)).length() < 1e-12);
    assert!(top.pose.axis.approx_eq(UnitVec3::Z, 1e-15));
    let side = at(20.0, quarter, -2.0);
    assert!((side.pose.p - Vec3::new(20.0, R - 2.0, 0.0)).length() < 1e-9);
    assert!(side.pose.axis.approx_eq(UnitVec3::Y, 1e-12));
    assert!((side.hint[0].deg - 90.0).abs() < 1e-12);
    // Unwrapped: two turns on, the same place with the angle two turns on.
    let wound = at(20.0, quarter + 2.0 * TURN * R, -2.0);
    assert!((wound.pose.p - side.pose.p).length() < 1e-9);
    assert!((wound.hint[0].deg - 810.0).abs() < 1e-9);
}

/// A slot wrapped round the stock: an engraving of a line along σ, 1 mm deep. Every move is a
/// helix about the axis at the floor's radius, the joint turning the way σ grows.
#[test]
fn a_wrapped_slot_is_helices_at_the_floor() {
    let j = job(json!({ "engrave": {} }), 3.0);
    let (p, _, chain) = plan(&j, vec![line((50.0, 0.0), (50.0, 40.0))]);
    assert_radial(&p, &chain);
    let c = &p.toolpath.chains[0];
    let floor: Vec<&PosePoint> = c
        .points
        .iter()
        .filter(|pt| (radial(pt.pose.p) - (R - 1.0)).abs() < 1e-9)
        .collect();
    assert!(floor.len() >= 2, "{c:?}");
    let last = floor.last().unwrap();
    assert!((last.hint[0].deg - 40.0 / R * 180.0 / m::PI).abs() < 1e-9);
    assert!(c.bends.iter().any(|b| matches!(
        b,
        PoseBend::Arc {
            ccw: false,
            normal,
            ..
        } if normal.approx_eq(UnitVec3::X, 0.0)
    )));
    // The material reported over the entry: the stock's surface, radially above it.
    let first = c.points[0].pose.p;
    let above = c.material_above.unwrap();
    assert!((radial(first) + above - R).abs() < 1e-9, "{above}");
}

/// A slot all the way round and a turn more: helices, none of them half a turn or more, and
/// the hints run on past 360°.
#[test]
fn a_slot_round_and_round_keeps_its_turn_count() {
    let j = job(json!({ "engrave": {} }), 3.0);
    let (p, _, chain) = plan(&j, vec![line((50.0, 0.0), (55.0, 1.5 * TURN * R))]);
    assert_radial(&p, &chain);
    let c = &p.toolpath.chains[0];
    let last = c.points.last().unwrap();
    assert!((last.hint[0].deg - 540.0).abs() < 1e-6, "{:?}", last.hint);
    for (k, pair) in c.points.windows(2).enumerate() {
        let turn = (pair[1].hint[0].deg - pair[0].hint[0].deg).abs();
        assert!(turn < 180.0, "move {k} turns {turn}°");
    }
}

/// A pocket across the seam (σ = π·r_w): planned on the plane as any pocket, its chains cross
/// 180° without a jump of the hints, every pose radial and valid on the chain.
#[test]
fn a_pocket_across_the_seam_is_one_region() {
    let j = job(json!({ "pocket": {} }), 3.0);
    let seam = m::PI * R;
    let (p, _, chain) = plan(&j, vec![rect(40.0, seam - 6.0, 60.0, seam + 6.0)]);
    assert_radial(&p, &chain);
    let angles: Vec<f64> = p
        .toolpath
        .chains
        .iter()
        .flat_map(|c| c.points.iter().map(|pt| pt.hint[0].deg))
        .collect();
    let (lo, hi) = angles
        .iter()
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(l, h), &a| {
            (l.min(a), h.max(a))
        });
    assert!(lo < 180.0 && hi > 180.0, "{lo} {hi}");
    assert!(hi - lo < 90.0, "{lo} {hi}");
}

/// A band all the way round: the pocket is carried across the seam by the tool's diameter,
/// so the cuts reach past 360°; a band that is not a rectangle, and a profile of one, are
/// refused.
#[test]
fn a_band_all_the_way_round_is_cleared_across_the_seam() {
    let j = job(json!({ "pocket": {} }), 3.0);
    let turn = TURN * R;
    let (p, _, chain) = plan(&j, vec![rect(40.0, 0.0, 50.0, turn)]);
    assert_radial(&p, &chain);
    let angles: Vec<f64> = p
        .toolpath
        .chains
        .iter()
        .flat_map(|c| c.points.iter().map(|pt| pt.hint[0].deg))
        .collect();
    let lo = angles.iter().copied().fold(f64::INFINITY, f64::min);
    let hi = angles.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    // The tool's centre reaches the seam from both sides: σ below 0 and above the turn.
    assert!(lo < 0.0 && hi > 360.0, "{lo} {hi}");
    let (c, w, _) = context(&j, vec![]);
    let kind = j.setups[0].operations[0].kind.clone();
    let mut skew = c.clone();
    skew.planar = Some(vec![
        Polyline::new(
            [
                (40.0, 0.0),
                (50.0, 0.0),
                (52.0, turn),
                (40.0, turn),
                (38.0, turn / 2.0),
            ]
            .map(|(x, y)| Vertex::line(Vec2::new(x, y)))
            .to_vec(),
            true,
        )
        .unwrap(),
    ]);
    let e = plan_wrapped(&kind, &skew, &w, TOL).unwrap_err();
    assert_eq!(e.code, code::UNSUPPORTED);
    let j = job(json!({ "profile": {} }), 3.0);
    let (mut c, w, _) = context(&j, vec![]);
    c.planar = Some(vec![rect(40.0, 0.0, 50.0, turn)]);
    let kind = j.setups[0].operations[0].kind.clone();
    let e = plan_wrapped(&kind, &c, &w, TOL).unwrap_err();
    assert_eq!(e.code, code::UNSUPPORTED);
    assert!(e.message.contains("only a pocket"), "{}", e.message);
}

/// A ring of six holes round the stock: each hole drilled radially, its tool axis fixed at the
/// hole's angle, which its hint gives.
#[test]
fn a_ring_of_holes_is_drilled_radially() {
    let j = job(json!({ "drill": {} }), 3.0);
    let step = TURN * R / 6.0;
    let holes: Vec<Polyline> = (0..6).map(|k| circle(50.0, k as f64 * step, 1.5)).collect();
    let (p, _, chain) = plan(&j, holes);
    assert_radial(&p, &chain);
    assert_eq!(p.toolpath.chains.len(), 6, "{:?}", p.toolpath.chains);
    let mut seen: Vec<f64> = p
        .toolpath
        .chains
        .iter()
        .map(|c| {
            let a = c.points[0].hint[0].deg;
            for pt in &c.points {
                assert!((pt.hint[0].deg - a).abs() < 1e-9);
                assert!(pt.pose.axis.approx_eq(c.points[0].pose.axis, 1e-12));
            }
            assert!(c.bends.iter().all(|b| *b == PoseBend::Straight));
            let bottom = c.points.iter().map(|pt| radial(pt.pose.p));
            assert!(
                (bottom.fold(f64::INFINITY, f64::min) - (R - 1.0)).abs() < 1e-9,
                "{c:?}"
            );
            a.rem_euclid(360.0)
        })
        .collect();
    seen.sort_by(f64::total_cmp);
    for (k, a) in seen.iter().enumerate() {
        let want = 60.0 * k as f64;
        assert!(
            (a - want).abs() < 1e-6 || (a - want - 360.0).abs() < 1e-6,
            "{seen:?}"
        );
    }
}

/// A profile round a circle on the plane: its arcs become chords, and the mapped chain stays
/// within the chord tolerance of the circle mapped point by point.
#[test]
fn arcs_of_the_plane_are_chorded_within_the_tolerance() {
    let j = job(json!({ "profile": { "side": "outside" } }), 3.0);
    let (p, w, chain) = plan(&j, vec![circle(50.0, 10.0, 8.0)]);
    assert_radial(&p, &chain);
    // The tool's centre runs round the circle grown by its radius, 1 mm deep.
    let rho = 8.0 + 1.5;
    for c in &p.toolpath.chains {
        // The chain's moves as they run: each a helix (or a line) of the plane's straight
        // between its ends, sampled finely.
        let plane = |pt: &PosePoint| {
            Vec3::new(
                pt.pose.p.x,
                pt.hint[0].deg * m::PI / 180.0 * R,
                radial(pt.pose.p) - R,
            )
        };
        let mut pts: Vec<Vec3> = vec![c.points[0].pose.p];
        for pair in c.points.windows(2) {
            let (a, b) = (plane(&pair[0]), plane(&pair[1]));
            for k in 1..=50 {
                let q = a + (b - a) * (k as f64 / 50.0);
                pts.push(w.pose_at(q).unwrap().pose.p);
            }
        }
        // Each level of the profile at its own radius.
        let level = radial(pts[0]);
        assert!(pts.iter().all(|q| (radial(*q) - level).abs() < 1e-9));
        assert!(c.points.len() > 8, "{}", c.points.len());
        // Sample the true circle of the plane, mapped, and find the chain within TOL of it.
        for k in 0..720 {
            let a = k as f64 * TURN / 720.0;
            let q = w
                .pose_at(Vec3::new(
                    50.0 + rho * m::cos(a),
                    10.0 + rho * m::sin(a),
                    level - R,
                ))
                .unwrap()
                .pose
                .p;
            let near = pts
                .windows(2)
                .map(|s| distance_to_segment(q, s[0], s[1]))
                .fold(f64::INFINITY, f64::min);
            assert!(near <= TOL + 1e-9, "{q}: {near}");
        }
    }
}

/// The distance of `p` from the X axis (the joint's line).
fn radial(p: Vec3) -> f64 {
    (p.y * p.y + p.z * p.z).sqrt()
}

fn distance_to_segment(q: Vec3, a: Vec3, b: Vec3) -> f64 {
    let ab = b - a;
    let t = ((q - a).dot(ab) / ab.dot(ab)).clamp(0.0, 1.0);
    (q - (a + ab * t)).length()
}

/// The footprint: a Ø12 tool on the 14 mm floor cuts too wide across the axis, and the error
/// names the largest tool that fits there (about (0.03·ρ²)^(1/3) mm radius); that tool passes.
#[test]
fn a_tool_too_wide_for_the_cylinder_is_refused_naming_the_largest() {
    let j = job(json!({ "engrave": {} }), 12.0);
    let (c, w, _) = context(&j, vec![line((50.0, 0.0), (50.0, 30.0))]);
    let kind = j.setups[0].operations[0].kind.clone();
    let e = plan_wrapped(&kind, &c, &w, TOL).unwrap_err();
    assert_eq!(e.code, code::INVALID_VALUE);
    assert!(e.pointer.ends_with("/tool"), "{}", e.pointer);
    let rho = R - 1.0;
    // The largest radius: its excess is the tolerance.
    let (mut lo, mut hi) = (0.0, rho);
    for _ in 0..80 {
        let mid = 0.5 * (lo + hi);
        if rho * m::atan2(mid / rho, (1.0 - (mid / rho) * (mid / rho)).sqrt()) - mid
            <= FOOTPRINT_TOL
        {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    let largest = (2.0 * lo * 100.0).floor() / 100.0;
    assert!(
        e.message.contains(&format!("Ø{largest:.2} mm")),
        "{} ({largest})",
        e.message
    );
    let j = job(json!({ "engrave": {} }), largest);
    let (c, w, _) = context(&j, vec![line((50.0, 0.0), (50.0, 30.0))]);
    plan_wrapped(&kind, &c, &w, TOL).unwrap();
    let j = job(json!({ "engrave": {} }), largest + 0.02);
    let (c, w, _) = context(&j, vec![line((50.0, 0.0), (50.0, 30.0))]);
    assert!(plan_wrapped(&kind, &c, &w, TOL).is_err());
}

#[test]
fn what_is_not_wrapped_is_an_error_naming_it() {
    let j = job(json!({ "engrave": {} }), 3.0);
    let (c, w, _) = context(&j, vec![line((50.0, 0.0), (50.0, 30.0))]);
    let facing = OpKind::Facing(serde_json::from_value(json!({})).unwrap());
    let e = plan_wrapped(&facing, &c, &w, TOL).unwrap_err();
    assert_eq!(e.code, code::UNSUPPORTED_AXIS_MODE);
    assert!(e.pointer.ends_with("/tool_axis/wrapped"), "{}", e.pointer);
    let kind = j.setups[0].operations[0].kind.clone();
    for t in [0.0, -1.0, f64::NAN, f64::INFINITY] {
        assert_eq!(
            plan_wrapped(&kind, &c, &w, t).unwrap_err().code,
            code::INVALID_VALUE
        );
    }
    // An operation that is not wrapped has no cylinder.
    let mut fixed = j.clone();
    fixed.setups[0].operations[0].tool_axis = ToolAxis::Fixed([0.0, 0.0, 1.0]);
    let none = BTreeMap::new();
    let m = fixed.resolve_machine(&none).unwrap();
    assert!(wrap_of(&fixed, m, 0, 0).is_none());
    assert!(unrolled_context(&fixed, m, 0, 0, &bbox).is_err());
}

/// A drill with a dwell at the bottom: a chain whose tool axis turns has no dwell, so the
/// wrapped drill is `unsupported` at the dwell, never drilled without it.
#[test]
fn a_wrapped_drill_with_a_dwell_is_unsupported_at_the_dwell() {
    let j = job(
        json!({ "drill": { "cycle": { "dwell": { "seconds": 0.5 } } } }),
        3.0,
    );
    let (c, w, _) = context(&j, vec![circle(50.0, 0.0, 1.5)]);
    let kind = j.setups[0].operations[0].kind.clone();
    let e = plan_wrapped(&kind, &c, &w, TOL).unwrap_err();
    assert_eq!(e.code, code::UNSUPPORTED);
    assert!(
        e.pointer.ends_with("/kind/drill/cycle/dwell"),
        "{}",
        e.pointer
    );
}

/// A drilled hole moves only along its tool axis, so the footprint's excess does not apply: a
/// Ø6 hole into the R15 rod plans, and so does a cross hole down to the axis.
#[test]
fn radial_drilling_is_not_held_to_the_footprint() {
    let j = job(json!({ "drill": {} }), 6.0);
    let (p, _, chain) = plan(&j, vec![circle(50.0, 0.0, 3.0)]);
    assert_radial(&p, &chain);
    assert_eq!(p.toolpath.chains.len(), 1);
    let mut j = job(json!({ "drill": {} }), 6.0);
    j.setups[0].operations[0].heights.bottom = Some(-R);
    let (p, _, chain) = plan(&j, vec![circle(50.0, 0.0, 3.0)]);
    p.toolpath.check(&chain).unwrap();
    let low = p.toolpath.chains[0]
        .points
        .iter()
        .map(|pt| radial(pt.pose.p))
        .fold(f64::INFINITY, f64::min);
    assert!(low < 1e-9, "{low}");
    // A slot's sideways moves are held to it.
    let j = job(json!({ "engrave": {} }), 6.0);
    let (c, w, _) = context(&j, vec![line((50.0, 0.0), (50.0, 30.0))]);
    let kind = j.setups[0].operations[0].kind.clone();
    assert!(plan_wrapped(&kind, &c, &w, TOL).is_err());
}

/// A diagnostic's place is mapped onto the cylinder, and its message says that the places it
/// names are the plane's: a Ø5 hole drilled with the Ø3 tool at σ a quarter turn round, and a
/// place a quarter turn round mapped to workpiece +Y.
#[test]
fn a_diagnostics_place_is_on_the_cylinder() {
    let j = job(json!({ "drill": {} }), 3.0);
    let quarter = TURN * R / 4.0;
    let (p, w, _) = plan(&j, vec![circle(50.0, quarter, 2.5)]);
    let d = p
        .diagnostics
        .iter()
        .find(|d| d.code == code::HOLE_LARGER_THAN_TOOL)
        .unwrap_or_else(|| panic!("{:?}", p.diagnostics));
    assert!(d.message.contains("unrolled plane"), "{}", d.message);
    let d = diagnostic_on_cylinder(
        Diagnostic {
            severity: crate::Severity::Warning,
            code: "c",
            pointer: "/x".into(),
            message: "m".into(),
            at: Some(Vec3::new(50.0, quarter, -1.0)),
        },
        &w,
    );
    let at = d.at.unwrap();
    assert!((at - Vec3::new(50.0, R - 1.0, 0.0)).length() < 1e-9, "{at}");
}

/// An error's places (`ErrorDetail::at`, a point of the workpiece frame's XY) have no point on
/// a cylinder: cleared, and named in the message as the plane's.
#[test]
fn an_errors_places_are_named_on_the_plane() {
    let e = on_the_plane(StrategyError {
        code: code::INVALID_VALUE,
        pointer: "/x".into(),
        message: "m".into(),
        details: vec![crate::ErrorDetail {
            code: "c",
            message: "here".into(),
            curves: vec![0],
            at: Some(Vec2::new(12.0, 34.5)),
        }],
    });
    assert_eq!(e.details[0].at, None);
    assert!(
        e.details[0]
            .message
            .contains("x 12.000, σ 34.500 mm on the unrolled plane"),
        "{}",
        e.details[0].message
    );
}

/// The point cap is checked as the chains are mapped, before a piece count past it is
/// allocated: a profile of a circle chorded to 1e-12 mm needs millions of chords.
#[test]
fn the_point_cap_stops_the_mapping_before_it_allocates() {
    let j = job(json!({ "profile": { "side": "outside" } }), 3.0);
    let (c, w, _) = context(&j, vec![circle(50.0, 10.0, 8.0)]);
    let kind = j.setups[0].operations[0].kind.clone();
    let e = plan_wrapped(&kind, &c, &w, 1e-12).unwrap_err();
    assert_eq!(e.code, code::INVALID_VALUE);
    assert!(e.message.contains("MAX_POINTS"), "{}", e.message);
}

/// A workpiece-frame fixture turns with the part, unseen on the unrolled plane: refused by
/// name.
#[test]
fn a_workpiece_fixture_is_refused_by_name() {
    let mut j = job(json!({ "engrave": {} }), 3.0);
    j.setups[0].fixtures.push(pathcraft_job::Fixture {
        name: "dog".into(),
        shape: pathcraft_job::FixtureShape::Box {
            min: [0.0, -2.0, -2.0],
            max: [3.0, 2.0, 2.0],
        },
        frame: pathcraft_job::FixtureFrame::Workpiece,
    });
    let none = BTreeMap::new();
    let m = j.resolve_machine(&none).unwrap();
    let e = unrolled_context(&j, m, 0, 0, &bbox).unwrap_err();
    assert_eq!(e.code, code::UNSUPPORTED);
    assert_eq!(e.pointer, "/setups/0/fixtures/0");
    assert!(e.message.contains("`dog`"), "{}", e.message);
}

/// The core around the axis (architecture §12.1, "Depth"): a wrapped engraving, profile or
/// pocket whose floor lies nearer to the axis than `min_core` is an error at its bottom that
/// names the field, the joint and the deepest cut; at `min_core` it plans; a smaller
/// `min_core` lets it nearer. The tool is thin, so that the footprint does not decide.
#[test]
fn a_floor_nearer_the_axis_than_min_core_is_an_error_naming_it() {
    let core = pathcraft_job::MIN_CORE_DEFAULT;
    let at = |kind: Value, depth: f64, min_core: Option<f64>| {
        let mut j = job(kind, 0.1);
        let op = &mut j.setups[0].operations[0];
        op.heights.bottom = Some(-depth);
        op.heights.step_down = Some(depth);
        op.min_core = min_core;
        let curves = match op.kind {
            OpKind::Engrave(_) => vec![line((50.0, 0.0), (50.0, 5.0))],
            _ => vec![rect(40.0, -2.0, 60.0, 2.0)],
        };
        let (c, w, _) = context(&j, curves);
        let kind = j.setups[0].operations[0].kind.clone();
        plan_wrapped(&kind, &c, &w, TOL)
    };
    for kind in [
        json!({ "engrave": {} }),
        json!({ "profile": {} }),
        json!({ "pocket": {} }),
    ] {
        let e = at(kind.clone(), R - 0.5 * core, None).unwrap_err();
        assert_eq!(e.code, code::INVALID_VALUE, "{kind}: {}", e.message);
        assert!(
            e.pointer.ends_with("/operations/0/heights/bottom"),
            "{}",
            e.pointer
        );
        for part in [
            "`min_core`".to_owned(),
            "joint A".to_owned(),
            format!("at most {:.3} mm deep", R - core),
        ] {
            assert!(e.message.contains(&part), "{kind}: {} ({part})", e.message);
        }
        // On the axis and beyond it: the same error, not the footprint's.
        for depth in [R, R + 2.0] {
            let e = at(kind.clone(), depth, None).unwrap_err();
            assert!(
                e.message.contains("`min_core`"),
                "{kind} {depth}: {}",
                e.message
            );
        }
    }
    // At the core it plans, and a smaller `min_core` lets the floor nearer.
    at(json!({ "engrave": {} }), R - core, None).unwrap();
    at(json!({ "engrave": {} }), R - 0.5 * core, Some(0.5 * core)).unwrap();
    let e = at(json!({ "engrave": {} }), R - 0.5 * core, Some(0.75 * core)).unwrap_err();
    assert!(e.message.contains("`min_core`"), "{}", e.message);
    // A drill is not held to it: it moves along its tool axis only (a cross hole).
    let mut j = job(json!({ "drill": {} }), 6.0);
    j.setups[0].operations[0].heights.bottom = Some(-R);
    plan(&j, vec![circle(50.0, 0.0, 3.0)]);
}
