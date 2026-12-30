//! Z-level roughing with adaptive passes (M4.7): the engagement of every level measured apart
//! from the planner, what is left, the entries, the material of earlier operations, and the
//! path against offset passes.

use super::*;
use crate::adaptive::LINK_DEG;
use crate::adaptive::PLAN_MARGIN_DEG;
use crate::adaptive::Report;
use crate::engagement;
use crate::engagement::Sampling;
use crate::zlevel::adaptive::EDGE_CLEARANCE;
use pathcraft_geom::Polyline;
use pathcraft_geom::Region;
use pathcraft_geom::Segment;
use pathcraft_geom::Vertex;

/// How far `p` lies outside the stock's outline (negative inside).
fn outside_stock(c: &Context, p: Vec2) -> f64 {
    let (lo, hi) = (c.stock.min.xy(), c.stock.max.xy());
    let dx = (lo.x - p.x).max(p.x - hi.x);
    let dy = (lo.y - p.y).max(p.y - hi.y);
    if dx <= 0.0 && dy <= 0.0 {
        dx.max(dy)
    } else {
        Vec2::new(dx.max(0.0), dy.max(0.0)).length()
    }
}

/// A stepped part as one closed mesh: tier k is the rectangle `(x0, y0, x1, y1)` from the top of
/// the tier under it (z = 0 for the first) up to its `top`, each strictly inside the one under
/// it.
fn steps(tiers: &[Tier]) -> Mesh {
    let mut b = Builder::default();
    let sq = |b: &mut Builder, r: (f64, f64, f64, f64), z: f64| -> Vec<u32> {
        [(r.0, r.1), (r.2, r.1), (r.2, r.3), (r.0, r.3)]
            .iter()
            .map(|&(x, y)| b.v(v3(x, y, z)))
            .collect()
    };
    let mut low = sq(&mut b, tiers[0].0, 0.0);
    b.quad(low[0], low[3], low[2], low[1]); // the underside
    for (k, &(rect, top)) in tiers.iter().enumerate() {
        let high = sq(&mut b, rect, top);
        for i in 0..4 {
            let j = (i + 1) % 4;
            b.quad(low[i], low[j], high[j], high[i]); // walls
        }
        match tiers.get(k + 1) {
            Some(&(next, _)) => {
                let inner = sq(&mut b, next, top);
                for i in 0..4 {
                    let j = (i + 1) % 4;
                    b.quad(high[i], high[j], inner[j], inner[i]); // the step's floor
                }
                low = inner;
            }
            None => b.quad(high[0], high[1], high[2], high[3]),
        }
    }
    b.mesh()
}

/// A tier of a stepped part: its rectangle `(x0, y0, x1, y1)` and the height of its top.
type Tier = ((f64, f64, f64, f64), f64);

/// Two bosses on a base in a stock of 40 × 30 × 10 mm.
const TIERS: [Tier; 3] = [
    ((0.0, 0.0, 40.0, 30.0), 3.0),
    ((8.0, 6.0, 32.0, 24.0), 6.0),
    ((14.0, 10.0, 26.0, 20.0), 10.0),
];

fn stepped() -> (Mesh, Context) {
    let stock = Aabb3 {
        min: v3(0.0, 0.0, 0.0),
        max: v3(40.0, 30.0, 10.0),
    };
    let mut c = ctx(stock, heights(0.0));
    c.heights.step_down = Some(1.5);
    c.heights.bottom = Some(3.0);
    (steps(&TIERS), c)
}

fn adaptive() -> ZLevel {
    ZLevel {
        adaptive: Some(pathcraft_job::Adaptive::default()),
        ..ZLevel::default()
    }
}

fn rect(r: (f64, f64, f64, f64)) -> Region {
    let outline = Polyline::new(
        vec![
            Vertex::line(Vec2::new(r.0, r.1)),
            Vertex::line(Vec2::new(r.2, r.1)),
            Vertex::line(Vec2::new(r.2, r.3)),
            Vertex::line(Vec2::new(r.0, r.3)),
        ],
        true,
    )
    .unwrap();
    Region::new(outline, Vec::new()).unwrap()
}

/// The material of the layer under a level at `z`, known from the tiers alone: the stock's
/// outline less the widest tier that rises above the level's floor.
fn layer(c: &Context, tiers: &[Tier], z: f64) -> Vec<Region> {
    let s = c.stock;
    let stock = rect((s.min.x, s.min.y, s.max.x, s.max.y));
    let lift = c.heights.allowance_z.unwrap_or(0.0) + WALL_MARGIN;
    match tiers.iter().find(|t| t.1 > z - lift + 1e-9) {
        Some(t) => {
            pathcraft_geom::difference(&[stock], &[rect(t.0)], OffsetLimits::default()).unwrap()
        }
        None => vec![stock],
    }
}

/// What the moves of one level did, measured with `engagement` on `material`.
struct Cut {
    z: f64,
    max_deg: f64,
    max_at: Vec2,
    /// The material after the level, and before it.
    after: Vec<Region>,
    before: f64,
    length: f64,
    /// The time at a cut feed of 1 mm per unit, each move at its feed scale.
    time: f64,
    plunges: usize,
}

/// The levels of `plan`, top-down, each cut out of `material(z)` in the plan's order.
fn cut_levels(c: &Context, plan: &Plan, material: &dyn Fn(f64) -> Vec<Region>) -> Vec<Cut> {
    let r = c.tool.effective_diameter() / 2.0;
    let sampling = Sampling {
        spacing: 0.03,
        max_samples: 10_000_000,
    };
    let mut out: Vec<Cut> = Vec::new();
    for chain in &plan.toolpath.chains {
        assert!(chain.bends_fit() && chain.feed_scale_fits());
        let z = chain.points[0].z;
        assert!(
            chain.points.iter().all(|p| p.z == z),
            "a chain leaves its level"
        );
        if out.last().is_none_or(|l| l.z != z) {
            assert!(out.iter().all(|l| l.z > z), "the levels are not top-down");
            let m = material(z);
            out.push(Cut {
                z,
                max_deg: 0.0,
                max_at: Vec2::ZERO,
                before: m.iter().map(Region::area).sum(),
                after: m,
                length: 0.0,
                time: 0.0,
                plunges: 0,
            });
        }
        let cut = out.last_mut().unwrap();
        if chain.points.len() == 1 {
            let p = chain.points[0].xy();
            let here = Segment {
                a: p,
                b: p,
                bulge: 0.0,
            };
            cut.after = engagement::remove_swept(&cut.after, &here, r).unwrap();
            cut.plunges += 1;
            assert!(chain.enters_material);
            continue;
        }
        let moves = engagement::chain_moves(chain, plan.toolpath.axis).unwrap();
        for (k, s) in moves.iter().enumerate() {
            let profile =
                engagement::along(&cut.after, std::slice::from_ref(s), r, sampling).unwrap();
            if let Some(i) = profile.max_at
                && profile.max.to_degrees() > cut.max_deg
            {
                cut.max_deg = profile.max.to_degrees();
                cut.max_at = profile.samples[i].centre;
            }
            cut.after = engagement::remove_swept(&cut.after, s, r).unwrap();
            cut.length += s.length();
            cut.time += s.length() / chain.feed_scale(k);
        }
    }
    out
}

