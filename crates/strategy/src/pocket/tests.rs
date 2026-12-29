use super::*;
use crate::plan;
use pathcraft_geom::Aabb3;
use pathcraft_geom::Vec3;
use pathcraft_geom::Vertex;
use pathcraft_geom::regions_from_loops;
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

fn v(x: f64, y: f64) -> Vec2 {
    Vec2::new(x, y)
}

fn poly(pts: &[(f64, f64)]) -> Polyline {
    Polyline::new(
        pts.iter().map(|&(x, y)| Vertex::line(v(x, y))).collect(),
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

fn pocket(pattern: PocketPattern, stepover: f64) -> OpKind {
    OpKind::Pocket(Pocket {
        clears: None,
        stepover,
        pattern,
        angle: 0.0,
        direction: CutDirection::Climb,
        feed_modulation: false,
        rest: false,
    })
}

fn seg_dist(p: Vec2, a: Vec2, b: Vec2) -> f64 {
    let d = b - a;
    let dd = d.dot(d);
    let t = if dd > 0.0 {
        ((p - a).dot(d) / dd).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (p - (a + d * t)).length()
}

/// The boundaries of `r` as segments, through a fine linearisation (chords up to 1e-4 inside
/// the arcs).
fn edges(r: &Region) -> Vec<(Vec2, Vec2)> {
    std::iter::once(r.outer())
        .chain(r.holes())
        .flat_map(|b| {
            let mut pts = b.linearize(1e-4, 1_000_000).unwrap();
            pts.push(pts[0]);
            pts.windows(2).map(|w| (w[0], w[1])).collect::<Vec<_>>()
        })
        .collect()
}

fn dist(edges: &[(Vec2, Vec2)], p: Vec2) -> f64 {
    edges
        .iter()
        .map(|&(a, b)| seg_dist(p, a, b))
        .fold(f64::INFINITY, f64::min)
}

/// The cuts of the last level as segments.
fn bottom_segments(p: &Plan) -> Vec<(Vec2, Vec2)> {
    let z = p
        .toolpath
        .chains
        .iter()
        .map(|c| c.points[0].z)
        .fold(f64::INFINITY, f64::min);
    p.toolpath
        .chains
        .iter()
        .filter(|c| c.points[0].z == z)
        .flat_map(|c| {
            let pts: Vec<Vec2> = crate::dense(c).iter().map(|q| q.xy()).collect();
            let mut segs: Vec<(Vec2, Vec2)> = pts.windows(2).map(|w| (w[0], w[1])).collect();
            if pts.len() == 1 {
                segs.push((pts[0], pts[0]));
            }
            segs
        })
        .collect()
}

/// No gouge: every point of the cuts is inside the region and at least the tool radius from
/// its boundary. Coverage: every point of the region within the radius of the reachable
/// centres (the region shrunk by the radius) is swept.
fn check(curves: Vec<Polyline>, kind: OpKind, samples: usize) {
    check_in(ctx(curves.clone()), curves, kind, samples);
}

fn check_in(c: Context, curves: Vec<Polyline>, kind: OpKind, samples: usize) {
    check_except(c, curves, kind, samples, &|_| false);
}

/// [`check_in`] with the coverage of the points where `skip` holds not checked; returns the
/// plan.
fn check_except(
    c: Context,
    curves: Vec<Polyline>,
    kind: OpKind,
    samples: usize,
    skip: &dyn Fn(Vec2) -> bool,
) -> Plan {
    let r = c.tool.effective_diameter() / 2.0;
    let p = plan(&kind, &c).unwrap();
    let region = &regions_from_loops(&curves).unwrap()[0];
    let zone = region.offset(-r, OffsetLimits::default()).unwrap();
    let region_edges = edges(region);
    let zone_edges: Vec<(Vec2, Vec2)> = zone.iter().flat_map(edges).collect();
    let segs = bottom_segments(&p);
    for &(a, b) in &segs {
        for k in 0..=10 {
            let q = a + (b - a) * (k as f64 / 10.0);
            assert!(region.contains(q), "{q} outside the region ({kind:?})");
            // The measured distance runs up to 1e-4 short (the boundaries' chords), so a gouge
            // from linearising arcs (up to 0.002 mm) still shows.
            assert!(
                dist(&region_edges, q) >= r - 1.1e-4,
                "{q}: gouge {} ({kind:?})",
                r - dist(&region_edges, q)
            );
        }
    }
    let bb = region.bbox();
    let mut seed = 0x9e37_79b9_7f4a_7c15u64;
    let mut rnd = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 11) as f64 / (1u64 << 53) as f64
    };
    let mut checked = 0;
    for _ in 0..samples {
        let q = v(
            bb.min.x + rnd() * (bb.max.x - bb.min.x),
            bb.min.y + rnd() * (bb.max.y - bb.min.y),
        );
        if !region.contains(q) || skip(q) {
            continue;
        }
        let reach = if zone.iter().any(|z| z.contains(q)) {
            0.0
        } else {
            dist(&zone_edges, q)
        };
        if reach > r - 0.01 {
            continue; // a corner the round tool cannot reach (M1.12 reports those)
        }
        let swept = segs
            .iter()
            .map(|&(a, b)| seg_dist(q, a, b))
            .fold(f64::INFINITY, f64::min);
        assert!(swept <= r + 1e-9, "{q} is {swept} from the cuts ({kind:?})");
        checked += 1;
    }
    assert!(checked > samples / 4, "{checked}");
    p
}

fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Polyline {
    poly(&[(x0, y0), (x1, y0), (x1, y1), (x0, y1)])
}

fn shapes() -> Vec<Vec<Polyline>> {
    vec![
        vec![rect(0.0, 0.0, 60.0, 40.0)],
        // An L with a rounded island.
        vec![
            poly(&[
                (0.0, 0.0),
                (80.0, 0.0),
                (80.0, 30.0),
                (30.0, 30.0),
                (30.0, 70.0),
                (0.0, 70.0),
            ]),
            circle(15.0, 15.0, 6.0),
        ],
        // A circle with two square islands.
        vec![
            circle(50.0, 50.0, 40.0),
            rect(30.0, 40.0, 45.0, 55.0),
            rect(55.0, 45.0, 70.0, 60.0),
        ],
    ]
}

#[test]
fn offset_pockets_cover_and_never_gouge() {
    for curves in shapes() {
        for stepover in [0.3, 0.5] {
            check(
                curves.clone(),
                pocket(PocketPattern::Offset, stepover),
                1500,
            );
        }
    }
}

/// Layouts with an island exactly a tool diameter from a wall, so that the reachable area
/// pinches to zero width along the island's side (`geom::offset` failed on each): tool, outer
/// rectangle, island, and the strip between the island and the wall. The tool centre keeps the
/// wall margin, so the strip is too narrow: offset and zigzag pockets cover the rest, never
/// gouge, and report the strip as unreachable.
#[test]
fn an_island_a_tool_diameter_from_a_wall() {
    type Rect = (f64, f64, f64, f64);
    let layouts: [(f64, Rect, Rect, Rect); 4] = [
        (
            8.0,
            (44.0, 35.0, 85.0, 57.0),
            (64.0, 45.0, 69.0, 49.0),
            (64.0, 49.0, 69.0, 57.0),
        ),
        (
            4.0,
            (40.0, 11.0, 85.0, 26.0),
            (66.0, 19.0, 74.0, 22.0),
            (66.0, 22.0, 74.0, 26.0),
        ),
        (
            4.0,
            (34.0, 17.0, 50.0, 50.0),
            (40.0, 36.0, 45.0, 46.0),
            (40.0, 46.0, 45.0, 50.0),
        ),
        (
            4.0,
            (38.0, 5.0, 86.0, 26.0),
            (66.0, 16.0, 71.0, 22.0),
            (66.0, 22.0, 71.0, 26.0),
        ),
    ];
    for (d, o, i, gap) in layouts {
        let curves = vec![rect(o.0, o.1, o.2, o.3), rect(i.0, i.1, i.2, i.3)];
        let in_gap = |q: Vec2| q.x > gap.0 && q.x < gap.2 && q.y > gap.1 && q.y < gap.3;
        for pattern in [PocketPattern::Offset, PocketPattern::Zigzag] {
            let mut c = ctx(curves.clone());
            c.tool = tool(d);
            let p = check_except(c, curves.clone(), pocket(pattern, 0.4), 1500, &in_gap);
            assert!(
                p.diagnostics.iter().any(|g| g.code == code::UNREACHABLE
                    && g.message.split(" near ").nth(1).is_some_and(|at| {
                        let xy: Vec<f64> = at
                            .trim_matches(|ch| ch == '(' || ch == ')')
                            .split(", ")
                            .filter_map(|n| n.parse().ok())
                            .collect();
                        xy.len() == 2 && in_gap(v(xy[0], xy[1]))
                    })),
                "{o:?} {pattern:?}: {:?}",
                p.diagnostics
            );
        }
    }
}

#[test]
fn zigzag_pockets_cover_and_never_gouge() {
    for curves in shapes() {
        for (stepover, angle) in [(0.4, 0.0), (0.6, 30.0)] {
            let k = OpKind::Pocket(Pocket {
                clears: None,
                stepover,
                pattern: PocketPattern::Zigzag,
                angle,
                direction: CutDirection::Climb,
                feed_modulation: false,
                rest: false,
            });
            check(curves.clone(), k, 1500);
        }
    }
}

#[test]
fn rings_link_outwards_in_one_chain_per_level() {
    let c = ctx(vec![rect(0.0, 0.0, 60.0, 40.0)]);
    let p = plan(&pocket(PocketPattern::Offset, 0.4), &c).unwrap();
    // A rectangle shrinks to one ring per step; they all link: one chain per level.
    let z: Vec<f64> = p.toolpath.chains.iter().map(|c| c.points[0].z).collect();
    assert_eq!(z, [-1.5, -3.0]);
    assert!(
        p.toolpath
            .chains
            .iter()
            .all(|c| c.enters_material && c.group == 0)
    );
    assert_eq!(p.toolpath.chains[1].material_top, -1.5);
    // The chain ends on the outermost ring: the radius and the wall margin inside the walls.
    let last = p.toolpath.chains[0].points.last().unwrap();
    let wall = last.x.min(60.0 - last.x).min(last.y).min(40.0 - last.y);
    assert!((wall - 3.0 - crate::WALL_MARGIN).abs() < 1e-9, "{last}");
    // Conventional runs the rings the other way.
    let mut k = Pocket {
        clears: None,
        stepover: 0.4,
        pattern: PocketPattern::Offset,
        angle: 0.0,
        direction: CutDirection::Conventional,
        feed_modulation: false,
        rest: false,
    };
    let q = plan(&OpKind::Pocket(k.clone()), &c).unwrap();
    assert_ne!(q.toolpath.chains[0].points, p.toolpath.chains[0].points);
    k.direction = CutDirection::Climb;
    assert_eq!(plan(&OpKind::Pocket(k), &c).unwrap(), p);
}

#[test]
fn narrow_regions_are_reported() {
    let c = ctx(vec![rect(0.0, 0.0, 30.0, 4.0), rect(40.0, 0.0, 80.0, 30.0)]);
    let p = plan(&pocket(PocketPattern::Offset, 0.4), &c).unwrap();
    // The slot, then the four corners of the wide pocket, each about r²(1 − π/4) = 1.93 mm².
    assert_eq!(p.diagnostics.len(), 5);
    assert!(p.diagnostics.iter().all(|d| d.code == code::UNREACHABLE));
    assert!(p.diagnostics[0].message.contains("region 0"));
    for d in &p.diagnostics[1..] {
        assert!(
            d.message.contains("of region 1 the tool cannot reach"),
            "{}",
            d.message
        );
        let a: f64 = d
            .message
            .split_whitespace()
            .nth(1)
            .unwrap()
            .parse()
            .unwrap();
        assert!((a - 1.93).abs() < 0.1, "{a}");
    }
    assert!(p.toolpath.chains.iter().all(|c| c.group == 1));
    let c = ctx(vec![rect(0.0, 0.0, 30.0, 4.0)]);
    assert_eq!(
        plan(&pocket(PocketPattern::Zigzag, 0.4), &c)
            .unwrap_err()
            .code,
        code::NOTHING_TO_CUT
    );
}

#[test]
fn errors_name_the_field() {
    let op = "/setups/0/operations/0";
    let k = pocket(PocketPattern::Offset, 0.4);
    let at = |c: &Context| plan(&k, c).unwrap_err().pointer;
    let mut c = ctx(vec![rect(0.0, 0.0, 60.0, 40.0)]);
    c.tool.center_cutting = false;
    // A tool that cannot plunge is fine here; linking needs a ramp or helix for it.
    assert!(plan(&k, &c).is_ok());
    let mut c = ctx(vec![rect(0.0, 0.0, 60.0, 40.0)]);
    c.heights.bottom = Some(-25.0);
    assert_eq!(at(&c), format!("{op}/heights/bottom"));
    c.heights.bottom = None;
    assert_eq!(at(&c), format!("{op}/heights/bottom"));
    let mut c = ctx(vec![rect(0.0, 0.0, 60.0, 40.0)]);
    c.heights.step_down = Some(1e-9);
    assert_eq!(at(&c), format!("{op}/heights/step_down"));
}

/// A helix entry needs room at every chain's start: zigzag passes, which start on the zone's
/// edge, get an entry point in front with room for the helix, joined inside the zone; coverage
/// and the no-gouge check still hold.
#[test]
fn zigzag_passes_get_room_for_a_helix() {
    for curves in shapes() {
        let k = OpKind::Pocket(Pocket {
            clears: None,
            stepover: 0.5,
            pattern: PocketPattern::Zigzag,
            angle: 30.0,
            direction: CutDirection::Climb,
            feed_modulation: false,
            rest: false,
        });
        let mut c = ctx(curves.clone());
        let plain = plan(&k, &c).unwrap();
        assert!(plain.toolpath.chains.iter().any(|ch| ch.entry_room < 4.0));
        c.helix_r = Some(2.0);
        let p = plan(&k, &c).unwrap();
        assert_eq!(p.toolpath.chains.len(), plain.toolpath.chains.len());
        for ch in &p.toolpath.chains {
            assert!(
                ch.entry_room >= 4.0,
                "{} at {} ({} points)",
                ch.entry_room,
                ch.points[0],
                ch.points.len()
            );
        }
        check_in(c, curves, k, 1500);
    }
    // No point of the zone has the room: the path is left as it is, and linking reports it.
    let mut c = ctx(vec![rect(0.0, 0.0, 60.0, 9.0)]);
    c.helix_r = Some(2.0);
    let p = plan(&pocket(PocketPattern::Zigzag, 0.4), &c).unwrap();
    assert!(p.toolpath.chains.iter().all(|ch| ch.entry_room < 4.0));
}

#[test]
fn ball_and_bull_nose_end_mills_are_refused() {
    let c = ctx(vec![poly(&[
        (0.0, 0.0),
        (40.0, 0.0),
        (40.0, 20.0),
        (0.0, 20.0),
    ])]);
    let kind = pocket(PocketPattern::Offset, 1.5);
    crate::assert_refuses_round_cutters(&c, &kind, "pocket");
}

fn modulated(pattern: PocketPattern, stepover: f64) -> OpKind {
    OpKind::Pocket(Pocket {
        clears: None,
        stepover,
        pattern,
        angle: 0.0,
        direction: CutDirection::Climb,
        feed_modulation: true,
        rest: false,
    })
}

fn bound_notes(p: &Plan) -> Vec<&Diagnostic> {
    p.diagnostics
        .iter()
        .filter(|d| d.code == code::FEED_SCALE_BOUND)
        .collect()
}

#[test]
fn feed_modulation_changes_only_the_feed_scales() {
    for curves in shapes() {
        for pattern in [PocketPattern::Offset, PocketPattern::Zigzag] {
            let mut c = ctx(curves.clone());
            c.heights.step_down = Some(1.5);
            let plain = plan(&pocket(pattern, 0.4), &c).unwrap();
            assert!(
                plain
                    .toolpath
                    .chains
                    .iter()
                    .all(|ch| ch.feed_scale.is_empty())
            );
            let p = plan(&modulated(pattern, 0.4), &c).unwrap();
            assert_eq!(p.toolpath.chains.len(), plain.toolpath.chains.len());
            let mut some_differ = false;
            for (a, b) in p.toolpath.chains.iter().zip(&plain.toolpath.chains) {
                assert_eq!(a.feed_scale.len() + 1, a.points.len());
                assert!(a.feed_scale_fits());
                assert!(
                    a.feed_scale
                        .iter()
                        .all(|&s| (feed::MIN_SCALE..=feed::MAX_SCALE).contains(&s))
                );
                some_differ |= a.feed_scale.iter().any(|&s| (s - 1.0).abs() > 0.01);
                let mut a = a.clone();
                a.feed_scale.clear();
                assert_eq!(&a, b);
            }
            assert!(some_differ, "{pattern:?}");
            // Everything else the plan says is the same, but for the bounds' notes.
            let others: Vec<&Diagnostic> = p
                .diagnostics
                .iter()
                .filter(|d| d.code != code::FEED_SCALE_BOUND)
                .collect();
            assert_eq!(others, plain.diagnostics.iter().collect::<Vec<_>>());
        }
    }
}

/// The rings of a rectangular offset pocket are rectangles one stepover apart, so every edge
/// cuts at the nominal radial depth and ends in an inside corner of the material, where the
/// tool engages its direction of travel: each edge into a corner slows to sin φ_nom =
/// 2·√(s(1 − s)) of the cut feed (the whole edge: a move's scale is that of its highest
/// engagement), and no move runs slower.
#[test]
fn moves_into_the_inside_corners_of_an_offset_pocket_slow_by_the_expected_factor() {
    let c = ctx(vec![rect(0.0, 0.0, 60.0, 40.0)]);
    for stepover in [0.15, 0.25, 0.4] {
        let p = plan(&modulated(PocketPattern::Offset, stepover), &c).unwrap();
        let factor = 2.0 * (stepover * (1.0 - stepover)).sqrt();
        let chain = &p.toolpath.chains[0];
        let mut corners = 0;
        for (k, w) in chain.points.windows(3).enumerate() {
            // Between two ring edges, not the links between rings (a stepover long) or the
            // piece that closes a ring, which runs over what the ring's start cut.
            let (d0, d1) = ((w[1] - w[0]).xy(), (w[2] - w[1]).xy());
            if d0.length() < 6.0 || d1.length() < 6.0 {
                continue;
            }
            let turn = d0.dot(d1) / (d0.length() * d1.length());
            if turn.abs() < 1e-9 {
                corners += 1;
                assert!(
                    (chain.feed_scale[k] - factor).abs() < 1e-6,
                    "s {stepover}, move {k} into {}: {} vs {factor}",
                    w[1],
                    chain.feed_scale[k]
                );
            }
        }
        assert!(corners >= 12, "s {stepover}: {corners} corners");
        assert!(
            chain.feed_scale.iter().all(|&s| s >= factor - 1e-6),
            "s {stepover}: {:?}",
            chain.feed_scale
        );
        // Nothing is slowed to the low bound (pieces that close a ring over what it cut may
        // run at the high one).
        assert!(
            bound_notes(&p).iter().all(|d| d.severity == Severity::Info),
            "{:?}",
            p.diagnostics
        );
    }
}

#[test]
fn a_pocket_measures_the_in_process_material() {
    use crate::material::Cut;
    use crate::material::InProcess;
    use std::sync::Arc;
    // An earlier pocket cleared a larger rectangle to the same depth: this one cuts air. Its
    // tool's shank is narrower than its cutter, so the pocket skips no level (`Cleared`) and
    // every pass runs through the cleared air.
    let earlier = ctx(vec![rect(-5.0, -5.0, 65.0, 45.0)]);
    let cleared = plan(&pocket(PocketPattern::Offset, 0.4), &earlier).unwrap();
    let mut c = ctx(vec![rect(0.0, 0.0, 60.0, 40.0)]);
    c.op_pointer = "/setups/0/operations/1".into();
    c.material = Some(Arc::new(InProcess::new(
        c.op_pointer.clone(),
        c.stock,
        vec![Arc::new(Cut {
            op_pointer: "/setups/0/operations/0".into(),
            tool: pathcraft_tool::Tool {
                shank_d: c.tool.effective_diameter() / 2.0,
                ..c.tool.clone()
            },
            toolpath: cleared.toolpath,
        })],
    )));
    let p = plan(&modulated(PocketPattern::Offset, 0.4), &c).unwrap();
    assert!(
        p.diagnostics.iter().any(|d| d.code == code::CLEARED_LEVELS
            && d.message.contains("shank narrower than its cutter"))
    );
    let moves: usize = p.toolpath.chains.iter().map(|ch| ch.feed_scale.len()).sum();
    assert!(
        p.toolpath
            .chains
            .iter()
            .all(|ch| ch.feed_scale.iter().all(|&s| s == feed::MAX_SCALE))
    );
    let notes = bound_notes(&p);
    assert_eq!(notes.len(), 1, "{:?}", p.diagnostics);
    assert_eq!(notes[0].severity, Severity::Info);
    assert_eq!(
        notes[0].pointer,
        "/setups/0/operations/1/kind/pocket/feed_modulation"
    );
    let first = p.toolpath.chains[0].points[0];
    let r = |x: f64| (x * 1000.0).round() / 1000.0;
    let first = Vec3::new(r(first.x), r(first.y), r(first.z));
    assert!(
        notes[0].message.starts_with(&format!(
            "feed modulation: {moves} moves engage little or no material; they run at 3 times"
        )) && notes[0].message.ends_with(&format!(
            ", the first from ({}, {}, {})",
            first.x, first.y, first.z
        )),
        "{}",
        notes[0].message
    );
    // Without the material, the same pocket cuts the stock: nothing at the high bound.
    c.material = None;
    let fresh = plan(&modulated(PocketPattern::Offset, 0.4), &c).unwrap();
    assert!(bound_notes(&fresh).is_empty(), "{:?}", fresh.diagnostics);
}

#[test]
fn a_chip_above_the_nominal_one_at_the_low_bound_is_a_warning() {
    // At 1 % of the diameter a corner (or a slot) asks for 0.199 of the cut feed.
    let c = ctx(vec![rect(0.0, 0.0, 12.0, 12.0)]);
    let p = plan(&modulated(PocketPattern::Offset, 0.01), &c).unwrap();
    let notes = bound_notes(&p);
    let low: Vec<_> = notes
        .iter()
        .filter(|d| d.severity == Severity::Warning)
        .collect();
    assert_eq!(low.len(), 1, "{:?}", p.diagnostics);
    let at_min: usize = p
        .toolpath
        .chains
        .iter()
        .map(|ch| {
            ch.feed_scale
                .iter()
                .filter(|&&s| s == feed::MIN_SCALE)
                .count()
        })
        .sum();
    assert!(at_min > 0);
    assert!(
        low[0].message.starts_with(&format!(
            "feed modulation: {at_min} moves engage so much that the nominal chip load would \
             need less than 0.2 times the cut feed"
        )) && low[0].message.contains(", the first from ("),
        "{}",
        low[0].message
    );
}

/// A rectangle with a square island: the offset rings around the island are bands whose edges
/// lie on the island's and the wall's offsets, so each move's swept band touches the boundary
/// the moves before it left. Feed modulation takes them out one by one and must not fail.
#[test]
fn feed_modulation_of_a_rectangle_with_a_square_island() {
    for stepover in [0.3, 0.4, 0.5] {
        for pattern in [PocketPattern::Offset, PocketPattern::Zigzag] {
            let mut c = ctx(vec![
                rect(0.0, 0.0, 60.0, 40.0),
                rect(20.0, 12.0, 36.0, 28.0),
            ]);
            c.heights.step_down = Some(1.5);
            let plain = plan(&pocket(pattern, stepover), &c).unwrap();
            let p = plan(&modulated(pattern, stepover), &c)
                .unwrap_or_else(|e| panic!("{pattern:?} {stepover}: {e:?}"));
            assert_eq!(p.toolpath.chains.len(), plain.toolpath.chains.len());
            for (a, b) in p.toolpath.chains.iter().zip(&plain.toolpath.chains) {
                assert_eq!(a.feed_scale.len() + 1, a.points.len());
                let mut a = a.clone();
                a.feed_scale.clear();
                assert_eq!(&a, b);
            }
        }
    }
}

/// The zigzag chains of the first level (`plan`'s chains at its depth), without the finishing
/// rings along the zone's boundary, which are closed.
fn first_level_zigzags(p: &Plan) -> Vec<&crate::Chain> {
    let z = p.toolpath.chains[0].points[0].z;
    p.toolpath
        .chains
        .iter()
        .filter(|c| c.points[0].z == z)
        .filter(|c| c.points.first() != c.points.last())
        .collect()
}

fn zigzag(angle: f64, stepover: f64) -> OpKind {
    OpKind::Pocket(Pocket {
        clears: None,
        stepover,
        pattern: PocketPattern::Zigzag,
        angle,
        direction: CutDirection::Climb,
        feed_modulation: false,
        rest: false,
    })
}

/// The way along a closed ring between two points on it: the shorter direction, the ring's
/// corners in between; none for a point off the ring.
#[test]
fn along_ring_takes_the_shorter_way_and_needs_both_ends_on_the_ring() {
    let sq = [
        v(0.0, 0.0),
        v(10.0, 0.0),
        v(10.0, 10.0),
        v(0.0, 10.0),
        v(0.0, 0.0),
    ];
    // One edge, either order: straight, no corner.
    assert_eq!(
        along_ring(&sq, v(2.0, 0.0), v(7.0, 0.0)),
        Some((5.0, vec![]))
    );
    assert_eq!(
        along_ring(&sq, v(7.0, 0.0), v(2.0, 0.0)),
        Some((5.0, vec![]))
    );
    // Two adjacent edges: round the corner between them.
    assert_eq!(
        along_ring(&sq, v(8.0, 0.0), v(10.0, 3.0)),
        Some((5.0, vec![v(10.0, 0.0)]))
    );
    // Across the start of the ring, the other way round.
    assert_eq!(
        along_ring(&sq, v(0.0, 2.0), v(3.0, 0.0)),
        Some((5.0, vec![v(0.0, 0.0)]))
    );
    // Opposite edges: through two corners, the shorter side.
    let (len, via) = along_ring(&sq, v(9.0, 0.0), v(9.0, 10.0)).unwrap();
    assert_eq!(len, 12.0);
    assert_eq!(via, vec![v(10.0, 0.0), v(10.0, 10.0)]);
    // A point off the ring, or a degenerate ring.
    assert_eq!(along_ring(&sq, v(5.0, 0.5), v(7.0, 0.0)), None);
    assert_eq!(along_ring(&sq[..2], v(2.0, 0.0), v(7.0, 0.0)), None);
}

/// Zigzag lines whose ends lie on one straight edge of the zone are joined along it: a
/// rectangle at any angle is one zigzag per level, not a chain per line (corpus 08 cut every
/// line on its own, each with an entry, before).
#[test]
fn zigzag_lines_join_along_a_straight_zone_edge() {
    let curves = vec![rect(0.0, 0.0, 60.0, 40.0)];
    for angle in [0.0, 30.0, 90.0] {
        let c = ctx(curves.clone());
        let p = plan(&zigzag(angle, 0.45), &c).unwrap();
        let zz = first_level_zigzags(&p);
        assert_eq!(zz.len(), 1, "angle {angle}: {} zigzags", zz.len());
        check(curves.clone(), zigzag(angle, 0.45), 1500);
    }
}

/// Around an island the straight connector would cut into it; the lines are joined along the
/// island's boundary instead, never closer to it than the tool's radius (the coverage and
/// no-gouge check), so the zone on each side of the island is one zigzag or close to it.
#[test]
fn zigzag_joins_round_an_island_follow_its_boundary() {
    let curves = vec![rect(0.0, 0.0, 70.0, 50.0), circle(35.0, 25.0, 8.0)];
    let c = ctx(curves.clone());
    let p = plan(&zigzag(30.0, 0.45), &c).unwrap();
    let zz = first_level_zigzags(&p);
    // 50 mm / 2.7 mm ≈ 25 lines, split by the island: a handful of zigzags, not 25.
    assert!(zz.len() <= 4, "{} zigzags", zz.len());
    // Every point of the zigzags is a tool radius (and the wall margin) from the island.
    for ch in &zz {
        for q in &ch.points {
            let d = (Vec2::new(q.x, q.y) - v(35.0, 25.0)).length();
            assert!(d >= 8.0 + 3.0 - 1e-6, "{q} is {d} from the island's centre");
        }
    }
    check(curves, zigzag(30.0, 0.45), 1500);
}

/// A connector along the boundary is taken only when it is short: lines on the two prongs of
/// a U are not joined round the U's bottom (the right prong is lower, so the zigzag that reaches
/// its top tries the left one), and nothing leaves the region.
#[test]
fn zigzag_never_joins_across_a_gap_by_a_long_way_round() {
    let u = poly(&[
        (0.0, 0.0),
        (60.0, 0.0),
        (60.0, 40.0),
        (40.0, 40.0),
        (40.0, 20.0),
        (20.0, 20.0),
        (20.0, 60.0),
        (0.0, 60.0),
    ]);
    let c = ctx(vec![u.clone()]);
    // The zigzag pieces before the level's passes are joined (`join`). The joined plan may hold
    // both prongs in one chain: its joins run through the bar the chain has already cut, each
    // point within the stepover of a cut move, never round the U through uncut stock.
    let region = regions_from_loops(std::slice::from_ref(&u))
        .unwrap()
        .remove(0);
    let base = centre_inset(&c, 6.0);
    let zone = region.offset(-base, OffsetLimits::default()).unwrap();
    let clearing = Clearing {
        base,
        over: 0.45 * 6.0,
        pattern: PocketPattern::Zigzag,
        angle: 0.0,
        reverse: false,
        helix_r: None,
        join: false,
    };
    let mut budget = MAX_POINTS;
    let pieces = clear(&region, &zone, &clearing, &mut budget, &c.cancel).unwrap();
    for (piece, _) in pieces.iter().filter(|(t, _)| !t.is_closed()) {
        // Near the bar a join along its top edge is barely longer than the straight connector
        // and is taken; higher up the way round is long, so no zigzag holds both prongs there
        // (a bound relative to the straight connector alone took the 80 mm way round the U
        // for a 40 mm connector).
        let upper: Vec<f64> = piece
            .pts
            .iter()
            .filter(|q| q.y > 30.0)
            .map(|q| q.x)
            .collect();
        let left = upper.iter().any(|&x| x < 20.0);
        let right = upper.iter().any(|&x| x > 40.0);
        assert!(!(left && right), "a zigzag on both prongs");
    }
    check(vec![u], zigzag(0.0, 0.45), 1500);
}

mod cleared;

/// The point a link leaves its chain at and the points of its way across at the level's depth,
/// with that depth and the next chain's first point.
fn link_across(p: &Plan, l: &Link) -> (f64, Vec2, Vec2, Vec3) {
    let c = &p.toolpath.chains[l.after];
    let end = *c.points.last().unwrap();
    let next = p.toolpath.chains[l.after + 1].points[0];
    (end.z, v(end.x, end.y), v(next.x, next.y), next)
}

/// Under `keep_down` a pocket links the levels of a region: after each level's last chain, across
/// at that level's depth inside the zone, then down onto the next level's first point. Without
/// it, none.
#[test]
fn keep_down_links_join_the_levels_of_a_region() {
    let curves = vec![rect(0.0, 0.0, 40.0, 30.0)];
    let mut c = ctx(curves.clone());
    c.heights.bottom = Some(-6.0);
    c.heights.step_down = Some(2.0);
    assert!(
        plan(&pocket(PocketPattern::Offset, 0.4), &c)
            .unwrap()
            .toolpath
            .links
            .is_empty()
    );
    c.keep_down = true;
    let p = plan(&pocket(PocketPattern::Offset, 0.4), &c).unwrap();
    assert_eq!(p.toolpath.links.len(), 2);
    let walls = edges(&regions_from_loops(&curves).unwrap()[0]);
    for l in &p.toolpath.links {
        let (z, from, to, next) = link_across(&p, l);
        assert!(next.z < z - 1.0);
        assert_eq!(*l.points.last().unwrap(), next);
        assert!(
            l.points
                .iter()
                .rev()
                .skip(1)
                .all(|q| (q.z - z).abs() < 1e-12)
        );
        for k in 0..=50 {
            let q = from + (to - from) * (k as f64 / 50.0);
            assert!(dist(&walls, q) >= 3.0 - 1e-6, "{q:?}");
        }
    }
}

/// The links of pockets with islands, narrow necks and several zones, offset and zigzag: every
/// one goes down a level (none joins two chains of one level, between which a zigzag leaves a
/// strip uncut) and keeps the tool a radius off every wall and island on its way across.
#[test]
fn keep_down_links_stay_off_islands_and_out_of_uncut_strips() {
    let mut linked = 0;
    for curves in shapes() {
        let walls: Vec<(Vec2, Vec2)> = regions_from_loops(&curves)
            .unwrap()
            .iter()
            .flat_map(edges)
            .collect();
        for kind in [pocket(PocketPattern::Offset, 0.4), zigzag(30.0, 0.4)] {
            let mut c = ctx(curves.clone());
            c.heights.bottom = Some(-6.0);
            c.heights.step_down = Some(2.0);
            c.keep_down = true;
            let Ok(p) = plan(&kind, &c) else { continue };
            for l in &p.toolpath.links {
                let (z, from, to, next) = link_across(&p, l);
                assert!(next.z < z - 1e-9);
                for k in 0..=50 {
                    let q = from + (to - from) * (k as f64 / 50.0);
                    assert!(dist(&walls, q) >= 3.0 - 1e-6, "{q:?}");
                }
                linked += 1;
            }
        }
    }
    assert!(linked > 0);
}

/// The way across must stay in the area a level left cut: not across an island, not out past a
/// wall.
#[test]
fn a_keep_down_link_never_crosses_an_island_or_a_wall() {
    let zone =
        regions_from_loops(&[rect(0.0, 0.0, 40.0, 30.0), rect(15.0, 10.0, 25.0, 20.0)]).unwrap();
    let mut budget = MAX_POINTS;
    let area = Area::new(&zone, &mut budget).unwrap();
    assert!(area.holds(v(2.0, 2.0), v(38.0, 5.0)));
    assert!(
        !area.holds(v(10.0, 15.0), v(30.0, 15.0)),
        "across the island"
    );
    assert!(!area.holds(v(2.0, 2.0), v(45.0, 5.0)), "out past a wall");
    assert!(
        !area.holds(v(17.0, 12.0), v(23.0, 18.0)),
        "inside the island"
    );
}

/// A clearing pocket (D79) takes its regions, floor and allowance from the V-carving it serves
/// (the engine resolves `clears`): one that reaches the strategy unresolved is refused at the
/// link, never planned from its own values (golden rule 2).
#[test]
fn an_unresolved_clears_link_is_refused_at_the_link() {
    let c = ctx(vec![rect(0.0, 0.0, 40.0, 30.0)]);
    let kind = OpKind::Pocket(Pocket {
        clears: Some("carve".into()),
        ..Pocket::default()
    });
    let e = plan(&kind, &c).unwrap_err();
    assert_eq!(
        (e.code, e.pointer.as_str()),
        (
            crate::code::UNSUPPORTED,
            format!("{}/kind/pocket/clears", c.op_pointer).as_str()
        )
    );
}

/// A level's pieces and finishing rings continue one chain where the way between them runs
/// through what the chain has cut (`join`): round an island, a zigzag needs one entry for each
/// of its two pieces (corpus 08 entered 4 times a level before, each with a helix; the
/// finishing rings follow the last piece), an offset pocket one for each of its two spirals
/// (each starts in uncut stock, on either side of the island) and one for each of the two small
/// rings at the deepest places beside them: they lie exactly one stepover (2.7 mm) from the
/// spirals' rings, and miss the join only by the chord tolerance taken off arcs, so what counts
/// as cut is never more than what was cut. Both still clear everything without a gouge.
#[test]
fn a_level_round_an_island_needs_an_entry_per_piece() {
    let curves = vec![rect(0.0, 0.0, 70.0, 50.0), circle(35.0, 25.0, 8.0)];
    for (kind, per_level) in [
        (zigzag(30.0, 0.45), 2),
        (pocket(PocketPattern::Offset, 0.45), 4),
    ] {
        let mut c = ctx(curves.clone());
        c.helix_r = Some(2.0);
        let p = plan(&kind, &c).unwrap();
        let mut levels: Vec<f64> = p.toolpath.chains.iter().map(|c| c.points[0].z).collect();
        levels.dedup();
        assert_eq!(
            p.toolpath.chains.len(),
            per_level * levels.len(),
            "{kind:?}"
        );
        check_in(c, curves.clone(), kind, 1500);
    }
}

/// The joins' work grows with the passes' length, not with its square per segment (rule 3):
/// a 200 mm square at a fine stepover plans at 45° about as fast as at 0°, where every
/// diagonal line would otherwise be filed under each cell of its bounding box.
#[test]
#[allow(clippy::disallowed_methods)] // A timing measurement, not an output path (§10).
fn joins_at_a_fine_stepover_cost_the_same_at_any_angle() {
    let curves = vec![rect(0.0, 0.0, 200.0, 200.0)];
    let mut c = ctx(curves);
    c.heights.step_down = Some(10.0);
    let mut took = Vec::new();
    for angle in [0.0, 45.0] {
        let t = std::time::Instant::now();
        let p = plan(&zigzag(angle, 0.025), &c).unwrap();
        took.push(t.elapsed().as_secs_f64());
        assert!(!p.toolpath.chains.is_empty());
    }
    eprintln!("0°: {:.2} s, 45°: {:.2} s", took[0], took[1]);
    assert!(took[1] < 5.0 * took[0].max(0.2), "{took:?}");
}
