//! The flute-length check of the strategies that cut walls (#556, `flute_depth`): pocket,
//! profile and adaptive through the strategy dispatch (z-level's own test covers z-level). A wall
//! deeper than the flutes is refused with a shank at least as wide as the cut and planned with
//! an info for a reduced neck; the verifier judges the shank either way (`shank_contact`).

use super::*;
use pathcraft_geom::Aabb3;
use pathcraft_geom::Polyline;
use pathcraft_geom::Vec2;
use pathcraft_geom::Vertex;
use pathcraft_job::Adaptive;
use pathcraft_job::CutDirection;
use pathcraft_job::Heights;
use pathcraft_job::Pocket;
use pathcraft_job::PocketPattern;
use pathcraft_job::Profile;
use pathcraft_job::ProfileSide;
use pathcraft_job::Selection;
use pathcraft_job::ToolAxis;
use pathcraft_tool::Cutter;
use pathcraft_tool::Tool;

/// A 24 × 16 rectangle cut 2 mm deep from the stock top at 0 with a 6 mm flat end mill whose
/// flutes are `flute_length` long and whose shank is `shank_d` wide.
fn ctx(flute_length: f64, shank_d: f64) -> Context {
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
            number: 3,
            name: "flat 6".into(),
            cutter: Cutter::Flat { d: 6.0 },
            measured_d: None,
            flute_length,
            shank_d,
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
        min_core: pathcraft_job::MIN_CORE_DEFAULT,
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
        part_edges: None,
    }
}

fn kinds() -> Vec<(&'static str, OpKind)> {
    vec![
        (
            "the pocket",
            OpKind::Pocket(Pocket {
                clears: None,
                stepover: 0.4,
                pattern: PocketPattern::Offset,
                angle: 0.0,
                direction: CutDirection::Climb,
                feed_modulation: false,
                rest: false,
            }),
        ),
        (
            "the profile",
            OpKind::Profile(Profile {
                side: ProfileSide::Outside,
                direction: CutDirection::Climb,
                tabs: None,
                isolation: None,
            }),
        ),
        ("the pocket", OpKind::Adaptive(Adaptive::default())),
    ]
}

fn flute_notes(p: &Plan) -> Vec<&Diagnostic> {
    p.diagnostics
        .iter()
        .filter(|d| d.code == code::DEEPER_THAN_FLUTES)
        .collect()
}

#[test]
fn flutes_just_shorter_than_the_wall_are_refused_and_just_longer_plan() {
    for (what, kind) in kinds() {
        let e = plan(&kind, &ctx(1.999, 6.0)).unwrap_err();
        assert_eq!(e.code, code::INVALID_VALUE, "{what}: {e}");
        assert_eq!(e.pointer, "/setups/0/operations/0/heights/bottom", "{what}");
        assert!(
            e.message.starts_with(&format!(
                "{what} is 2 mm deep, more than the flute length 1.999 mm of tool T3 (flat 6)"
            )),
            "{e}"
        );
        // A wider shank is refused as well.
        assert!(plan(&kind, &ctx(1.999, 8.0)).is_err(), "{what}");
        for flutes in [2.0, 2.001] {
            let p = plan(&kind, &ctx(flutes, 6.0)).unwrap_or_else(|e| panic!("{what}: {e}"));
            assert!(flute_notes(&p).is_empty(), "{what}");
        }
    }
}

/// The owner's decision on #556: a reduced neck (a shank narrower than the cut) may go deeper
/// than its flutes; the strategy plans and says so, and the verifier judges the shank.
#[test]
fn a_reduced_neck_plans_deeper_than_its_flutes_with_an_info() {
    for (what, kind) in kinds() {
        // Each level within the flutes (profile's own rule for the step-down).
        let mut c = ctx(1.0, 4.0);
        c.heights.step_down = Some(0.5);
        let p = plan(&kind, &c).unwrap_or_else(|e| panic!("{what}: {e}"));
        let notes = flute_notes(&p);
        assert_eq!(notes.len(), 1, "{what}");
        assert_eq!(notes[0].severity, Severity::Info);
        assert_eq!(notes[0].pointer, "/setups/0/operations/0/heights/bottom");
        assert!(
            notes[0]
                .message
                .contains("2 mm deep, more than the flute length 1 mm"),
            "{}",
            notes[0].message
        );
    }
}