/// The most each of `report`'s links engages, degrees, measured with `engagement` on its
/// level's material (`material(z)`) less what the plan's moves before it swept. A link is found
/// in its level's moves where its first move starts and the moves from there reach its end
/// after its length (the tool may have passed its start before).
fn link_engagement(
    c: &Context,
    plan: &Plan,
    report: &Report,
    material: &dyn Fn(f64) -> Vec<Region>,
) -> Vec<f64> {
    let r = c.tool.effective_diameter() / 2.0;
    let sampling = Sampling {
        spacing: 0.03,
        max_samples: 10_000_000,
    };
    let mut out = vec![0.0; report.links.len()];
    let mut zs: Vec<f64> = report.links.iter().map(|l| l.z).collect();
    zs.dedup();
    for z in zs {
        let moves: Vec<Segment> = plan
            .toolpath
            .chains
            .iter()
            .filter(|ch| ch.points[0].z == z && ch.points.len() > 1)
            .flat_map(|ch| engagement::chain_moves(ch, plan.toolpath.axis).unwrap())
            .collect();
        // Where each link of the level starts among its moves.
        let mut starts: Vec<(usize, usize)> = Vec::new();
        for (k, link) in report.links.iter().enumerate().filter(|l| l.1.z == z) {
            let (a, b) = (link.moves[0].a, link.moves.last().unwrap().b);
            let len: f64 = link.moves.iter().map(Segment::length).sum();
            let from = starts.last().map_or(0, |s| s.0);
            let follows = |i: usize| {
                let mut run = 0.0;
                for m in &moves[i..] {
                    run += m.length();
                    if (m.b - b).length() < 1e-6 && (run - len).abs() <= 1e-6 + 1e-4 * len {
                        return true;
                    }
                    if run > len + 1e-3 {
                        return false;
                    }
                }
                false
            };
            let i = (from..moves.len())
                .find(|&i| (moves[i].a - a).length() < 1e-9 && follows(i))
                .unwrap_or_else(|| panic!("z = {z}: the link from {a} to {b} is not in the plan"));
            starts.push((i, k));
        }
        let mut after = material(z);
        let mut done = 0;
        for (i, k) in starts {
            for m in &moves[done..i] {
                after = engagement::remove_swept(&after, m, r).unwrap();
            }
            done = i;
            let p = engagement::along(&after, &report.links[k].moves, r, sampling).unwrap();
            out[k] = p.max.to_degrees();
        }
    }
    out
}

fn planned(z: &ZLevel, c: &Context, part: &Mesh) -> (Plan, Report) {
    let (plan, report) = plan_with_report(z, c, part).unwrap();
    (plan, report.unwrap())
}

/// [`planned`] without the morphed passes (D152 keeps them on the stepped part): the passes
/// around the stock with their links and bridges, or the closed material, as the cost decides.
fn unmorphed(z: &ZLevel, c: &Context, part: &Mesh) -> (Plan, Report) {
    let (plan, report) = super::plan_morphed(z, c, part, None).unwrap();
    (plan, report.unwrap())
}

/// The exit criterion's first half on a 3D part (D71): on every level of a stepped part no
/// level move passes the target, measured with `engagement` on the layer's material as the
/// moves before it left it, the entries included; the tool keeps off the part; and nothing a
/// tool of this diameter reaches is left beyond what the plan reports.
#[test]
fn every_level_of_a_stepped_part_is_cut_within_the_target() {
    stepped_part_within_the_target(Some(MORPH_MARGIN));
    stepped_part_within_the_target(None);
}

/// [`every_level_of_a_stepped_part_is_cut_within_the_target`] with the plan production makes
/// (the morphed passes, D152: `morph` the margin) or without the morphed passes (`None`: the
/// passes around the stock, whose links and bridges round the bosses are checked too).
fn stepped_part_within_the_target(morph: Option<f64>) {
    let (part, c) = stepped();
    let z = adaptive();
    let target = pathcraft_job::ADAPTIVE_TARGET_DEG;
    let (plan, report) = super::plan_morphed(&z, &c, &part, morph).unwrap();
    let report = report.unwrap();
    let levels = cut_levels(&c, &plan, &|z| layer(&c, &TIERS, z));
    // No move meets material more than one layer above its level.
    let all: Vec<f64> = super::levels(&part, 10.0, 3.0, 1.5, 0.0)
        .unwrap()
        .iter()
        .map(|l| l.z)
        .collect();
    let deep = deep_cuts(&c, &plan, &all, 10.0, &|z| layer(&c, &TIERS, z));
    assert!(deep.is_empty(), "{deep:?}");
    // 8.6, 7.2 and the floor at 6 around the upper boss; 5.8, 4.4 and the floor at 3 around
    // the lower. The level at the bottom itself lies in the base and has nothing to cut.
    assert_eq!(
        levels.len(),
        6,
        "{:?}",
        levels.iter().map(|l| l.z).collect::<Vec<_>>()
    );
    assert!(
        report.max_engagement_deg <= target - PLAN_MARGIN_DEG + 1e-9,
        "planned with {:.2}°",
        report.max_engagement_deg
    );
    for l in &levels {
        assert!(
            l.max_deg <= target,
            "z = {}: {:.2}° at {} is over the target",
            l.z,
            l.max_deg,
            l.max_at
        );
        assert!(l.max_deg > 30.0, "z = {}: nothing was cut", l.z);
        // What is left of the layer: the reported pieces, and no more than the band of the
        // wall margin along the walls besides.
        let reported: f64 = report
            .left
            .iter()
            .filter(|p| p.z == l.z)
            .map(|p| p.area)
            .sum::<f64>()
            + report
                .corners
                .iter()
                .filter(|p| levels[p.0.min(levels.len() - 1)].z == l.z)
                .map(|p| p.2)
                .sum::<f64>();
        let left: f64 = l.after.iter().map(Region::area).sum();
        assert!(
            left <= reported + 0.5,
            "z = {}: {left:.3} mm² of {:.0} left, {reported:.3} reported",
            l.z,
            l.before
        );
        eprintln!(
            "z = {}: max {:.2}° at {}, {:.0} mm, time {:.0}, {} plunges, {left:.3} mm² left",
            l.z, l.max_deg, l.max_at, l.length, l.time, l.plunges
        );
    }
    assert_eq!(
        levels.iter().map(|l| l.plunges).sum::<usize>(),
        report.plunges
    );
    // Only a plunge enters material: every other chain starts where the tool is free (D71), so
    // linking is asked for no ramp and no helix.
    for chain in &plan.toolpath.chains {
        assert_eq!(chain.enters_material, chain.points.len() == 1);
        assert_eq!(chain.entry_room, 0.0);
    }
    // Every level is open to the stock's edge: it is entered from beside the stock, where the
    // tool goes down in air to the level itself, and cut from the edge inwards without a
    // plunge.
    assert_eq!(report.plunges, 0);
    let r = c.tool.effective_diameter() / 2.0;
    for z in levels.iter().map(|l| l.z) {
        let first = plan
            .toolpath
            .chains
            .iter()
            .find(|ch| ch.points[0].z == z)
            .unwrap();
        assert!(
            outside_stock(&c, first.points[0].xy()) >= r + EDGE_CLEARANCE - 1e-6,
            "z = {z}: the level starts at {}",
            first.points[0]
        );
        assert_eq!(first.material_top, z);
    }
    for ch in &plan.toolpath.chains {
        let beside = outside_stock(&c, ch.points[0].xy()) >= r + EDGE_CLEARANCE - 1e-6;
        assert!(
            beside || ch.material_top > ch.points[0].z,
            "{}",
            ch.points[0]
        );
    }
    // The passes around the stock: their links and bridges round the bosses.
    if morph.is_none() {
        // The pieces the bosses cut the passes around the stock into are linked round the bosses'
        // walls in the same chain, through what the level has cut or in air beside the stock: every
        // link, measured on the layer as the moves before it left it, cuts nothing (a sliver of a
        // footprint's rounding at most). Each level is one chain or two.
        let links = link_engagement(&c, &plan, &report, &|z| layer(&c, &TIERS, z));
        let outside = report
            .links
            .iter()
            .filter(|l| l.moves.iter().any(|m| outside_stock(&c, m.b) > 0.0))
            .count();
        eprintln!(
            "{} links, {outside} of them beside the stock, the most engaging {:.4}°",
            links.len(),
            links.iter().copied().fold(0.0, f64::max)
        );
        // Some run through the air beside the stock, the others through what the level has cut.
        assert!(links.len() >= levels.len() && outside > 0 && outside < links.len());
        for (l, deg) in report.links.iter().zip(&links) {
            assert!(
                *deg <= LINK_DEG,
                "z = {}: the link from {} engages {deg:.3}°",
                l.z,
                l.moves[0].a
            );
        }
        // Where no link reaches the next piece, a bridge across the boss's band lets one go on:
        // one chain a level.
        assert!(
            plan.toolpath.chains.len() <= levels.len(),
            "{} chains",
            plan.toolpath.chains.len()
        );
    }
    // The tool keeps the wall margin off the part, on walls and floors, links included.
    let pos = positions(&plan, 0.2);
    assert!(xy_clearance(&part, &pos, WALL_MARGIN) >= 3.0 + WALL_MARGIN - 1e-6);
    // The plan warns of nothing: all of it could be cut.
    assert!(
        plan.diagnostics
            .iter()
            .all(|d| d.severity != Severity::Warning),
        "{:?}",
        plan.diagnostics
    );

    // Against offset passes at the default stepover (no feed modulation: every move at the cut
    // feed).
    let offset = plan_with_report(&ZLevel::default(), &c, &part).unwrap().0;
    let off = cut_levels(&c, &offset, &|z| layer(&c, &TIERS, z));
    let sum = |l: &[Cut]| {
        (
            l.iter().map(|l| l.length).sum::<f64>(),
            l.iter().map(|l| l.time).sum::<f64>(),
            l.iter().map(|l| l.max_deg).fold(0.0, f64::max),
        )
    };
    let (al, at, am) = sum(&levels);
    let (ol, ot, om) = sum(&off);
    eprintln!(
        "adaptive: {al:.0} mm, time {at:.0}, max {am:.1}°, {} loops, {} plunges, {} chains; \
         offset: {ol:.0} mm, time {ot:.0}, max {om:.1}°, {} chains",
        report.loops,
        report.plunges,
        plan.toolpath.chains.len(),
        offset.toolpath.chains.len()
    );
    // Offset passes slot: that is what the adaptive passes are for. Cut from the stock's edge
    // inwards at half offset's stepover, the adaptive passes are about three times as long
    // (offset leaves out its pass along the stock edge, `edge`, and cuts only the corners: 2247
    // mm against 2593 with it; adaptive 7030).
    assert!(om > 170.0 && am <= target);
    if morph.is_none() {
        assert!(al < 3.2 * ol && at < 2.5 * ot);
    } else {
        // The morphed passes, one family from the stock's edge to the walls, cost more here:
        // 3.71 times offset's length and 2.83 times its time (D152 keeps them within 30 % of
        // the cheapest other plan of each level; the owner's decision to keep). The bounds sit
        // just above, so the production plan's cost is held.
        assert!(al < 3.8 * ol && at < 2.9 * ot, "{al:.0} mm, {at:.0}");
    }
}

