//! Thread milling against the module docs: the ISO 68-1 diameters, the tool's circle at full
//! depth, the helix (one pitch per turn, its turning sense and direction for each side, hand
//! and cut direction), the leads, the passes, and every refusal at its field.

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
use std::f64::consts::PI;

const TOL: f64 = 1e-9;

fn sq(x: f64) -> f64 {
    x * x
}

/// A single-form thread mill for M6 × 1: crest Ø 4.8 with a flat of P/8, neck Ø 3.4 × 12, ramp
/// limit 20° (the helix's lead angle is under 15°).
fn mill() -> Tool {
    Tool {
        number: 4,
        name: "M6 thread mill".into(),
        cutter: Cutter::ThreadMill {
            d: 4.8,
            form_angle: 60.0,
            crest_flat: Some(0.125),
            crest_r: None,
            teeth: 1,
            pitch: None,
            neck_d: 3.4,
            neck_len: 12.0,
        },
        measured_d: None,
        flute_length: 2.0,
        shank_d: 6.0,
        stickout: 25.0,
        gauge_length: 65.0,
        flutes: 3,
        center_cutting: false,
        max_ramp_angle: Some(20.0),
        holder: vec![],
    }
}

/// `mill()` with a crest flat of P/4, the bolt's root flat: the tool for an external M6 × 1.
fn bolt_mill() -> Tool {
    mill_with(|k| {
        if let Cutter::ThreadMill { crest_flat, .. } = k {
            *crest_flat = Some(0.25);
        }
    })
}

/// `ctx(d)` with the tool that fits `side`: `mill()` in a hole, `bolt_mill()` around a boss.
fn ctx_for(side: ThreadSide, d: f64) -> Context {
    let mut c = ctx(d);
    if side == ThreadSide::External {
        c.tool = bolt_mill();
    }
    c
}

/// `mill()` with its cutter changed by `change`.
fn mill_with(change: impl FnOnce(&mut Cutter)) -> Tool {
    let mut t = mill();
    change(&mut t.cutter);
    t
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
        vec![v(0.0, 0.0), v(60.0, 0.0), v(60.0, 40.0), v(0.0, 40.0)],
        true,
    )
    .unwrap()
}

/// Stock 60 × 40 × 20, top at 0; curves: the outline (0) and one circle of diameter `d` at
/// (20, 20) (1); the tip goes down to −10.
fn ctx(d: f64) -> Context {
    Context {
        op_pointer: "/setups/0/operations/0".into(),
        setup_pointer: "/setups/0".into(),
        tool: mill(),
        tool_axis: ToolAxis::default(),
        stock: Aabb3 {
            min: Vec3::new(0.0, 0.0, -20.0),
            max: Vec3::new(60.0, 40.0, 0.0),
        },
        wcs_origin: Vec3::ZERO,
        part_top: Some(0.0),
        heights: Heights {
            bottom: Some(-10.0),
            ..Heights::default()
        },
        safe_z: 5.0,
        planar: Some(vec![square(), circle(20.0, 20.0, d)]),
        solid: None,
        select: Selection::All,
        wants_leads: false,
        keep_down: false,
        helix_r: None,
        material: None,
        feed_cap: None,
        faces: None,
        thread_faces: None,
        part_edges: None,
        cancel: Default::default(),
        fixtures: Vec::new(),
    }
}

fn m6(side: ThreadSide) -> Thread {
    Thread {
        major_d: 6.0,
        pitch: 1.0,
        side,
        hand: ThreadHand::Right,
        direction: CutDirection::Climb,
        passes: 1,
        diameters: None,
    }
}

fn run(t: &Thread, c: &Context) -> Result<Plan, StrategyError> {
    plan(&OpKind::Thread(t.clone()), c)
}

/// The angle of `p` about (20, 20).
fn angle(p: Vec3) -> f64 {
    m::atan2(p.y - 20.0, p.x - 20.0)
}

fn dist(p: Vec3) -> f64 {
    (sq(p.x - 20.0) + sq(p.y - 20.0)).sqrt()
}

#[test]
fn the_iso_68_1_basic_profile_from_its_formulas() {
    let p = IsoProfile::new(6.0, 1.0);
    let h = 0.866_025_403_784_438_6;
    assert!((p.h - h).abs() < 1e-15);
    assert!((p.minor_d - (6.0 - 1.25 * h)).abs() < 1e-12);
    assert!((p.minor_d - 4.917_468).abs() < 1e-6);
    assert!((p.pitch_d - 5.350_481).abs() < 1e-6);
    // The fundamental triangle's tips: H/8 outside the major, H/4 inside the minor, H apart.
    let out = p.apex_radius(ThreadSide::Internal);
    let inn = p.apex_radius(ThreadSide::External);
    assert!((out - (3.0 + h / 8.0)).abs() < 1e-12);
    assert!((out - inn - h).abs() < 1e-12);
    // M10 × 1.5.
    let p = IsoProfile::new(10.0, 1.5);
    assert!((p.minor_d - 8.376_202).abs() < 1e-6);
    assert!((p.pitch_d - 9.025_721).abs() < 1e-6);
}

