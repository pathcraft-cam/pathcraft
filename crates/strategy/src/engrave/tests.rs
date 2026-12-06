use super::*;
use crate::Bend;
use crate::Chain;
use crate::plan;
use pathcraft_geom::Aabb3;
use pathcraft_geom::Polyline;
use pathcraft_geom::Vec2;
use pathcraft_geom::Vec3;
use pathcraft_geom::Vertex;
use pathcraft_job::Heights;
use pathcraft_job::OpKind;
use pathcraft_job::Selection;
use pathcraft_job::ToolAxis;
use pathcraft_tool::Cutter;
use pathcraft_tool::Tool;

fn tool(cutter: Cutter, flute_length: f64) -> Tool {
    Tool {
        number: 3,
        name: "engraving".into(),
        cutter,
        measured_d: None,
        flute_length,
        shank_d: cutter.diameter(),
        stickout: 30.0,
        gauge_length: 70.0,
        flutes: 1,
        center_cutting: true,
        max_ramp_angle: None,
        holder: vec![],
    }
}

fn vbit(angle: f64) -> Cutter {
    Cutter::Vbit {
        d: 6.0,
        angle,
        tip_d: 0.0,
    }
}

fn v(x: f64, y: f64) -> Vec2 {
    Vec2::new(x, y)
}

fn open(pts: &[(f64, f64)]) -> Polyline {
    Polyline::new(
        pts.iter().map(|&(x, y)| Vertex::line(v(x, y))).collect(),
        false,
    )
    .unwrap()
}

fn square() -> Polyline {
    Polyline::new(
        [(10.0, 10.0), (20.0, 10.0), (20.0, 20.0), (10.0, 20.0)]
            .iter()
            .map(|&(x, y)| Vertex::line(v(x, y)))
            .collect(),
        true,
    )
    .unwrap()
}

/// A quarter arc from (30, 0) to (40, 10) about (30, 10), counter-clockwise.
fn quarter_arc() -> Polyline {
    Polyline::new(
        vec![
            Vertex::arc(
                v(30.0, 0.0),
                pathcraft_geom::m::tan(std::f64::consts::FRAC_PI_8),
            ),
            Vertex::line(v(40.0, 10.0)),
        ],
        false,
    )
    .unwrap()
}

/// Stock 60 x 40 with its top at 0, a 90° V-bit of 6 mm, 0.5 mm deep.
fn ctx(curves: Vec<Polyline>) -> Context {
    Context {
        op_pointer: "/setups/0/operations/0".into(),
        setup_pointer: "/setups/0".into(),
        tool: tool(vbit(90.0), 3.0),
        tool_axis: ToolAxis::default(),
        stock: Aabb3 {
            min: Vec3::new(-10.0, -10.0, -10.0),
            max: Vec3::new(50.0, 30.0, 0.0),
        },
        wcs_origin: Vec3::ZERO,
        part_top: Some(0.0),
        heights: Heights {
            bottom: Some(-0.5),
            ..Heights::default()
        },
        safe_z: 5.0,
        planar: Some(curves),
        solid: None,
        select: Selection::All,
        wants_leads: false,
        keep_down: false,
        helix_r: None,
        material: None,
        cancel: Default::default(),
        fixtures: Vec::new(),
    }
}

fn engrave() -> OpKind {
    OpKind::Engrave(Engrave::default())
}

/// The chain's points at the depth: all but its last, the V-bit's feed straight up out of its
/// line to the stock top (checked here).
fn cut(c: &Chain) -> &[Vec3] {
    let (lift, cut) = c.points.split_last().unwrap();
    let end = cut.last().unwrap();
    assert_eq!(
        (lift.x, lift.y, lift.z),
        (end.x, end.y, 0.0),
        "{:?}",
        c.points
    );
    assert!(end.z < 0.0);
    assert_eq!(c.bend(cut.len() - 1), Bend::Straight);
    cut
}

