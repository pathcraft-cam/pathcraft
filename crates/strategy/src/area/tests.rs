use super::*;
use pathcraft_geom::Aabb3;
use pathcraft_geom::Vec3;
use pathcraft_geom::m;
use pathcraft_job::CutDirection;
use pathcraft_job::Drill;
use pathcraft_job::Facing;
use pathcraft_job::Heights;
use pathcraft_job::Pocket;
use pathcraft_job::PocketPattern;
use pathcraft_job::Profile;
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

fn v(x: f64, y: f64) -> Vec2 {
    Vec2::new(x, y)
}

fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Polyline {
    Polyline::new(
        [(x0, y0), (x1, y0), (x1, y1), (x0, y1)]
            .iter()
            .map(|&(x, y)| Vertex::line(v(x, y)))
            .collect(),
        true,
    )
    .unwrap()
}

fn circle(cx: f64, cy: f64, r: f64) -> Polyline {
    Polyline::new(
        vec![
            Vertex::arc(v(cx + r, cy), 1.0),
            Vertex::arc(v(cx - r, cy), 1.0),
        ],
        true,
    )
    .unwrap()
}

fn line(a: Vec2, b: Vec2) -> Polyline {
    Polyline::new(vec![Vertex::line(a), Vertex::line(b)], false).unwrap()
}

fn ctx(curves: Vec<Polyline>) -> Context {
    Context {
        op_pointer: "/setups/0/operations/0".into(),
        setup_pointer: "/setups/0".into(),
        tool: tool(6.0),
        tool_axis: ToolAxis::default(),
        stock: Aabb3 {
            min: Vec3::new(-10.0, -10.0, -21.0),
            max: Vec3::new(110.0, 110.0, 0.0),
        },
        wcs_origin: Vec3::ZERO,
        part_top: Some(0.0),
        heights: Heights {
            bottom: Some(-3.0),
            ..Heights::default()
        },
        min_core: pathcraft_job::MIN_CORE_DEFAULT,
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
        feed_cap: None,
        faces: None,
        part_edges: None,
    }
}

fn pocket() -> OpKind {
    OpKind::Pocket(Pocket {
        clears: None,
        stepover: 0.4,
        pattern: PocketPattern::Offset,
        angle: 0.0,
        direction: CutDirection::Climb,
        feed_modulation: false,
        rest: false,
    })
}

fn profile(side: ProfileSide) -> OpKind {
    OpKind::Profile(Profile {
        isolation: None,
        side,
        direction: CutDirection::Climb,
        tabs: None,
    })
}

fn inside(a: &CutArea, p: Vec2) -> bool {
    a.regions.iter().any(|r| r.contains(p))
}

fn area(a: &CutArea) -> f64 {
    a.regions.iter().map(Region::area).sum()
}

#[test]
fn a_pocket_clears_its_region_less_the_corners_the_tool_cannot_reach() {
    let a = cut_area(&pocket(), &ctx(vec![rect(0.0, 0.0, 40.0, 20.0)])).unwrap();
    assert_eq!(a.axis, UnitVec3::Z);
    assert_eq!(a.tool_diameter, 6.0);
    assert_eq!(a.regions.len(), 1);
    // The rectangle with its corners rounded to the tool radius, inside the wall margin.
    let want = 40.0 * 20.0 - (4.0 - m::PI) * 9.0;
    assert!((area(&a) - want).abs() < 0.2, "{} vs {want}", area(&a));
    assert!(inside(&a, v(0.01, 10.0)) && inside(&a, v(20.0, 19.99)));
    assert!(!inside(&a, v(0.2, 0.2)), "a sharp corner stays");
    assert!(a.diagnostics.is_empty());
}

