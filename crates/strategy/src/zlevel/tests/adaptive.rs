//! Z-level roughing with adaptive passes (M4.7): the engagement of every level measured apart
//! from the planner, what is left, the entries, the material of earlier operations, and the
//! path against offset passes.

use super::*;
use crate::adaptive::PLAN_MARGIN_DEG;
use crate::adaptive::Report;
use crate::engagement;
use crate::engagement::Sampling;
use pathcraft_geom::Polyline;
use pathcraft_geom::Region;
use pathcraft_geom::Segment;
use pathcraft_geom::Vertex;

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

fn planned(z: &ZLevel, c: &Context, part: &Mesh) -> (Plan, Report) {
    let (plan, report) = plan_with_report(z, c, part).unwrap();
    (plan, report.unwrap())
}

/// The exit criterion's first half on a 3D part (D71): on every level of a stepped part no
/// level move passes the target, measured with `engagement` on the layer's material as the
/// moves before it left it, the entries included; the tool keeps off the part; and nothing a
/// tool of this diameter reaches is left beyond what the plan reports.
#[test]
fn every_level_of_a_stepped_part_is_cut_within_the_target() {
    let (part, c) = stepped();
    let z = adaptive();
    let target = pathcraft_job::ADAPTIVE_TARGET_DEG;
    let (plan, report) = planned(&z, &c, &part);
    let levels = cut_levels(&c, &plan, &|z| layer(&c, &TIERS, z));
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
    // The tool keeps the wall margin off the part, on walls and floors.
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
    // Offset passes slot: that is what the adaptive passes are for.
    assert!(om > 170.0 && am <= target);
    assert!(al < 6.0 * ol && at < 4.0 * ot);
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
/// above (a rapid stops over it).
#[test]
fn levels_under_one_another_share_a_plan_and_are_entered_from_the_level_above() {
    let (part, c) = boxed();
    let (plan, report) = planned(&adaptive(), &c, &part);
    let levels = level_chains(&plan);
    assert_eq!(
        levels.iter().map(|l| l.0).collect::<Vec<_>>(),
        [6.0, 4.0, 2.0]
    );
    let flat = |c: &Chain| c.points.iter().map(|p| p.xy()).collect::<Vec<_>>();
    let first: Vec<_> = levels[0].1.iter().map(|c| flat(c)).collect();
    for (k, (z, chains)) in levels.iter().enumerate() {
        assert!(
            chains.iter().map(|c| flat(c)).eq(first.iter().cloned()),
            "z = {z}"
        );
        let above = if k == 0 { 8.0 } else { levels[k - 1].0 };
        for c in chains {
            assert!(c.group == k && c.points.iter().all(|p| p.z == *z));
            assert!(
                c.material_top >= above && c.material_top <= 8.0,
                "z = {z}: an entry under material at {}",
                c.material_top
            );
        }
        // Every entry lies where the level above's tool stood (the levels share a plan), so
        // the material over it stands at that level's floor exactly, whether or not other
        // moves of that level pass around the footprint.
        for c in chains {
            assert_eq!(
                c.material_top, above,
                "z = {z}: the entry at {}",
                c.points[0]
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
    // What is cut there is the pass along the boss's walls: the material's section holds a
    // sliver within its tolerance of them (it never holds less than the stock has).
    assert!(
        above < 0.05 * first_above,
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
    assert!(p.toolpath.chains.len() > 10);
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