/// Pieces of the passes around the stock that open towards a boss end on one side of its band
/// and start on the other: the plan cuts a bridge along one of the region's passes round the
/// boss's cleared sides and links on from its end. Every bridge is cut within the plan's limit,
/// measured apart from the planner on the layer as the moves before it left it; a link goes on
/// from the end of each, and that link, like every other, cuts nothing (at most `LINK_DEG`),
/// running through what the level has cut or in air beside the stock.
#[test]
fn bridges_round_a_boss_are_cut_within_the_target_and_linked_through_cleared_space() {
    let (part, c) = stepped();
    let (plan, report) = unmorphed(&adaptive(), &c, &part);
    assert!(!report.bridges.is_empty(), "no bridge was cut");
    let target = pathcraft_job::ADAPTIVE_TARGET_DEG;
    let r = c.tool.effective_diameter() / 2.0;
    let sampling = Sampling {
        spacing: 0.03,
        max_samples: 10_000_000,
    };
    // Each bridge is in the plan, and measured on the layer less the moves before it.
    for b in &report.bridges {
        let moves: Vec<Segment> = plan
            .toolpath
            .chains
            .iter()
            .filter(|ch| ch.points[0].z == b.z && ch.points.len() > 1)
            .flat_map(|ch| engagement::chain_moves(ch, plan.toolpath.axis).unwrap())
            .collect();
        let a = b.moves[0].a;
        let i = moves
            .iter()
            .position(|m| (m.a - a).length() < 1e-9 && (m.b - b.moves[0].b).length() < 1e-6)
            .unwrap_or_else(|| panic!("z = {}: the bridge from {a} is not in the plan", b.z));
        let mut after = layer(&c, &TIERS, b.z);
        for m in &moves[..i] {
            after = engagement::remove_swept(&after, m, r).unwrap();
        }
        let p = engagement::along(&after, &b.moves, r, sampling).unwrap();
        assert!(
            p.max.to_degrees() <= target - PLAN_MARGIN_DEG + 0.5,
            "z = {}: the bridge from {a} engages {:.2}°",
            b.z,
            p.max.to_degrees()
        );
        // It cuts: it is not a link in disguise.
        assert!(p.max.to_degrees() > LINK_DEG, "z = {}: {a}", b.z);
    }
    // No link is empty (a bridge that ends where the next piece is entered needs none).
    for l in &report.links {
        let len: f64 = l.moves.iter().map(Segment::length).sum();
        assert!(len > 0.0, "z = {}: an empty link", l.z);
    }
    // A link leaves from the end of a bridge, and every link cuts nothing.
    let links = link_engagement(&c, &plan, &report, &|z| layer(&c, &TIERS, z));
    let mut after_bridge = 0;
    for b in &report.bridges {
        let end = b.moves.last().unwrap().b;
        for (l, deg) in report.links.iter().zip(&links) {
            if l.z == b.z && (l.moves[0].a - end).length() < 1e-6 {
                after_bridge += 1;
                assert!(*deg <= LINK_DEG, "z = {}: {deg:.3}° after a bridge", l.z);
            }
        }
    }
    assert!(after_bridge > 0, "no link goes on from a bridge");
    assert!(links.iter().all(|d| *d <= LINK_DEG), "{links:?}");
    eprintln!(
        "{} bridges, {after_bridge} links from their ends, {} chains",
        report.bridges.len(),
        plan.toolpath.chains.len()
    );
}

/// A box in the middle of its stock: every level has the same region and the same material.
fn boxed() -> (Mesh, Context) {
    let stock = Aabb3 {
        min: v3(0.0, 0.0, 0.0),
        max: v3(36.0, 28.0, 8.0),
    };
    let mut c = ctx(stock, heights(0.0));
    c.heights.bottom = Some(2.0);
    (cuboid(v3(11.0, 9.0, 0.0), v3(25.0, 19.0, 8.0)), c)
}

fn level_chains(plan: &Plan) -> Vec<(f64, Vec<&Chain>)> {
    let mut out: Vec<(f64, Vec<&Chain>)> = Vec::new();
    for c in &plan.toolpath.chains {
        let z = c.points[0].z;
        match out.last_mut() {
            Some(l) if l.0 == z => l.1.push(c),
            _ => out.push((z, vec![c])),
        }
    }
    out
}