fn width_info(p: &Plan) -> &Diagnostic {
    let d: Vec<_> = p
        .diagnostics
        .iter()
        .filter(|d| d.code == code::CUT_WIDTH)
        .collect();
    assert_eq!(d.len(), 1, "{:?}", p.diagnostics);
    assert_eq!(d[0].severity, Severity::Info);
    assert_eq!(d[0].pointer, "/setups/0/operations/0/heights/bottom");
    d[0]
}

#[test]
fn an_open_curve_is_followed_as_drawn_at_the_bottom() {
    let pts = [(0.0, 0.0), (10.0, 0.0), (10.0, 5.0), (25.0, 5.0)];
    let p = plan(&engrave(), &ctx(vec![open(&pts)])).unwrap();
    assert_eq!(p.toolpath.chains.len(), 1);
    let c = &p.toolpath.chains[0];
    let want: Vec<Vec3> = pts.iter().map(|&(x, y)| Vec3::new(x, y, -0.5)).collect();
    assert_eq!(
        cut(c),
        want,
        "on centre, in the drawn direction, tip at the bottom"
    );
    assert!(c.bends.iter().all(|b| *b == Bend::Straight));
    assert!(c.enters_material);
    assert_eq!(c.material_top, 0.0);
    assert_eq!(c.waste, None, "the line is the drawing: no waste side");
    assert!(c.bends_fit() && c.feed_scale_fits() && c.power_fits() && !c.is_laser());
    assert!(p.toolpath.reorder);
}

#[test]
fn a_closed_curve_is_followed_as_a_loop_from_its_first_vertex() {
    let p = plan(&engrave(), &ctx(vec![square()])).unwrap();
    let c = &p.toolpath.chains[0];
    let xy: Vec<(f64, f64)> = cut(c).iter().map(|p| (p.x, p.y)).collect();
    assert_eq!(
        xy,
        [
            (10.0, 10.0),
            (20.0, 10.0),
            (20.0, 20.0),
            (10.0, 20.0),
            (10.0, 10.0)
        ],
        "once round, back to the start"
    );
    assert!(cut(c).iter().all(|p| p.z == -0.5));
}

#[test]
fn arcs_stay_arcs() {
    let p = plan(&engrave(), &ctx(vec![quarter_arc()])).unwrap();
    let c = &p.toolpath.chains[0];
    assert_eq!(cut(c).len(), 2);
    assert!(c.bends_fit());
    assert!((c.points[0] - Vec3::new(30.0, 0.0, -0.5)).length() < 1e-9);
    assert!((c.points[1] - Vec3::new(40.0, 10.0, -0.5)).length() < 1e-9);
    let Bend::Arc { center, ccw } = c.bend(0) else {
        panic!("a straight move for an arc: {:?}", c.bends);
    };
    assert!(ccw);
    assert!((center.xy() - v(30.0, 10.0)).length() < 1e-9);
}

/// Each curve is a group of its own, cut level by level before the next curve. A V-bit left
/// every line it cut, so each pass comes down above the stock top (whose material stands
/// beside the line); a flat end mill's slot holds its body, and a deeper pass comes down to
/// the pass before.
#[test]
fn step_downs_cut_each_curve_depth_first() {
    let mut c = ctx(vec![open(&[(0.0, 0.0), (10.0, 0.0)]), square()]);
    c.heights.bottom = Some(-0.9);
    c.heights.step_down = Some(0.4);
    let z = [-0.3, -0.6, -0.9];
    for (cutter, tops) in [
        (vbit(90.0), [0.0, 0.0, 0.0]),
        (Cutter::Flat { d: 1.0 }, [0.0, -0.3, -0.6]),
    ] {
        c.tool.cutter = cutter;
        let p = plan(&engrave(), &c).unwrap();
        let got: Vec<(usize, f64, f64)> = p
            .toolpath
            .chains
            .iter()
            .map(|c| (c.group, c.points[0].z, c.material_top))
            .collect();
        assert_eq!(got.len(), 6);
        for (k, &(group, level, top)) in got.iter().enumerate() {
            assert_eq!(group, k / 3);
            assert!((level - z[k % 3]).abs() < 1e-12, "{got:?}");
            assert!((top - tops[k % 3]).abs() < 1e-12, "{cutter:?} {got:?}");
        }
    }
    c.tool.cutter = vbit(90.0);
    // Without a step-down the line is cut in one pass.
    c.heights.step_down = None;
    assert_eq!(plan(&engrave(), &c).unwrap().toolpath.chains.len(), 2);
}