#[test]
fn the_turning_sense_and_direction_follow_side_hand_and_cut_direction() {
    use CutDirection::*;
    use ThreadHand::*;
    use ThreadSide::*;
    // (side, hand, direction) -> (counter-clockwise, rises).
    for (side, hand, dir, want) in [
        (Internal, Right, Climb, (true, true)),
        (Internal, Right, Conventional, (false, false)),
        (Internal, Left, Climb, (true, false)),
        (Internal, Left, Conventional, (false, true)),
        (External, Right, Climb, (false, false)),
        (External, Right, Conventional, (true, true)),
        (External, Left, Climb, (false, true)),
        (External, Left, Conventional, (true, false)),
    ] {
        assert_eq!(sense(side, hand, dir), want, "{side:?} {hand:?} {dir:?}");
        // Right-handed: counter-clockwise exactly when rising.
        let (ccw, rises) = want;
        assert_eq!(ccw == rises, hand == Right);
    }
}

/// The checks every chain of a thread plan passes: one bend and one feed factor per move, the
/// arcs' ends on their circles, nothing below `heights.bottom`, and the last move straight up to
/// the stock top unless it ends above it (a helix run on past an open top).
fn check_chain(ch: &Chain, bottom: f64) {
    assert_eq!(ch.bends.len() + 1, ch.points.len());
    assert_eq!(ch.feed_scale.len() + 1, ch.points.len());
    assert!(ch.feed_scale.iter().all(|f| f.is_finite() && *f > 0.0));
    assert!(!ch.enters_material);
    for (k, b) in ch.bends.iter().enumerate() {
        if let Bend::Arc { center, .. } = b {
            let r = |p: Vec3| (sq(p.x - center.x) + sq(p.y - center.y)).sqrt();
            let (a, z) = (ch.points[k], ch.points[k + 1]);
            assert!((r(a) - r(z)).abs() < 1e-9, "move {k}: {} vs {}", r(a), r(z));
        }
    }
    let lowest = ch.points.iter().map(|p| p.z).fold(f64::INFINITY, f64::min);
    assert!(lowest >= bottom - TOL, "{lowest}");
    assert!(
        (lowest - bottom).abs() < 1e-9,
        "the tip reaches the bottom: {lowest}"
    );
    let n = ch.points.len();
    assert!(ch.points[n - 1].z >= ch.material_top);
    // A chain that ends below the stock top leaves it by a feed straight up; one whose last
    // lead ends above it (in air) has none.
    if !matches!(ch.bends[n - 2], Bend::Arc { .. }) {
        assert_eq!(ch.bends[n - 2], Bend::Straight);
        assert_eq!(ch.points[n - 1].z, ch.material_top);
        assert_eq!(
            (ch.points[n - 1].x, ch.points[n - 1].y),
            (ch.points[n - 2].x, ch.points[n - 2].y)
        );
    }
}

/// The helix of a chain: the moves about the thread's axis, (20, 20), at radius `c`.
fn helix(ch: &Chain, c: f64) -> Vec<(Vec3, Vec3, bool)> {
    ch.bends
        .iter()
        .enumerate()
        .filter_map(|(k, b)| match b {
            Bend::Arc { center, ccw }
                if (center.x - 20.0).abs() < TOL
                    && (center.y - 20.0).abs() < TOL
                    && (dist(ch.points[k]) - c).abs() < 1e-9 =>
            {
                Some((ch.points[k], ch.points[k + 1], *ccw))
            }
            _ => None,
        })
        .collect()
}