/// Levels under one another with the same region are planned once (the same path at each
/// height), and each is entered from what the level above left: its entries' material stands
/// no higher than the level above where that level's tool went, and never lower than the level
/// above (a rapid stops over it), except beside the stock, where no material stands over the
/// footprint and the rapid goes down to the level.
#[test]
fn levels_under_one_another_share_a_plan_and_are_entered_from_the_level_above() {
    let (part, c) = boxed();
    let (plan, report) = planned(&adaptive(), &c, &part);
    let levels = level_chains(&plan);
    assert_eq!(
        levels.iter().map(|l| l.0).collect::<Vec<_>>(),
        [6.0, 4.0, 2.0]
    );
    let r = c.tool.effective_diameter() / 2.0;
    let beside = |ch: &Chain| outside_stock(&c, ch.points[0].xy()) >= r + EDGE_CLEARANCE - 1e-6;
    let flat = |c: &Chain| c.points.iter().map(|p| p.xy()).collect::<Vec<_>>();
    let first: Vec<_> = levels[0].1.iter().map(|c| flat(c)).collect();
    for (k, (z, chains)) in levels.iter().enumerate() {
        assert!(
            chains.iter().map(|c| flat(c)).eq(first.iter().cloned()),
            "z = {z}"
        );
        let above = if k == 0 { 8.0 } else { levels[k - 1].0 };
        for ch in chains {
            assert!(ch.group == k && ch.points.iter().all(|p| p.z == *z));
            if beside(ch) {
                assert_eq!(ch.material_top, *z, "z = {z}: beside the stock");
                continue;
            }
            assert!(
                ch.material_top >= above && ch.material_top <= 8.0,
                "z = {z}: an entry under material at {}",
                ch.material_top
            );
            // Every other entry lies where the level above's tool stood (the levels share a
            // plan), so the material over it stands at that level's floor exactly, whether or
            // not other moves of that level pass around the footprint.
            assert_eq!(
                ch.material_top, above,
                "z = {z}: the entry at {}",
                ch.points[0]
            );
        }
    }
    assert_eq!(
        report.plunges,
        3 * levels[0].1.iter().filter(|c| c.points.len() == 1).count()
    );
    // Every level's layer is whole under the level above: each is cut within the target.
    let s = c.stock;
    let layer = pathcraft_geom::difference(
        &[rect((s.min.x, s.min.y, s.max.x, s.max.y))],
        &[rect((11.0, 9.0, 25.0, 19.0))],
        OffsetLimits::default(),
    )
    .unwrap();
    for l in cut_levels(&c, &plan, &|_| layer.clone()) {
        assert!(
            l.max_deg <= 90.0 && l.max_deg > 30.0,
            "z = {}: {}",
            l.z,
            l.max_deg
        );
    }
}

/// A level clears only what the setup's earlier operations left there (the in-process
/// material): after offset roughing around the upper boss only the levels under it are cut.
#[test]
fn what_earlier_operations_cut_is_not_cut_again() {
    let (part, c) = stepped();
    let z = adaptive();
    let (first, _) = planned(&z, &c, &part);
    // After offset roughing down to the upper boss's foot (z = 6): the levels above it find
    // nothing, the levels under it are cut as without it.
    let mut upper = c.clone();
    upper.heights.bottom = Some(6.0);
    let rough = plan(&ZLevel::default(), &upper, &part).unwrap();
    let after = rest_ctx(&c, 6.0, 1.5, vec![cut_of(&upper, &rough)]);
    let (rest, report) = planned(&z, &after, &part);
    let above: f64 = rest
        .toolpath
        .chains
        .iter()
        .filter(|c| c.points[0].z > 6.0)
        .map(|c| {
            dense(c)
                .windows(2)
                .map(|w| (w[1] - w[0]).length())
                .sum::<f64>()
        })
        .sum();
    let first_above: f64 = first
        .toolpath
        .chains
        .iter()
        .filter(|c| c.points[0].z > 6.0)
        .map(|c| {
            dense(c)
                .windows(2)
                .map(|w| (w[1] - w[0]).length())
                .sum::<f64>()
        })
        .sum();
    // What is cut there is the pass along the boss's walls, once on each of the three levels:
    // the material's section holds a sliver within its tolerance of them (it never holds less
    // than the stock has). The pass runs round the boss (12 × 10 mm) at the tool's reach.
    let walls = 2.0 * (12.0 + 10.0) + 2.0 * m::PI * (3.0 + WALL_MARGIN);
    assert!(
        above <= 3.0 * walls + 0.1 && above < 0.1 * first_above,
        "{above} mm of {first_above} above z = 6"
    );
    let lower = |p: &Plan| -> Vec<Chain> {
        p.toolpath
            .chains
            .iter()
            .filter(|c| c.points[0].z < 5.9)
            .cloned()
            .map(|mut c| {
                // The material over an entry is the rough's floor here, not this plan's.
                c.material_top = 0.0;
                c.group = 0;
                c
            })
            .collect()
    };
    assert!(!lower(&rest).is_empty() && lower(&rest) == lower(&first));
    assert!(report.max_engagement_deg <= 90.0 - PLAN_MARGIN_DEG + 1e-9);
}

#[test]
fn adaptive_levels_are_the_same_on_any_number_of_threads() {
    let (part, c) = stepped();
    let z = adaptive();
    let p = crate::par::testing::same_on_any_threads(|| plan(&z, &c, &part)).unwrap();
    assert!(p.toolpath.chains.len() >= 6);
    assert!(plan(&z, &c, &part).unwrap() == p);
}

#[test]
fn a_cancel_stops_the_adaptive_levels_at_its_checkpoint() {
    let (part, mut c) = boxed();
    c.heights.bottom = Some(5.0);
    c.heights.step_down = Some(3.0);
    let z = adaptive();
    let n = crate::par::testing::cancels_where_counted(&c, |c| plan(&z, c, &part));
    assert!(n > 100, "{n} checkpoints");
    let files = [
        "zlevel/adaptive.rs",
        "adaptive/walk.rs",
        "adaptive/rings.rs",
    ];
    let inside = crate::par::testing::cancels_inside(&c, &files, |c| plan(&z, c, &part));
    for file in files {
        assert!(
            inside.iter().any(|p| p.contains(file)),
            "no checkpoint in {file}"
        );
    }
}

/// Parameters are hostile (golden rule 3): each bad number is an error at its field under
/// `zlevel/adaptive`, and a set-up the adaptive passes do not take is `unsupported`, never a
/// path.
#[test]
fn hostile_adaptive_parameters_and_set_ups_are_errors() {
    use pathcraft_job::Adaptive;
    let (part, c) = boxed();
    let at = |f: &str| format!("/setups/0/operations/0{f}");
    let check = |c: &Context, a: Adaptive, rest: bool, code: &str, pointer: String| {
        let z = ZLevel {
            adaptive: Some(a),
            rest,
            ..ZLevel::default()
        };
        let e = plan(&z, c, &part).unwrap_err();
        assert_eq!((e.code, &e.pointer), (code, &pointer), "{e:?}");
    };
    let bad = [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, -1.0, 0.0, 1e300];
    for v in bad {
        for (field, a) in [
            (
                "target_engagement_deg",
                Adaptive {
                    target_engagement_deg: v,
                    ..Adaptive::default()
                },
            ),
            (
                "stepover",
                Adaptive {
                    stepover: v,
                    ..Adaptive::default()
                },
            ),
            (
                "corner_radius",
                Adaptive {
                    corner_radius: Some(v),
                    ..Adaptive::default()
                },
            ),
            (
                "loop_radius",
                Adaptive {
                    loop_radius: Some(v),
                    ..Adaptive::default()
                },
            ),
        ] {
            check(
                &c,
                a,
                false,
                code::INVALID_VALUE,
                at(&format!("/kind/zlevel/adaptive/{field}")),
            );
        }
        if v.is_nan() || v.is_infinite() || v < 0.0 {
            let a = Adaptive {
                smoothing_radius: Some(v),
                ..Adaptive::default()
            };
            let field = at("/kind/zlevel/adaptive/smoothing_radius");
            check(&c, a, false, code::INVALID_VALUE, field);
        }
    }
    // A stepover whose straight pass leaves no room under the target.
    let a = Adaptive {
        stepover: 0.5,
        ..Adaptive::default()
    };
    let field = at("/kind/zlevel/adaptive/stepover");
    check(&c, a, false, code::INVALID_VALUE, field);
    // A stepover that would give more passes than the cap is refused before a pass is built.
    let a = Adaptive {
        stepover: 1e-9,
        ..Adaptive::default()
    };
    let field = at("/kind/zlevel/adaptive/stepover");
    check(&c, a, false, code::TOO_LARGE, field);
    // Rest roughing with it, and a tool that is not a flat end mill.
    let rest = at("/kind/zlevel/rest");
    check(&c, Adaptive::default(), true, code::UNSUPPORTED, rest);
    for cutter in [Cutter::Ball { d: 6.0 }, Cutter::Bull { d: 6.0, r: 1.0 }] {
        let mut round = c.clone();
        round.tool = tool(cutter);
        check(
            &round,
            Adaptive::default(),
            false,
            code::UNSUPPORTED,
            at("/tool"),
        );
    }
    // A tool that cannot plunge has no way into the closed levels around the box... but here
    // the stock's edge is open: the levels are entered from beside it, if anywhere. A pocket
    // closed all around is an error that says how the levels are entered.
    let mut no_plunge = c.clone();
    no_plunge.tool.center_cutting = false;
    match plan(&adaptive(), &no_plunge, &part) {
        Ok(p) => assert!(p.toolpath.chains.iter().all(|c| !c.enters_material)),
        Err(e) => {
            assert_eq!(
                (e.code, e.pointer.as_str()),
                (code::INVALID_VALUE, at("/tool").as_str())
            );
            assert!(e.message.contains("two vertical plunges"), "{}", e.message);
        }
    }
}

