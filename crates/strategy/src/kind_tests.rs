//! The job's `adaptive` kind (M4.11) through the strategy dispatch: its parameters with the
//! format's defaults, its errors at its own fields, and the in-process material it reads.

use super::*;
use pathcraft_geom::Aabb3;
use pathcraft_geom::Polyline;
use pathcraft_geom::Vec2;
use pathcraft_geom::Vertex;
use pathcraft_job::Adaptive;
use pathcraft_job::Heights;
use pathcraft_job::Selection;
use pathcraft_job::ToolAxis;
use pathcraft_tool::Cutter;
use pathcraft_tool::Tool;

fn ctx(d: f64) -> Context {
    let rect = Polyline::new(
        [(0.0, 0.0), (24.0, 0.0), (24.0, 16.0), (0.0, 16.0)]
            .iter()
            .map(|&(x, y)| Vertex::line(Vec2::new(x, y)))
            .collect(),
        true,
    )
    .unwrap();
    Context {
        op_pointer: "/setups/0/operations/0".into(),
        setup_pointer: "/setups/0".into(),
        tool: Tool {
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
        },
        tool_axis: ToolAxis::default(),
        stock: Aabb3 {
            min: Vec3::new(-10.0, -10.0, -21.0),
            max: Vec3::new(40.0, 30.0, 0.0),
        },
        wcs_origin: Vec3::ZERO,
        part_top: Some(0.0),
        heights: Heights {
            bottom: Some(-2.0),
            ..Heights::default()
        },
        safe_z: 5.0,
        planar: Some(vec![rect]),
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
        thread_faces: None,
        part_edges: None,
    }
}

/// The kind's defaults are the strategy's defaults for the tool; given values pass through.
#[test]
fn the_adaptive_kind_plans_with_the_formats_defaults() {
    for d in [6.0, 2.0, 10.0] {
        assert_eq!(
            adaptive_params(&Adaptive::default(), &ctx(d)),
            adaptive::Adaptive::for_tool(d),
            "{d}"
        );
    }
    let given = Adaptive {
        target_engagement_deg: 70.0,
        stepover: 0.15,
        smoothing_radius: Some(1.0),
        corner_radius: Some(0.4),
        loop_radius: Some(1.2),
        direction: pathcraft_job::CutDirection::Conventional,
        feed_modulation: false,
    };
    assert_eq!(
        adaptive_params(&given, &ctx(6.0)),
        adaptive::Adaptive {
            target_engagement_deg: 70.0,
            stepover: 0.15,
            smoothing_radius: 1.0,
            corner_radius: 0.4,
            loop_radius: 1.2,
            direction: pathcraft_job::CutDirection::Conventional,
            feed_modulation: false,
        }
    );
    let c = ctx(6.0);
    let kind = OpKind::Adaptive(Adaptive::default());
    let p = plan(&kind, &c).unwrap();
    assert!(!p.toolpath.chains.is_empty());
    assert_eq!(
        p,
        adaptive::plan(&adaptive::Adaptive::for_tool(6.0), &c).unwrap()
    );
    // Every move carries a feed scale (feed modulation is on by default).
    assert!(
        p.toolpath
            .chains
            .iter()
            .filter(|ch| ch.points.len() > 1)
            .all(|ch| ch.feed_scale.len() == ch.points.len() - 1)
    );
    assert!(reads_material(&kind));
    assert_refuses_round_cutters(&c, &kind, "adaptive");
}

/// A value the job validator would refuse is refused by the plan too, at the same field.
#[test]
fn the_adaptive_kind_reports_bad_values_at_their_fields() {
    let c = ctx(6.0);
    for (a, field) in [
        (
            Adaptive {
                target_engagement_deg: f64::NAN,
                ..Adaptive::default()
            },
            "target_engagement_deg",
        ),
        (
            Adaptive {
                stepover: 0.3,
                target_engagement_deg: 68.0,
                ..Adaptive::default()
            },
            "stepover",
        ),
        (
            Adaptive {
                corner_radius: Some(3.5),
                ..Adaptive::default()
            },
            "corner_radius",
        ),
        (
            Adaptive {
                loop_radius: Some(0.1),
                ..Adaptive::default()
            },
            "loop_radius",
        ),
        (
            Adaptive {
                smoothing_radius: Some(f64::INFINITY),
                ..Adaptive::default()
            },
            "smoothing_radius",
        ),
    ] {
        let e = plan(&OpKind::Adaptive(a), &c).unwrap_err();
        assert_eq!(e.code, code::INVALID_VALUE, "{field}: {e}");
        assert_eq!(
            e.pointer,
            format!("/setups/0/operations/0/kind/adaptive/{field}")
        );
    }
}

/// The raster cuts its picked faces (M2m.5): the dispatch passes them to it, and refuses a
/// raster's picked edges as `unsupported` at `geometry/select`, naming the kind.
#[test]
fn a_rasters_faces_pass_the_dispatch_and_its_edges_do_not() {
    let kind: OpKind =
        serde_json::from_value(serde_json::json!({ "dropcutter": { "stepover": 1 } })).unwrap();
    assert!(kind.reads_faces() && cuts_faces(&kind));
    let at = "/setups/0/operations/2";
    assert!(faces_refused(&kind, &Selection::Faces(vec![0]), at).is_none());
    assert!(faces_refused(&kind, &Selection::All, at).is_none());
    let Some(e) = faces_refused(&kind, &Selection::Edges(vec![0]), at) else {
        panic!("the raster's edges are refused");
    };
    assert_eq!(e.code, code::UNSUPPORTED);
    assert_eq!(e.pointer, format!("{at}/geometry/select"));
    assert!(e.message.contains("dropcutter"), "{}", e.message);
}