#[test]
fn a_pocket_leaves_its_island_standing() {
    let c = ctx(vec![rect(0.0, 0.0, 40.0, 20.0), circle(20.0, 10.0, 4.0)]);
    let a = cut_area(&pocket(), &c).unwrap();
    assert_eq!(a.regions.len(), 1);
    assert_eq!(a.regions[0].holes().len(), 1);
    assert!(!inside(&a, v(20.0, 10.0)) && !inside(&a, v(23.9, 10.0)));
    assert!(inside(&a, v(24.1, 10.0)) && inside(&a, v(35.0, 10.0)));
}

#[test]
fn a_region_too_narrow_for_the_tool_is_a_warning() {
    let c = ctx(vec![
        rect(0.0, 0.0, 40.0, 20.0),
        rect(50.0, 0.0, 54.0, 20.0),
    ]);
    let a = cut_area(&pocket(), &c).unwrap();
    assert_eq!(a.regions.len(), 1);
    assert_eq!(a.diagnostics.len(), 1);
    assert_eq!(a.diagnostics[0].code, code::UNREACHABLE);
}

#[test]
fn a_profile_sweeps_a_band_as_wide_as_the_tool_on_its_side() {
    let c = ctx(vec![rect(0.0, 0.0, 40.0, 20.0)]);
    let out = cut_area(&profile(ProfileSide::Outside), &c).unwrap();
    assert!(inside(&out, v(20.0, -0.1)) && inside(&out, v(20.0, -5.9)));
    assert!(!inside(&out, v(20.0, 0.1)) && !inside(&out, v(20.0, -6.1)));
    assert!(!inside(&out, v(20.0, 10.0)));
    let inner = cut_area(&profile(ProfileSide::Inside), &c).unwrap();
    assert!(inside(&inner, v(20.0, 0.1)) && inside(&inner, v(20.0, 5.9)));
    assert!(!inside(&inner, v(20.0, -0.1)) && !inside(&inner, v(20.0, 6.1)));
    assert!(!inside(&inner, v(20.0, 10.0)));
    // Outside, the band's outer corners are round: its area is the outer rectangle's with
    // round corners less the part (with the wall margin).
    let r = 6.001;
    let want = (40.0 + 2.0 * r) * (20.0 + 2.0 * r) - (4.0 - m::PI) * r * r - 40.002 * 20.002;
    assert!((area(&out) - want).abs() < 0.05, "{} vs {want}", area(&out));
}

#[test]
fn the_allowance_moves_the_band_away_from_the_wall() {
    let mut c = ctx(vec![rect(0.0, 0.0, 40.0, 20.0)]);
    c.heights.allowance_xy = Some(1.0);
    let out = cut_area(&profile(ProfileSide::Outside), &c).unwrap();
    assert!(!inside(&out, v(20.0, -0.9)) && inside(&out, v(20.0, -1.1)));
    assert!(inside(&out, v(20.0, -6.9)) && !inside(&out, v(20.0, -7.1)));
}

#[test]
fn a_profile_on_the_curves_sweeps_both_sides_of_open_and_closed_ones() {
    let mut c = ctx(vec![line(v(0.0, 0.0), v(10.0, 0.0))]);
    let on = cut_area(&profile(ProfileSide::On), &c).unwrap();
    // A slot: the line's length times the diameter and a full circle at the ends.
    assert!(on.diagnostics.is_empty(), "{:?}", on.diagnostics);
    let want = 10.0 * 6.0 + m::PI * 9.0;
    assert!((area(&on) - want).abs() < 1e-6, "{} vs {want}", area(&on));
    assert!(inside(&on, v(-2.9, 0.0)) && inside(&on, v(5.0, 2.9)) && inside(&on, v(5.0, -2.9)));
    // One arc, a half circle of radius 5: its length is 5π.
    let half = Polyline::new(
        vec![Vertex::arc(v(0.0, 0.0), 1.0), Vertex::line(v(10.0, 0.0))],
        false,
    )
    .unwrap();
    c.planar = Some(vec![half]);
    let on = cut_area(&profile(ProfileSide::On), &c).unwrap();
    let want = 5.0 * m::PI * 6.0 + m::PI * 9.0;
    assert!((area(&on) - want).abs() < 1e-6, "{} vs {want}", area(&on));
    assert!(inside(&on, v(5.0, -5.0)) && !inside(&on, v(5.0, 0.0)));
    c.planar = Some(vec![rect(0.0, 0.0, 40.0, 20.0)]);
    let on = cut_area(&profile(ProfileSide::On), &c).unwrap();
    assert!(inside(&on, v(20.0, 2.9)) && inside(&on, v(20.0, -2.9)));
    assert!(!inside(&on, v(20.0, 3.1)) && !inside(&on, v(20.0, -3.1)));
    assert!(on.diagnostics.is_empty());
}