/// Two boxes with a channel of 6.3 mm between them: a 6 mm tool fits, but not on a pass with
/// the corner radius, so the channel stays. It is reported with its place and levels, and
/// what is left of each layer is no more than what is reported (rule 2).
#[test]
fn what_the_passes_cannot_cut_is_reported_with_its_place_and_levels() {
    let stock = Aabb3 {
        min: v3(0.0, 0.0, 0.0),
        max: v3(40.0, 30.0, 8.0),
    };
    let mut c = ctx(stock, heights(0.0));
    c.heights.bottom = Some(4.0);
    let boxes = [(8.0, 8.0, 17.0, 22.0), (23.3, 8.0, 32.0, 22.0)];
    let mut b = Builder::default();
    for r in boxes {
        b.cuboid(v3(r.0, r.1, 0.0), v3(r.2, r.3, 8.0));
    }
    let part = b.mesh();
    let (plan, report) = planned(&adaptive(), &c, &part);
    let layer = pathcraft_geom::difference(
        &[rect((0.0, 0.0, 40.0, 30.0))],
        &boxes.map(rect),
        OffsetLimits::default(),
    )
    .unwrap();
    let levels = cut_levels(&c, &plan, &|_| layer.clone());
    assert_eq!(levels.iter().map(|l| l.z).collect::<Vec<_>>(), [6.0, 4.0]);
    for (li, l) in levels.iter().enumerate() {
        assert!(l.max_deg <= 90.0, "z = {}: {:.2}°", l.z, l.max_deg);
        // The channel (6.3 × 14 mm) is what is left, less what the loops at its ends reach.
        let left: f64 = l.after.iter().map(Region::area).sum();
        assert!(left > 60.0 && left < 6.3 * 14.0 + 0.5, "{left:.2} mm² left");
        let places: Vec<Vec2> = report
            .corners
            .iter()
            .filter(|p| p.0 == li)
            .map(|p| p.1)
            .collect();
        assert!(
            !places.is_empty()
                && places
                    .iter()
                    .all(|p| p.x > 17.0 && p.x < 23.3 && p.y > 8.0 && p.y < 22.0),
            "{places:?}"
        );
    }
    let in_channel = |d: &&Diagnostic| {
        d.severity == Severity::Warning
            && d.code == code::ENGAGEMENT_LIMITED
            && d.pointer == "/setups/0/operations/0/kind/zlevel/adaptive"
            && d.message.contains("on the levels from z = 6 to 4")
    };
    let notes: Vec<&Diagnostic> = plan.diagnostics.iter().filter(in_channel).collect();
    // One for each side of the channel (the two places lie more than a tool radius apart).
    assert_eq!(notes.len(), 2, "{:?}", plan.diagnostics);
    assert!(
        notes[0].message.contains("near (18.501, 15)") && notes[0].message.contains("not cut"),
        "{}",
        notes[0].message
    );
}

/// A frame flush with the stock's outline, `[0, 36] × [0, 28]` with the opening
/// `[8, 28] × [8, 20]`, 6 mm high: the levels' material is the pocket inside it.
fn frame() -> (Mesh, Context) {
    let mut b = Builder::default();
    let sq = |b: &mut Builder, r: (f64, f64, f64, f64), z: f64| -> Vec<u32> {
        [(r.0, r.1), (r.2, r.1), (r.2, r.3), (r.0, r.3)]
            .iter()
            .map(|&(x, y)| b.v(v3(x, y, z)))
            .collect()
    };
    let (outer, inner) = ((0.0, 0.0, 36.0, 28.0), (8.0, 8.0, 28.0, 20.0));
    let (o0, o1, i0, i1) = (
        sq(&mut b, outer, 0.0),
        sq(&mut b, outer, 6.0),
        sq(&mut b, inner, 0.0),
        sq(&mut b, inner, 6.0),
    );
    for i in 0..4 {
        let j = (i + 1) % 4;
        b.quad(o1[i], o1[j], i1[j], i1[i]); // top
        b.quad(o0[i], i0[i], i0[j], o0[j]); // bottom
        b.quad(o0[i], o0[j], o1[j], o1[i]); // outer walls
        b.quad(i0[i], i1[i], i1[j], i0[j]); // the opening's walls
    }
    let stock = Aabb3 {
        min: v3(0.0, 0.0, 0.0),
        max: v3(36.0, 28.0, 6.0),
    };
    let mut c = ctx(stock, heights(0.0));
    c.heights.step_down = Some(1.5);
    c.heights.bottom = Some(2.0);
    (b.mesh(), c)
}

/// Closed material keeps its entry (D71): a pocket whose levels do not reach the stock's edge
/// is entered with two plunges on each level, never from beside the stock, and cut within the
/// target.
#[test]
fn closed_material_is_entered_with_two_plunges() {
    let (part, c) = frame();
    assert!((volume(&part) - (36.0 * 28.0 - 20.0 * 12.0) * 6.0).abs() < 1e-9);
    let (plan, report) = planned(&adaptive(), &c, &part);
    let pocket = vec![rect((8.0, 8.0, 28.0, 20.0))];
    let levels = cut_levels(&c, &plan, &|_| pocket.clone());
    assert_eq!(levels.len(), 3);
    for l in &levels {
        assert!(
            l.max_deg <= 90.0 && l.max_deg > 30.0,
            "z = {}: {}",
            l.z,
            l.max_deg
        );
        assert_eq!(l.plunges, 2, "z = {}", l.z);
    }
    assert_eq!(report.plunges, 6);
    for ch in &plan.toolpath.chains {
        let p = ch.points[0].xy();
        assert!(p.x > 8.0 && p.x < 28.0 && p.y > 8.0 && p.y < 20.0, "{p}");
        assert!(ch.material_top > ch.points[0].z);
    }
}

/// A fixture where the tool would go beside the stock keeps every level inside the stock's
/// outline, as without the edge entries: the levels are entered as closed material and no
/// tool position comes nearer to the fixture than the tool's radius. A fixture lower than the
/// lowest level less the clearance, or beyond the band the tool would sweep, leaves the edge
/// entries; one with a coordinate that is not finite counts as standing there.
#[test]
fn a_fixture_beside_the_stock_keeps_the_levels_in_the_stock() {
    // The plan production makes (the morphed passes, D152) and the one without them.
    for morph in [Some(MORPH_MARGIN), None] {
        fixture_beside_the_stock(morph);
    }
}