#[test]
fn the_cut_width_at_depth_comes_from_the_tools_profile() {
    let line = || vec![open(&[(0.0, 0.0), (10.0, 0.0)])];
    // 90° V-bit, sharp: twice the depth.
    let p = plan(&engrave(), &ctx(line())).unwrap();
    assert_eq!(
        width_info(&p).message,
        "tool T3 (engraving, a V-bit) cuts a line 1 mm wide at the top, 0.5 mm deep (0 mm at \
         the tip, 90° included angle)"
    );
    // 60° V-bit with a 0.2 mm tip, 0.3 mm deep: 0.2 + 2 · 0.3 · tan 30° = 0.546.
    let mut c = ctx(line());
    c.tool.cutter = Cutter::Vbit {
        d: 6.0,
        angle: 60.0,
        tip_d: 0.2,
    };
    c.heights.bottom = Some(-0.3);
    let w = cut_width(&c.tool, 0.3).unwrap();
    assert!((w - (0.2 + 0.6 * pathcraft_geom::m::tan(30f64.to_radians()))).abs() < 1e-12);
    assert!(
        width_info(&plan(&engrave(), &c).unwrap())
            .message
            .contains("cuts a line 0.546 mm wide at the top, 0.3 mm deep (0.2 mm at the tip, 60°")
    );
    // An engraver: its tip flat.
    c.tool.cutter = Cutter::Engraver {
        d: 3.175,
        angle: 30.0,
        tip_flat: 0.1,
    };
    let w = cut_width(&c.tool, 0.3).unwrap();
    assert!((w - (0.1 + 0.6 * pathcraft_geom::m::tan(15f64.to_radians()))).abs() < 1e-12);
    let p = plan(&engrave(), &c).unwrap();
    let m = &width_info(&p).message;
    assert!(m.contains("(engraving, an engraver) cuts"), "{m}");
    assert!(m.contains("0.261 mm wide"), "{m}");
    // A flat end mill: its diameter at every depth (the measured one when set).
    c.tool.cutter = Cutter::Flat { d: 1.0 };
    c.tool.measured_d = Some(0.98);
    assert_eq!(
        width_info(&plan(&engrave(), &c).unwrap()).message,
        "tool T3 (engraving, a flat end mill) cuts a line 0.98 mm wide at the top, 0.3 mm deep"
    );
    // A ball end mill below its radius: 2 √(h (d − h)).
    c.tool.measured_d = None;
    c.tool.cutter = Cutter::Ball { d: 2.0 };
    let w = cut_width(&c.tool, 0.3).unwrap();
    assert!((w - 2.0 * (0.3f64 * 1.7).sqrt()).abs() < 1e-12);
    assert!(
        width_info(&plan(&engrave(), &c).unwrap())
            .message
            .contains("1.428 mm wide")
    );
}