#[test]
fn drilling_cuts_the_tools_disc_at_each_circle() {
    let mut c = ctx(vec![
        circle(10.0, 10.0, 3.0),
        rect(0.0, 0.0, 40.0, 20.0),
        circle(30.0, 10.0, 3.0),
    ]);
    c.select = Selection::Curves(vec![0, 1, 2]);
    let d = OpKind::Drill(Drill::default());
    let a = cut_area(&d, &c).unwrap();
    assert!(a.regions.is_empty());
    assert_eq!(
        a.holes,
        vec![(0, v(10.0, 10.0), 6.0), (2, v(30.0, 10.0), 6.0)]
    );
    assert_eq!(a.tool_diameter, 6.0);
    // The rectangle, chosen by hand, is not drilled: a warning says so.
    assert_eq!(a.diagnostics.len(), 1);
    assert_eq!(a.diagnostics[0].code, code::NOT_DRILLED);
}

#[test]
fn an_open_curve_in_a_pockets_choice_is_an_error() {
    let mut c = ctx(vec![
        rect(0.0, 0.0, 40.0, 20.0),
        line(v(0.0, 30.0), v(9.0, 30.0)),
    ]);
    c.select = Selection::Curves(vec![0, 1]);
    let e = cut_area(&pocket(), &c).unwrap_err();
    assert_eq!(e.code, code::INVALID_VALUE);
    assert!(e.message.contains("contour 2 is open"), "{}", e.message);
}

#[test]
fn other_kinds_and_tool_axes_are_errors() {
    let c = ctx(vec![rect(0.0, 0.0, 40.0, 20.0)]);
    let e = cut_area(
        &OpKind::Facing(serde_json::from_str::<Facing>("{}").unwrap()),
        &c,
    )
    .unwrap_err();
    assert_eq!(e.code, code::UNSUPPORTED);
    let mut tilted = c.clone();
    tilted.tool_axis = ToolAxis::Fixed([1.0, 0.0, 0.0]);
    let e = cut_area(&pocket(), &tilted).unwrap_err();
    assert_eq!(e.code, code::UNSUPPORTED_AXIS_MODE);
    let mut ball = c;
    ball.tool.cutter = Cutter::Ball { d: 6.0 };
    assert_eq!(
        cut_area(&pocket(), &ball).unwrap_err().code,
        code::UNSUPPORTED
    );
}

/// Adaptive clearing keeps its passes in the pocket's zone, so it shades the pocket's area.
#[test]
fn adaptive_clearing_sweeps_the_pocket_area() {
    let c = ctx(vec![rect(0.0, 0.0, 40.0, 20.0), circle(20.0, 10.0, 4.0)]);
    let a = cut_area(&OpKind::Adaptive(pathcraft_job::Adaptive::default()), &c).unwrap();
    assert_eq!(a, cut_area(&pocket(), &c).unwrap());
}

/// An M6 × 1 thread job (M5.45): a single-form thread mill, 10 mm deep, on `curves`; its
/// crest's flat is a nut's root flat, P/8 ([`bolt_ctx`] has the bolt's).
fn thread_ctx(curves: Vec<Polyline>) -> Context {
    thread_ctx_with(curves, 0.125)
}

/// [`thread_ctx`] with the crest's flat of a bolt's root, P/4: the tool for an external thread.
fn bolt_ctx(curves: Vec<Polyline>) -> Context {
    thread_ctx_with(curves, 0.25)
}