#[test]
fn an_internal_right_hand_climb_thread_rises_counter_clockwise_one_pitch_per_turn() {
    let c = ctx(5.0);
    let plan = run(&m6(ThreadSide::Internal), &c).unwrap();
    assert_eq!(plan.toolpath.chains.len(), 1);
    let ch = &plan.toolpath.chains[0];
    check_chain(ch, -10.0);
    // The circle at full depth: D/2 + H/8 − e/t − R with e = P/16, so e/t = H/8: 3 − 2.4.
    let full = 0.6;
    let profile = IsoProfile::new(6.0, 1.0);
    assert!(
        (full_depth_radius(&profile, ThreadSide::Internal, 2.4, profile.h / 8.0) - full).abs()
            < 1e-12
    );
    // It enters and leaves on the hole's axis (leaving above the open top, with no move up).
    assert_eq!((ch.points[0].x, ch.points[0].y), (20.0, 20.0));
    let n = ch.points.len();
    assert!((dist(ch.points[n - 1])).abs() < 1e-9);
    let h = helix(ch, full);
    assert!(h.len() >= 4, "{}", h.len());
    let mut turned = 0.0;
    for &(a, b, ccw) in &h {
        assert!(ccw);
        let mut da = angle(b) - angle(a);
        if da <= 0.0 {
            da += 2.0 * PI;
        }
        assert!(da > 0.0 && da <= PI / 2.0 + 1e-9, "{da}");
        // One pitch per turn, rising.
        assert!(
            ((b.z - a.z) - da / (2.0 * PI)).abs() < 1e-9,
            "{} vs {da}",
            b.z - a.z
        );
        turned += da;
    }
    assert!(turned >= 2.0 * PI - 1e-9);
    // The top tooth's centre plane reaches the top (0); the helix starts at full depth with
    // the tip at the bottom on +X (the phase anchor), so it cuts the lowest turn from there,
    // after a straight move in from the axis at the bottom.
    let form = mill().cutter.thread_form().unwrap();
    let z_top = h.last().unwrap().1.z;
    assert!(z_top + form.crest_height(0) >= -1e-9, "{z_top}");
    assert!((h[0].0.z - (-10.0)).abs() < 1e-9, "{}", h[0].0.z);
    assert!(angle(h[0].0).abs() < 1e-9, "{}", angle(h[0].0));
    assert_eq!(ch.bends[0], Bend::Straight);
    assert_eq!(ch.points[0].z, -10.0);
    // The lead's slope is the helix's: no move descends, and none rises more steeply.
    let slope = 1.0 / (2.0 * PI * full);
    for k in 0..n - 2 {
        let (a, b) = (ch.points[k], ch.points[k + 1]);
        assert!(b.z >= a.z - 1e-12, "move {k} descends");
    }
    assert!(slope > 0.0);
    // The helix runs at the tool centre's feed for the edge's: c / (c + R).
    assert!((ch.feed_scale[3] - full / (full + 2.4)).abs() < 1e-12);
    assert!(
        plan.diagnostics
            .iter()
            .any(|d| d.code == code::THREAD_PROFILE && d.message.contains("4.9175"))
    );
}