/// A cutter narrower at its tip than its body leaves its line at feed, straight up to the
/// stock top, on every pass, also where its body cuts the full width at the surface: a
/// rapid's tool is the body's cylinder from the tip, which holds the material the tip left
/// beside the line (regression: a shallow pass of a cutter whose last pass cut with its full
/// body ended in its line). A flat end mill ends at depth.
#[test]
fn a_cutter_narrower_at_its_tip_than_its_body_feeds_up_out_of_its_line() {
    let line = |cutter: Cutter, bottom: f64| {
        let mut c = ctx(vec![open(&[(0.0, 0.0), (10.0, 0.0)]), quarter_arc()]);
        c.tool.cutter = cutter;
        c.heights.bottom = Some(bottom);
        c.heights.step_down = Some(-bottom / 2.0);
        plan(&engrave(), &c).unwrap()
    };
    let engraver = Cutter::Engraver {
        d: 1.0,
        angle: 90.0,
        tip_flat: 0.2,
    };
    for (cutter, bottom) in [
        (vbit(60.0), -0.4),
        (
            Cutter::Engraver {
                d: 3.175,
                angle: 30.0,
                tip_flat: 0.2,
            },
            -0.4,
        ),
        (Cutter::Ball { d: 3.0 }, -0.4),
        (Cutter::Bull { d: 3.0, r: 1.0 }, -0.4),
        // 2 mm deep, a ball of 3 mm cuts with its full diameter, as does this cone's body
        // 1 mm deep; the first pass of the engraver, 0.5 mm deep, does too, its second the
        // same, and yet both leave the narrower line of the tip below.
        (Cutter::Ball { d: 3.0 }, -2.0),
        (engraver, -1.0),
        (engraver, -0.6),
    ] {
        let p = line(cutter, bottom);
        assert_eq!(p.toolpath.chains.len(), 4);
        for c in &p.toolpath.chains {
            let n = c.points.len();
            let (end, lift) = (c.points[n - 2], c.points[n - 1]);
            assert_eq!((lift.x, lift.y, lift.z), (end.x, end.y, 0.0), "{cutter:?}");
            assert!(end.z < 0.0 && c.bends_fit(), "{cutter:?}");
            assert_eq!(c.bend(n - 2), Bend::Straight);
            assert_eq!(c.material_top, 0.0, "{cutter:?}");
        }
    }
    let p = line(Cutter::Flat { d: 1.0 }, -0.4);
    for c in &p.toolpath.chains {
        let z = c.points[0].z;
        assert!(c.points.iter().all(|p| p.z == z), "{:?}", c.points);
    }
}

/// Deeper than the cone is high, the body cuts: the width is the body's and the run says so.
#[test]
fn deeper_than_the_cone_the_body_cuts() {
    let mut c = ctx(vec![open(&[(0.0, 0.0), (10.0, 0.0)])]);
    c.tool = tool(
        Cutter::Engraver {
            d: 1.0,
            angle: 90.0,
            tip_flat: 0.2,
        },
        3.0,
    );
    c.heights.bottom = Some(-1.0); // the cone is 0.4 mm high
    let p = plan(&engrave(), &c).unwrap();
    let m = &width_info(&p).message;
    assert!(
        m.contains("cuts a line 1 mm wide at the top, 1 mm deep"),
        "{m}"
    );
    assert!(
        m.ends_with(
            "this is deeper than its cone is high (0.4 mm), so its body cuts at the full diameter"
        ),
        "{m}"
    );
}

#[test]
fn the_depth_stays_within_the_cutting_length() {
    let mut c = ctx(vec![open(&[(0.0, 0.0), (10.0, 0.0)])]);
    c.heights.bottom = Some(-3.0);
    assert!(plan(&engrave(), &c).is_ok(), "exactly the cutting length");
    c.heights.bottom = Some(-3.01);
    let e = plan(&engrave(), &c).unwrap_err();
    assert_eq!(e.code, code::INVALID_VALUE);
    assert_eq!(e.pointer, "/setups/0/operations/0/heights/bottom");
    assert_eq!(
        e.message,
        "the engraving is 3.01 mm deep, more than the cutting length (flute_length) 3 mm of \
         tool T3 (engraving)"
    );
}

/// The line is cut into the stock top: a `heights.top` may repeat it, and any other is
/// refused, never measured from (regression: a top 1 mm below the stock top let the tool
/// 3.5 mm into the stock with 3 mm flutes, and reported the line narrower than it is).
#[test]
fn a_top_other_than_the_stock_top_is_unsupported() {
    let mut c = ctx(vec![open(&[(0.0, 0.0), (10.0, 0.0)])]);
    c.heights.top = Some(0.0);
    assert!(plan(&engrave(), &c).is_ok());
    for top in [-1.0, 0.5] {
        c.heights.top = Some(top);
        c.heights.bottom = Some(top - 0.5);
        let e = plan(&engrave(), &c).unwrap_err();
        assert_eq!(e.code, code::UNSUPPORTED, "{top}");
        assert_eq!(e.pointer, "/setups/0/operations/0/heights/top");
        assert_eq!(
            e.message,
            format!(
                "an engraving is cut into the stock top (0): a top of {top} is not \
                 implemented (engraving a surface an earlier operation lowered needs the \
                 material it left); remove `heights.top`"
            )
        );
    }
    c.heights.top = Some(f64::NAN);
    let e = plan(&engrave(), &c).unwrap_err();
    assert_eq!(
        (e.code, e.pointer.as_str()),
        (code::INVALID_VALUE, "/setups/0/operations/0/heights/top")
    );
}