fn thread_ctx_with(curves: Vec<Polyline>, crest_flat: f64) -> Context {
    let mut c = ctx(curves);
    c.tool.cutter = serde_json::from_value(serde_json::json!({
        "kind": "thread_mill", "d": 4.8, "form_angle": 60, "crest_flat": crest_flat,
        "teeth": 1, "neck_d": 3.4, "neck_len": 12
    }))
    .unwrap();
    c.tool.center_cutting = false;
    c.tool.max_ramp_angle = Some(30.0);
    c.heights.bottom = Some(-10.0);
    c
}

fn thread(side: &str, hand: &str) -> OpKind {
    OpKind::Thread(
        serde_json::from_value(serde_json::json!({
            "major_d": 6, "pitch": 1, "side": side, "hand": hand
        }))
        .unwrap(),
    )
}

/// Thread milling shades the ring each thread is cut in (M5.45): from a drilled hole's wall out
/// to the major diameter, or from a boss's wall in to the minor diameter, whichever way the
/// thread turns; a curve that is not a full circle is left, with the strategy's own
/// `not_threaded`, and a thread that does not plan is the plan's error.
#[test]
fn thread_milling_shades_the_ring_of_each_thread() {
    let minor = 6.0 - 1.25 * 3f64.sqrt() / 2.0;
    for hand in ["right", "left"] {
        // A 5 mm hole, at least the minor diameter.
        let mut c = thread_ctx(vec![circle(10.0, 10.0, 2.5), rect(30.0, 0.0, 50.0, 20.0)]);
        c.select = Selection::Curves(vec![0, 1]);
        let a = cut_area(&thread("internal", hand), &c).unwrap();
        assert_eq!(a.tool_diameter, 4.8);
        assert!(a.holes.is_empty());
        assert!(inside(&a, v(12.75, 10.0)), "{hand}");
        assert!(!inside(&a, v(10.0, 10.0)) && !inside(&a, v(12.4, 10.0)));
        assert!(!inside(&a, v(13.1, 10.0)) && !inside(&a, v(40.0, 10.0)));
        let want = std::f64::consts::PI * (9.0 - 6.25);
        assert!((area(&a) - want).abs() < 0.01 * want, "{}", area(&a));
        assert!(
            a.diagnostics
                .iter()
                .any(|d| d.code == code::NOT_THREADED && d.message.contains(": 1")),
            "{:?}",
            a.diagnostics
        );

        // A 5.9 mm boss, at most the major diameter.
        let c = bolt_ctx(vec![circle(10.0, 10.0, 2.95)]);
        let a = cut_area(&thread("external", hand), &c).unwrap();
        assert!(inside(&a, v(10.0 + (minor / 2.0 + 2.95) / 2.0, 10.0)));
        assert!(!inside(&a, v(10.0 + minor / 2.0 - 0.05, 10.0)));
        assert!(!inside(&a, v(13.0, 10.0)));
        let want = std::f64::consts::PI * (2.95 * 2.95 - minor * minor / 4.0);
        assert!((area(&a) - want).abs() < 0.01 * want, "{}", area(&a));
    }
    // A 4 mm hole is narrower than the minor diameter: the plan's error, not a ring.
    let c = thread_ctx(vec![circle(10.0, 10.0, 2.0)]);
    let t = thread("internal", "right");
    let e = cut_area(&t, &c).unwrap_err();
    assert_eq!(e, crate::plan(&t, &c).unwrap_err());
    // A tool axis other than +Z is `unsupported_axis_mode`, never taken for +Z.
    let mut tilted = thread_ctx(vec![circle(10.0, 10.0, 2.5)]);
    tilted.tool_axis = ToolAxis::Fixed([1.0, 0.0, 0.0]);
    assert_eq!(
        cut_area(&t, &tilted).unwrap_err().code,
        code::UNSUPPORTED_AXIS_MODE
    );
}