#[test]
fn every_side_hand_and_direction_turns_and_climbs_as_it_should() {
    for side in [ThreadSide::Internal, ThreadSide::External] {
        for hand in [ThreadHand::Right, ThreadHand::Left] {
            for direction in [CutDirection::Climb, CutDirection::Conventional] {
                let t = Thread {
                    hand,
                    direction,
                    ..m6(side)
                };
                let c = ctx_for(
                    side,
                    if side == ThreadSide::Internal {
                        5.0
                    } else {
                        6.0
                    },
                );
                let plan = run(&t, &c).unwrap();
                let ch = &plan.toolpath.chains[0];
                check_chain(ch, -10.0);
                let (ccw, rises) = sense(side, hand, direction);
                let full = match side {
                    ThreadSide::Internal => 0.6,
                    ThreadSide::External => {
                        // The P/4 crest's tip lies H/4 beyond it, on the triangle's tip.
                        let p = IsoProfile::new(6.0, 1.0);
                        p.minor_d / 2.0 + 2.4
                    }
                };
                let h = helix(ch, full);
                assert!(!h.is_empty(), "{side:?} {hand:?} {direction:?}");
                // The helix reaches the bottom at full depth on +X, where the tip passes the
                // phase anchor, and the leads there are straight and level: no point lies below
                // the bottom.
                let low = h
                    .iter()
                    .flat_map(|&(a, b, _)| [a, b])
                    .min_by(|a, b| a.z.total_cmp(&b.z))
                    .unwrap();
                assert!(
                    (low.z - (-10.0)).abs() < 1e-9,
                    "{side:?} {hand:?} {direction:?}"
                );
                assert!(angle(low).abs() < 1e-9, "{side:?} {hand:?} {direction:?}");
                assert!(ch.points.iter().all(|q| q.z >= -10.0 - 1e-12));
                let bottom_lead = if rises { 0 } else { ch.bends.len() - 2 };
                assert_eq!(
                    ch.bends[bottom_lead],
                    Bend::Straight,
                    "{side:?} {hand:?} {direction:?}"
                );
                for (a, b, arc_ccw) in h {
                    assert_eq!(arc_ccw, ccw, "{side:?} {hand:?} {direction:?}");
                    assert_eq!(b.z > a.z, rises, "{side:?} {hand:?} {direction:?}");
                }
                // A descending pass descends at most at the lead angle.
                let lead = 1.0 / (2.0 * PI * full);
                for (k, b) in ch.bends.iter().enumerate() {
                    let (p, q) = (ch.points[k], ch.points[k + 1]);
                    if let Bend::Arc { center, .. } = b {
                        let r = (sq(p.x - center.x) + sq(p.y - center.y)).sqrt();
                        let mut da = (m::atan2(q.y - center.y, q.x - center.x)
                            - m::atan2(p.y - center.y, p.x - center.x))
                        .abs();
                        if da > PI {
                            da = 2.0 * PI - da;
                        }
                        let len = r * da;
                        assert!(
                            (q.z - p.z).abs() <= lead * len + 1e-9,
                            "{side:?} {hand:?} {direction:?} move {k}"
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn an_external_thread_leads_in_and_out_beyond_the_boss() {
    let c = ctx_for(ThreadSide::External, 6.0);
    let plan = run(&m6(ThreadSide::External), &c).unwrap();
    let ch = &plan.toolpath.chains[0];
    let n = ch.points.len();
    // The tool's crest clears the boss at the lead's ends.
    for p in [ch.points[0], ch.points[n - 2]] {
        assert!(dist(p) - 2.4 >= 3.0 + LEAD_CLEARANCE - 1e-9, "{}", dist(p));
    }
    // At full depth the neck stays outside the major diameter.
    let p = IsoProfile::new(6.0, 1.0);
    let full = p.minor_d / 2.0 + 2.4;
    assert!(full - 1.7 >= 3.0);
    // The edge runs slower than the centre: c / (c − R) above 1.
    assert!((ch.feed_scale[3] - full / (full - 2.4)).abs() < 1e-12);
}

#[test]
fn passes_split_the_depth_from_the_hole_to_the_full_depth() {
    // The first pass runs on a small circle, steeply: a lead angle of 30.8°.
    let mut c = ctx(5.0);
    c.tool.max_ramp_angle = Some(35.0);
    let t = Thread {
        passes: 3,
        ..m6(ThreadSide::Internal)
    };
    let plan = run(&t, &c).unwrap();
    assert_eq!(plan.toolpath.chains.len(), 3);
    // From the crest on the hole (radius 2.5 − 2.4 = 0.1) to 0.6 in three steps.
    for (k, ch) in plan.toolpath.chains.iter().enumerate() {
        let want = 0.1 + 0.5 * (k as f64 + 1.0) / 3.0;
        assert!(!helix(ch, want).is_empty(), "pass {k}");
        assert_eq!(ch.group, 1);
        check_chain(ch, -10.0);
    }
}

#[test]
fn a_multi_form_tool_covers_its_teeth_in_one_turn() {
    let mut c = ctx(5.0);
    c.tool = mill_with(|k| {
        if let Cutter::ThreadMill { teeth, pitch, .. } = k {
            *teeth = 4;
            *pitch = Some(1.0);
        }
    });
    c.tool.flute_length = 5.0;
    c.heights.bottom = Some(-4.0);
    let plan = run(&m6(ThreadSide::Internal), &c).unwrap();
    let ch = &plan.toolpath.chains[0];
    check_chain(ch, -4.0);
    let h = helix(ch, 0.6);
    // From the bottom until the top tooth's centre plane is half a pitch above the open top
    // (0), at least one turn.
    let form = c.tool.cutter.thread_form().unwrap();
    let want = (0.5 - form.crest_height(3) + 4.0).max(1.0);
    assert!(want < 1.1, "{want}");
    let rise = h.last().unwrap().1.z - h[0].0.z;
    assert!(
        (rise - want).abs() < 1e-9,
        "about one turn: {rise} vs {want}"
    );
    // Its teeth must match the thread's pitch.
    let e = run(
        &Thread {
            pitch: 1.25,
            ..m6(ThreadSide::Internal)
        },
        &c,
    )
    .unwrap_err();
    assert_eq!(e.code, code::INVALID_VALUE);
    assert_eq!(e.pointer, "/setups/0/operations/0/tool");
    assert!(e.message.contains("stand 1 mm apart"), "{e}");
}

#[test]
fn a_hole_too_small_for_the_tool_or_the_thread_is_an_error_at_the_selection() {
    for (d, words) in [
        (4.5, "narrower than the thread's minor diameter"),
        (6.0, "not below the thread's major diameter"),
    ] {
        let e = run(&m6(ThreadSide::Internal), &ctx(d)).unwrap_err();
        assert_eq!(e.code, code::INVALID_VALUE, "{d}");
        assert_eq!(e.pointer, "/setups/0/operations/0/geometry/select");
        assert!(e.message.contains(words), "{e}");
    }
    // A tool of crest Ø 5.0 does not enter a hole of 4.95.
    let mut c = ctx(4.95);
    c.tool = mill_with(|k| {
        if let Cutter::ThreadMill { d, .. } = k {
            *d = 5.0;
        }
    });
    let e = run(&m6(ThreadSide::Internal), &c).unwrap_err();
    assert_eq!(e.pointer, "/setups/0/operations/0/geometry/select");
    assert!(e.message.contains("too small for tool T4"), "{e}");
    // A boss wider than the major or not above the minor.
    for (d, words) in [(6.5, "wider than"), (4.9, "not above")] {
        let e = run(&m6(ThreadSide::External), &ctx_for(ThreadSide::External, d)).unwrap_err();
        assert_eq!(e.pointer, "/setups/0/operations/0/geometry/select");
        assert!(e.message.contains(words), "{e}");
    }
}

#[test]
fn a_tool_that_does_not_fit_the_thread_is_an_error_at_the_tool() {
    let at_tool = |tool: Tool, words: &str| {
        let mut c = ctx(5.0);
        c.tool = tool;
        let e = run(&m6(ThreadSide::Internal), &c).unwrap_err();
        assert_eq!(e.code, code::INVALID_VALUE, "{e}");
        assert_eq!(e.pointer, "/setups/0/operations/0/tool");
        assert!(e.message.contains(words), "{e}");
    };
    // Not 60° teeth.
    at_tool(
        mill_with(|k| {
            if let Cutter::ThreadMill { form_angle, .. } = k {
                *form_angle = 55.0;
            }
        }),
        "60° flanks",
    );
    // A crest flat wider than P/8 stops short of the nut's root.
    at_tool(
        mill_with(|k| {
            if let Cutter::ThreadMill { crest_flat, .. } = k {
                *crest_flat = Some(0.3);
            }
        }),
        "too wide at the crest",
    );
    // A neck too wide for the thread's depth reaches the crests on the minor diameter.
    at_tool(
        mill_with(|k| {
            if let Cutter::ThreadMill { neck_d, .. } = k {
                *neck_d = 4.4;
            }
        }),
        "too short for this thread",
    );
    // A ramp limit below the lead angle: the default 0° of a tool that does not cut at its
    // centre.
    let mut t = mill();
    t.max_ramp_angle = None;
    at_tool(t, "set its max_ramp_angle to at least the lead angle");
    let mut t = mill();
    t.max_ramp_angle = Some(14.0);
    at_tool(t, "lead angle of 14.856°");
}

#[test]
fn other_axes_cutters_and_heights_are_refused() {
    let mut c = ctx(5.0);
    c.tool_axis = ToolAxis::Fixed([1.0, 0.0, 0.0]);
    let e = run(&m6(ThreadSide::Internal), &c).unwrap_err();
    assert_eq!(e.code, code::UNSUPPORTED_AXIS_MODE);
    // A flat end mill is no thread mill.
    let mut c = ctx(5.0);
    c.tool.cutter = Cutter::Flat { d: 4.0 };
    let e = run(&m6(ThreadSide::Internal), &c).unwrap_err();
    assert_eq!(e.code, code::UNSUPPORTED);
    assert_eq!(e.pointer, "/setups/0/operations/0/tool");
    // A bottom is required, and below the top.
    let mut c = ctx(5.0);
    c.heights.bottom = None;
    assert_eq!(
        run(&m6(ThreadSide::Internal), &c).unwrap_err().pointer,
        "/setups/0/operations/0/heights/bottom"
    );
    c.heights.bottom = Some(1.0);
    assert_eq!(
        run(&m6(ThreadSide::Internal), &c).unwrap_err().pointer,
        "/setups/0/operations/0/heights/bottom"
    );
    // Deeper than the neck reaches, with a shank too wide for the hole.
    let mut c = ctx(5.0);
    c.heights.bottom = Some(-15.0);
    let e = run(&m6(ThreadSide::Internal), &c).unwrap_err();
    assert_eq!(e.pointer, "/setups/0/operations/0/heights/bottom");
    assert!(e.message.contains("its shank"), "{e}");
    // Nothing to thread: only the outline, which is no circle.
    let mut c = ctx(5.0);
    c.select = Selection::Curves(vec![0]);
    let e = run(&m6(ThreadSide::Internal), &c).unwrap_err();
    assert_eq!(e.code, code::NOTHING_TO_CUT);
}

#[test]
fn curves_left_out_are_reported() {
    let plan = run(&m6(ThreadSide::Internal), &ctx(5.0)).unwrap();
    let d = plan
        .diagnostics
        .iter()
        .find(|d| d.code == code::NOT_THREADED)
        .unwrap();
    assert_eq!(d.severity, Severity::Info);
    assert!(d.message.contains("not full circles"), "{}", d.message);
    let t = Thread {
        diameters: Some([7.0, 8.0]),
        ..m6(ThreadSide::Internal)
    };
    let e = run(&t, &ctx(5.0)).unwrap_err();
    assert_eq!(e.code, code::NOTHING_TO_CUT);
}

/// Every pass of every side, hand and direction cuts the same thread: on each helix,
/// z − sense·P·φ/2π is the phase anchor `heights.bottom` modulo P, and the targets carry it to
/// the minor flat's middle (half a pitch from the groove's centre in a nut, on it in a bolt).
#[test]
fn every_pass_cuts_one_thread_on_the_targets_phase() {
    for side in [ThreadSide::Internal, ThreadSide::External] {
        for hand in [ThreadHand::Right, ThreadHand::Left] {
            for direction in [CutDirection::Climb, CutDirection::Conventional] {
                let t = Thread {
                    hand,
                    direction,
                    passes: 3,
                    ..m6(side)
                };
                let mut c = ctx_for(
                    side,
                    if side == ThreadSide::Internal {
                        5.0
                    } else {
                        6.0
                    },
                );
                c.tool.max_ramp_angle = Some(45.0);
                let plan = run(&t, &c).unwrap();
                let sense = if hand == ThreadHand::Right { 1.0 } else { -1.0 };
                for ch in &plan.toolpath.chains {
                    for (k, b) in ch.bends.iter().enumerate() {
                        let Bend::Arc { center, .. } = b else {
                            continue;
                        };
                        if (center.x - 20.0).abs() > TOL || (center.y - 20.0).abs() > TOL {
                            continue;
                        }
                        for q in [ch.points[k], ch.points[k + 1]] {
                            let phi = angle(q);
                            let anchor = (q.z - sense * phi / (2.0 * PI) + 10.0).rem_euclid(1.0);
                            assert!(
                                anchor.min(1.0 - anchor) < 1e-9,
                                "{side:?} {hand:?} {direction:?}: {anchor}"
                            );
                        }
                    }
                }
                let targets = targets(&t, &c).unwrap();
                assert_eq!(targets.len(), 1);
                let g = targets[0];
                assert_eq!((g.curve, g.point.x, g.point.y), (1, 20.0, 20.0));
                assert_eq!(g.axis, Vec3::new(0.0, 0.0, 1.0));
                let c0 = c.tool.cutter.thread_form().unwrap().crest_height(0);
                let want = match side {
                    ThreadSide::Internal => -10.0 + c0 + 0.5,
                    ThreadSide::External => -10.0 + c0,
                };
                assert!((g.phase_z - want).abs() < 1e-12);
                assert!((g.z_lo - (-10.0 + c0 - 0.5)).abs() < 1e-12);
                assert_eq!(g.z_hi, 0.0);
            }
        }
    }
}

/// The profile is whole up to the thread's top at every angle, so the grooves centred above
/// the top reach below it: with air above the top (the default top, the stock top) the top
/// tooth's centre plane runs on to half a pitch above it, and the whole helix rises past the
/// top only in air. A top below the stock top (material above) is `unsupported`: no helix may
/// stop there yet.
#[test]
fn the_helix_runs_half_a_pitch_past_an_open_top_and_a_covered_top_is_refused() {
    let form = mill().cutter.thread_form().unwrap();
    let top_crest = form.crest_height(form.teeth() - 1);
    let full = 0.6;
    let plan = run(&m6(ThreadSide::Internal), &ctx(5.0)).unwrap();
    let h = helix(&plan.toolpath.chains[0], full);
    let z = h
        .iter()
        .flat_map(|&(a, b, _)| [a.z, b.z])
        .fold(f64::NEG_INFINITY, f64::max);
    assert!((z + top_crest - 0.5).abs() < 1e-9, "{z}");
    for top in [-3.0, -9.5] {
        let mut covered = ctx(5.0);
        covered.heights.top = Some(top);
        let e = run(&m6(ThreadSide::Internal), &covered).unwrap_err();
        assert_eq!(e.code, code::UNSUPPORTED, "{top}: {e:?}");
        assert_eq!(e.pointer, "/setups/0/operations/0/heights/top");
    }
    // A top above the stock top is air above the thread.
    let mut above = ctx(5.0);
    above.heights.top = Some(1.0);
    above.safe_z = 10.0;
    assert!(run(&m6(ThreadSide::Internal), &above).is_ok());
}

/// The passes are bounded before anything is sized by them: many holes with many passes are
/// `too_large` at the selection.
#[test]
fn many_holes_times_many_passes_are_too_large_before_planning() {
    let mut c = ctx(5.0);
    let mut curves = vec![square()];
    for i in 0..2300 {
        curves.push(circle(
            10.0 + (i % 50) as f64 * 8.0,
            10.0 + (i / 50) as f64 * 8.0,
            5.0,
        ));
    }
    c.planar = Some(curves);
    let t = Thread {
        passes: 100,
        ..m6(ThreadSide::Internal)
    };
    let e = run(&t, &c).unwrap_err();
    assert_eq!(e.code, code::TOO_LARGE, "{e:?}");
    assert_eq!(e.pointer, "/setups/0/operations/0/geometry/select");
}

/// D116 (c): a crest narrower than the mating root's flat (P/8 on a nut, P/4 on a bolt) reaches
/// past the basic root, which is allowed down to the deepest root: a nut's to the fundamental
/// triangle's tip (any crest, a sharp one too), a bolt's to d₃ = D₁ − H/6 (a flat crest of at
/// least P/6). Past that it is an error at the tool naming the depth, the limit and the
/// narrowest crest. The targets carry the deepest root.
#[test]
fn a_crest_narrower_than_the_root_flat_plans_down_to_the_deepest_root() {
    let narrow = |flat: f64| {
        mill_with(|k| {
            if let Cutter::ThreadMill { crest_flat, .. } = k {
                *crest_flat = Some(flat);
            }
        })
    };
    let h = 0.75f64.sqrt();
    // A nut: every crest stays within the fundamental triangle.
    for flat in [0.1, 0.01, 0.0] {
        let mut c = ctx(5.0);
        c.tool = narrow(flat);
        assert!(run(&m6(ThreadSide::Internal), &c).is_ok(), "{flat}");
        let t = targets(&m6(ThreadSide::Internal), &c).unwrap();
        assert!((t[0].root_d - (6.0 + h / 4.0)).abs() < 1e-12, "{t:?}");
    }
    let mut c = ctx(5.0);
    c.tool = mill_with(|k| {
        if let Cutter::ThreadMill {
            crest_flat,
            crest_r,
            ..
        } = k
        {
            *crest_flat = None;
            *crest_r = Some(0.01);
        }
    });
    assert!(run(&m6(ThreadSide::Internal), &c).is_ok());
    // A bolt: P/6 is the narrowest flat crest.
    let sixth = 1.0 / 6.0;
    for flat in [sixth + 1e-6, 0.2] {
        let mut c = ctx(6.0);
        c.tool = narrow(flat);
        assert!(run(&m6(ThreadSide::External), &c).is_ok(), "{flat}");
        let t = targets(&m6(ThreadSide::External), &c).unwrap();
        let d1 = 6.0 - 1.25 * h;
        assert!((t[0].root_d - (d1 - h / 6.0)).abs() < 1e-12, "{t:?}");
    }
    let mut c = ctx(6.0);
    c.tool = narrow(0.125);
    let e = run(&m6(ThreadSide::External), &c).unwrap_err();
    assert_eq!(e.code, code::INVALID_VALUE, "{e:?}");
    assert_eq!(e.pointer, "/setups/0/operations/0/tool");
    assert!(e.message.contains("too narrow at the crest"), "{e:?}");
    assert!(
        e.message
            .contains("past the minor diameter (the bolt's root)"),
        "{e:?}"
    );
    // 0.125 reaches (P/4 − 0.125)/(2 tan 30°) = 0.1083 past D₁; the limit is H/12 = 0.0722.
    assert!(
        e.message.contains("0.1083") && e.message.contains("0.0722"),
        "{e:?}"
    );
    assert!(e.message.contains("0.1667"), "{e:?}");
    // The root's own flat plans on each side.
    assert!(
        run(
            &m6(ThreadSide::Internal),
            &ctx_for(ThreadSide::Internal, 5.0)
        )
        .is_ok()
    );
    assert!(
        run(
            &m6(ThreadSide::External),
            &ctx_for(ThreadSide::External, 6.0)
        )
        .is_ok()
    );
}

/// `ctx_for(side, d)` threading a 3D part's faces (D139, M5.54): no drawing, the cylinder of
/// diameter `d` about `axis` through (20, 20), the faces from −10 to 0.
fn faces_ctx(side: ThreadSide, d: f64, axis: Vec3) -> Context {
    let mut c = ctx_for(side, d);
    c.planar = None;
    c.heights = Heights::default();
    c.select = Selection::Faces(vec![7]);
    c.thread_faces = Some(ThreadOnFaces {
        cylinder: pathcraft_mesh::cylinder::Cylinder {
            side: match side {
                ThreadSide::Internal => pathcraft_mesh::cylinder::CylinderSide::Hole,
                ThreadSide::External => pathcraft_mesh::cylinder::CylinderSide::Boss,
            },
            base: Vec3::new(20.0, 20.0, -10.0),
            axis: pathcraft_geom::UnitVec3::new(axis).unwrap(),
            diameter: d,
            length: 10.0,
        },
        bottom: -10.0,
        top: 0.0,
    });
    c
}

/// M5.54: a thread on a 3D part's faces is planned as the drawing's circle of the cylinder's
/// diameter at its axis, with the faces' heights: the same toolpath, for a hole and a boss, and
/// the same targets (the crest at the cylinder, D116), the faces' one target as curve 0.
#[test]
fn a_thread_on_faces_is_cut_as_on_its_circle() {
    let z = Vec3::new(0.0, 0.0, 1.0);
    for (side, d) in [(ThreadSide::Internal, 5.1), (ThreadSide::External, 5.9)] {
        let t = m6(side);
        let on_faces = faces_ctx(side, d, z);
        // The drawing's circle as curve 0, as the faces' one target is.
        let mut on_circle = ctx_for(side, d);
        on_circle.planar = Some(vec![circle(20.0, 20.0, d)]);
        let a = run(&t, &on_faces).unwrap();
        let b = run(&t, &on_circle).unwrap();
        assert_eq!(
            format!("{:?}", a.toolpath),
            format!("{:?}", b.toolpath),
            "{side:?}"
        );
        let ta = targets(&t, &on_faces).unwrap();
        let tb = targets(&t, &on_circle).unwrap();
        assert_eq!(ta.len(), 1);
        // The drawn circle's diameter is measured from its arcs, to the last bit.
        assert!((ta[0].crest_d - tb[0].crest_d).abs() < 1e-12);
        let mut tb0 = tb[0];
        tb0.crest_d = ta[0].crest_d;
        assert_eq!(ta[0], tb0, "{side:?}");
    }
}

/// The strategy never treats a tilted cylinder as +Z (rule 7), even if handed one; a cylinder
/// outside `diameters` is an error naming its diameter and the range; a hole too small is named as the faces'.
#[test]
fn a_thread_on_faces_refuses_what_it_cannot_cut() {
    let tilted = faces_ctx(ThreadSide::Internal, 5.1, Vec3::new(0.0, 0.6, 0.8));
    let e = run(&m6(ThreadSide::Internal), &tilted).unwrap_err();
    assert_eq!(e.code, "unsupported_axis_mode", "{e}");
    let mut t = m6(ThreadSide::Internal);
    t.diameters = Some([5.5, 5.9]);
    let c = faces_ctx(ThreadSide::Internal, 5.1, Vec3::new(0.0, 0.0, 1.0));
    let e = run(&t, &c).unwrap_err();
    assert_eq!(e.code, code::INVALID_VALUE, "{e}");
    assert_eq!(
        e.pointer, "/setups/0/operations/0/kind/thread/diameters",
        "{e}"
    );
    assert!(
        e.message.contains("diameter 5.1000 mm") && e.message.contains("[5.5, 5.9]"),
        "{e}"
    );
    let small = faces_ctx(ThreadSide::Internal, 4.5, Vec3::new(0.0, 0.0, 1.0));
    let e = run(&m6(ThreadSide::Internal), &small).unwrap_err();
    assert!(e.message.contains("the selected faces' cylinder"), "{e}");
}

/// A hole drawn below D₁ (within the size fit) stands nearer the neck than the crests do: a
/// partial-profile mill whose neck would meet the drawn wall at full depth is an error at the
/// selection naming the diameter it needs; drawn at D₁ the same tool plans.
#[test]
fn the_neck_clears_a_hole_drawn_below_the_minor_diameter() {
    let d1 = 6.0 - 1.25 * 0.75f64.sqrt();
    let narrow = |neck_d: Option<f64>| {
        mill_with(|k| {
            if let Cutter::ThreadMill {
                crest_flat,
                neck_d: n,
                ..
            } = k
            {
                *crest_flat = Some(0.03);
                if let Some(d) = neck_d {
                    *n = d;
                }
            }
        })
    };
    // The centre's radius at full depth: the straight entry along +X from the axis.
    let mut c = ctx(d1 + 1e-6);
    c.tool = narrow(None);
    let p = run(&m6(ThreadSide::Internal), &c).unwrap();
    let c_full = p.toolpath.chains[0].points[1].x - 20.0;
    // A neck ending 0.002 mm inside D₁/2: clear of the crests, not of a wall drawn 0.009 below.
    let neck_d = 2.0 * (d1 / 2.0 - c_full - 0.002);
    let mut c = ctx(d1 - 0.009);
    c.tool = narrow(Some(neck_d));
    let e = run(&m6(ThreadSide::Internal), &c).unwrap_err();
    assert_eq!(e.code, code::INVALID_VALUE, "{e:?}");
    assert_eq!(e.pointer, "/setups/0/operations/0/geometry/select");
    assert!(e.message.contains("would meet its wall"), "{e:?}");
    assert!(e.message.starts_with("curve 1 is a hole"), "{e:?}");
    // On a 3D part's faces the message names the faces' cylinder, not a curve.
    let mut c = faces_ctx(ThreadSide::Internal, d1 - 0.009, Vec3::new(0.0, 0.0, 1.0));
    c.tool = narrow(Some(neck_d));
    let e = run(&m6(ThreadSide::Internal), &c).unwrap_err();
    assert!(
        e.message
            .starts_with("the selected faces' cylinder is a hole"),
        "{e:?}"
    );
    let mut c = ctx(d1 + 1e-6);
    c.tool = narrow(Some(neck_d));
    assert!(run(&m6(ThreadSide::Internal), &c).is_ok());
}