/// The passes of all curves together hold at most `profile::MAX_POINTS` points: a curve of
/// 300 vertices in 10 000 passes is `too_large`, not 3 million points.
#[test]
fn the_points_of_all_passes_are_bounded() {
    let pts: Vec<(f64, f64)> = (0..300)
        .map(|k| (f64::from(k) * 0.1, f64::from(k % 2)))
        .collect();
    let mut c = ctx(vec![open(&pts)]);
    c.heights.bottom = Some(-3.0);
    c.heights.step_down = Some(0.0003);
    let e = plan(&engrave(), &c).unwrap_err();
    assert_eq!(e.code, code::TOO_LARGE);
    assert_eq!(e.pointer, "/setups/0/operations/0/heights/step_down");
    assert!(e.message.contains("2000000 points"), "{e}");
    // A tenth of the passes fit.
    c.heights.step_down = Some(0.003);
    assert_eq!(plan(&engrave(), &c).unwrap().toolpath.chains.len(), 1000);
}

#[test]
fn bad_heights_are_errors_at_their_fields() {
    let line = || ctx(vec![open(&[(0.0, 0.0), (10.0, 0.0)])]);
    let at = |f: &str| format!("/setups/0/operations/0{f}");
    let mut c = line();
    c.heights.bottom = None;
    let e = plan(&engrave(), &c).unwrap_err();
    assert_eq!(
        (e.code, e.pointer),
        (code::INVALID_VALUE, at("/heights/bottom"))
    );
    for bottom in [0.0, 0.2, f64::NAN, f64::NEG_INFINITY] {
        let mut c = line();
        c.heights.bottom = Some(bottom);
        let e = plan(&engrave(), &c).unwrap_err();
        assert_eq!(
            (e.code, e.pointer),
            (code::INVALID_VALUE, at("/heights/bottom")),
            "{bottom}"
        );
    }
    for step in [0.0, -1.0, f64::NAN] {
        let mut c = line();
        c.heights.step_down = Some(step);
        let e = plan(&engrave(), &c).unwrap_err();
        assert_eq!(
            (e.code, e.pointer),
            (code::INVALID_VALUE, at("/heights/step_down")),
            "{step}"
        );
    }
    let mut c = line();
    c.heights.step_down = Some(1e-9);
    let e = plan(&engrave(), &c).unwrap_err();
    assert_eq!(
        (e.code, e.pointer),
        (code::TOO_LARGE, at("/heights/step_down"))
    );
    for name in ["allowance_xy", "allowance_z"] {
        let mut c = line();
        if name == "allowance_xy" {
            c.heights.allowance_xy = Some(0.1);
        } else {
            c.heights.allowance_z = Some(0.1);
        }
        let e = plan(&engrave(), &c).unwrap_err();
        assert_eq!(
            (e.code, e.pointer),
            (code::UNSUPPORTED, at(&format!("/heights/{name}")))
        );
    }
}

