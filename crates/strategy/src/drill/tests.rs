use super::*;
use crate::plan;
use pathcraft_geom::Aabb3;
use pathcraft_geom::Polyline;
use pathcraft_geom::Vec2;
use pathcraft_geom::Vertex;
use pathcraft_job::Heights;
use pathcraft_job::OpKind;
use pathcraft_job::Selection;
use pathcraft_job::ToolAxis;
use pathcraft_tool::Cutter;
use pathcraft_tool::Tool;

fn tool(d: f64) -> Tool {
    Tool {
        number: 1,
        name: "flat".into(),
        cutter: Cutter::Flat { d },
        measured_d: None,
        flute_length: 20.0,
        shank_d: d,
        stickout: 30.0,
        gauge_length: 70.0,
        flutes: 2,
        center_cutting: true,
        max_ramp_angle: None,
        holder: vec![],
    }
}

fn circle(cx: f64, cy: f64, d: f64) -> Polyline {
    let r = d / 2.0;
    Polyline::new(
        vec![
            Vertex::arc(Vec2::new(cx + r, cy), 1.0),
            Vertex::arc(Vec2::new(cx - r, cy), 1.0),
        ],
        true,
    )
    .unwrap()
}

fn square() -> Polyline {
    let v = |x, y| Vertex::line(Vec2::new(x, y));
    Polyline::new(
        vec![v(0.0, 0.0), v(80.0, 0.0), v(80.0, 40.0), v(0.0, 40.0)],
        true,
    )
    .unwrap()
}

/// Stock 80 x 40 x 21, top at 0; curves: the outline (0), holes of 6 mm (1, 2) and 10 mm (3).
fn ctx() -> Context {
    Context {
        op_pointer: "/setups/0/operations/0".into(),
        setup_pointer: "/setups/0".into(),
        tool: tool(6.0),
        tool_axis: ToolAxis::default(),
        stock: Aabb3 {
            min: Vec3::new(0.0, 0.0, -21.0),
            max: Vec3::new(80.0, 40.0, 0.0),
        },
        wcs_origin: Vec3::ZERO,
        part_top: Some(0.0),
        heights: Heights {
            bottom: Some(-10.0),
            ..Heights::default()
        },
        safe_z: 5.0,
        planar: Some(vec![
            square(),
            circle(10.0, 10.0, 6.0),
            circle(30.0, 10.0, 6.0),
            circle(50.0, 20.0, 10.0),
        ]),
        solid: None,
        select: Selection::All,
        wants_leads: false,
        keep_down: false,
        helix_r: None,
        material: None,
        cancel: Default::default(),
        fixtures: Vec::new(),
        feed_cap: None,
        faces: None,
    }
}

fn drill(cycle: DrillKind) -> OpKind {
    OpKind::Drill(Drill {
        cycle,
        ..Drill::default()
    })
}

fn points(p: &Plan) -> Vec<(f64, f64, f64, f64)> {
    p.toolpath
        .chains
        .iter()
        .map(|c| (c.points[0].x, c.points[0].y, c.points[0].z, c.material_top))
        .collect()
}

#[test]
fn every_circle_is_drilled_once_from_the_r_plane() {
    let p = plan(&drill(DrillKind::Simple), &ctx()).unwrap();
    // The feed starts at the R plane, 2 mm above the top: material_top + 1 mm standoff.
    assert_eq!(
        points(&p),
        [
            (10.0, 10.0, -10.0, 1.0),
            (30.0, 10.0, -10.0, 1.0),
            (50.0, 20.0, -10.0, 1.0)
        ]
    );
    assert!(
        p.toolpath
            .chains
            .iter()
            .all(|c| c.points.len() == 1 && c.enters_material && c.dwell.is_none())
    );
    // The outline is not a circle; under `all` that is information, not a warning. The 10 mm
    // hole is larger than the 6 mm tool (D48).
    let found: Vec<_> = p.diagnostics.iter().map(|d| (d.severity, d.code)).collect();
    assert_eq!(
        found,
        [
            (Severity::Info, code::NOT_DRILLED),
            (Severity::Warning, code::HOLE_LARGER_THAN_TOOL)
        ]
    );
}

#[test]
fn pecks_and_dwell() {
    let p = plan(&drill(DrillKind::Peck { depth: 4.0 }), &ctx()).unwrap();
    let first: Vec<_> = points(&p).into_iter().take(3).collect();
    // Pecks to -4, -8 and the bottom; each later peck descends at rapid to 1 mm above the last.
    assert_eq!(
        first,
        [
            (10.0, 10.0, -4.0, 1.0),
            (10.0, 10.0, -8.0, -4.0),
            (10.0, 10.0, -10.0, -8.0)
        ]
    );
    assert_eq!(p.toolpath.chains.len(), 9);
    let p = plan(&drill(DrillKind::Dwell { seconds: 0.5 }), &ctx()).unwrap();
    assert!(p.toolpath.chains.iter().all(|c| c.dwell == Some(0.5)));
    // A peck as deep as the hole is a single plunge.
    let p = plan(&drill(DrillKind::Peck { depth: 10.0 }), &ctx()).unwrap();
    assert_eq!(p.toolpath.chains.len(), 3);
}

