use super::*;
use crate::Bend;
use crate::plan;
use pathcraft_geom::Aabb3;
use pathcraft_geom::Vec3;
use pathcraft_geom::Vertex;
use pathcraft_geom::m;
use pathcraft_job::Heights;
use pathcraft_job::OpKind;
use pathcraft_job::Selection;
use pathcraft_job::ToolAxis;
use pathcraft_tool::Cutter;
use pathcraft_tool::Tool;

pub(super) fn tool(d: f64) -> Tool {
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

pub(super) fn v(x: f64, y: f64) -> Vec2 {
    Vec2::new(x, y)
}

pub(super) fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Polyline {
    Polyline::new(
        vec![
            Vertex::line(v(x0, y0)),
            Vertex::line(v(x1, y0)),
            Vertex::line(v(x1, y1)),
            Vertex::line(v(x0, y1)),
        ],
        true,
    )
    .unwrap()
}

pub(super) fn circle(cx: f64, cy: f64, r: f64) -> Polyline {
    Polyline::new(
        vec![
            Vertex::arc(v(cx + r, cy), 1.0),
            Vertex::arc(v(cx - r, cy), 1.0),
        ],
        true,
    )
    .unwrap()
}

/// A 40 x 20 plate with a 10 mm hole at (20, 10), on stock 60 x 40 with its top at 0; a 6 mm
/// tool, bottom at -6 (default step 1.5 mm: four levels).
pub(super) fn ctx(curves: Vec<Polyline>) -> Context {
    Context {
        op_pointer: "/setups/0/operations/0".into(),
        setup_pointer: "/setups/0".into(),
        tool: tool(6.0),
        tool_axis: ToolAxis::default(),
        stock: Aabb3 {
            min: Vec3::new(-10.0, -10.0, -21.0),
            max: Vec3::new(50.0, 30.0, 0.0),
        },
        wcs_origin: Vec3::ZERO,
        part_top: Some(0.0),
        heights: Heights {
            bottom: Some(-6.0),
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

fn plate() -> Context {
    ctx(vec![rect(0.0, 0.0, 40.0, 20.0), circle(20.0, 10.0, 5.0)])
}

pub(super) fn profile(side: ProfileSide, direction: CutDirection) -> OpKind {
    OpKind::Profile(Profile {
        isolation: None,
        side,
        direction,
        tabs: None,
    })
}

/// Signed area of a chain's XY path (positive: counter-clockwise).
fn area(c: &Chain) -> f64 {
    crate::dense(c)
        .windows(2)
        .map(|w| w[0].x * w[1].y - w[1].x * w[0].y)
        .sum::<f64>()
        / 2.0
}

/// Shortest distance from `p` to the edges of the 40 x 20 rectangle.
fn rect_distance(p: Vec3) -> f64 {
    let dx = (0.0 - p.x).max(p.x - 40.0).max(0.0);
    let dy = (0.0 - p.y).max(p.y - 20.0).max(0.0);
    if dx > 0.0 || dy > 0.0 {
        (dx * dx + dy * dy).sqrt()
    } else {
        (p.x).min(40.0 - p.x).min(p.y).min(20.0 - p.y)
    }
}

#[test]
fn outside_climb_runs_clockwise_around_the_part_and_inside_its_hole_the_other_way() {
    let p = plan(
        &profile(ProfileSide::Outside, CutDirection::Climb),
        &plate(),
    )
    .unwrap();
    // Two loops (the outline and the hole), four levels each, depth first.
    assert_eq!(p.toolpath.chains.len(), 8);
    assert!(p.toolpath.reorder);
    let z: Vec<f64> = p
        .toolpath
        .chains
        .iter()
        .take(4)
        .map(|c| c.points[0].z)
        .collect();
    assert_eq!(z, [-1.5, -3.0, -4.5, -6.0]);
    let tops: Vec<f64> = p
        .toolpath
        .chains
        .iter()
        .take(4)
        .map(|c| c.material_top)
        .collect();
    assert_eq!(tops, [0.0, -1.5, -3.0, -4.5]);
    let outline = &p.toolpath.chains[0];
    // Clockwise, the radius and the wall margin off the outline everywhere (within the chord
    // tolerance), closed.
    assert!(area(outline) < 0.0);
    assert_eq!(outline.points.first(), outline.points.last());
    let path = crate::dense(outline);
    for q in &path {
        assert!(
            (rect_distance(*q) - 3.0 - crate::WALL_MARGIN).abs() <= LINEARIZE_TOL + 1e-9,
            "{q}"
        );
    }
    // The rounded corners are arcs, not chords: four quarter circles about the corners.
    assert_eq!(
        outline
            .bends
            .iter()
            .filter(|b| matches!(b, Bend::Arc { ccw: false, .. }))
            .count(),
        4
    );
    // No point of any move comes closer to the part than the tool radius.
    for w in path.windows(2) {
        for k in 0..=20 {
            let q = w[0] + (w[1] - w[0]) * (k as f64 / 20.0);
            assert!(rect_distance(q) >= 3.0 - 1e-9, "{q}: {}", rect_distance(q));
        }
    }
    // Area of the offset: the rectangle grown by the radius and the margin, its corners rounded
    // by them, give or take the edges.
    let r = 3.0 + crate::WALL_MARGIN;
    let expect = 40.0 * 20.0 + 2.0 * r * 60.0 + m::PI * r * r;
    assert!(
        (area(outline).abs() - expect).abs() < 0.05,
        "{}",
        area(outline)
    );
    // The hole shrinks to radius 2 (less the margin) and is cut counter-clockwise (the part on
    // the right).
    let hole = &p.toolpath.chains[4];
    assert!(area(hole) > 0.0);
    let want = 2.0 - crate::WALL_MARGIN;
    assert!(
        hole.bends
            .iter()
            .any(|b| matches!(b, Bend::Arc { ccw: true, .. }))
    );
    for q in &crate::dense(hole) {
        // On the circle, or on a chord near the start at most 0.002 mm inside it.
        let r = (*q - Vec3::new(20.0, 10.0, q.z)).length();
        assert!(
            (want - LINEARIZE_TOL - 1e-9..=want + 1e-9).contains(&r),
            "{r}"
        );
    }
    // Conventional reverses both.
    let c = plan(
        &profile(ProfileSide::Outside, CutDirection::Conventional),
        &plate(),
    )
    .unwrap();
    assert!(area(&c.toolpath.chains[0]) > 0.0 && area(&c.toolpath.chains[4]) < 0.0);
}

#[test]
fn inside_cuts_within_the_region_and_reports_what_does_not_fit() {
    let c = ctx(vec![rect(0.0, 0.0, 40.0, 20.0)]);
    let p = plan(&profile(ProfileSide::Inside, CutDirection::Climb), &c).unwrap();
    let l = &p.toolpath.chains[0];
    // 34 x 14 (less the wall margin) with sharp corners, counter-clockwise (the surrounding
    // material on the right).
    let m = crate::WALL_MARGIN;
    assert!((area(l) - (34.0 - 2.0 * m) * (14.0 - 2.0 * m)).abs() < 1e-9);
    // Started in the middle of a long edge, not on a corner.
    assert_eq!(l.points.len(), 6);
    assert_eq!(l.points[0].xy(), v(20.0, 3.0 + m));
    // A slot 4 mm wide is narrower than the 6 mm tool: a warning with its place, and nothing to cut.
    let mut c = ctx(vec![rect(0.0, 0.0, 30.0, 4.0), rect(50.0, 0.0, 80.0, 20.0)]);
    c.stock.max.x = 90.0;
    let p = plan(&profile(ProfileSide::Inside, CutDirection::Climb), &c).unwrap();
    // The slot, then the four corners of the other cut-out, which keep material.
    assert_eq!(p.diagnostics.len(), 5);
    assert!(
        p.diagnostics[1..]
            .iter()
            .all(|d| d.message.contains("left on the part"))
    );
    assert_eq!(
        (p.diagnostics[0].severity, p.diagnostics[0].code),
        (Severity::Warning, code::UNREACHABLE)
    );
    assert!(
        p.diagnostics[0].message.contains("region 0"),
        "{}",
        p.diagnostics[0].message
    );
    assert_eq!(p.toolpath.chains.len(), 4);
    let c = ctx(vec![rect(0.0, 0.0, 30.0, 4.0)]);
    let e = plan(&profile(ProfileSide::Inside, CutDirection::Climb), &c).unwrap_err();
    assert_eq!(e.code, code::NOTHING_TO_CUT);
    // allowance_xy moves the path further out.
    let mut c = plate();
    c.heights.allowance_xy = Some(0.5);
    let p = plan(&profile(ProfileSide::Outside, CutDirection::Climb), &c).unwrap();
    assert!((rect_distance(p.toolpath.chains[0].points[0]) - 3.5).abs() <= LINEARIZE_TOL + 1e-9);
}

#[test]
fn on_follows_curves_open_and_closed() {
    let line = Polyline::new(
        vec![Vertex::line(v(0.0, 0.0)), Vertex::line(v(10.0, 5.0))],
        false,
    )
    .unwrap();
    let c = ctx(vec![line.clone(), rect(20.0, 0.0, 30.0, 10.0)]);
    let p = plan(&profile(ProfileSide::On, CutDirection::Climb), &c).unwrap();
    let first = &p.toolpath.chains[0];
    assert_eq!((first.points[0].x, first.points[1].x), (0.0, 10.0));
    // The closed curve runs clockwise for climb, as if the part were inside it.
    assert!(area(&p.toolpath.chains[4]) < 0.0);
    let p = plan(&profile(ProfileSide::On, CutDirection::Conventional), &c).unwrap();
    assert_eq!(p.toolpath.chains[0].points[0].x, 10.0);
    assert!(area(&p.toolpath.chains[4]) > 0.0);
    // Open curves cannot be cut outside or inside.
    let mut c = ctx(vec![line, rect(20.0, 0.0, 30.0, 10.0)]);
    c.select = Selection::Curves(vec![0]);
    let e = plan(&profile(ProfileSide::Outside, CutDirection::Climb), &c).unwrap_err();
    assert_eq!(e.pointer, "/setups/0/operations/0/geometry/select/curves/0");
}

#[test]
fn tabs_leave_spans_uncut_on_the_lowest_levels() {
    let k = OpKind::Profile(Profile {
        isolation: None,
        side: ProfileSide::Outside,
        direction: CutDirection::Climb,
        tabs: Some(Tabs {
            count: 2,
            width: 4.0,
            height: 2.0,
            shape: pathcraft_job::TabShape::Rect,
        }),
    });
    let c = ctx(vec![rect(0.0, 0.0, 40.0, 20.0)]);
    let p = plan(&k, &c).unwrap();
    let ch = &p.toolpath.chains;
    // A level at the tab top (-4) is added; below it every level is two stretches.
    let z: Vec<f64> = ch.iter().map(|c| c.points[0].z).collect();
    assert_eq!(z, [-1.5, -3.0, -4.0, -4.5, -4.5, -6.0, -6.0]);
    let len = |c: &Chain| {
        crate::dense(c)
            .windows(2)
            .map(|w| (w[1] - w[0]).length())
            .sum::<f64>()
    };
    let full = len(&ch[0]);
    let cut: f64 = ch[3..5].iter().map(len).sum();
    assert!((full - cut - 2.0 * 4.0).abs() < 1e-6, "{full} {cut}");
    // Each stretch is entered beside a tab: the highest material there is the tab top.
    assert!(ch[3..].iter().all(|c| c.material_top == -4.0));
    // The stretches start and end 4 mm apart, at the tabs' edges.
    assert!(
        ((ch[3].points.last().unwrap().xy() - ch[4].points[0].xy()).length() - 4.0).abs() < 1e-6
    );
    for bad in [
        Tabs {
            count: 2,
            width: 4.0,
            height: 6.0,
            shape: pathcraft_job::TabShape::Rect,
        },
        Tabs {
            count: 20,
            width: 9.0,
            height: 1.0,
            shape: pathcraft_job::TabShape::Rect,
        },
    ] {
        let k = OpKind::Profile(Profile {
            isolation: None,
            side: ProfileSide::Outside,
            direction: CutDirection::Climb,
            tabs: Some(bad),
        });
        assert!(
            plan(&k, &c)
                .unwrap_err()
                .pointer
                .contains("/kind/profile/tabs/")
        );
    }
}

#[test]
fn errors_name_the_field() {
    let op = "/setups/0/operations/0";
    let k = profile(ProfileSide::Outside, CutDirection::Climb);
    let at = |c: &Context| plan(&k, c).unwrap_err().pointer;
    let mut c = plate();
    c.tool.center_cutting = false;
    // A tool that cannot plunge is fine here; linking needs a ramp or helix for it.
    assert!(plan(&k, &c).is_ok());
    let mut c = plate();
    c.heights.bottom = Some(-25.0);
    assert_eq!(at(&c), format!("{op}/heights/bottom"));
    let mut c = plate();
    c.heights.bottom = None;
    assert_eq!(at(&c), format!("{op}/heights/bottom"));
    let mut c = plate();
    c.heights.step_down = Some(30.0);
    assert_eq!(at(&c), format!("{op}/heights/step_down"));
    let mut c = plate();
    c.planar = None;
    assert_eq!(at(&c), format!("{op}/geometry/part"));
    // Crossing curves make no regions.
    let c = ctx(vec![rect(0.0, 0.0, 10.0, 10.0), rect(5.0, 5.0, 15.0, 15.0)]);
    let e = plan(&k, &c).unwrap_err();
    assert!(
        e.message.contains("contours 1 and 2 cross"),
        "{}",
        e.message
    );
}

/// Cutting around an L-shaped part leaves material in its one inside corner, reported there.
#[test]
fn inside_corners_of_an_outside_profile_are_reported() {
    let l = Polyline::new(
        [
            (0.0, 0.0),
            (40.0, 0.0),
            (40.0, 10.0),
            (10.0, 10.0),
            (10.0, 20.0),
            (0.0, 20.0),
        ]
        .iter()
        .map(|&(x, y)| Vertex::line(v(x, y)))
        .collect(),
        true,
    )
    .unwrap();
    let p = plan(
        &profile(ProfileSide::Outside, CutDirection::Climb),
        &ctx(vec![l]),
    )
    .unwrap();
    assert_eq!(p.diagnostics.len(), 1, "{:?}", p.diagnostics);
    assert!(
        p.diagnostics[0]
            .message
            .contains("left on the part near (10."),
        "{}",
        p.diagnostics[0].message
    );
}

/// With leads requested, every chain reports the room for a lead arc on its waste side.
#[test]
fn lead_rooms_are_measured_when_leads_are_wanted() {
    let mut c = ctx(vec![rect(0.0, 0.0, 40.0, 20.0)]);
    let p = plan(&profile(ProfileSide::Inside, CutDirection::Climb), &c).unwrap();
    assert!(p.toolpath.chains.iter().all(|c| c.lead_room == [0.0, 0.0]));
    c.wants_leads = true;
    let p = plan(&profile(ProfileSide::Inside, CutDirection::Climb), &c).unwrap();
    let ch = &p.toolpath.chains[0];
    assert_eq!(ch.waste, Some(Side::Left));
    // Inside the 34 x 14 zone (less the margin), from (20, 3): a tangent disc into it touches
    // the far edge at r 7 (less the margin).
    let r = 7.0 - crate::WALL_MARGIN;
    assert!(
        (ch.lead_room[0] - r).abs() < 1e-6 && (ch.lead_room[1] - r).abs() < 1e-6,
        "{:?}",
        ch.lead_room
    );
    // Outside a lone part there is room up to the measuring limit.
    let p = plan(&profile(ProfileSide::Outside, CutDirection::Climb), &c).unwrap();
    assert_eq!(p.toolpath.chains[0].lead_room, [50.0, 50.0]);
    // On a curve there is no waste side.
    let p = plan(&profile(ProfileSide::On, CutDirection::Climb), &c).unwrap();
    assert_eq!(p.toolpath.chains[0].waste, None);
}

/// With leads requested, every chain reports the room for a straight lead along its end moves.
#[test]
fn line_rooms_run_along_the_end_moves_until_the_part() {
    let mut c = ctx(vec![rect(0.0, 0.0, 40.0, 20.0)]);
    let p = plan(&profile(ProfileSide::Inside, CutDirection::Climb), &c).unwrap();
    assert_eq!(p.toolpath.chains[0].line_room, [0.0, 0.0]);
    c.wants_leads = true;
    // Inside: the loop starts mid-edge at (20, 3); back along the first move and on along the
    // last, the ray runs along the edge to the zone's corner, 17 mm (less the margin) away, and
    // would then leave the zone. Sampled every 0.05 mm, so up to 0.05 mm short.
    let p = plan(&profile(ProfileSide::Inside, CutDirection::Climb), &c).unwrap();
    let want = 17.0 - crate::WALL_MARGIN;
    for room in p.toolpath.chains[0].line_room {
        assert!(room <= want + 1e-9 && room > want - 0.05 - 1e-9, "{room}");
    }
    // Outside a lone part the ray runs off into the waste: room up to the measuring limit.
    let p = plan(&profile(ProfileSide::Outside, CutDirection::Climb), &c).unwrap();
    for room in p.toolpath.chains[0].line_room {
        assert!((room - 50.0).abs() < 1e-6, "{room}");
    }
    // Two parts, the second taller: from the first part's start (10, 13), on its top edge,
    // the ray beyond the last move (+x) runs into the second part's offset at x = 30 − 3.001;
    // back along the first move (−x) it runs off into the waste.
    let mut c = ctx(vec![
        rect(0.0, 0.0, 20.0, 10.0),
        rect(30.0, -5.0, 50.0, 15.0),
    ]);
    c.wants_leads = true;
    let p = plan(&profile(ProfileSide::Outside, CutDirection::Climb), &c).unwrap();
    let ch = &p.toolpath.chains[0];
    assert_eq!(ch.points[0].xy(), v(10.0, 13.0 + crate::WALL_MARGIN));
    let want = 20.0 - 3.0 - crate::WALL_MARGIN;
    assert!((ch.line_room[0] - 50.0).abs() < 1e-6, "{:?}", ch.line_room);
    assert!(
        ch.line_room[1] <= want + 1e-9 && ch.line_room[1] > want - 0.05 - 1e-9,
        "{:?}",
        ch.line_room
    );
}

#[test]
fn ball_and_bull_nose_end_mills_are_refused() {
    let kind = profile(ProfileSide::Outside, CutDirection::Climb);
    crate::assert_refuses_round_cutters(&plate(), &kind, "profile");
}

/// Tabs on a disc: every tab end lies inside an arc of the tool-centre circle. The stretches
/// start and end exactly where the placement rule puts the tab ends on the linearised loop
/// (what the reference rebuilds, D47), reach the circle along the linearised edges, and cut the
/// rest as arcs; nothing comes closer to the disc than the tool radius plus the margin.
#[test]
fn tabs_on_arcs_end_where_the_rule_puts_them() {
    let tabs = Tabs {
        count: 3,
        width: 4.0,
        height: 2.0,
        shape: pathcraft_job::TabShape::Rect,
    };
    let k = OpKind::Profile(Profile {
        isolation: None,
        side: ProfileSide::Outside,
        direction: CutDirection::Climb,
        tabs: Some(tabs),
    });
    let disc = circle(20.0, 10.0, 8.0);
    let p = plan(&k, &ctx(vec![disc.clone()])).unwrap();
    let rho = 8.0 + 3.0 + crate::WALL_MARGIN;
    // The rule, rebuilt here: the tool-centre circle clockwise (climb, outside), linearised
    // avoiding the disc, started in the middle of its longest edge.
    let grown = Region::new(disc, vec![])
        .unwrap()
        .offset(3.0 + crate::WALL_MARGIN, OffsetLimits::default())
        .unwrap();
    let pts = grown[0]
        .outer()
        .reversed()
        .linearize_avoiding(LINEARIZE_TOL, 100_000, Some(Side::Right))
        .unwrap();
    let n = pts.len();
    let edge = |k: usize| (pts[(k + 1) % n] - pts[k]).length();
    let mut l = 0;
    for k in 1..n {
        if edge(k) > edge(l) {
            l = k;
        }
    }
    let mut ring = vec![(pts[l] + pts[(l + 1) % n]) * 0.5];
    ring.extend((1..=n).map(|k| pts[(l + k) % n]));
    ring.push(ring[0]);
    let mut cum = vec![0.0];
    for w in ring.windows(2) {
        cum.push(cum.last().unwrap() + (w[1] - w[0]).length());
    }
    let total = *cum.last().unwrap();
    let at = |s: f64| {
        let s = s.rem_euclid(total);
        let k = cum.partition_point(|&c| c < s).max(1);
        ring[k - 1] + (ring[k] - ring[k - 1]) * ((s - cum[k - 1]) / (cum[k] - cum[k - 1]))
    };
    let bottom: Vec<&Chain> = p
        .toolpath
        .chains
        .iter()
        .filter(|c| c.points[0].z == -6.0)
        .collect();
    assert_eq!(bottom.len(), 3);
    for (k, ch) in bottom.iter().enumerate() {
        let c = (k as f64 + 0.5) * total / 3.0;
        let next = (k as f64 + 1.5) * total / 3.0;
        let (s0, s1) = (at(c + 2.0), at(next - 2.0));
        assert!((ch.points[0].xy() - s0).length() < 1e-9, "{k}: start");
        assert!(
            (ch.points.last().unwrap().xy() - s1).length() < 1e-9,
            "{k}: end"
        );
        assert!(
            ch.bends
                .iter()
                .any(|b| matches!(b, Bend::Arc { ccw: false, .. }))
        );
        for q in crate::dense(ch) {
            let r = (q.xy() - v(20.0, 10.0)).length();
            assert!(
                (rho - 1e-9..=rho + LINEARIZE_TOL + 1e-9).contains(&r),
                "{k}: {r}"
            );
        }
    }
    // Above the tabs, whole circles of arcs: a handful of moves instead of hundreds of chords.
    let top = &p.toolpath.chains[0];
    assert!(top.points.len() < 10, "{} points", top.points.len());
}

/// Shortest distance from `p` to the rectangle `x0..x1` × `y0..y1` (0 inside it).
fn box_distance(p: Vec3, x0: f64, y0: f64, x1: f64, y1: f64) -> f64 {
    let dx = (x0 - p.x).max(p.x - x1).max(0.0);
    let dy = (y0 - p.y).max(p.y - y1).max(0.0);
    (dx * dx + dy * dy).sqrt()
}

/// Two parts 4 mm apart, less than the 6 mm tool: an outside profile goes around both together
/// and never between them, and the material left between them is reported with its place.
#[test]
fn outside_regions_closer_than_the_tool_are_cut_around_together() {
    let c = ctx(vec![
        rect(0.0, 0.0, 10.0, 20.0),
        rect(14.0, 0.0, 24.0, 20.0),
    ]);
    let p = plan(&profile(ProfileSide::Outside, CutDirection::Climb), &c).unwrap();
    // One loop around both, four levels.
    assert_eq!(p.toolpath.chains.len(), 4);
    for ch in &p.toolpath.chains {
        let path = crate::dense(ch);
        for w in path.windows(2) {
            for k in 0..=20 {
                let q = w[0] + (w[1] - w[0]) * (k as f64 / 20.0);
                let d = box_distance(q, 0.0, 0.0, 10.0, 20.0)
                    .min(box_distance(q, 14.0, 0.0, 24.0, 20.0));
                assert!(d >= 3.0 - 1e-9, "{q} is {d} mm from a part");
            }
        }
    }
    // The 4 x 20 strip between them (plus what the round tool leaves at its two ends) stays.
    let between: Vec<_> = p
        .diagnostics
        .iter()
        .filter(|d| d.code == code::UNREACHABLE && d.message.contains("near (12"))
        .collect();
    assert_eq!(between.len(), 1, "{:?}", p.diagnostics);
    assert_eq!(p.diagnostics.len(), 1, "{:?}", p.diagnostics);
    // Far enough apart, each part has its own loop and nothing is reported.
    let c = ctx(vec![
        rect(0.0, 0.0, 10.0, 20.0),
        rect(17.0, 0.0, 27.0, 20.0),
    ]);
    let p = plan(&profile(ProfileSide::Outside, CutDirection::Climb), &c).unwrap();
    assert_eq!(p.toolpath.chains.len(), 8);
    assert!(p.diagnostics.is_empty(), "{:?}", p.diagnostics);
}

/// A 4 mm hole in a part cut from outside with a 6 mm tool is not cut: a warning with its place.
#[test]
fn a_hole_smaller_than_the_tool_is_reported() {
    let c = ctx(vec![rect(0.0, 0.0, 40.0, 20.0), circle(20.0, 10.0, 2.0)]);
    let p = plan(&profile(ProfileSide::Outside, CutDirection::Climb), &c).unwrap();
    assert_eq!(p.toolpath.chains.len(), 4);
    assert_eq!(p.diagnostics.len(), 1, "{:?}", p.diagnostics);
    let d = &p.diagnostics[0];
    assert_eq!((d.severity, d.code), (Severity::Warning, code::UNREACHABLE));
    // π 2² mm² at the hole's centre.
    assert!(
        d.message.starts_with("about 12.57 mm²") && d.message.contains("near (20, 10)"),
        "{}",
        d.message
    );
}

/// The loops (chain groups) and the diagnostics of an outside climb profile of `c`.
fn outside(c: &Context) -> (usize, Vec<String>) {
    let p = plan(&profile(ProfileSide::Outside, CutDirection::Climb), c).unwrap();
    let groups: std::collections::BTreeSet<usize> =
        p.toolpath.chains.iter().map(|c| c.group).collect();
    assert!(p.diagnostics.iter().all(|d| d.code == code::UNREACHABLE));
    (
        groups.len(),
        p.diagnostics.into_iter().map(|d| d.message).collect(),
    )
}

/// Parts exactly one tool diameter apart: the tool keeps the wall margin from both, so it does
/// not pass, and the strip between them is reported whole.
#[test]
fn outside_regions_a_tool_diameter_apart_are_not_cut_between() {
    let (loops, d) = outside(&ctx(vec![
        rect(0.0, 0.0, 10.0, 20.0),
        rect(16.0, 0.0, 26.0, 20.0),
    ]));
    assert_eq!(loops, 1);
    assert_eq!(d.len(), 1, "{d:?}");
    assert!(d[0].contains("near (13, 10)"), "{}", d[0]);
    // 6 x 20 less the two ends the tool rounds off; never more than the strip.
    let area: f64 = d[0]
        .split_whitespace()
        .nth(1)
        .and_then(|a| a.parse().ok())
        .unwrap();
    assert!((90.0..120.0).contains(&area), "{}", d[0]);
    // A hair wider than the tool and its margins: cut between, nothing left.
    let (loops, d) = outside(&ctx(vec![
        rect(0.0, 0.0, 10.0, 20.0),
        rect(16.01, 0.0, 26.0, 20.0),
    ]));
    assert_eq!((loops, d.len()), (2, 0), "{d:?}");
}

/// Round parts in a triangle, each pair 3 mm apart: one loop of arcs around the three, and the
/// material in their middle is reported once.
#[test]
fn outside_round_regions_close_together_share_one_loop() {
    let (loops, d) = outside(&ctx(vec![
        circle(0.0, 0.0, 5.0),
        circle(13.0, 0.0, 5.0),
        circle(6.5, 11.0, 5.0),
    ]));
    assert_eq!(loops, 1);
    assert_eq!(d.len(), 1, "{d:?}");
    assert!(d[0].contains("near (6.5, 3.6"), "{}", d[0]);
}

/// An island in a hole (even-odd nesting): with 4 mm between them the 6 mm tool does not enter
/// the ring, which is reported; with 10 mm it cuts the hole's wall and around the island.
#[test]
fn outside_ring_between_a_hole_and_its_island() {
    let (loops, d) = outside(&ctx(vec![
        rect(0.0, 0.0, 40.0, 20.0),
        circle(20.0, 10.0, 8.0),
        circle(20.0, 10.0, 4.0),
    ]));
    assert_eq!(loops, 1);
    assert_eq!(d.len(), 1, "{d:?}");
    // π (8² − 4²) mm².
    assert!(d[0].starts_with("about 150.80 mm²"), "{}", d[0]);
    let mut c = ctx(vec![
        rect(0.0, 0.0, 40.0, 30.0),
        circle(20.0, 15.0, 14.0),
        circle(20.0, 15.0, 4.0),
    ]);
    c.stock.max.y = 40.0;
    let (loops, d) = outside(&c);
    assert_eq!((loops, d.len()), (3, 0), "{d:?}");
}

/// `allowance_xy` counts towards the room the tool needs: 7 mm apart with 0.6 mm left on each
/// wall is too narrow for the 6 mm tool.
#[test]
fn outside_allowance_narrows_the_gap_between_regions() {
    let mut c = ctx(vec![
        rect(0.0, 0.0, 10.0, 20.0),
        rect(17.0, 0.0, 27.0, 20.0),
    ]);
    assert_eq!(outside(&c).0, 2);
    c.heights.allowance_xy = Some(0.6);
    let (loops, d) = outside(&c);
    assert_eq!(loops, 1);
    assert_eq!(d.len(), 1, "{d:?}");
    assert!(d[0].contains("near (13.5, 10)"), "{}", d[0]);
}

/// The area shown for an outside profile is the band along the shared loop: nothing of it lies
/// between parts the tool cannot pass.
#[test]
fn cut_area_of_an_outside_profile_follows_the_shared_loop() {
    let c = ctx(vec![
        rect(0.0, 0.0, 10.0, 20.0),
        rect(14.0, 0.0, 24.0, 20.0),
    ]);
    let a = crate::area::cut_area(&profile(ProfileSide::Outside, CutDirection::Climb), &c).unwrap();
    assert!(!a.regions.is_empty());
    let cut = |p: Vec2| a.regions.iter().any(|r| r.contains(p));
    assert!(cut(v(-3.0, 10.0)) && cut(v(27.0, 10.0)) && cut(v(12.0, 24.0)));
    assert!(!cut(v(12.0, 10.0)) && !cut(v(5.0, 10.0)) && !cut(v(19.0, 10.0)));
}

pub(super) fn with_tabs(count: u32, width: f64) -> OpKind {
    OpKind::Profile(Profile {
        isolation: None,
        side: ProfileSide::Outside,
        direction: CutDirection::Climb,
        tabs: Some(Tabs {
            count,
            width,
            height: 2.0,
            shape: pathcraft_job::TabShape::Rect,
        }),
    })
}

/// Two parts sharing one loop each keep their tabs, on their own stretch of it, where the loop
/// runs along their wall: neither is cut free. Judged by the material each keeps
/// (`tab_tests::held_pieces`), not by the gaps in the path.
#[test]
fn every_region_of_a_shared_loop_keeps_its_tabs() {
    use super::tab_tests::held_pieces;
    use super::tab_tests::straight;
    // Squares corner to corner, 5.94 mm apart: one tab each. The middle of a square's stretch
    // of the loop is its far corner's arc, where a tab would keep nothing; the tab sits on the
    // wall before that corner and keeps what a 4 mm tab keeps on a straight wall.
    let parts = [rect(0.0, 0.0, 10.0, 10.0), rect(14.2, 14.2, 24.2, 24.2)];
    let p = plan(&with_tabs(1, 4.0), &ctx(parts.to_vec())).unwrap();
    for part in &parts {
        let pieces = held_pieces(&p, part, 0.05);
        assert_eq!(pieces.len(), 1, "{pieces:?}");
        assert!((pieces[0] - straight(4.0)).abs() < 0.03, "{pieces:?}");
    }
    // Circles 6 mm apart, two tabs each: each disc keeps two pieces of its wall, the share of
    // the 3 mm span its radius gives (5.05 / 8.0) less the end discs' chords.
    let parts = [circle(0.0, 0.0, 5.0), circle(16.0, 0.0, 5.0)];
    let c = ctx(parts.to_vec());
    let p = plan(&with_tabs(2, 3.0), &c).unwrap();
    for part in &parts {
        let pieces = held_pieces(&p, part, 0.05);
        assert_eq!(pieces.len(), 2, "{pieces:?}");
        assert!(pieces.iter().all(|l| (l - 1.03).abs() < 0.05), "{pieces:?}");
    }
    // A region with too little of the loop for its tabs is named.
    let e = plan(&with_tabs(1, 60.0), &c).unwrap_err();
    assert_eq!(e.code, code::INVALID_VALUE);
    assert!(e.pointer.ends_with("/kind/profile/tabs/width"));
    assert!(e.message.contains("region 0"), "{}", e.message);
    // Far apart, each loop has its own tabs as before.
    let parts = [circle(0.0, 0.0, 5.0), circle(20.0, 0.0, 5.0)];
    let p = plan(&with_tabs(2, 3.0), &ctx(parts.to_vec())).unwrap();
    for part in &parts {
        assert_eq!(held_pieces(&p, part, 0.05).len(), 2);
    }
}

/// Grown outlines that just touch (regions the tool diameter and both wall margins apart, or
/// touching once the allowance is on) are planned, not refused.
#[test]
fn outside_regions_whose_grown_outlines_touch_are_planned() {
    let m = crate::WALL_MARGIN;
    for gap in [6.0 + 2.0 * m, 6.0 + 2.0 * m + 1e-7] {
        let (loops, d) = outside(&ctx(vec![
            circle(0.0, 0.0, 5.0),
            circle(10.0 + gap, 0.0, 5.0),
        ]));
        assert_eq!((loops, d.len()), (2, 0), "{gap}: {d:?}");
        let g = gap / 2.0_f64.sqrt();
        let (loops, d) = outside(&ctx(vec![
            rect(0.0, 0.0, 10.0, 10.0),
            rect(10.0 + g, 10.0 + g, 20.0 + g, 20.0 + g),
        ]));
        assert_eq!((loops, d.len()), (2, 0), "{gap}: {d:?}");
    }
    // Circles 1 mm apart whose allowances touch; a rectangle and a circle 1 mm apart.
    let mut c = ctx(vec![circle(0.0, 0.0, 5.0), circle(11.0, 0.0, 5.0)]);
    c.heights.allowance_xy = Some(0.5);
    assert_eq!(outside(&c).0, 1);
    let (loops, d) = outside(&ctx(vec![
        rect(0.0, 0.0, 10.0, 10.0),
        circle(16.0, 5.0, 5.0),
    ]));
    assert_eq!((loops, d.len()), (1, 1), "{d:?}");
    // One region whose own grown outline touches itself: a dovetail notch with its mouth the
    // tool diameter and both margins wide.
    let dove = Polyline::new(
        [
            (0.0, 0.0),
            (30.0, 0.0),
            (30.0, 20.0),
            (18.0 + m, 20.0),
            (22.0, 8.0),
            (8.0, 8.0),
            (12.0 - m, 20.0),
            (0.0, 20.0),
        ]
        .iter()
        .map(|&(x, y)| Vertex::line(v(x, y)))
        .collect(),
        true,
    )
    .unwrap();
    let p = plan(
        &profile(ProfileSide::Outside, CutDirection::Climb),
        &ctx(vec![dove]),
    );
    assert!(p.is_ok(), "{:?}", p.err());
}

/// A region selected twice is cut once.
#[test]
fn a_region_selected_twice_is_cut_once() {
    let mut c = ctx(vec![
        rect(0.0, 0.0, 10.0, 10.0),
        rect(20.0, 0.0, 30.0, 10.0),
    ]);
    let k = profile(ProfileSide::Outside, CutDirection::Climb);
    c.select = Selection::Regions(vec![0, 1]);
    let once = plan(&k, &c).unwrap();
    for ids in [vec![0, 1, 0], vec![0, 0, 1, 1]] {
        c.select = Selection::Regions(ids);
        assert_eq!(plan(&k, &c).unwrap(), once);
    }
    c.select = Selection::Regions(vec![0, 0]);
    assert_eq!(plan(&k, &c).unwrap().toolpath.chains.len(), 4);
    let a = crate::area::cut_area(&k, &c).unwrap();
    assert_eq!(a.regions.len(), 1);
}

/// The search for what is left stops when the operation is cancelled.
#[test]
fn outside_leftover_search_is_cancellable() {
    let mut c = ctx(vec![
        rect(0.0, 0.0, 10.0, 20.0),
        rect(14.0, 0.0, 24.0, 20.0),
    ]);
    c.cancel = pathcraft_geom::Cancel::after(0);
    let e = plan(&profile(ProfileSide::Outside, CutDirection::Climb), &c).unwrap_err();
    assert_eq!(e.code, code::CANCELLED);
}