fn fixture_beside_the_stock(morph: Option<f64>) {
    let planned = |z: &ZLevel, c: &Context, part: &Mesh| {
        let (plan, report) = super::plan_morphed(z, c, part, morph).unwrap();
        (plan, report.unwrap())
    };
    let (part, c) = stepped();
    let r = c.tool.effective_diameter() / 2.0;
    let jaw = |x0: f64, top: f64| Aabb3 {
        min: v3(x0, 0.0, -10.0),
        max: v3(x0 + 10.0, 30.0, top),
    };
    let with = |f: Aabb3| {
        let mut c = c.clone();
        c.fixtures = vec![f];
        c
    };
    let beside = |c: &Context, p: &Plan| {
        p.toolpath
            .chains
            .iter()
            .filter(|ch| outside_stock(c, ch.points[0].xy()) >= r + EDGE_CLEARANCE - 1e-6)
            .count()
    };
    let (open, open_report) = planned(&adaptive(), &c, &part);
    assert!(beside(&c, &open) >= 6 && open_report.plunges == 0);

    // A vise jaw 4 mm beside the stock's +x side, as high as the stock: out of reach of the
    // tool along the stock's edge, in reach of the passes beside it (the outermost 4.2 mm
    // out, two passes of 1.2 mm from the one that cuts the stock's first 1.2 mm).
    let clamped = with(jaw(44.0, 10.0));
    let (plan, report) = planned(&adaptive(), &clamped, &part);
    assert_eq!(beside(&clamped, &plan), 0);
    assert!(report.plunges > 0);
    // Nor are the levels' pieces linked round the walls: links belong to levels open beside
    // the stock (the passes around it; the morphed passes need none).
    if morph.is_none() {
        assert!(!open_report.links.is_empty());
    }
    assert!(report.links.is_empty());
    let pos = positions(&plan, 0.2);
    assert!(pos.iter().all(|p| outside_stock(&clamped, p.xy()) <= 1e-9));
    assert!(pos.iter().all(|p| p.x <= 44.0 - r));
    // The same with its top just above the lowest level (3.001) less the clearance, a wide
    // holder reaching a jaw beyond the band, or a box that is not finite.
    let mut holder = c.clone();
    holder.fixtures = vec![jaw(60.0, 60.0)];
    holder.tool.holder = vec![pathcraft_tool::HolderSection {
        z0: 50.0,
        z1: 80.0,
        d0: 50.0,
        d1: 50.0,
    }];
    let mut nan = jaw(44.0, 10.0);
    nan.min.y = f64::NAN;
    for c in [with(jaw(44.0, 2.001 + 1e-3)), holder, with(nan)] {
        let (plan, _) = planned(&adaptive(), &c, &part);
        assert_eq!(beside(&c, &plan), 0, "{:?}", c.fixtures);
    }
    // Lower than that, or beyond the band the tool sweeps: the levels are entered from beside
    // the stock as without the fixture.
    let band = 40.0 + 4.2 + r + EDGE_CLEARANCE;
    for f in [jaw(44.0, 2.001 - 1e-3), jaw(band + 1e-3, 10.0)] {
        let c = with(f);
        let (plan, report) = planned(&adaptive(), &c, &part);
        assert!(beside(&c, &plan) >= 6 && report.plunges == 0, "{f:?}");
        // The tool passes over the low jaw and keeps its radius off the far one.
        assert!(
            positions(&plan, 0.2)
                .iter()
                .all(|p| p.x <= f.min.x - r || p.z >= f.max.z + EDGE_CLEARANCE)
        );
    }
}

/// What the open edge would reach is cut or reported on every level (golden rule 2): a block
/// 2 mm off the stock's edge leaves a strip narrower than the tool beside it. A level planned
/// from the stock's edge reaches the strip from outside the stock; a level kept as closed
/// material (its passes cut apart by the block cost more than the closed entries) cannot, and
/// warns of the strip as unreachable.
#[test]
fn a_strip_the_closed_material_leaves_beside_the_stock_is_reported() {
    let tiers: [Tier; 2] = [
        ((0.0, 0.0, 80.0, 60.0), 3.0),
        ((2.0, 20.0, 40.0, 40.0), 10.0),
    ];
    let stock = Aabb3 {
        min: v3(0.0, 0.0, 0.0),
        max: v3(80.0, 60.0, 10.0),
    };
    let mut c = ctx(stock, heights(0.0));
    c.heights.step_down = Some(1.5);
    c.heights.bottom = Some(3.0);
    let (plan, _) = planned(&adaptive(), &c, &steps(&tiers));
    // The levels whose passes run beside the strip, outside the stock.
    let mut levels: Vec<(f64, bool)> = Vec::new();
    for ch in &plan.toolpath.chains {
        let Some(z) = ch.points.iter().map(|p| p.z).reduce(f64::min) else {
            continue;
        };
        if z < 3.0 + 1e-6 {
            continue;
        }
        let beside = ch
            .points
            .iter()
            .any(|p| (p.z - z).abs() < 1e-9 && p.x < 0.5 && p.y > 21.0 && p.y < 39.0);
        match levels.iter_mut().find(|(lz, _)| (*lz - z).abs() < 1e-9) {
            Some(l) => l.1 |= beside,
            None => levels.push((z, beside)),
        }
    }
    assert!(!levels.is_empty());
    let uncut = levels.iter().any(|&(_, beside)| !beside);
    let reported = plan.diagnostics.iter().any(|d| {
        d.code == code::UNREACHABLE
            && d.message
                .split_once("near (")
                .and_then(|(_, rest)| rest.split_once(')'))
                .and_then(|(xy, _)| xy.split_once(", "))
                .and_then(|(x, y)| Some((x.parse::<f64>().ok()?, y.parse::<f64>().ok()?)))
                .is_some_and(|(x, y)| x < 2.0 && (20.0..=40.0).contains(&y))
    });
    assert!(
        !uncut || reported,
        "levels {levels:?}: {:?}",
        plan.diagnostics
    );
}

/// The in-process material after levels planned as closed material (a vise jaw beside the
/// stock keeps them inside its outline, so they are cleared with loops): its section reads at
/// every level, holds the part and none of what the passes cleared, and a rest pass after it
/// plans on it. One arrangement of every stadium the loops sweep met the arrangement's cap
/// here ("more than 32000000 pieces" at z = 7.5 and 9 with a tolerance of 0.01 mm).
#[test]
fn the_material_after_closed_levels_is_read_and_a_rest_pass_runs() {
    let (part, c) = stepped();
    let mut closed = c.clone();
    closed.fixtures = vec![Aabb3 {
        min: v3(44.0, 0.0, -10.0),
        max: v3(54.0, 30.0, 10.0),
    }];
    // The rough leaves 0.5 mm on the part for the rest pass to take.
    closed.heights.allowance_xy = Some(0.5);
    closed.heights.allowance_z = Some(0.5);
    let (rough, report) = planned(&adaptive(), &closed, &part);
    assert!(report.loops > 300 && report.plunges > 0, "{report:?}");
    let first = cut_of(&closed, &rough);
    let ip = InProcess::new(REST_OP, c.stock, vec![Arc::clone(&first)]);
    for tol in [0.01, crate::rest3d::SECTION_TOL] {
        for z in [4.5, 6.0, 7.5, 9.0] {
            let regions = ip.regions_at(UnitVec3::Z, z, tol).unwrap();
            let held = |p: Vec2| regions.iter().any(|r| r.contains(p));
            // The tier that rises above z stays whole.
            let (t, _) = *TIERS.iter().find(|t| t.1 > z).unwrap();
            for p in [
                ((t.0 + t.2) / 2.0, (t.1 + t.3) / 2.0),
                (t.0 + 0.01, t.1 + 0.01),
                (t.2 - 0.01, t.3 - 0.01),
            ] {
                assert!(held(Vec2::new(p.0, p.1)), "z = {z}, tol {tol}: {p:?}");
            }
            // What the levels cleared is gone: beside the upper boss above 6, and beside the
            // lower tier and in front of the jaw below.
            let cleared = if z > 6.0 {
                [(11.0, 15.0), (29.0, 15.0), (20.0, 8.0)]
            } else {
                [(4.0, 15.0), (36.0, 15.0), (20.0, 3.0)]
            };
            for p in cleared {
                assert!(!held(Vec2::new(p.0, p.1)), "z = {z}, tol {tol}: {p:?}");
            }
        }
    }
    // A rest pass without the allowance reads the material at every level it plans and takes
    // the skin the rough left.
    let mut rc = rest_ctx(&closed, 6.0, 1.5, vec![first]);
    rc.heights.allowance_xy = Some(0.0);
    rc.heights.allowance_z = Some(0.0);
    let rest = ZLevel {
        rest: true,
        ..ZLevel::default()
    };
    let r = plan(&rest, &rc, &part).unwrap();
    assert!(!r.toolpath.chains.is_empty());
}

