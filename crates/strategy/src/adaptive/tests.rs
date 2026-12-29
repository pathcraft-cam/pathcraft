use super::*;
use crate::engagement;
use pathcraft_geom::Aabb3;
use pathcraft_geom::Polyline;
use pathcraft_geom::Vertex;
use pathcraft_job::Heights;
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

fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Polyline {
    poly(&[(x0, y0), (x1, y0), (x1, y1), (x0, y1)])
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
            bottom: Some(-1.5),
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

/// What cutting a plan's chains does, measured apart from the planner: every chain of the
/// first level is cut move by move on the level's material (`engagement::along_removing`; a
/// chain of one point is a plunge and takes out the tool's disc).
struct Cut {
    /// The largest engagement of a level move, degrees, and where.
    max_deg: f64,
    max_at: Vec2,
    /// The material after the level.
    after: Vec<Region>,
    /// The length of the level's moves (mm) and their time at a cut feed of 1 mm per unit.
    length: f64,
    time: f64,
    plunges: usize,
}

/// `material` less what the tool sweeps along `s`: the exact band.
fn remove(material: &[Region], s: &Segment, r: f64) -> Vec<Region> {
    engagement::remove_swept(material, s, r)
        .unwrap_or_else(|e| panic!("the band of {s:?} cannot be removed: {e}"))
}

fn cut_first_level(c: &Context, plan: &Plan, spacing: f64) -> Cut {
    let z = plan.toolpath.chains[0].points[0].z;
    let r = c.tool.effective_diameter() / 2.0;
    let regions = planar::selected_regions(c, &c.select).unwrap();
    let mut material = Vec::new();
    for region in &regions {
        material.extend(pocket::material_at(c, plan.toolpath.axis, region, z, "/t").unwrap());
    }
    let sampling = Sampling {
        spacing,
        max_samples: 10_000_000,
    };
    let mut cut = Cut {
        max_deg: 0.0,
        max_at: Vec2::ZERO,
        after: Vec::new(),
        length: 0.0,
        time: 0.0,
        plunges: 0,
    };
    for chain in plan.toolpath.chains.iter().filter(|c| c.points[0].z == z) {
        assert!(chain.bends_fit() && chain.feed_scale_fits());
        if chain.points.len() == 1 {
            let p = chain.points[0].xy();
            let here = Segment {
                a: p,
                b: p,
                bulge: 0.0,
            };
            material = remove(&material, &here, r);
            cut.plunges += 1;
            continue;
        }
        let moves = engagement::chain_moves(chain, plan.toolpath.axis).unwrap();
        for s in &moves {
            let profile =
                engagement::along(&material, std::slice::from_ref(s), r, sampling).unwrap();
            if let Some(i) = profile.max_at
                && profile.max.to_degrees() > cut.max_deg
            {
                cut.max_deg = profile.max.to_degrees();
                cut.max_at = profile.samples[i].centre;
            }
            material = remove(&material, s, r);
        }
        for (k, s) in moves.iter().enumerate() {
            cut.length += s.length();
            cut.time += s.length() / chain.feed_scale(k);
        }
    }
    cut.after = material;
    cut
}

/// Length and time (at a cut feed of 1) of the first level of a plan.
fn length_time(plan: &Plan) -> (f64, f64) {
    let z = plan.toolpath.chains[0].points[0].z;
    let (mut len, mut time) = (0.0, 0.0);
    for chain in plan.toolpath.chains.iter().filter(|c| c.points[0].z == z) {
        let moves = engagement::chain_moves(chain, plan.toolpath.axis).unwrap();
        for (k, s) in moves.iter().enumerate() {
            len += s.length();
            time += s.length() / chain.feed_scale(k);
        }
    }
    (len, time)
}

/// Offset pocketing of `c` at `stepover`, with feed modulation.
fn offset_pocket(c: &Context, stepover: f64) -> Result<Plan, StrategyError> {
    crate::plan(
        &pathcraft_job::OpKind::Pocket(pathcraft_job::Pocket {
            clears: None,
            stepover,
            pattern: pathcraft_job::PocketPattern::Offset,
            angle: 0.0,
            direction: CutDirection::Climb,
            feed_modulation: true,
            rest: false,
        }),
        c,
    )
}

/// The spacing (mm) of the tests' own engagement samples: a third of the plan's for the 6 mm
/// tool (0.094 mm), so the tests also see between the plan's samples.
const CHECK_SPACING: f64 = 0.03;

fn star(cx: f64, cy: f64, outer: f64, inner: f64) -> Polyline {
    let pts: Vec<(f64, f64)> = (0..10)
        .map(|k| {
            let r = if k % 2 == 0 { outer } else { inner };
            let a = m::PI / 2.0 + m::PI * k as f64 / 5.0;
            (cx + r * m::cos(a), cy + r * m::sin(a))
        })
        .collect();
    poly(&pts)
}

/// The synthetic pockets of the tests, by name.
fn shape(name: &str) -> Context {
    match name {
        "rectangle" => ctx(vec![rect(0.0, 0.0, 40.0, 30.0)]),
        // Open on the left: the region runs 8 mm past the stock's edge at x = 0.
        "open" => {
            let mut c = ctx(vec![rect(-8.0, 10.0, 30.0, 34.0)]);
            c.stock.min.x = 0.0;
            c
        }
        // 5 mm of room for the 6 mm tool's centre across the slot.
        "slot" => ctx(vec![rect(0.0, 0.0, 40.0, 11.0)]),
        // Corners of 32°, 39° and 109°.
        "sharp" => ctx(vec![poly(&[(0.0, 0.0), (45.0, 0.0), (10.0, 28.0)])]),
        "island" => ctx(vec![
            rect(0.0, 0.0, 44.0, 34.0),
            rect(16.0, 11.0, 28.0, 23.0),
        ]),
        // A pocket around an island that holds a pocket of its own.
        "nested" => ctx(vec![
            rect(0.0, 0.0, 50.0, 40.0),
            rect(11.0, 9.0, 39.0, 31.0),
            rect(16.0, 13.0, 34.0, 27.0),
        ]),
        "star" => ctx(vec![star(30.0, 30.0, 26.0, 12.0)]),
        _ => panic!("no shape {name}"),
    }
}

const SHAPES: [&str; 7] = [
    "rectangle",
    "open",
    "slot",
    "sharp",
    "island",
    "nested",
    "star",
];

/// The boundaries of `r` as segments, through a fine linearisation.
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

/// What a shape's plan measures to.
struct Measured {
    plan: Plan,
    report: Report,
    cut: Cut,
}

/// Plans `name` with `a` and checks what every shape must hold: the engagement of every level
/// move within the target, the path inside the region less the tool radius, and nothing left
/// but what the tool cannot reach and what the plan reports.
fn check(name: &str, a: &Adaptive) -> Measured {
    let c = shape(name);
    let (plan, report) = plan_with_report(a, &c).unwrap_or_else(|e| panic!("{name}: {e:?}"));
    let r = c.tool.effective_diameter() / 2.0;
    let regions = planar::selected_regions(&c, &c.select).unwrap();

    // 1. The engagement, measured apart from the planner on the material each move meets. The
    // plan keeps its own samples PLAN_MARGIN_DEG below the target; these finer samples must
    // stay within the target itself.
    let cut = cut_first_level(&c, &plan, CHECK_SPACING);
    assert!(
        cut.max_deg <= a.target_engagement_deg,
        "{name}: {:.2}° at {} is over the target {}°",
        cut.max_deg,
        cut.max_at,
        a.target_engagement_deg
    );
    assert!(
        report.max_engagement_deg <= a.target_engagement_deg - PLAN_MARGIN_DEG + 1e-9,
        "{name}: planned with {:.2}°",
        report.max_engagement_deg
    );

    // 2. The tool centre stays in the region, at least the tool radius from its edges.
    let all: Vec<(Vec2, Vec2)> = regions.iter().flat_map(edges).collect();
    for chain in &plan.toolpath.chains {
        for p in crate::dense(chain) {
            let p = p.xy();
            assert!(regions.iter().any(|g| g.contains(p)), "{name}: {p} outside");
            let room = all
                .iter()
                .map(|&(a, b)| seg_dist(p, a, b))
                .fold(f64::INFINITY, f64::min);
            assert!(room >= r + 5e-4, "{name}: {p} is {room} from the edge");
        }
    }

    // 3. What is left of the level's material: what no tool of this radius reaches (the
    // regions less their openings), the corners and the pieces the plan reports, and no more
    // than the band of the wall margin and the reach's inset along the walls besides.
    let unreachable: f64 = regions
        .iter()
        .map(|g| {
            let open = rest::opening(std::slice::from_ref(g), r).unwrap();
            g.area() - open.iter().map(Region::area).sum::<f64>()
        })
        .sum();
    let reported: f64 = report.left.iter().map(|l| l.area).sum::<f64>()
        + report.corners.iter().map(|c| c.2).sum::<f64>();
    let perimeter: f64 = all.iter().map(|&(a, b)| (b - a).length()).sum();
    let left: f64 = cut.after.iter().map(Region::area).sum();
    assert!(
        left <= unreachable + reported + 0.02 * perimeter + 0.5,
        "{name}: {left:.2} mm² left, {unreachable:.2} unreachable, {reported:.2} reported"
    );
    Measured { plan, report, cut }
}

fn defaults() -> Adaptive {
    Adaptive::for_tool(6.0)
}

/// D71 and requirement 4: on every test shape no level move passes the target, measured with
/// `engagement` on the material the moves before it left; so no full-width slot either. The
/// shapes with room everywhere are cleared but for their corners.
#[test]
fn the_engagement_stays_within_the_target_on_every_shape() {
    let runs = par::map(&SHAPES, |name| (*name, check(name, &defaults())));
    for (name, m) in &runs {
        let (len, time) = length_time(&m.plan);
        let c = shape(name);
        // Offset pocketing of the same shape at the same stepover, with feed modulation: as it
        // is planned (one feed per move), and with its moves cut in parts of a quarter of the
        // tool radius, which is what the adaptive plan's moves are (`split`).
        let stepover = defaults().stepover;
        let offset = offset_pocket(&c, stepover).unwrap();
        let (pl, pt) = length_time(&offset);
        let parts = time_in_parts(&c, &offset, stepover, 0.75);
        assert!(
            len < 2.7 * pl && time < 1.9 * pt,
            "{name}: {len:.0} mm in {time:.0} against {pl:.0} mm in {pt:.0} of offset pocketing"
        );
        eprintln!(
            "{name}: max {:.2}° at {} (planned {:.2}°), {} loops, {} plunges, \
             {} chains, path {len:.0} mm, time {time:.0}; offset pocket {pl:.0} mm, {pt:.0} \
             (in parts {parts:.0}); left {}, corners {}",
            m.cut.max_deg,
            m.cut.max_at,
            m.report.max_engagement_deg,
            m.report.loops,
            m.report.plunges,
            m.plan.toolpath.chains.len(),
            m.report.left.len(),
            m.report.corners.len(),
        );
        assert!(m.cut.max_deg < 170.0, "{name}: a slot");
        assert_eq!(m.cut.plunges, m.report.plunges, "{name}");
    }
    for (name, m) in &runs {
        {
            assert!(m.report.left.is_empty(), "{name}: {:?}", m.report.left);
        }
    }
}

/// The promise holds for smaller loops too: circles of 0.5 to 1.5 mm with the 6 mm tool on the
/// nested, sharp and rectangular pockets, measured apart from the planner at `CHECK_SPACING`.
/// With circles of 0.75 mm the nested pocket's pass along the island's left wall meets the
/// scallops of the groove round the island's corner after a bow: its engagement rose by 8° to
/// 15° per plan sample spacing into a drop where the tool's edge passes the scallops, and the
/// plan's samples on either side of the peak read 87.8° where it reaches 94.0° (95.5° with
/// circles of 0.5 mm). Gaps like that get samples of their own (`walk::gap_peak`).
#[test]
fn the_engagement_stays_within_the_target_with_small_loops() {
    let runs: Vec<(f64, &str)> = [0.5, 0.75, 1.0, 1.5]
        .into_iter()
        .flat_map(|r| ["nested", "sharp", "rectangle"].map(|name| (r, name)))
        .collect();
    let measured = par::map(&runs, |&(r, name)| {
        let a = Adaptive {
            loop_radius: r,
            ..defaults()
        };
        check(name, &a)
    });
    for ((r, name), m) in runs.iter().zip(&measured) {
        let (len, time) = length_time(&m.plan);
        let moves: usize = m
            .plan
            .toolpath
            .chains
            .iter()
            .map(|c| c.points.len().saturating_sub(1))
            .sum();
        eprintln!(
            "loop radius {r}, {name}: max {:.2}° at {} (planned {:.2}°), {} loops, {moves} \
             moves, path {len:.0} mm, time {time:.0}",
            m.cut.max_deg, m.cut.max_at, m.report.max_engagement_deg, m.report.loops,
        );
    }
}

/// What two samples bound between them: the slope before carried on, the slope after carried
/// back, and nothing across a vertex (two samples at one length).
#[test]
fn a_gap_is_bounded_by_the_slopes_beside_it() {
    let at = |distance: f64, deg: f64| engagement::Sample {
        move_index: 0,
        t: 0.0,
        distance,
        centre: Vec2::ZERO,
        direction: v(1.0, 0.0),
        engagement: engagement::Engagement {
            angle: deg.to_radians(),
            arcs: Vec::new(),
        },
    };
    let peak = |s: &[engagement::Sample], j: usize| walk::gap_peak(s, j).to_degrees();
    // A rise of 40° per sample into a fall of 32°: the peak may reach 90° between 50° and 52°.
    let s = [at(0.0, 10.0), at(1.0, 50.0), at(2.0, 52.0), at(3.0, 20.0)];
    assert!((peak(&s, 1) - 90.0).abs() < 1e-9, "{}", peak(&s, 1));
    // At the ends only the side with a neighbour counts, and a slope the wrong way none.
    assert!((peak(&s, 0) - 50.0).abs() < 1e-9, "{}", peak(&s, 0));
    assert!((peak(&s, 2) - 54.0).abs() < 1e-9, "{}", peak(&s, 2));
    // Two samples at one vertex bound nothing, and neither carries a slope across it.
    let s = [at(0.0, 10.0), at(1.0, 50.0), at(1.0, 30.0), at(2.0, 31.0)];
    assert_eq!(peak(&s, 1), 0.0);
    assert!((peak(&s, 2) - 31.0).abs() < 1e-9, "{}", peak(&s, 2));
    assert_eq!(peak(&s, 3), 0.0);
}

/// Why no entry of this strategy is a ramp or a helix (D71): a tool that came down into
/// material stands in its own footprint, and whichever way it then moves at that level, its
/// whole front half meets material. Two footprints side by side leave only two cusps between
/// them.
#[test]
fn a_level_move_from_a_single_footprint_reads_a_slot() {
    let block = Region::new(rect(0.0, 0.0, 30.0, 30.0), vec![]).unwrap();
    let r = 3.0;
    let at = v(15.0, 15.0);
    let one = pathcraft_geom::difference(
        &[block],
        &[path::disc(at, r).unwrap()],
        OffsetLimits::default(),
    )
    .unwrap();
    for k in 0..12 {
        let a = m::PI * k as f64 / 6.0;
        let e = engagement::engagement(&one, at, v(m::cos(a), m::sin(a)), r).unwrap();
        assert!((e.angle - m::PI).abs() < 1e-6, "{k}: {}", e.angle);
    }
    // The second plunge, a gap away: the move between the two holes cuts the cusps only.
    for target in [30.0_f64, 60.0, 90.0, 120.0] {
        let limit = (target - PLAN_MARGIN_DEG).to_radians();
        let gap = pair_gap(r, limit);
        let two = pathcraft_geom::difference(
            &one,
            &[path::disc(at + v(gap, 0.0), r).unwrap()],
            OffsetLimits::default(),
        )
        .unwrap();
        // The chain runs from the second hole towards the first as far as the middle (the
        // walk loops from there): 2·arcsin(g / 2R) at the start, less after it.
        let half = Segment {
            a: at + v(gap, 0.0),
            b: at + v(0.5 * gap, 0.0),
            bulge: 0.0,
        };
        let sampling = Sampling {
            spacing: 0.01,
            max_samples: 100_000,
        };
        let p = engagement::along(&two, &[half], r, sampling).unwrap();
        let x = gap / (2.0 * r);
        let want = 2.0 * m::atan2(x, (1.0 - x * x).sqrt());
        assert!((p.max - want).abs() < 1e-6, "{target}: {} vs {want}", p.max);
        assert!(p.max < 0.85 * limit, "{target}");
        assert_eq!(p.max_at, Some(0));
        // At the far end the tool would stand at the end of a slot again.
        let whole = Segment {
            a: at + v(gap, 0.0),
            b: at,
            bulge: 0.0,
        };
        let p = engagement::along(&two, &[whole], r, sampling).unwrap();
        assert!((p.max - m::PI).abs() < 1e-6);
    }
}

/// The entries: closed material gets two plunges (chains of one point, which linking always
/// plunges) and a chain that starts in the second hole; no chain that moves asks linking to
/// bring it down through material, so no ramp or helix is ever linked. An open side is entered
/// from outside the stock without a plunge.
#[test]
fn closed_material_is_entered_by_two_plunges_and_an_open_side_from_outside() {
    let a = defaults();
    let closed = shape("rectangle");
    let (planned, report) = plan_with_report(&a, &closed).unwrap();
    let chains = &planned.toolpath.chains;
    assert_eq!(report.plunges, 2);
    assert!(chains[0].points.len() == 1 && chains[0].enters_material);
    assert!(chains[1].points.len() == 1 && chains[1].enters_material);
    assert!(chains[2].points.len() > 2 && !chains[2].enters_material);
    assert_eq!(chains[2].points[0], chains[1].points[0]);
    let gap = (chains[0].points[0] - chains[1].points[0]).length();
    let limit = (a.target_engagement_deg - PLAN_MARGIN_DEG).to_radians();
    assert!((gap - pair_gap(3.0, limit)).abs() < 1e-9, "{gap}");
    for c in chains {
        assert_eq!(c.enters_material, c.points.len() == 1);
        assert_eq!(c.entry_room, 0.0);
    }
    // A tool that cannot plunge has no way into closed material.
    let mut no_plunge = closed.clone();
    no_plunge.tool.center_cutting = false;
    no_plunge.tool.max_ramp_angle = Some(3.0);
    let e = plan(&a, &no_plunge).unwrap_err();
    assert_eq!(e.code, code::INVALID_VALUE);
    assert_eq!(e.pointer, "/setups/0/operations/0/tool");
    assert!(e.message.contains("cannot plunge"), "{}", e.message);

    // Open on the left: the chain starts with the whole tool outside the stock.
    for c in [shape("open"), {
        let mut c = shape("open");
        c.tool.center_cutting = false;
        c
    }] {
        let (plan, report) = plan_with_report(&a, &c).unwrap();
        assert_eq!(report.plunges, 0);
        let first = &plan.toolpath.chains[0];
        assert!(plan.toolpath.chains.iter().all(|c| !c.enters_material));
        assert!(
            first.points[0].x <= c.stock.min.x - 3.0 + 1e-6,
            "{}",
            first.points[0]
        );
    }
}

/// The depth levels are pocket's: equal steps down to the bottom, each level the same plan at
/// its height, entered above the floor the level before left.
#[test]
fn levels_step_down_like_a_pocket() {
    let mut c = shape("rectangle");
    c.heights.bottom = Some(-4.0);
    c.heights.step_down = Some(1.5);
    let (plan, report) = plan_with_report(&defaults(), &c).unwrap();
    let mut zs: Vec<f64> = plan.toolpath.chains.iter().map(|c| c.points[0].z).collect();
    zs.dedup();
    assert_eq!(zs.len(), 3);
    assert!((zs[0] + 4.0 / 3.0).abs() < 1e-12 && (zs[1] + 8.0 / 3.0).abs() < 1e-12);
    assert_eq!(zs[2], -4.0);
    assert_eq!(report.plunges, 6);
    let level = |z: f64| -> Vec<&Chain> {
        plan.toolpath
            .chains
            .iter()
            .filter(|c| c.points[0].z == z)
            .collect()
    };
    let first = level(zs[0]);
    for (k, &z) in zs.iter().enumerate() {
        let chains = level(z);
        assert_eq!(chains.len(), first.len());
        for (a, b) in chains.iter().zip(&first) {
            assert!(a.points.iter().all(|p| p.z == z));
            assert_eq!(a.points.len(), b.points.len());
            assert!(
                a.points
                    .iter()
                    .zip(&b.points)
                    .all(|(p, q)| p.xy() == q.xy())
            );
            assert_eq!(a.material_top, if k == 0 { 0.0 } else { zs[k - 1] });
            assert_eq!(a.group, 0);
        }
    }
    // A top above the stock: the levels in air have nothing to cut and get no chains.
    c.heights.top = Some(3.0);
    c.heights.bottom = Some(-1.5);
    let plan = plan_with_report(&defaults(), &c).unwrap().0;
    assert!(plan.toolpath.chains.iter().all(|c| c.points[0].z < 0.0));
}

/// Pateloup's smoothing: every pass is tangent-continuous, has no corner tighter than its
/// radius towards the inside, and lies in the zone (the region less the tool radius and the
/// wall margin).
#[test]
fn the_passes_are_smooth_and_stay_in_the_zone() {
    for name in ["rectangle", "sharp", "island", "star"] {
        let c = shape(name);
        let regions = planar::selected_regions(&c, &c.select).unwrap();
        let base = pocket::centre_inset(&c, 6.0);
        let layout = rings::Layout {
            base,
            over: 1.2,
            wall_radius: 0.3,
            inner_radius: 3.0,
            reverse: false,
        };
        for region in &regions {
            let zone = Zone::new(&region.offset(-base, OffsetLimits::default()).unwrap());
            let passes = rings::passes(region, &layout, &Cancel::never()).unwrap();
            assert!(passes.rings.len() > 3 && !passes.walls.is_empty(), "{name}");
            for (k, level) in passes.rings.iter().enumerate() {
                for route in level {
                    let n = route.pieces.len();
                    for (i, piece) in route.pieces.iter().enumerate() {
                        let next = &route.pieces[(i + 1) % n];
                        // Tangent-continuous: the directions at a joint agree within 0.1°.
                        let turn = piece.dir(1.0).cross(next.dir(0.0)).abs();
                        assert!(turn < 2e-3, "{name} pass {k}: a kink of {turn} rad");
                        assert!((piece.seg.b - next.seg.a).length() < 1e-9);
                        // No turn towards the inside (counter-clockwise) tighter than the
                        // pass's radius.
                        if piece.seg.bulge > 0.0 {
                            let least = if k == 0 { 0.3 } else { 0.3_f64.min(3.0) };
                            let radius = piece.radius().unwrap();
                            assert!(radius >= least - 1e-6, "{name} pass {k}: radius {radius}");
                        }
                        for t in [0.0, 0.25, 0.5, 0.75] {
                            let room = zone.room(piece.point(t));
                            assert!(room >= -1e-6, "{name} pass {k}: {room} outside the zone");
                        }
                    }
                }
            }
        }
    }
    // A loop leaves and rejoins the pass along the pass's own direction.
    let (centre, arcs) = path::circle(v(2.0, 1.0), v(0.6, 0.8), 1.0, 1.5);
    assert!((centre - v(2.0 - 1.2, 1.0 + 0.9)).length() < 1e-12);
    let first = path::Piece::new(arcs[0]).unwrap();
    let last = path::Piece::new(arcs[3]).unwrap();
    assert!((first.dir(0.0) - v(0.6, 0.8)).length() < 1e-9);
    assert!((last.dir(1.0) - v(0.6, 0.8)).length() < 1e-9);
    assert_eq!(arcs[0].a, arcs[3].b);
    for (i, a) in arcs.iter().enumerate() {
        assert!((path::Piece::new(*a).unwrap().radius().unwrap() - 1.5).abs() < 1e-12);
        assert_eq!(a.b, arcs[(i + 1) % 4].a);
    }
}

/// Within a chain the path turns without a kink wherever it cuts: along the passes and round
/// the loops. Kinks are only where a link meets a lead or a pass.
#[test]
fn a_chain_is_tangent_continuous_along_passes_and_loops() {
    let c = shape("rectangle");
    let plan = super::plan(&defaults(), &c).unwrap();
    let mut joints = 0usize;
    let mut kinks = 0usize;
    for chain in &plan.toolpath.chains {
        let moves = engagement::chain_moves(chain, plan.toolpath.axis).unwrap();
        for w in moves.windows(2) {
            let (Some(a), Some(b)) = (path::Piece::new(w[0]), path::Piece::new(w[1])) else {
                continue;
            };
            joints += 1;
            if a.dir(1.0).cross(b.dir(0.0)).abs() > 2e-3 || a.dir(1.0).dot(b.dir(0.0)) < 0.0 {
                kinks += 1;
            }
        }
    }
    // One or two per pass (the link to the lead arc, or a straight link's end).
    assert!(
        joints > 300 && kinks <= 2 * 12,
        "{kinks} kinks in {joints} joints"
    );
}

#[test]
fn the_plan_is_the_same_on_any_number_of_threads() {
    let mut c = shape("nested");
    c.heights.bottom = Some(-3.0);
    c.heights.step_down = Some(1.5);
    let a = defaults();
    let planned = par::testing::same_on_any_threads(|| plan(&a, &c)).unwrap();
    assert!(planned.toolpath.chains.iter().any(|c| c.group == 1));
    // And the same again: nothing depends on what ran before.
    assert!(plan(&a, &c).unwrap() == planned);
}

#[test]
fn a_cancelled_plan_stops_at_its_next_checkpoint() {
    let c = ctx(vec![rect(0.0, 0.0, 24.0, 18.0)]);
    let a = defaults();
    let n = par::testing::cancels_where_counted(&c, |c| plan(&a, c));
    assert!(n > 100, "{n} checkpoints");
    let inside = par::testing::cancels_inside(
        &c,
        &["adaptive/walk.rs", "adaptive/rings.rs", "adaptive/mod.rs"],
        |c| plan(&a, c),
    );
    for file in ["adaptive/walk.rs", "adaptive/rings.rs", "adaptive/mod.rs"] {
        assert!(
            inside.iter().any(|p| p.contains(file)),
            "no checkpoint in {file}"
        );
    }
}

/// Parameters are hostile (golden rule 3): every number that is not finite or out of its
/// range is an error at its field, never a panic or a path.
#[test]
fn hostile_parameters_are_errors() {
    let c = shape("rectangle");
    let at = |field: &str| format!("/setups/0/operations/0/kind/adaptive/{field}");
    let bad = [
        f64::NAN,
        f64::INFINITY,
        f64::NEG_INFINITY,
        -1.0,
        0.0,
        1e300,
        -0.0,
    ];
    type Set = fn(&mut Adaptive, f64);
    let fields: [(&str, Set); 5] = [
        ("target_engagement_deg", |a, x| a.target_engagement_deg = x),
        ("stepover", |a, x| a.stepover = x),
        ("corner_radius", |a, x| a.corner_radius = x),
        ("loop_radius", |a, x| a.loop_radius = x),
        ("smoothing_radius", |a, x| a.smoothing_radius = x),
    ];
    for (field, set) in fields {
        for x in bad {
            // A smoothing radius of 0 is allowed (the corner radius is used), and a huge one
            // is the tool radius.
            if field == "smoothing_radius" && (x == 0.0 || x == 1e300) {
                continue;
            }
            let mut a = defaults();
            set(&mut a, x);
            let e = plan(&a, &c).unwrap_err();
            assert_eq!(e.code, code::INVALID_VALUE, "{field} = {x}: {e:?}");
            assert_eq!(e.pointer, at(field), "{field} = {x}");
        }
    }
    let with = |f: fn(&mut Adaptive)| {
        let mut a = defaults();
        f(&mut a);
        plan(&a, &c)
    };
    // Out of range.
    for e in [
        with(|a| a.target_engagement_deg = 9.0),
        with(|a| a.target_engagement_deg = 181.0),
        with(|a| a.stepover = 0.51),
        with(|a| a.corner_radius = 0.1),
        with(|a| a.corner_radius = 3.01),
        with(|a| a.loop_radius = 3.01),
    ] {
        assert_eq!(e.unwrap_err().code, code::INVALID_VALUE);
    }
    // A stepover whose straight pass does not fit under the target names the largest that does.
    let e = with(|a| {
        a.target_engagement_deg = 50.0;
        a.stepover = 0.2;
    })
    .unwrap_err();
    assert_eq!(e.pointer, at("stepover"));
    assert!(e.message.contains("at most 0.165"), "{}", e.message);

    // Heights: no bottom, a bottom that is not a number or above the top, more levels than
    // the cap, a pocket deeper than the flutes.
    let heights = |f: fn(&mut Heights)| {
        let mut c = c.clone();
        f(&mut c.heights);
        plan(&defaults(), &c).unwrap_err()
    };
    assert_eq!(
        heights(|h| h.bottom = None).pointer,
        "/setups/0/operations/0/heights/bottom"
    );
    assert_eq!(
        heights(|h| h.bottom = Some(f64::NAN)).code,
        code::INVALID_VALUE
    );
    assert_eq!(heights(|h| h.bottom = Some(1.0)).code, code::INVALID_VALUE);
    assert_eq!(
        heights(|h| h.top = Some(f64::INFINITY)).code,
        code::INVALID_VALUE
    );
    assert_eq!(
        heights(|h| h.bottom = Some(-30.0)).code,
        code::INVALID_VALUE
    );
    for (step, code) in [
        (1e-9, code::TOO_LARGE),
        (0.0, code::INVALID_VALUE),
        (-1.0, code::INVALID_VALUE),
        (f64::NAN, code::INVALID_VALUE),
        (f64::INFINITY, code::INVALID_VALUE),
    ] {
        let mut c = c.clone();
        c.heights.step_down = Some(step);
        let e = plan(&defaults(), &c).unwrap_err();
        assert_eq!(e.code, code, "step_down {step}");
        assert_eq!(e.pointer, "/setups/0/operations/0/heights/step_down");
    }
    // The tool and its axis.
    let mut ball = c.clone();
    ball.tool.cutter = Cutter::Ball { d: 6.0 };
    assert_eq!(
        plan(&defaults(), &ball).unwrap_err().code,
        code::UNSUPPORTED
    );
    let mut tilted = c.clone();
    tilted.tool_axis = ToolAxis::Fixed([1.0, 0.0, 0.0]);
    assert_eq!(
        plan(&defaults(), &tilted).unwrap_err().code,
        code::UNSUPPORTED_AXIS_MODE
    );
    // A drawing with nothing to select, and no drawing.
    let mut none = c.clone();
    none.planar = None;
    assert!(plan(&defaults(), &none).is_err());
}

/// Where the tool has no room, nothing is cut over the target and nothing is dropped silently:
/// a region too narrow for a pass is named, a neck too narrow for one counts as a corner, and a
/// region whose only pass is too short to open is reported as left.
#[test]
fn what_cannot_be_cut_within_the_target_is_reported() {
    // 6.4 mm wide for a 6 mm tool: no pass with the corner radius fits.
    let narrow = ctx(vec![rect(0.0, 0.0, 40.0, 6.4)]);
    let e = plan(&defaults(), &narrow).unwrap_err();
    assert_eq!(e.code, code::NOTHING_TO_CUT);
    // Beside a region that can be cut, it is a warning with its place.
    let both = ctx(vec![
        rect(0.0, 0.0, 30.0, 20.0),
        rect(0.0, 30.0, 40.0, 36.4),
    ]);
    let (planned, report) = plan_with_report(&defaults(), &both).unwrap();
    assert!(planned.toolpath.chains.iter().all(|c| c.group == 0));
    let notes: Vec<&Diagnostic> = planned
        .diagnostics
        .iter()
        .filter(|d| d.code == code::ENGAGEMENT_LIMITED && d.severity == Severity::Warning)
        .collect();
    assert_eq!(notes.len(), 1, "{:?}", planned.diagnostics);
    assert!(
        notes[0]
            .message
            .starts_with("region 1 ((0, 30) to (40, 36.4))"),
        "{}",
        notes[0].message
    );
    assert!(report.left.is_empty());
    // The corners the walls' pass keeps are infos with their places, one per corner.
    let corners: Vec<&Diagnostic> = planned
        .diagnostics
        .iter()
        .filter(|d| d.code == code::ENGAGEMENT_LIMITED && d.severity == Severity::Info)
        .collect();
    assert_eq!(corners.len(), 4);
    assert_eq!(report.corners.len(), 4);
    for (_, at, area) in &report.corners {
        // (R + ρ)² − R² times 1 − π/4, for R = 3 and ρ = 0.3.
        assert!((area - 0.406).abs() < 0.06, "{area} at {at}");
    }

    // A hole 6.75 mm across: its one pass is 2.5 mm long, too short to open from two plunges
    // a quarter of the tool radius apart.
    let hole = ctx(vec![
        rect(0.0, 0.0, 30.0, 20.0),
        rect(40.0, 0.0, 46.75, 6.75),
    ]);
    let (planned, report) = plan_with_report(&defaults(), &hole).unwrap();
    assert!(planned.toolpath.chains.iter().all(|c| c.group == 0));
    assert!(report.left.iter().all(|l| l.region == 1) && !report.left.is_empty());
    let warned = planned
        .diagnostics
        .iter()
        .filter(|d| d.code == code::ENGAGEMENT_LIMITED && d.severity == Severity::Warning)
        .count();
    assert!(warned >= 1, "{:?}", planned.diagnostics);

    // A neck 6.5 mm wide between two rooms: no pass goes through it, the rooms are cut, and
    // the neck is named as what the walls' pass leaves.
    let (planned, report) = plan_with_report(&defaults(), &ctx(vec![dumbbell(6.5)])).unwrap();
    assert!(report.left.is_empty());
    let neck: Vec<&(usize, Vec2, f64)> = report
        .corners
        .iter()
        .filter(|(_, at, _)| (19.0..=31.0).contains(&at.x) && (6.0..=14.0).contains(&at.y))
        .collect();
    let area: f64 = neck.iter().map(|c| c.2).sum();
    assert!(neck.len() == 2 && area > 30.0, "{:?}", report.corners);
    assert!(planned.diagnostics.iter().any(|d| {
        d.code == code::ENGAGEMENT_LIMITED
            && d.severity == Severity::Info
            && d.message.contains("stays in a corner")
    }));
}

/// Requirement 5: with feed modulation every move carries a feed scale from the engagement it
/// was planned with; without, none does. The existing modulation (`feed::modulate`) also runs
/// on a chain of the plan.
#[test]
fn moves_carry_feed_scales_from_their_engagement() {
    let c = shape("rectangle");
    let mut a = defaults();
    let plan_on = plan(&a, &c).unwrap();
    let mut fast = 0usize;
    let mut slow = 0usize;
    for chain in &plan_on.toolpath.chains {
        assert!(chain.feed_scale_fits());
        if chain.points.len() == 1 {
            assert!(chain.feed_scale.is_empty());
            continue;
        }
        assert_eq!(chain.feed_scale.len() + 1, chain.points.len());
        for &s in &chain.feed_scale {
            assert!((feed::MIN_SCALE..=feed::MAX_SCALE).contains(&s), "{s}");
            fast += usize::from(s == feed::MAX_SCALE);
            slow += usize::from(s < 1.0);
        }
    }
    // Loops run mostly in cleared space, at the highest scale; where a move engages more than
    // a straight pass at the stepover it runs slower than the cut feed.
    assert!(fast > 50 && slow > 10, "{fast} fast, {slow} slow");
    assert!(
        plan_on
            .diagnostics
            .iter()
            .any(|d| d.code == code::FEED_SCALE_BOUND)
    );

    a.feed_modulation = false;
    let plan_off = plan(&a, &c).unwrap();
    assert!(
        plan_off
            .toolpath
            .chains
            .iter()
            .all(|c| c.feed_scale.is_empty())
    );
    assert!(
        !plan_off
            .diagnostics
            .iter()
            .any(|d| d.code == code::FEED_SCALE_BOUND)
    );
    // The same path either way; with feed modulation some moves are cut in parts, each with a
    // feed of its own, so its chains have the other's points in order and more between them.
    assert_eq!(
        plan_on.toolpath.chains.len(),
        plan_off.toolpath.chains.len()
    );
    let mut cut_in_parts = 0usize;
    for (x, y) in plan_on
        .toolpath
        .chains
        .iter()
        .zip(&plan_off.toolpath.chains)
    {
        let mut rest = x.points.iter();
        for p in &y.points {
            assert!(rest.any(|q| (*q - *p).length() < 1e-9), "{p} is missing");
        }
        cut_in_parts += x.points.len() - y.points.len();
        let length = |c: &Chain| -> f64 {
            engagement::chain_moves(c, plan_on.toolpath.axis)
                .unwrap()
                .iter()
                .map(Segment::length)
                .sum()
        };
        assert!((length(x) - length(y)).abs() < 1e-6 * (1.0 + length(y)));
    }
    assert!(cut_in_parts > 20, "{cut_in_parts}");

    // The scales are those of `feed::move_scales` for the engagement of each move on the
    // material the moves before it left, or lower (the plan measures a loop on the material
    // before the whole loop, which reads at least as much).
    let chains = &plan_on.toolpath.chains;
    let region = &planar::selected_regions(&c, &c.select).unwrap()[0];
    let mut material = pocket::material_at(&c, plan_on.toolpath.axis, region, -1.5, "/t").unwrap();
    for hole in &chains[..2] {
        let p = hole.points[0].xy();
        let here = Segment {
            a: p,
            b: p,
            bulge: 0.0,
        };
        material = remove(&material, &here, 3.0);
    }
    let sampling = Sampling {
        spacing: 0.02,
        max_samples: 1_000_000,
    };
    let nominal = feed::nominal_engagement(a.stepover).unwrap();
    let moves = engagement::chain_moves(&chains[2], plan_on.toolpath.axis).unwrap();
    let mut lower = 0usize;
    for (k, s) in moves.iter().enumerate().take(120) {
        let profile = engagement::along(&material, std::slice::from_ref(s), 3.0, sampling).unwrap();
        let own = feed::move_scales(&profile, 1, nominal).unwrap().scales[0];
        let planned = chains[2].feed_scale[k];
        assert!(
            planned <= own * 1.02 + 1e-9,
            "move {k}: {planned} against {own}"
        );
        lower += usize::from(planned < own * 0.98);
        material = remove(&material, s, 3.0);
    }
    assert!(
        lower < 40,
        "{lower} of 120 moves run slower than their own engagement asks"
    );
}

#[test]
fn conventional_cutting_runs_the_passes_the_other_way() {
    let c = ctx(vec![rect(0.0, 0.0, 30.0, 22.0)]);
    let mut a = defaults();
    a.direction = CutDirection::Conventional;
    let (planned, report) = plan_with_report(&a, &c).unwrap();
    assert!(report.left.is_empty());
    let cut = cut_first_level(&c, &planned, CHECK_SPACING);
    assert!(cut.max_deg <= a.target_engagement_deg, "{}", cut.max_deg);
    // The last pass, along the walls, runs clockwise: the wall is on the left.
    let last = planned.toolpath.chains.last().unwrap();
    let pts: Vec<Vec2> = crate::dense(last).iter().map(|p| p.xy()).collect();
    let tail = &pts[pts.len() - 400..];
    let centre = v(15.0, 11.0);
    let turn: f64 = tail
        .windows(2)
        .map(|w| (w[0] - centre).cross(w[1] - centre))
        .sum();
    assert!(turn < 0.0, "{turn}");
}

#[test]
fn route_and_zone_geometry() {
    // A quarter arc of radius 2 about the origin, then a line.
    let arc = Segment {
        a: v(2.0, 0.0),
        b: v(0.0, 2.0),
        bulge: m::tan(m::PI / 8.0),
    };
    let line = Segment {
        a: v(0.0, 2.0),
        b: v(-3.0, 2.0),
        bulge: 0.0,
    };
    let route = Route::new([arc, line]);
    assert!((route.len() - (m::PI + 3.0)).abs() < 1e-9);
    let (p, d) = route.at(m::PI / 2.0).unwrap();
    let h = std::f64::consts::FRAC_1_SQRT_2;
    assert!((p - v(2.0 * h, 2.0 * h)).length() < 1e-9 && (d - v(-h, h)).length() < 1e-9);
    let (p, d) = route.at(m::PI + 1.0).unwrap();
    assert!((p - v(-1.0, 2.0)).length() < 1e-9 && (d - v(-1.0, 0.0)).length() < 1e-9);
    let part = route.sub(m::PI / 2.0, m::PI + 1.0);
    assert_eq!(part.len(), 2);
    assert!((part[0].a - v(2.0 * h, 2.0 * h)).length() < 1e-9 && part[0].b == v(0.0, 2.0));
    assert!((part[0].arc().unwrap().radius - 2.0).abs() < 1e-9);
    assert!((part[1].b - v(-1.0, 2.0)).length() < 1e-9);
    let (dist, s) = route.nearest(v(3.0 * h, 3.0 * h)).unwrap();
    assert!((dist - 1.0).abs() < 1e-9 && (s - m::PI / 2.0).abs() < 1e-9);
    assert!(route.sub(1.0, 1.0).is_empty());
    assert!(
        Route::new([Segment {
            a: v(f64::NAN, 0.0),
            b: v(1.0, 0.0),
            bulge: 0.0
        }])
        .is_empty()
    );
    assert!(route.at(-5.0).is_some() && route.at(1e9).is_some());
    assert!(Route::default().at(0.0).is_none());

    // A 10 × 4 zone: a circle through a point of its lower edge fits up to radius 2.
    let zone = Zone::new(&[Region::new(rect(0.0, 0.0, 10.0, 4.0), vec![]).unwrap()]);
    assert!((zone.fit(v(5.0, 0.0), v(0.0, 1.0), 3.0) - 2.0).abs() < 1e-4);
    assert_eq!(zone.fit(v(5.0, 0.0), v(0.0, 1.0), 1.5), 1.5);
    // Near a corner the largest circle is the one inscribed in it.
    assert!((zone.fit(v(1.0, 0.0), v(0.0, 1.0), 3.0) - 1.0).abs() < 1e-4);
    assert!(zone.room(v(5.0, 1.0)) > 0.99 && zone.room(v(5.0, -1.0)) < -0.99);
    let material = [Region::new(rect(0.0, 0.0, 10.0, 4.0), vec![]).unwrap()];
    assert!(clear_at(&material, v(-3.0, 2.0), 3.0 - 1e-6));
    assert!(!clear_at(&material, v(-2.9, 2.0), 3.0));
    assert!(!clear_at(&material, v(5.0, 2.0), 0.5));
}

/// A link runs along a rail either way: along an open route from one length to another in
/// whichever direction they lie, round a closed curve the shorter way (across its start where
/// that is shorter), joined end to end.
#[test]
fn links_travel_along_a_rail_the_shorter_way() {
    // The square [0, 4]², counter-clockwise from the origin: 16 mm round.
    let square = Route::of(&rect(0.0, 0.0, 4.0, 4.0), false);
    assert!((square.len() - 16.0).abs() < 1e-9);
    let ends = |segs: &[Segment]| {
        let len: f64 = segs.iter().map(Segment::length).sum();
        assert!(segs.windows(2).all(|w| (w[0].b - w[1].a).length() < 1e-12));
        (segs[0].a, segs[segs.len() - 1].b, len)
    };
    let close = |p: Vec2, q: Vec2| (p - q).length() < 1e-9;
    // From (2, 0) to (4, 2): forwards, 4 mm.
    let (a, b, len) = ends(&travel(&square, true, 2.0, 6.0));
    assert!(close(a, v(2.0, 0.0)) && close(b, v(4.0, 2.0)) && (len - 4.0).abs() < 1e-9);
    assert!((travel_len(&square, true, 2.0, 6.0) - 4.0).abs() < 1e-9);
    // Backwards, the same way travelled the other way.
    let (a, b, len) = ends(&travel(&square, true, 6.0, 2.0));
    assert!(close(a, v(4.0, 2.0)) && close(b, v(2.0, 0.0)) && (len - 4.0).abs() < 1e-9);
    // From (2, 0) to (0, 2) the short way is back across the start: 4 mm, not 12.
    for (sa, sb, from, to) in [
        (2.0, 14.0, v(2.0, 0.0), v(0.0, 2.0)),
        (14.0, 2.0, v(0.0, 2.0), v(2.0, 0.0)),
    ] {
        let (a, b, len) = ends(&travel(&square, true, sa, sb));
        assert!(close(a, from) && close(b, to) && (len - 4.0).abs() < 1e-9);
        assert!((travel_len(&square, true, sa, sb) - 4.0).abs() < 1e-9);
    }
    // An open route has no way across its start: 12 mm, either way.
    let (a, b, len) = ends(&travel(&square, false, 14.0, 2.0));
    assert!(close(a, v(0.0, 2.0)) && close(b, v(2.0, 0.0)) && (len - 12.0).abs() < 1e-9);
    assert!((travel_len(&square, false, 14.0, 2.0) - 12.0).abs() < 1e-9);
    // An arc travelled the other way keeps its circle.
    let arc = Segment {
        a: v(2.0, 0.0),
        b: v(0.0, 2.0),
        bulge: m::tan(m::PI / 8.0),
    };
    let back = reversed(&[arc]);
    let (g, h) = (arc.arc().unwrap(), back[0].arc().unwrap());
    assert!(back[0].a == arc.b && back[0].b == arc.a);
    assert!((g.center - h.center).length() < 1e-9 && (g.sweep + h.sweep).abs() < 1e-9);
}

/// Two rooms of 20 mm joined by a neck `w` wide and 10 mm long.
fn dumbbell(w: f64) -> Polyline {
    let (a, b) = (10.0 - 0.5 * w, 10.0 + 0.5 * w);
    poly(&[
        (0.0, 0.0),
        (20.0, 0.0),
        (20.0, a),
        (30.0, a),
        (30.0, 0.0),
        (50.0, 0.0),
        (50.0, 20.0),
        (30.0, 20.0),
        (30.0, b),
        (20.0, b),
        (20.0, 20.0),
        (0.0, 20.0),
    ])
}

/// The time of the first level of `plan` when every move is cut in parts of at most `part` mm,
/// each with the feed scale of its own engagement at the nominal engagement of `stepover`.
fn time_in_parts(c: &Context, plan: &Plan, stepover: f64, part: f64) -> f64 {
    let z = plan.toolpath.chains[0].points[0].z;
    let r = c.tool.effective_diameter() / 2.0;
    let regions = planar::selected_regions(c, &c.select).unwrap();
    let mut material = Vec::new();
    for region in &regions {
        material.extend(pocket::material_at(c, plan.toolpath.axis, region, z, "/t").unwrap());
    }
    let nominal = feed::nominal_engagement(stepover).unwrap();
    let sampling = Sampling {
        spacing: r * SAMPLE_SPACING,
        max_samples: 10_000_000,
    };
    let mut time = 0.0;
    for chain in plan.toolpath.chains.iter().filter(|c| c.points[0].z == z) {
        for s in &engagement::chain_moves(chain, plan.toolpath.axis).unwrap() {
            let Some(piece) = path::Piece::new(*s) else {
                continue;
            };
            let n = (piece.len / part).ceil().max(1.0) as usize;
            let parts: Vec<Segment> = (0..n)
                .map(|k| piece.sub(k as f64 / n as f64, (k + 1) as f64 / n as f64))
                .collect();
            let profile = engagement::along(&material, &parts, r, sampling).unwrap();
            let scales = feed::move_scales(&profile, parts.len(), nominal).unwrap();
            time += parts
                .iter()
                .zip(scales.scales)
                .map(|(p, s)| p.length() / s)
                .sum::<f64>();
            material = remove(&material, s, r);
        }
    }
    time
}

/// The loops of a plan's first level: for every run of arcs about one centre that turns by at
/// least 100° (a loop's circle, or the arc a bow keeps of it; the passes' own corners turn by
/// less), its radius and its turn.
fn loop_arcs(plan: &Plan) -> Vec<(f64, f64)> {
    let z = plan.toolpath.chains[0].points[0].z;
    let mut loops = Vec::new();
    for chain in plan.toolpath.chains.iter().filter(|c| c.points[0].z == z) {
        // The centre, radius and turn of the run of arcs being read.
        let mut run: Option<(Vec3, f64, f64)> = None;
        let mut close = |run: &mut Option<(Vec3, f64, f64)>| {
            if let Some((_, radius, turn)) = run.take()
                && turn >= 100.0_f64.to_radians()
            {
                loops.push((radius, turn));
            }
        };
        for (k, bend) in chain.bends.iter().enumerate() {
            let Bend::Arc { center, .. } = *bend else {
                close(&mut run);
                continue;
            };
            let (p, q) = (chain.points[k] - center, chain.points[k + 1] - center);
            let swept = m::atan2(p.xy().cross(q.xy()), p.xy().dot(q.xy())).abs();
            match &mut run {
                Some((c, _, turn)) if (*c - center).length() < 1e-9 => *turn += swept,
                _ => {
                    close(&mut run);
                    run = Some((center, p.length(), swept));
                }
            }
        }
        close(&mut run);
    }
    loops
}

/// The radii of [`loop_arcs`].
fn circle_radii(plan: &Plan) -> Vec<f64> {
    loop_arcs(plan).iter().map(|l| l.0).collect()
}

/// M4.5: a slot is cut by a trochoidal groove along its wall whose circles reach across it, at
/// the largest pitch that measures within the limit; the passes of the narrow part inside it
/// come after the groove and find nothing to cut.
#[test]
fn a_slot_is_cut_by_a_trochoid_as_wide_as_the_slot() {
    let a = defaults();
    let m = check("slot", &a);
    // The tool centre has 5 mm less two wall margins across the slot: circles of 2.5 mm.
    let radii = circle_radii(&m.plan);
    let wide = radii.iter().filter(|r| (2.45..2.5).contains(*r)).count();
    assert!(wide >= 12, "{wide} circles across the slot of {radii:?}");
    assert!(radii.iter().all(|r| *r < 2.5), "{radii:?}");
    // 31 mm of slot between its ends: a pitch of more than a millimetre (Stage A's train of
    // loops of the loop radius took 48 loops).
    assert!(m.report.loops <= 34, "{} loops", m.report.loops);
    assert!(m.report.left.is_empty());
    // The narrow part's inner curve is cut after the pass around it.
    let c = shape("slot");
    let region = &planar::selected_regions(&c, &c.select).unwrap()[0];
    let layout = rings::Layout {
        base: pocket::centre_inset(&c, 6.0),
        over: 1.2,
        wall_radius: 0.3,
        inner_radius: 3.0,
        reverse: false,
    };
    let passes = rings::passes(region, &layout, &Cancel::never()).unwrap();
    assert_eq!(passes.under, vec![vec![None], vec![Some(0)]]);
    // A rectangle's innermost curves lie in its last pass rounded with the smoothing radius.
    let c = shape("rectangle");
    let region = &planar::selected_regions(&c, &c.select).unwrap()[0];
    let passes = rings::passes(region, &layout, &Cancel::never()).unwrap();
    assert_eq!(passes.rings.len(), 10);
    for (k, under) in passes.under.iter().enumerate() {
        assert_eq!(under, &vec![(k > 7).then_some(7)], "depth {k}");
    }
    // The first pass of the rectangle is a groove too: circles of the tool radius.
    let (plan, report) = plan_with_report(&a, &c).unwrap();
    assert!(report.loops >= 3, "{}", report.loops);
    assert!(circle_radii(&plan).iter().any(|r| (r - 3.0).abs() < 1e-6));
}

/// M4.5: necks and narrow slots are cut through by trochoids of the circles that fit, and
/// nothing is left or over the target; a pocket too tight for two plunges a gap apart is
/// entered by two nearer ones.
#[test]
fn necks_and_tight_pockets_are_cut_within_the_target() {
    let a = defaults();
    let cases: Vec<(&str, Context)> = vec![
        ("neck 7", ctx(vec![dumbbell(7.0)])),
        ("neck 8", ctx(vec![dumbbell(8.0)])),
        ("neck 10", ctx(vec![dumbbell(10.0)])),
        ("slot 8", ctx(vec![rect(0.0, 0.0, 40.0, 8.0)])),
        ("hole 6.9", ctx(vec![rect(0.0, 0.0, 6.9, 6.9)])),
        ("slot 6.8", ctx(vec![rect(0.0, 0.0, 40.0, 6.8)])),
        ("slot 9", ctx(vec![rect(0.0, 0.0, 40.0, 9.0)])),
        ("hole 7.5", ctx(vec![rect(0.0, 0.0, 7.5, 7.5)])),
        ("hole 8.5", ctx(vec![rect(0.0, 0.0, 8.5, 8.5)])),
    ];
    let runs = par::map(&cases, |(name, c)| {
        let (plan, report) = plan_with_report(&a, c).unwrap();
        let cut = cut_first_level(c, &plan, CHECK_SPACING);
        (*name, report, cut)
    });
    for ((name, report, cut), (_, c)) in runs.iter().zip(&cases) {
        assert!(
            cut.max_deg <= a.target_engagement_deg,
            "{name}: {:.2}° at {}",
            cut.max_deg,
            cut.max_at
        );
        assert!(report.left.is_empty(), "{name}: {:?}", report.left);
        assert_eq!(report.plunges, cut.plunges, "{name}");
        assert!(report.loops > 0, "{name}");
        // Nothing stands but what no tool of this radius reaches, the walls' corners and the
        // band of the wall margin.
        let region = &planar::selected_regions(c, &c.select).unwrap()[0];
        let open = rest::opening(std::slice::from_ref(region), 3.0).unwrap();
        let unreachable = region.area() - open.iter().map(Region::area).sum::<f64>();
        let perimeter: f64 = edges(region).iter().map(|&(a, b)| (b - a).length()).sum();
        let corners: f64 = report.corners.iter().map(|c| c.2).sum();
        let left: f64 = cut.after.iter().map(Region::area).sum();
        assert!(
            left <= unreachable + corners + 0.02 * perimeter + 0.5,
            "{name}: {left:.2} mm² left, {unreachable:.2} unreachable, {corners:.2} in corners"
        );
    }
    // In the 7 mm neck the tool centre has 1 mm across: circles of 0.5 mm go through it.
    let neck = plan_with_report(&a, &cases[0].1).unwrap().0;
    let small = circle_radii(&neck)
        .iter()
        .filter(|r| (0.45..0.5).contains(*r))
        .count();
    assert!(small >= 10, "{small} circles in the neck");
    // The two plunges of the 7.5 mm pocket are a quarter of its one pass apart.
    let tight = plan_with_report(&a, &cases[7].1).unwrap().0;
    let chains = &tight.toolpath.chains;
    let gap = (chains[0].points[0] - chains[1].points[0]).length();
    let limit = (a.target_engagement_deg - PLAN_MARGIN_DEG).to_radians();
    assert!(
        gap >= 0.75 - 1e-9 && gap < 0.5 * pair_gap(3.0, limit),
        "{gap}"
    );
}

/// M4.5: with feed modulation a move is written in parts where its chip load changes, each at
/// the scale of `feed::move_scales` for the samples on it.
#[test]
fn a_move_is_cut_in_parts_where_its_chip_load_changes() {
    // A block from x = 10 on; the tool runs along y = 0 with 1.2 mm of it beside the path.
    let block = [Region::new(rect(10.0, -1.8, 40.0, 20.0), vec![]).unwrap()];
    let r = 3.0;
    let nominal = feed::nominal_engagement(0.2).unwrap();
    let sampling = Sampling {
        spacing: r * SAMPLE_SPACING,
        max_samples: 100_000,
    };
    let line = |x0: f64, x1: f64| Segment {
        a: v(x0, -3.6),
        b: v(x1, -3.6),
        bulge: 0.0,
    };
    let moves = [line(0.0, 30.0), line(30.0, 30.5)];
    let profile = engagement::along(&block, &moves, r, sampling).unwrap();
    let whole = feed::move_scales(&profile, 2, nominal).unwrap().scales;
    assert!((whole[0] - 1.0).abs() < 1e-6, "{whole:?}");
    let (parts, split_profile) = split::by_load(&moves, &profile, nominal, r);
    let scales = feed::move_scales(&split_profile, parts.len(), nominal).unwrap();
    // In air up to where the tool's edge meets the block (x = 10 − √(9 − 1.8²) = 7.6), then
    // rising to the straight cut's load: the highest scale, steps down, the cut feed.
    assert!(
        parts.len() >= 4 && parts.len() <= 12,
        "{} parts",
        parts.len()
    );
    assert_eq!(scales.scales[0], feed::MAX_SCALE);
    assert!((parts[0].b.x - 7.6).abs() < 0.2, "{}", parts[0].b);
    let n = parts.len();
    assert!((scales.scales[n - 2] - 1.0).abs() < 1e-6 && parts[n - 2].b == moves[0].b);
    assert!(parts[n - 2].length() > 15.0);
    for w in scales.scales[..n - 1].windows(2) {
        assert!(w[1] < w[0], "{:?}", scales.scales);
    }
    // The parts are the moves, end to end; none is shorter than a quarter of the tool radius.
    assert_eq!(parts[0].a, moves[0].a);
    assert_eq!(parts[n - 1], moves[1]);
    for w in parts.windows(2) {
        assert!((w[0].b - w[1].a).length() < 1e-12);
    }
    assert!(
        parts[..n - 1]
            .iter()
            .all(|p| p.length() >= split::MIN_PART * r - 1e-9)
    );
    // Every sample is on its part, a sample at a cut on both parts; so no part runs faster
    // than any of its samples allows.
    assert_eq!(split_profile.samples.len(), profile.samples.len() + n - 2);
    for s in &split_profile.samples {
        let part = parts[s.move_index];
        assert!(s.centre.x >= part.a.x - 1e-9 && s.centre.x <= part.b.x + 1e-9);
        let own = feed::chip_ratio(nominal) / feed::sample_chip_ratio(s).unwrap();
        assert!(scales.scales[s.move_index] <= own.max(feed::MIN_SCALE) + 1e-12);
    }
    // The time of the long move falls by what the air before the block took at the cut feed.
    let time = |parts: &[Segment], scales: &[f64]| -> f64 {
        parts.iter().zip(scales).map(|(p, s)| p.length() / s).sum()
    };
    assert!(time(&parts, &scales.scales) < time(&moves, &whole) - 4.5);

    // A move with one load and a short move stay whole.
    let even = [line(12.0, 30.0)];
    let p = engagement::along(&block, &even, r, sampling).unwrap();
    assert_eq!(split::by_load(&even, &p, nominal, r).0, even.to_vec());
    let short = [line(7.0, 8.0)];
    let p = engagement::along(&block, &short, r, sampling).unwrap();
    assert_eq!(split::by_load(&short, &p, nominal, r).0, short.to_vec());
    // A move without samples, and one with a sample that is not finite.
    let none = engagement::along(&block, &[], r, sampling).unwrap();
    assert_eq!(split::by_load(&moves, &none, nominal, r).0, moves.to_vec());
    let mut broken = profile.clone();
    broken.samples[40].direction = v(f64::NAN, 0.0);
    assert_eq!(
        split::by_load(&moves, &broken, nominal, r).0,
        moves.to_vec()
    );
    assert!(split::by_load(&[], &profile, nominal, r).0.is_empty());
}

/// Hostile sizes (golden rule 3): a stepover that would give a region more passes than the cap
/// is refused before any is built, and small ones on small regions plan at once.
#[test]
fn a_tiny_stepover_is_refused_or_planned_but_never_runs_away() {
    let mut a = defaults();
    a.stepover = 1e-7;
    let e = plan(&a, &ctx(vec![rect(0.0, 0.0, 7.0, 7.0)])).unwrap_err();
    assert_eq!(e.code, code::TOO_LARGE);
    assert_eq!(e.pointer, "/setups/0/operations/0/kind/adaptive/stepover");
    assert!(
        e.message.contains("more than 100000 passes"),
        "{}",
        e.message
    );
    for (stepover, w) in [(1e-4, 7.0), (1e-4, 7.5), (1e-3, 8.0)] {
        a.stepover = stepover;
        let c = ctx(vec![rect(0.0, 0.0, w, w)]);
        let (planned, report) = plan_with_report(&a, &c).unwrap();
        assert!(report.left.is_empty() && report.loops < 100);
        let cut = cut_first_level(&c, &planned, CHECK_SPACING);
        assert!(cut.max_deg <= a.target_engagement_deg, "{}", cut.max_deg);
    }
}

/// Plans whose loops, passes and entries meet the cut before them where its boundary has arcs
/// joining tangent, or tangent to the next band (`geom::difference` failed on each): planned,
/// and cut move by move on the level's material.
#[test]
fn cuts_that_touch_the_material_left_before_them() {
    let mut cases: Vec<(&str, Adaptive, Context)> = Vec::new();
    // A 40 × 30 mm rectangle away from the origin, 3 mm deep, at a target of 80°.
    let mut c = ctx(vec![rect(30.0, 15.0, 70.0, 45.0)]);
    c.heights.bottom = Some(-3.0);
    let a = Adaptive {
        target_engagement_deg: 80.0,
        ..defaults()
    };
    cases.push(("rectangle at 80°", a, c));
    cases.push(("neck 7", defaults(), ctx(vec![dumbbell(7.0)])));
    let a = Adaptive {
        stepover: 0.35,
        ..defaults()
    };
    cases.push(("sharp at 0.35", a, shape("sharp")));
    let runs = par::map(&cases, |(name, a, c)| {
        let (plan, _) = plan_with_report(a, c).unwrap_or_else(|e| panic!("{name}: {}", e.message));
        cut_first_level(c, &plan, CHECK_SPACING);
        *name
    });
    assert_eq!(runs.len(), 3);
}

/// A loop turns back once it has cut: where its circle runs in cleared space for a half turn
/// or more, the plan keeps the circle's arcs that meet material and goes from the one to the
/// other the short way, tangent to both. The engagement of every move of such a plan is
/// checked like any other's (`check`).
#[test]
fn a_loop_turns_back_through_cleared_space_once_it_has_cut() {
    let a = defaults();
    let m = check("sharp", &a);
    // A bow of a loop of the tool radius has two arcs of a quarter of it; no chain has a kink
    // but where a link meets a lead or a pass.
    let mut turns = 0usize;
    let (mut joints, mut kinks) = (0usize, 0usize);
    for chain in &m.plan.toolpath.chains {
        let moves = engagement::chain_moves(chain, m.plan.toolpath.axis).unwrap();
        turns += moves
            .iter()
            .filter(|s| s.arc().is_some_and(|g| (g.radius - 0.75).abs() < 1e-6))
            .count();
        for w in moves.windows(2) {
            let (Some(a), Some(b)) = (path::Piece::new(w[0]), path::Piece::new(w[1])) else {
                continue;
            };
            joints += 1;
            if a.dir(1.0).cross(b.dir(0.0)).abs() > 2e-3 || a.dir(1.0).dot(b.dir(0.0)) < 0.0 {
                kinks += 1;
            }
        }
    }
    assert!(
        turns >= 20 && turns.is_multiple_of(2),
        "{turns} arcs of 0.75 mm"
    );
    assert!(
        joints > 300 && kinks <= 2 * 12,
        "{kinks} kinks in {joints} joints"
    );
    // The same loops as circles would be 2π·ρ each; the bows are shorter by more than 50 mm.
    let (len, _) = length_time(&m.plan);
    assert!(len < 750.0, "{len}");
    assert_eq!(m.report.loops, 39);
}

/// The geometry of a bow: the circle's arcs up to the turn it leaves the circle at and from the
/// turn it joins it again, and between them an arc, a line and an arc, tangent at every joint,
/// inside the circle, turning as the circle turns, on either side of the pass.
#[test]
fn bow_geometry() {
    use bow::Loop;
    let tau = 2.0 * m::PI;
    for side in [1.0, -1.0] {
        let lp = Loop {
            p: v(2.0, 1.0),
            d: v(0.6, 0.8),
            side,
            radius: 2.0,
        };
        let centre = lp.p + lp.d.perp() * (side * 2.0);
        for (from, to) in [(2.0, 5.5), (0.0, 4.0), (2.5, tau), (1.0, 1.0 + m::PI)] {
            let b = bow::bow(&lp, from, to).unwrap();
            let moves: Vec<Segment> = b
                .before
                .iter()
                .chain(&b.through)
                .chain(&b.after)
                .copied()
                .collect();
            // From the pass point round to it, every joint tangent.
            assert!((moves[0].a - lp.p).length() < 1e-9);
            assert!((moves[moves.len() - 1].b - lp.p).length() < 1e-9);
            let pieces: Vec<path::Piece> = moves
                .iter()
                .map(|s| path::Piece::new(*s).unwrap())
                .collect();
            assert!((pieces[0].dir(0.0) - lp.d).length() < 1e-9);
            assert!((pieces[pieces.len() - 1].dir(1.0) - lp.d).length() < 1e-9);
            for w in pieces.windows(2) {
                assert!((w[0].seg.b - w[1].seg.a).length() < 1e-9);
                assert!(
                    (w[0].dir(1.0) - w[1].dir(0.0)).length() < 1e-7,
                    "{side} {from} {to}"
                );
            }
            // The way through: an arc of a quarter of the radius, a line, such an arc; inside
            // the circle; all arcs turn the circle's way.
            assert_eq!(b.through.len(), 3);
            assert!(b.through[1].bulge == 0.0);
            for k in [0, 2] {
                assert!((b.through[k].arc().unwrap().radius - 0.5).abs() < 1e-9);
            }
            for piece in &pieces {
                assert!(piece.seg.bulge * side >= 0.0);
                for t in [0.0, 0.25, 0.5, 0.75, 1.0] {
                    assert!((piece.point(t) - centre).length() <= 2.0 + 1e-9);
                }
            }
            // It turns once round in all, and saves (ρ − q)·(φ − 2·sin(φ/2)).
            let turn: f64 = moves
                .iter()
                .filter_map(|s| s.arc())
                .map(|g| g.sweep.abs())
                .sum();
            assert!((turn - tau).abs() < 1e-6, "{turn}");
            let len: f64 = pieces.iter().map(|p| p.len).sum();
            let phi = to - from;
            let saved = 1.5 * (phi - 2.0 * m::sin(phi / 2.0));
            assert!((tau * 2.0 - len - saved).abs() < 1e-6, "{len} {saved}");
            // The circle's arcs are those of the circle.
            for s in b.before.iter().chain(&b.after) {
                let g = s.arc().unwrap();
                assert!((g.center - centre).length() < 1e-9 && (g.radius - 2.0).abs() < 1e-9);
            }
        }
        // Less than a half turn in cleared space, a small circle and numbers no bow is built
        // from: the circle stays.
        assert!(bow::bow(&lp, 2.0, 5.0).is_none());
        assert!(bow::bow(&lp, 5.0, 2.0).is_none());
        assert!(bow::bow(&lp, -0.1, 4.0).is_none() && bow::bow(&lp, 2.0, 7.0).is_none());
        assert!(
            bow::bow(&lp, f64::NAN, 4.0).is_none() && bow::bow(&lp, 1.0, f64::INFINITY).is_none()
        );
        for radius in [0.4, 0.0, -1.0, f64::NAN, f64::INFINITY] {
            assert!(bow::bow(&Loop { radius, ..lp }, 1.0, 5.0).is_none());
        }
        assert!(
            bow::bow(
                &Loop {
                    p: v(f64::NAN, 0.0),
                    ..lp
                },
                1.0,
                5.0
            )
            .is_none()
        );
        assert!(
            bow::bow(
                &Loop {
                    d: v(f64::INFINITY, 0.0),
                    ..lp
                },
                1.0,
                5.0
            )
            .is_none()
        );
    }
}

/// Layouts with an island exactly a tool diameter from a wall, so that the reachable area
/// pinches to zero width along the island's side (`geom::offset` failed on each): tool,
/// target, stepover, outer rectangle, island. Planned, and cut move by move on the level's
/// material within the target (the pocket's test:
/// `pocket::tests::an_island_a_tool_diameter_from_a_wall`).
#[test]
fn an_island_a_tool_diameter_from_a_wall() {
    type Rect = (f64, f64, f64, f64);
    let layouts: [(f64, f64, f64, Rect, Rect); 4] = [
        (
            8.0,
            67.0,
            0.052,
            (44.0, 35.0, 85.0, 57.0),
            (64.0, 45.0, 69.0, 49.0),
        ),
        (
            4.0,
            80.0,
            0.108,
            (40.0, 11.0, 85.0, 26.0),
            (66.0, 19.0, 74.0, 22.0),
        ),
        (
            4.0,
            70.0,
            0.25,
            (34.0, 17.0, 50.0, 50.0),
            (40.0, 36.0, 45.0, 46.0),
        ),
        (
            4.0,
            44.0,
            0.103,
            (38.0, 5.0, 86.0, 26.0),
            (66.0, 16.0, 71.0, 22.0),
        ),
    ];
    let runs = par::map(&layouts, |&(d, target, stepover, o, i)| {
        let mut c = ctx(vec![rect(o.0, o.1, o.2, o.3), rect(i.0, i.1, i.2, i.3)]);
        c.tool = tool(d);
        let mut a = Adaptive::for_tool(d);
        a.target_engagement_deg = target;
        a.stepover = stepover;
        let (planned, _) =
            plan_with_report(&a, &c).unwrap_or_else(|e| panic!("{o:?} {i:?}: {}", e.message));
        let cut = cut_first_level(&c, &planned, CHECK_SPACING);
        assert!(cut.max_deg <= target, "{o:?} {i:?}: {}", cut.max_deg);
        d
    });
    assert_eq!(runs.len(), 4);
}

#[test]
fn cost_counts_a_move_no_faster_than_the_machine_runs_it() {
    // Two moves of 10 mm: one at three times the cut feed (in cleared space), one at it.
    let plan = LevelPlan {
        chains: vec![Chain2 {
            track: Track::lines(vec![v(0.0, 0.0), v(10.0, 0.0), v(10.0, 10.0)]),
            scales: vec![3.0, 1.0],
            enters: false,
        }],
        ..LevelPlan::default()
    };
    // Without a machine limit the scale counts in full: 10 / 3 + 10, and one chain of 7.
    let free = cost(&plan, 7.0, feed::MAX_SCALE);
    assert!((free - (10.0 / 3.0 + 10.0 + 7.0)).abs() < 1e-12, "{free}");
    // A machine that runs cutting moves at most 1.48 times the cut feed: 10 / 1.48 + 10.
    let capped = cost(&plan, 7.0, 1.48);
    assert!(
        (capped - (10.0 / 1.48 + 10.0 + 7.0)).abs() < 1e-12,
        "{capped}"
    );
    // The cap never lowers a scale below the move's own, nor raises one.
    let low = LevelPlan {
        chains: vec![Chain2 {
            track: Track::lines(vec![v(0.0, 0.0), v(10.0, 0.0)]),
            scales: vec![0.5],
            enters: false,
        }],
        ..LevelPlan::default()
    };
    assert!((cost(&low, 0.0, 1.48) - 20.0).abs() < 1e-12);
}

#[test]
fn the_scale_cap_is_the_machines_cutting_limit_over_the_cut_feed() {
    let mut c = ctx(vec![rect(0.0, 0.0, 10.0, 10.0)]);
    // No machine known: the feed modulation's own bound.
    assert_eq!(scale_cap(&c), feed::MAX_SCALE);
    // max_cut 4000 at a cut feed of 2700.
    c.feed_cap = Some(4000.0 / 2700.0);
    assert_eq!(scale_cap(&c), 4000.0 / 2700.0);
    // A machine faster than the modulation's bound: that bound.
    c.feed_cap = Some(5.0);
    assert_eq!(scale_cap(&c), feed::MAX_SCALE);
    // Nothing usable: the bound.
    for bad in [f64::NAN, f64::INFINITY, 0.0, -1.0] {
        c.feed_cap = Some(bad);
        assert_eq!(scale_cap(&c), feed::MAX_SCALE, "{bad}");
    }
}