#[test]
fn diameters_and_selections_filter() {
    let k = OpKind::Drill(Drill {
        diameters: Some([5.0, 7.0]),
        ..Drill::default()
    });
    let p = plan(&k, &ctx()).unwrap();
    assert_eq!(p.toolpath.chains.len(), 2);
    assert!(
        p.diagnostics
            .iter()
            .any(|d| d.pointer.ends_with("/kind/drill/diameters"))
    );
    // Selected by hand, a curve that is not a circle is a warning.
    let mut c = ctx();
    c.select = Selection::Curves(vec![0, 3]);
    let p = plan(&drill(DrillKind::Simple), &c).unwrap();
    assert_eq!(points(&p), [(50.0, 20.0, -10.0, 1.0)]);
    assert_eq!(p.diagnostics[0].severity, Severity::Warning);
    // Regions: the outline with its holes is one region; its circles are drilled.
    c.select = Selection::Regions(vec![0]);
    assert_eq!(
        plan(&drill(DrillKind::Simple), &c)
            .unwrap()
            .toolpath
            .chains
            .len(),
        3
    );
    c.select = Selection::Curves(vec![7]);
    let e = plan(&drill(DrillKind::Simple), &c).unwrap_err();
    assert_eq!(
        (e.code, e.pointer.as_str()),
        (
            code::INVALID_VALUE,
            "/setups/0/operations/0/geometry/select/curves/0"
        )
    );
}

#[test]
fn a_tool_larger_than_a_hole_is_refused_naming_both_diameters_and_the_contour() {
    // The two 6 mm circles (contours 2 and 3) are smaller than an 8 mm tool.
    let mut c = ctx();
    c.tool = tool(8.0);
    let e = plan(&drill(DrillKind::Simple), &c).unwrap_err();
    assert_eq!(e.code, code::HOLE_SMALLER_THAN_TOOL);
    assert_eq!(e.pointer, "/setups/0/operations/0/tool");
    assert!(
        e.message.contains("8 mm")
            && e.message.contains("2 selected holes")
            && e.message.contains("contour 2 (diameter 6 mm)"),
        "{}",
        e.message
    );
    let details: Vec<_> = e.details.iter().map(|d| (d.curves.clone(), d.at)).collect();
    assert_eq!(
        details,
        [
            (vec![1], Some(Vec2::new(10.0, 10.0))),
            (vec![2], Some(Vec2::new(30.0, 10.0)))
        ]
    );
    // One hole is named by itself.
    c.select = Selection::Curves(vec![2]);
    let e = plan(&drill(DrillKind::Simple), &c).unwrap_err();
    assert!(
        e.message
            .starts_with("the tool cuts 8 mm, larger than the hole of contour 3 (diameter 6 mm)"),
        "{}",
        e.message
    );
    // The refusal comes before any other check of the operation: a missing bottom is not
    // reported first.
    c.heights.bottom = None;
    assert_eq!(
        plan(&drill(DrillKind::Simple), &c).unwrap_err().code,
        code::HOLE_SMALLER_THAN_TOOL
    );
    // Left out by the diameter filter, the small holes are not refused.
    let mut c = ctx();
    c.tool = tool(8.0);
    let OpKind::Drill(mut d) = drill(DrillKind::Simple) else {
        unreachable!()
    };
    d.diameters = Some([9.0, 11.0]);
    assert_eq!(
        plan(&OpKind::Drill(d), &c).unwrap().toolpath.chains.len(),
        1
    );
}

#[test]
fn a_hole_larger_than_the_tool_is_a_warning_with_its_location() {
    // D48: the 10 mm circle at (50, 20), drilled with the 6 mm tool, comes out at 6 mm.
    let p = plan(&drill(DrillKind::Simple), &ctx()).unwrap();
    let large: Vec<_> = p
        .diagnostics
        .iter()
        .filter(|d| d.code == code::HOLE_LARGER_THAN_TOOL)
        .collect();
    assert_eq!(large.len(), 1, "{:?}", p.diagnostics);
    assert_eq!(large[0].severity, Severity::Warning);
    assert!(
        large[0].message.contains("(50.000, 20.000)"),
        "{}",
        large[0].message
    );
    // A hole within the fit allowance is drilled without a warning.
    let mut c = ctx();
    c.tool = tool(9.96);
    c.select = Selection::Curves(vec![3]);
    let p = plan(&drill(DrillKind::Simple), &c).unwrap();
    assert!(
        p.diagnostics
            .iter()
            .all(|d| d.code != code::HOLE_LARGER_THAN_TOOL),
        "{:?}",
        p.diagnostics
    );
}

#[test]
fn errors_name_the_field() {
    let at = |c: &Context| plan(&drill(DrillKind::Simple), c).unwrap_err().pointer;
    let op = "/setups/0/operations/0";
    let mut c = ctx();
    c.planar = Some(vec![square()]);
    let e = plan(&drill(DrillKind::Simple), &c).unwrap_err();
    assert_eq!(
        (e.code, e.pointer),
        (code::NOTHING_TO_CUT, format!("{op}/geometry/select"))
    );
    let mut c = ctx();
    c.planar = None;
    assert_eq!(at(&c), format!("{op}/geometry/part"));
    let mut c = ctx();
    c.heights.bottom = None;
    assert_eq!(at(&c), format!("{op}/heights/bottom"));
    c.heights.bottom = Some(0.0);
    assert_eq!(at(&c), format!("{op}/heights/bottom"));
    c.heights.bottom = Some(-25.0); // deeper than the 20 mm flutes
    assert_eq!(at(&c), format!("{op}/heights/bottom"));
    let mut c = ctx();
    c.tool.center_cutting = false;
    assert_eq!(at(&c), format!("{op}/tool"));
    let mut c = ctx();
    c.safe_z = 2.5; // the R plane at 2 needs safe_z at 3 or above
    assert_eq!(at(&c), format!("{op}/kind/drill/clearance"));
    let e = plan(&drill(DrillKind::Peck { depth: 1e-6 }), &ctx()).unwrap_err();
    assert_eq!(e.code, code::TOO_LARGE);
}

#[test]
fn ball_and_bull_nose_end_mills_are_refused() {
    crate::assert_refuses_round_cutters(&ctx(), &drill(DrillKind::Simple), "drill");
}