#[test]
fn the_selection_chooses_the_curves() {
    let curves = vec![
        open(&[(0.0, 0.0), (10.0, 0.0)]),
        square(),
        open(&[(0.0, 25.0), (10.0, 25.0)]),
    ];
    let mut c = ctx(curves);
    c.select = Selection::Curves(vec![2, 1]);
    let p = plan(&engrave(), &c).unwrap();
    let starts: Vec<(f64, f64)> = p
        .toolpath
        .chains
        .iter()
        .map(|c| (c.points[0].x, c.points[0].y))
        .collect();
    assert_eq!(starts, [(0.0, 25.0), (10.0, 10.0)]);
    // A region's boundary curves.
    c.select = Selection::Regions(vec![0]);
    let p = plan(&engrave(), &c).unwrap();
    assert_eq!(p.toolpath.chains.len(), 1);
    assert_eq!(cut(&p.toolpath.chains[0]).len(), 5);
    // A curve the drawing does not have.
    c.select = Selection::Curves(vec![7]);
    let e = plan(&engrave(), &c).unwrap_err();
    assert_eq!(e.code, code::INVALID_VALUE);
    assert_eq!(e.pointer, "/setups/0/operations/0/geometry/select/curves/0");
    // Nothing selected, and no drawing.
    c.select = Selection::Curves(vec![]);
    let e = plan(&engrave(), &c).unwrap_err();
    assert_eq!(
        (e.code, e.pointer.as_str()),
        (code::NOTHING_TO_CUT, "/setups/0/operations/0/geometry")
    );
    c.planar = None;
    let e = plan(&engrave(), &c).unwrap_err();
    assert_eq!(e.pointer, "/setups/0/operations/0/geometry/part");
}

/// The cutters an engraving takes, and the one it refuses (a chamfer mill bevels edges).
#[test]
fn end_mills_v_bits_and_engravers_engrave_and_a_chamfer_mill_does_not() {
    let line = || ctx(vec![open(&[(0.0, 0.0), (10.0, 0.0)])]);
    for cutter in [
        Cutter::Flat { d: 1.0 },
        Cutter::Ball { d: 2.0 },
        Cutter::Bull { d: 3.0, r: 0.5 },
        vbit(60.0),
        Cutter::Engraver {
            d: 3.175,
            angle: 30.0,
            tip_flat: 0.2,
        },
    ] {
        let mut c = line();
        c.tool.cutter = cutter;
        let p = plan(&engrave(), &c).unwrap_or_else(|e| panic!("{cutter:?}: {e}"));
        assert_eq!(p.toolpath.chains.len(), 1);
    }
    let mut c = line();
    c.tool.cutter = Cutter::Chamfer {
        d: 6.0,
        angle: 90.0,
        tip_d: 1.0,
    };
    let e = plan(&engrave(), &c).unwrap_err();
    assert_eq!(e.code, code::UNSUPPORTED);
    assert_eq!(e.pointer, "/setups/0/operations/0/tool");
    assert_eq!(
        e.message,
        "engrave does not cut with chamfer mills, and tool T3 (engraving) is one (cutter kind \
         `chamfer`); engrave cuts with end mills, V-bits and engravers"
    );
}

#[test]
fn another_tool_axis_is_unsupported() {
    let mut c = ctx(vec![square()]);
    c.tool_axis = ToolAxis::Fixed([1.0, 0.0, 0.0]);
    let e = plan(&engrave(), &c).unwrap_err();
    assert_eq!(e.code, code::UNSUPPORTED_AXIS_MODE);
    c.tool_axis = ToolAxis::Wrapped { joint: "A".into() };
    let e = plan(&engrave(), &c).unwrap_err();
    assert_eq!(e.code, code::UNSUPPORTED_AXIS_MODE);
}

/// Cancelling stops the plan at its first curve.
#[test]
fn a_cancelled_plan_stops() {
    let mut c = ctx(vec![square()]);
    c.cancel = pathcraft_geom::Cancel::new();
    c.cancel.set();
    let e = plan(&engrave(), &c).unwrap_err();
    assert_eq!(e.code, code::CANCELLED);
}

/// An engraving projected onto a 3D part (M5.14) is refused until it is planned, never
/// engraved into the stock top instead (rule 2).
#[test]
fn a_projected_engraving_is_unsupported_until_planned() {
    let kind = OpKind::Engrave(Engrave {
        onto: Some(pathcraft_job::Onto {
            part: "model".to_owned(),
            depth: 0.2,
        }),
    });
    let e = crate::plan(&kind, &ctx(vec![square()])).unwrap_err();
    assert_eq!(e.code, code::UNSUPPORTED);
    assert_eq!(e.pointer, "/setups/0/operations/0/kind/engrave/onto");
}