/// A move that cuts material the levels above left over its layer: deeper than one step.
#[derive(Debug, Clone, Copy)]
struct Deep {
    z: f64,
    /// How far (mm) the material it meets reaches above the level.
    depth: f64,
    /// The material it meets there above the layer (mm²).
    area: f64,
}

/// The moves of `plan` that meet material standing more than one layer above their level,
/// measured apart from the planner in the plan's order: level `levels[k]` (top-down, every
/// level of the plan, with or without chains) has the layer from it up to the level above
/// (`start_top` for the first), whose material is `material(z)`; a move at a level cuts that
/// layer and every layer above it within its radius (a flat end mill cuts everything above its
/// tip), and meets a layer above its own where that layer still holds material.
fn deep_cuts(
    c: &Context,
    plan: &Plan,
    levels: &[f64],
    start_top: f64,
    material: &dyn Fn(f64) -> Vec<Region>,
) -> Vec<Deep> {
    let r = c.tool.effective_diameter() / 2.0;
    let lim = OffsetLimits::default();
    let mut layers: Vec<Vec<Region>> = levels.iter().map(|&z| material(z)).collect();
    let tops: Vec<f64> = std::iter::once(start_top)
        .chain(levels.iter().copied())
        .collect();
    let mut out = Vec::new();
    for chain in &plan.toolpath.chains {
        let z = chain.points[0].z;
        let k = levels
            .iter()
            .position(|&l| l == z)
            .expect("a chain off the levels");
        let moves: Vec<Segment> = if chain.points.len() == 1 {
            let p = chain.points[0].xy();
            vec![Segment {
                a: p,
                b: p,
                bulge: 0.0,
            }]
        } else {
            engagement::chain_moves(chain, plan.toolpath.axis).unwrap()
        };
        for s in &moves {
            let sw = engagement::swept(s, r).unwrap();
            for (i, u) in layers[..=k].iter_mut().enumerate() {
                if i < k {
                    let outside = pathcraft_geom::difference(&sw, u, lim).unwrap();
                    let met = pathcraft_geom::difference(&sw, &outside, lim).unwrap();
                    // Slivers no wider than 0.01 mm are the arithmetic of two bands along one
                    // path (the tool's wall margin is 0.001 mm).
                    let area: f64 = met
                        .iter()
                        .filter(|g| !g.offset(-0.005, lim).unwrap().is_empty())
                        .map(Region::area)
                        .sum();
                    if area > 1e-3 {
                        out.push(Deep {
                            z,
                            depth: tops[i] - z,
                            area,
                        });
                    }
                }
                *u = pathcraft_geom::difference(u, &sw, lim).unwrap();
            }
        }
    }
    out
}

/// The most any move of `plan` engages, degrees, at which level, and what is left of each
/// level's layer after the plan: each move measured with
/// `engagement` on the material of its own level's layer as every move before it left it (a
/// move at a level cuts that layer and every layer above it within its radius), in the plan's
/// order whatever it is.
fn engagement_in_order(
    c: &Context,
    plan: &Plan,
    levels: &[f64],
    material: &dyn Fn(f64) -> Vec<Region>,
) -> (f64, f64, Vec<Vec<Region>>) {
    let r = c.tool.effective_diameter() / 2.0;
    let sampling = Sampling {
        spacing: 0.03,
        max_samples: 10_000_000,
    };
    let mut layers: Vec<Vec<Region>> = levels.iter().map(|&z| material(z)).collect();
    let (mut most, mut at_z) = (0.0f64, f64::NAN);
    for chain in &plan.toolpath.chains {
        let z = chain.points[0].z;
        let k = levels
            .iter()
            .position(|&l| l == z)
            .expect("a chain off the levels");
        let moves: Vec<Segment> = if chain.points.len() == 1 {
            let p = chain.points[0].xy();
            vec![Segment {
                a: p,
                b: p,
                bulge: 0.0,
            }]
        } else {
            engagement::chain_moves(chain, plan.toolpath.axis).unwrap()
        };
        for s in &moves {
            if chain.points.len() > 1 {
                let p =
                    engagement::along(&layers[k], std::slice::from_ref(s), r, sampling).unwrap();
                if p.max.to_degrees() > most {
                    (most, at_z) = (p.max.to_degrees(), z);
                }
            }
            for layer in &mut layers[..=k] {
                *layer = engagement::remove_swept(layer, s, r).unwrap();
            }
        }
    }
    (most, at_z, layers)
}

/// A boss 2.5 mm from the stock's edge on a tier 2 mm from it: the levels above the tier are
/// cleared as closed material, which leaves the strip between the boss and the stock's edge
/// (narrower than the tool from inside); the levels beside the tier have no room for a closed
/// pass and are cleared from beside the stock, whose passes reach into that strip.
const STRIP: [Tier; 3] = [
    ((0.0, 0.0, 80.0, 60.0), 3.0),
    ((2.0, 2.0, 78.0, 58.0), 5.0),
    ((2.5, 20.0, 40.0, 40.0), 10.0),
];

fn strip() -> (Mesh, Context, Vec<f64>) {
    let stock = Aabb3 {
        min: v3(0.0, 0.0, 0.0),
        max: v3(80.0, 60.0, 10.0),
    };
    let mut c = ctx(stock, heights(0.0));
    c.heights.step_down = Some(1.5);
    c.heights.bottom = Some(3.0);
    let part = steps(&STRIP);
    let levels: Vec<f64> = levels(&part, 10.0, 3.0, 1.5, 0.0)
        .unwrap()
        .iter()
        .map(|l| l.z)
        .collect();
    (part, c, levels)
}

