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
        safe_z: 5.0,
        planar: Some(curves),
        solid: None,
        select: Selection::All,
        wants_leads: false,
        helix_r: None,
        material: None,
    }
}

fn pocket(pattern: PocketPattern, stepover: f64) -> OpKind {
    OpKind::Pocket(Pocket {
        stepover,
        pattern,
        angle: 0.0,
        direction: CutDirection::Climb,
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
    let r = 3.0;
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
        if !region.contains(q) {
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

#[test]
fn zigzag_pockets_cover_and_never_gouge() {
    for curves in shapes() {
        for (stepover, angle) in [(0.4, 0.0), (0.6, 30.0)] {
            let k = OpKind::Pocket(Pocket {
                stepover,
                pattern: PocketPattern::Zigzag,
                angle,
                direction: CutDirection::Climb,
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
        stepover: 0.4,
        pattern: PocketPattern::Offset,
        angle: 0.0,
        direction: CutDirection::Conventional,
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
            stepover: 0.5,
            pattern: PocketPattern::Zigzag,
            angle: 30.0,
            direction: CutDirection::Climb,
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