/// The roadmap's "a level cuts what a level above left uncut at more than one step's depth":
/// on the strip part the first level beside the tier (z = 4.4) cut the strip the closed levels
/// above left, 5.6 mm deep at a step-down of 1.4 mm (measured with `deep_cuts`). The column is
/// now cut a step at a time from the top, with the lower level's region at each level above,
/// before that level: no move meets material more than one layer above its level, every move
/// keeps within the engagement target, measured apart from the planner in the plan's order,
/// and the strip is cut wherever the lower region reaches it.
#[test]
fn material_a_level_above_left_is_cut_a_step_at_a_time() {
    let (part, c, lv) = strip();
    let (plan, report) = planned(&adaptive(), &c, &part);
    let deep = deep_cuts(&c, &plan, &lv, 10.0, &|z| layer(&c, &STRIP, z));
    assert!(deep.is_empty(), "{deep:?}");
    // The steps up the column come after the levels above and before the level beside the
    // tier: one at each closed level's height.
    let zs: Vec<f64> = plan
        .toolpath
        .chains
        .iter()
        .map(|ch| ch.points[0].z)
        .collect();
    let back = zs.windows(2).position(|w| w[1] > w[0]).unwrap() + 1;
    let is_step = |i: usize| i >= back && zs[i] > lv[4];
    let up: Vec<f64> = (0..zs.len())
        .filter(|&i| is_step(i))
        .map(|i| zs[i])
        .collect();
    assert_eq!(up, lv[..4].to_vec(), "{zs:?}");
    // Without them the level beside the tier cuts the column whole.
    let mut without = plan.clone();
    without.toolpath.chains = (0..zs.len())
        .filter(|&i| !is_step(i))
        .map(|i| plan.toolpath.chains[i].clone())
        .collect();
    let deep = deep_cuts(&c, &without, &lv, 10.0, &|z| layer(&c, &STRIP, z));
    assert!(
        deep.iter()
            .any(|d| d.z == lv[4] && (d.depth - 5.6).abs() < 1e-9 && d.area > 30.0),
        "{deep:?}"
    );
    let target = pathcraft_job::ADAPTIVE_TARGET_DEG;
    let (most, at_z, layers) = engagement_in_order(&c, &plan, &lv, &|z| layer(&c, &STRIP, z));
    assert!(most <= target, "{most:.2}° at z = {at_z}");
    assert!(report.max_engagement_deg <= target - PLAN_MARGIN_DEG + 1e-9);
    // Of the strip (2.5 × 20 mm on the closed levels) only its part over the tier stays,
    // which the lower region does not reach (0.5 × 20 mm), and it stays reported.
    for (z, l) in lv.iter().zip(&layers).take(4) {
        let left: f64 = l.iter().map(Region::area).sum();
        assert!(left < 10.5, "z = {z}: {left:.3} mm² left");
    }
    assert!(
        plan.diagnostics
            .iter()
            .any(|d| d.code == code::UNREACHABLE && d.message.starts_with("material near (1, 30)"))
    );
    assert!(
        plan.diagnostics
            .iter()
            .all(|d| !d.message.contains("more than one step")),
        "{:?}",
        plan.diagnostics
    );
    // The steps keep the wall margin off the part like every level.
    let pos = positions(&plan, 0.2);
    assert!(xy_clearance(&part, &pos, WALL_MARGIN) >= 3.0 + WALL_MARGIN - 1e-6);
}

/// Where the column is not cut from above (the steps turned off here), the level beside the
/// tier keeps its passes off it: no move cuts deeper than a step, and what stands is reported
/// with its place and levels.
#[test]
fn material_a_level_above_left_uncut_is_kept_off_and_reported() {
    let (part, c, lv) = strip();
    crate::zlevel::adaptive::NO_STEPS.with(|s| s.set(true));
    let planned = plan_with_report(&adaptive(), &c, &part);
    crate::zlevel::adaptive::NO_STEPS.with(|s| s.set(false));
    let plan = planned.unwrap().0;
    let deep = deep_cuts(&c, &plan, &lv, 10.0, &|z| layer(&c, &STRIP, z));
    assert!(deep.is_empty(), "{deep:?}");
    let zs: Vec<f64> = plan
        .toolpath
        .chains
        .iter()
        .map(|ch| ch.points[0].z)
        .collect();
    assert!(zs.windows(2).all(|w| w[0] >= w[1]), "{zs:?}");
    let kept: Vec<&Diagnostic> = plan
        .diagnostics
        .iter()
        .filter(|d| d.message.contains("more than one step"))
        .collect();
    // The strip, and on its own a corner piece that joins it by a band thinner than twice
    // COLUMN_TOL (it does not count as one column with it, `staying`).
    assert!(
        kept.iter()
            .all(|d| (d.severity, d.code) == (Severity::Warning, code::ENGAGEMENT_LIMITED)),
        "{:?}",
        plan.diagnostics
    );
    assert_eq!(
        kept.iter()
            .filter(|d| d.message.contains("on the levels from z = 4.4 to 3.001"))
            .count(),
        1,
        "{:?}",
        plan.diagnostics
    );
    assert!(kept.len() <= 2, "{:?}", plan.diagnostics);
    let (most, _, _) = engagement_in_order(&c, &plan, &lv, &|z| layer(&c, &STRIP, z));
    assert!(most <= pathcraft_job::ADAPTIVE_TARGET_DEG);
}

/// Two pieces a level left that lie closer than twice their growth are kept off as one: grown
/// one by one they overlapped, and the difference with the face could not close a boundary
/// (corpus 17 at stepover 0.15 and step-down 0.5). Pieces further apart stay apart.
#[test]
fn pieces_kept_off_that_grow_into_one_another_are_kept_off_as_one() {
    use crate::zlevel::adaptive::off;
    let face = rect((0.0, 0.0, 20.0, 20.0));
    for (gap, holes) in [(0.004, 1), (0.03, 2), (2.0, 2)] {
        let keep = [
            rect((5.0, 5.0, 10.0 - gap / 2.0, 15.0)),
            rect((10.0 + gap / 2.0, 5.0, 15.0, 15.0)),
        ];
        let parts = off(&face, &keep).unwrap();
        assert_eq!(parts.len(), 1, "gap {gap}");
        assert_eq!(parts[0].holes().len(), holes, "gap {gap}");
        // The face less the pieces and a band at most twice COLUMN_TOL wide round them.
        let kept = 400.0 - parts[0].area();
        let pieces = 2.0 * 10.0 * (5.0 - gap / 2.0);
        assert!(kept >= pieces - 1e-9, "gap {gap}: {kept} < {pieces}");
        assert!(
            kept <= pieces + 2.0 * 40.0 * 0.01 + 0.2,
            "gap {gap}: {kept}"
        );
    }
}

/// What stays standing in the pieces a level above left and the parts kept off them share no
/// area: a spike of a piece thinner than twice COLUMN_TOL is left out of the opened piece the
/// parts are kept off, so it falls to a part, and it is not counted as staying too. Counted
/// both ways, the material the levels left overlapped itself, and the next boolean operation
/// failed to close a boundary (corpus 17 at z = -14 with the closed plan kept there, #437).
#[test]
fn what_stays_and_the_parts_kept_off_it_share_no_area() {
    use crate::zlevel::adaptive::off;
    use crate::zlevel::adaptive::staying;
    let face = rect((0.0, 0.0, 20.0, 20.0));
    // A block with a spike 0.004 mm wide and 3 mm long on its top.
    let piece = Region::new(
        Polyline::new(
            [
                (5.0, 5.0),
                (10.0, 5.0),
                (10.0, 10.0),
                (7.502, 10.0),
                (7.502, 13.0),
                (7.498, 13.0),
                (7.498, 10.0),
                (5.0, 10.0),
            ]
            .iter()
            .map(|&(x, y)| Vertex::line(Vec2::new(x, y)))
            .collect(),
            true,
        )
        .unwrap(),
        vec![],
    )
    .unwrap();
    let keep = [piece];
    let stays = staying(std::slice::from_ref(&face), &keep).unwrap();
    let parts = off(&face, &keep).unwrap();
    assert!(!stays.is_empty() && !parts.is_empty());
    let area = |rs: &[Region]| rs.iter().map(Region::area).sum::<f64>();
    for part in &parts {
        let outside =
            pathcraft_geom::difference(&stays, std::slice::from_ref(part), OffsetLimits::default())
                .unwrap();
        let shared = area(&stays) - area(&outside);
        assert!(shared.abs() <= 1e-12, "{shared} mm² shared with a part");
    }
    // The block stays, less a band at most COLUMN_TOL deep at its corners; the spike does not.
    assert!((area(&stays) - 25.0).abs() <= 1e-3, "{}", area(&stays));
}
