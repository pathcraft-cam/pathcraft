//! Rest pocketing (`pocket.rest`, M4.8): the material an earlier tool left, cleared with a
//! smaller one.

use super::leftover::intersect;
use super::*;
use crate::material::Cut;
use crate::material::InProcess;
use crate::plan;
use crate::track::Track;
use pathcraft_geom::Aabb3;
use pathcraft_geom::UnitVec3;
use pathcraft_geom::Vec3;
use pathcraft_geom::Vertex;
use pathcraft_geom::regions_from_loops;
use pathcraft_job::Heights;
use pathcraft_job::OpKind;
use pathcraft_job::Selection;
use pathcraft_job::ToolAxis;
use pathcraft_tool::Cutter;
use pathcraft_tool::Tool;
use std::sync::Arc;

const OP: &str = "/setups/0/operations/1";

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

fn poly(pts: &[(f64, f64)]) -> Polyline {
    Polyline::new(
        pts.iter()
            .map(|&(x, y)| Vertex::line(Vec2::new(x, y)))
            .collect(),
        true,
    )
    .unwrap()
}

/// The 40 × 30 mm pocket with sharp corners, from (10, 10).
fn square() -> Polyline {
    poly(&[(10.0, 10.0), (50.0, 10.0), (50.0, 40.0), (10.0, 40.0)])
}

fn stock() -> Aabb3 {
    Aabb3 {
        min: Vec3::new(0.0, 0.0, -10.0),
        max: Vec3::new(60.0, 50.0, 0.0),
    }
}

fn ctx(curves: Vec<Polyline>, d: f64, op: &str) -> Context {
    Context {
        op_pointer: op.into(),
        setup_pointer: "/setups/0".into(),
        tool: tool(d),
        tool_axis: ToolAxis::default(),
        stock: stock(),
        wcs_origin: Vec3::ZERO,
        part_top: Some(0.0),
        heights: Heights {
            bottom: Some(-3.0),
            step_down: Some(1.5),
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

fn pocket(rest: bool, pattern: PocketPattern) -> OpKind {
    OpKind::Pocket(Pocket {
        clears: None,
        stepover: 0.4,
        pattern,
        angle: 0.0,
        direction: CutDirection::Climb,
        rest,
        feed_modulation: false,
    })
}

/// The rough (`rough_d`, a full pocket of `curves`) planned as operation 0, and the context of
/// the rest pocket (`d`) after it, as operation 1.
fn after_rough(curves: Vec<Polyline>, rough_d: f64, d: f64) -> (Plan, Context) {
    let rough = plan(
        &pocket(false, PocketPattern::Offset),
        &ctx(curves.clone(), rough_d, "/setups/0/operations/0"),
    )
    .unwrap();
    let mut c = ctx(curves, d, OP);
    c.material = Some(Arc::new(InProcess::new(
        OP,
        stock(),
        vec![Arc::new(Cut {
            op_pointer: "/setups/0/operations/0".into(),
            tool: tool(rough_d),
            toolpath: rough.toolpath.clone(),
        })],
    )));
    (rough, c)
}

/// The material inside `region` at height `z` after `cuts` (tolerance 1e-3 mm), and its area.
fn left_in(region: &Region, cuts: Vec<Arc<Cut>>, z: f64) -> f64 {
    let section = InProcess::new(OP, stock(), cuts)
        .regions_at(UnitVec3::Z, z, 1e-3)
        .unwrap();
    intersect(std::slice::from_ref(region), &section)
        .unwrap()
        .iter()
        .map(Region::area)
        .sum()
}

fn cut(op: usize, d: f64, toolpath: &Toolpath) -> Arc<Cut> {
    Arc::new(Cut {
        op_pointer: format!("/setups/0/operations/{op}"),
        tool: tool(d),
        toolpath: toolpath.clone(),
    })
}

fn length(p: &Plan) -> f64 {
    p.toolpath
        .chains
        .iter()
        .map(|c| {
            crate::dense(c)
                .windows(2)
                .map(|w| (w[1] - w[0]).length())
                .sum::<f64>()
        })
        .sum()
}

fn seg_dist(p: Vec2, a: Vec2, b: Vec2) -> f64 {
    let d = b - a;
    let t = ((p - a).dot(d) / d.dot(d)).clamp(0.0, 1.0);
    (p - (a + d * t)).length()
}

/// Distance from `p` to the square's walls.
fn to_walls(p: Vec2) -> f64 {
    let c = [(10.0, 10.0), (50.0, 10.0), (50.0, 40.0), (10.0, 40.0)].map(|(x, y)| Vec2::new(x, y));
    (0..4)
        .map(|i| seg_dist(p, c[i], c[(i + 1) % 4]))
        .fold(f64::INFINITY, f64::min)
}

/// The analytic case: a 6 mm rough leaves a fillet of radius 3 in each corner, (4 − π)·3² in
/// all four ((1 − π/4)·r² each); the 2 mm rest pass leaves (4 − π)·1². Measured on the
/// in-process material within its tolerance: the sections are at most 1e-3 mm above the true
/// material, plus the wall margin both tools keep (a band of at most 0.002 mm along the 140 mm
/// of walls).
#[test]
fn a_rest_pass_shrinks_the_corner_fillets_to_its_own_radius() {
    let region = &regions_from_loops(&[square()]).unwrap()[0];
    for pattern in [PocketPattern::Offset, PocketPattern::Zigzag] {
        let (rough, c) = after_rough(vec![square()], 6.0, 2.0);
        let rest = plan(&pocket(true, pattern), &c).unwrap();
        assert!(!rest.toolpath.chains.is_empty());
        let band = 0.002 * 140.0 + 0.01;
        for z in [-3.0, -2.0, -0.5] {
            let before = left_in(region, vec![cut(0, 6.0, &rough.toolpath)], z);
            let after = left_in(
                region,
                vec![cut(0, 6.0, &rough.toolpath), cut(1, 2.0, &rest.toolpath)],
                z,
            );
            let want_before = (4.0 - m::PI) * 9.0;
            let want_after = 4.0 - m::PI;
            assert!(
                before >= want_before - 0.01 && before <= want_before + band,
                "{pattern:?} z = {z}: {before} vs {want_before}"
            );
            assert!(
                after >= want_after - 0.01 && after <= want_after + band,
                "{pattern:?} z = {z}: {after} vs {want_after}"
            );
        }
        // The tool centre never leaves the zone: the radius and the wall margin from the walls.
        for ch in &rest.toolpath.chains {
            for q in crate::dense(ch) {
                assert!(region.contains(q.xy()), "{q}");
                assert!(to_walls(q.xy()) >= 1.0 + crate::WALL_MARGIN - 1e-6, "{q}");
            }
        }
        // It cuts near the corners only: far less path than a full pocket with the same tool,
        // every point within the rough's radius plus the rest tool's of a corner.
        let full = plan(
            &pocket(false, pattern),
            &ctx(vec![square()], 2.0, "/setups/0/operations/1"),
        )
        .unwrap();
        let (lr, lf) = (length(&rest), length(&full));
        // A zigzag rest pass joins its lines along the zone's edge in each corner (one chain where
        // there were two, for a few connectors' length): 3.2 % of the full pocket.
        assert!(lr < 0.035 * lf, "{pattern:?}: {lr} of {lf}");
        for ch in &rest.toolpath.chains {
            for q in crate::dense(ch) {
                let near = [(10.0, 10.0), (50.0, 10.0), (50.0, 40.0), (10.0, 40.0)]
                    .iter()
                    .map(|&(x, y)| (q.xy() - Vec2::new(x, y)).length())
                    .fold(f64::INFINITY, f64::min);
                assert!(near < 3.0 + 1.0 + 0.5, "{pattern:?}: {q}");
            }
        }
        // The unreachable corners of the 2 mm tool are still reported.
        let unreachable = rest
            .diagnostics
            .iter()
            .filter(|d| d.code == code::UNREACHABLE)
            .count();
        assert_eq!(unreachable, 4, "{:?}", rest.diagnostics);
    }
}

/// The context `c` with its rough cut by a tool whose shank is narrower than its cutter: the
/// material model is the same (it takes the cutter's radius above the tip), but no pass is
/// opened in air, so every pass is the closed ring entered from above.
fn necked(c: Context, rough: &Plan, rough_d: f64) -> Context {
    let mut t = tool(rough_d);
    t.shank_d = rough_d / 2.0;
    Context {
        material: Some(Arc::new(InProcess::new(
            OP,
            stock(),
            vec![Arc::new(Cut {
                op_pointer: "/setups/0/operations/0".into(),
                tool: t,
                toolpath: rough.toolpath.clone(),
            })],
        ))),
        ..c
    }
}

/// With no pass opened in air (a necked rough tool), every chain enters from above the
/// material: its `material_top` is at least the highest material under the tool at its start,
/// after the rough and the chains of the rest pass's own earlier levels cut before it in its
/// order (sampled on a 0.05 mm heightfield, as the oracle samples), and below the stock top
/// where the level above cleared the corner (rapids stop 1 mm above the remaining material).
#[test]
fn rest_entries_stop_above_the_remaining_material() {
    let (rough, c) = after_rough(vec![square()], 6.0, 2.0);
    let c = necked(c, &rough, 6.0);
    let mut heights = c.heights;
    heights.step_down = Some(1.0);
    let c = Context { heights, ..c };
    let rest = plan(&pocket(true, PocketPattern::Offset), &c).unwrap();
    let chains = &rest.toolpath.chains;
    let mut levels: Vec<f64> = chains.iter().map(|c| c.points[0].z).collect();
    levels.sort_by(|a, b| b.total_cmp(a));
    levels.dedup();
    assert_eq!(levels, [-1.0, -2.0, -3.0]);
    let mut tight = 0;
    // The heightfields after the rough and each set of earlier chains, by their indices.
    let mut fields: Vec<(Vec<usize>, crate::material::Heightfield)> = Vec::new();
    for (i, ch) in chains.iter().enumerate() {
        let z = ch.points[0].z;
        let earlier: Vec<usize> = (0..i).filter(|&j| chains[j].points[0].z > z).collect();
        let k = match fields.iter().position(|(e, _)| *e == earlier) {
            Some(k) => k,
            None => {
                let before = InProcess::new(
                    OP,
                    stock(),
                    vec![
                        cut(0, 6.0, &rough.toolpath),
                        cut(
                            1,
                            2.0,
                            &Toolpath {
                                axis: UnitVec3::Z,
                                chains: earlier.iter().map(|&j| chains[j].clone()).collect(),
                                reorder: false,
                                links: Vec::new(),
                            },
                        ),
                    ],
                );
                let hf = before.heightfield(UnitVec3::Z, 0.05, 1e-3).unwrap();
                fields.push((earlier, hf));
                fields.len() - 1
            }
        };
        let hf = &fields[k].1;
        assert!(ch.enters_material);
        let s = ch.points[0].xy();
        let (nx, ny) = hf.dims();
        let mut top = f64::NEG_INFINITY;
        for i in 0..nx {
            for j in 0..ny {
                let q = hf.centre(i, j).unwrap();
                if (q - s).length() <= 1.0 {
                    top = top.max(hf.top(i, j).unwrap());
                }
            }
        }
        assert!(
            ch.material_top >= top - 1e-9,
            "level {z}: {} < {top}",
            ch.material_top
        );
        let lk = levels.iter().position(|&l| l == z).unwrap();
        if lk == 0 {
            assert_eq!(ch.material_top, 0.0);
        } else if ch.material_top == levels[lk - 1] {
            tight += 1;
        }
    }
    assert!(tight > 0, "no entry used the level above");
}

/// With `rest: false` the material changes nothing: the plan is the same with or without it.
#[test]
fn without_rest_the_material_changes_nothing() {
    let (_, c) = after_rough(vec![square()], 6.0, 2.0);
    let none = Context {
        material: None,
        ..c.clone()
    };
    for pattern in [PocketPattern::Offset, PocketPattern::Zigzag] {
        let k = pocket(false, pattern);
        assert_eq!(plan(&k, &c).unwrap(), plan(&k, &none).unwrap());
    }
}

#[test]
fn rest_without_an_earlier_operation_is_an_error() {
    let mut c = ctx(vec![square()], 2.0, OP);
    let e = plan(&pocket(true, PocketPattern::Offset), &c).unwrap_err();
    assert_eq!(e.code, code::UNSUPPORTED);
    assert_eq!(e.pointer, format!("{OP}/kind/pocket/rest"));
    c.material = Some(Arc::new(InProcess::new(OP, stock(), vec![])));
    let e = plan(&pocket(true, PocketPattern::Offset), &c).unwrap_err();
    assert_eq!(e.code, code::INVALID_VALUE);
    assert_eq!(e.pointer, format!("{OP}/kind/pocket/rest"));
    assert!(e.message.contains("no enabled operation"), "{}", e.message);
    // The tool axis is checked first, as for every pocket.
    c.tool_axis = ToolAxis::Fixed([1.0, 0.0, 0.0]);
    let e = plan(&pocket(true, PocketPattern::Offset), &c).unwrap_err();
    assert_eq!(e.code, code::UNSUPPORTED_AXIS_MODE);
}

/// A round pocket roughed with the same small tool leaves only the model's tolerance band along
/// its wall: the rest pocket finds nothing to cut and says so, with no chain.
#[test]
fn nothing_left_is_a_warning_and_no_chain() {
    let circle = Polyline::new(
        vec![
            Vertex::arc(Vec2::new(40.0, 25.0), 1.0),
            Vertex::arc(Vec2::new(20.0, 25.0), 1.0),
        ],
        true,
    )
    .unwrap();
    let (_, c) = after_rough(vec![circle], 2.0, 2.0);
    let p = plan(&pocket(true, PocketPattern::Offset), &c).unwrap();
    assert!(p.toolpath.chains.is_empty());
    let w: Vec<_> = p
        .diagnostics
        .iter()
        .filter(|d| d.code == code::NOTHING_TO_CUT)
        .collect();
    assert_eq!(w.len(), 1, "{:?}", p.diagnostics);
    assert_eq!(w[0].severity, Severity::Warning);
    assert_eq!(w[0].pointer, format!("{OP}/kind/pocket/rest"));
}

/// A 1 mm rough leaves corner fillets of (1 − π/4)·0.25 = 0.054 mm², below `rest::MIN_AREA`:
/// the rest pocket leaves them, with an info that names the largest, and cuts nothing.
#[test]
fn crumbs_below_the_minimum_area_are_left_and_reported() {
    let (_, c) = after_rough(vec![square()], 1.0, 0.5);
    let p = plan(&pocket(true, PocketPattern::Offset), &c).unwrap();
    assert!(
        p.toolpath.chains.is_empty(),
        "{:?}",
        p.toolpath.chains.len()
    );
    let info: Vec<_> = p
        .diagnostics
        .iter()
        .filter(|d| d.code == code::SMALL_LEFTOVER)
        .collect();
    assert_eq!(info.len(), 1, "{:?}", p.diagnostics);
    assert_eq!(info[0].severity, Severity::Info);
    // Four corners on each of the two levels.
    assert!(
        info[0].message.starts_with("8 pieces"),
        "{}",
        info[0].message
    );
    assert!(p.diagnostics.iter().any(|d| d.code == code::NOTHING_TO_CUT));
}

/// The rest pocket after a Ø6 rough that left 0.3 mm on the walls (`allowance_xy`), with feed
/// modulation, and its context.
fn modulated_rest() -> (Plan, Context) {
    let curves = vec![square()];
    let mut rc = ctx(curves.clone(), 6.0, "/setups/0/operations/0");
    rc.heights.allowance_xy = Some(0.3);
    let rough = plan(&pocket(false, PocketPattern::Offset), &rc).unwrap();
    let mut c = ctx(curves, 2.0, OP);
    c.material = Some(Arc::new(InProcess::new(
        OP,
        stock(),
        vec![cut(0, 6.0, &rough.toolpath)],
    )));
    let kind = OpKind::Pocket(Pocket {
        clears: None,
        stepover: 0.4,
        pattern: PocketPattern::Offset,
        angle: 0.0,
        direction: CutDirection::Climb,
        rest: true,
        feed_modulation: true,
    });
    (plan(&kind, &c).unwrap(), c)
}

/// The distance from `p` to the nearest corner of the square.
fn to_corner(p: Vec2) -> f64 {
    [(10.0, 10.0), (50.0, 10.0), (50.0, 40.0), (10.0, 40.0)]
        .iter()
        .map(|&(x, y)| (p - Vec2::new(x, y)).length())
        .fold(f64::INFINITY, f64::min)
}

/// A rest pass with feed modulation reads the material the rough left, not the stock: along the
/// walls it meets the 0.3 mm the rough left, in the corners the rough's fillets as well, so the
/// engagement is higher there. Replayed level by level on the same material, the samples within
/// 3 mm of a corner engage more than those along the walls, and every move's scale is what the
/// engagement gives: the moves that reach a corner run slower than the cut feed, none of them at
/// the stock's full-slot engagement.
#[test]
fn a_modulated_rest_pass_slows_down_in_the_corners_the_rough_left() {
    let (p, c) = modulated_rest();
    assert!(!p.toolpath.chains.is_empty());
    let region = &regions_from_loops(&[square()]).unwrap()[0];
    let sampling = crate::engagement::Sampling {
        spacing: FEED_SAMPLE_SPACING,
        max_samples: MAX_FEED_SAMPLES,
    };
    let (mut corner, mut wall) = (0.0f64, 0.0f64);
    // Each level's material, updated by its chains in their order (the pieces come depth-first,
    // so the levels interleave).
    let mut materials: Vec<(f64, Vec<Region>)> = Vec::new();
    for ch in &p.toolpath.chains {
        assert_eq!(ch.feed_scale.len() + 1, ch.points.len());
        let z = ch.points[0].z;
        let k = match materials.iter().position(|(l, _)| *l == z) {
            Some(k) => k,
            None => {
                let mat = material_at(&c, UnitVec3::Z, region, z, OP).unwrap();
                assert!(!mat.is_empty());
                materials.push((z, mat));
                materials.len() - 1
            }
        };
        let material = &mut materials[k].1;
        let moves = crate::engagement::chain_moves(ch, UnitVec3::Z).unwrap();
        let (profile, after) =
            crate::engagement::along_removing(material, &moves, 1.0, sampling).unwrap();
        for s in &profile.samples {
            let a = s.engagement.angle;
            if to_corner(s.centre) < 3.0 {
                corner = corner.max(a);
            } else if to_corner(s.centre) > 6.0 {
                wall = wall.max(a);
            }
        }
        *material = after;
    }
    assert!(wall > 0.0, "the walls' 0.3 mm is engaged");
    assert!(corner > 1.2 * wall, "corner {corner} vs wall {wall}");
    // Not the full slot of the stock: the rough's material is what is read.
    assert!(corner < 0.95 * m::PI, "{corner}");
    let scales: Vec<f64> = p
        .toolpath
        .chains
        .iter()
        .flat_map(|c| c.feed_scale.iter().copied())
        .collect();
    assert!(
        scales
            .iter()
            .all(|s| (feed::MIN_SCALE..=feed::MAX_SCALE).contains(s))
    );
    assert!(scales.iter().any(|&s| s < 1.0), "{scales:?}");
    // The same rest pocket without modulation has the same paths.
    let mut plain = c.clone();
    plain.op_pointer = OP.into();
    let unmodulated = plan(&pocket(true, PocketPattern::Offset), &plain).unwrap();
    assert_eq!(unmodulated.toolpath.chains.len(), p.toolpath.chains.len());
    for (a, b) in unmodulated.toolpath.chains.iter().zip(&p.toolpath.chains) {
        assert_eq!(a.points, b.points);
        assert!(a.feed_scale.is_empty());
    }
}

/// A rest pass that runs where nothing is left (the level's material empty): every move at the
/// most feed modulation allows, and the info that says so.
#[test]
fn a_rest_pass_in_air_runs_at_the_highest_scale() {
    let (p, c) = modulated_rest();
    let region = &regions_from_loops(&[square()]).unwrap()[0];
    let mut chains = p.toolpath.chains.clone();
    let level_of = vec![0; chains.len()];
    // A level above the stock: its material is empty.
    let mut tally = Tally::default();
    let m = Modulation {
        radius: 1.0,
        stepover: 0.4,
        max_samples: MAX_FEED_SAMPLES,
    };
    modulate_region(
        &c,
        UnitVec3::Z,
        region,
        &[5.0],
        &level_of,
        &mut chains,
        &m,
        &mut tally,
    )
    .unwrap();
    for ch in &chains {
        assert_eq!(ch.feed_scale.len() + 1, ch.points.len());
        assert!(
            ch.feed_scale.iter().all(|&s| s == feed::MAX_SCALE),
            "{:?}",
            ch.feed_scale
        );
    }
    let notes = tally.diagnostics(OP);
    assert_eq!(notes.len(), 1, "{notes:?}");
    assert_eq!(notes[0].severity, Severity::Info);
    assert_eq!(notes[0].code, code::FEED_SCALE_BOUND);
}

/// More engagement samples in a chain than the cap is `too_large` at the operation's
/// `feed_modulation`, never a rest pocket at the plain feed.
#[test]
fn a_rest_pass_over_the_sample_cap_is_too_large() {
    let (p, c) = modulated_rest();
    let region = &regions_from_loops(&[square()]).unwrap()[0];
    let mut chains = p.toolpath.chains.clone();
    let z = chains[0].points[0].z;
    let level_of = vec![0; chains.len()];
    let m = Modulation {
        radius: 1.0,
        stepover: 0.4,
        max_samples: 10,
    };
    let e = modulate_region(
        &c,
        UnitVec3::Z,
        region,
        &[z],
        &level_of,
        &mut chains,
        &m,
        &mut Tally::default(),
    )
    .unwrap_err();
    assert_eq!(e.code, code::TOO_LARGE);
    assert_eq!(e.pointer, format!("{OP}/kind/pocket/feed_modulation"));
}

/// Rest and feed modulation together plan (they were `unsupported` before): every move of
/// every chain has its scale.
#[test]
fn rest_with_feed_modulation_plans() {
    let (_, c) = after_rough(vec![square()], 6.0, 2.0);
    let kind = OpKind::Pocket(Pocket {
        clears: None,
        stepover: 0.4,
        pattern: PocketPattern::Offset,
        angle: 0.0,
        direction: CutDirection::Climb,
        rest: true,
        feed_modulation: true,
    });
    let p = plan(&kind, &c).unwrap();
    assert!(!p.toolpath.chains.is_empty());
    for ch in &p.toolpath.chains {
        assert_eq!(ch.feed_scale.len() + 1, ch.points.len());
    }
}

/// The safety property itself, measured independently: after a flat or a ball Ø6 rough, at 1 %,
/// 50 % and 99 % of the way up each layer of a rest pass (0.75 mm levels), the true scale of
/// every move on the material there is never below the scale the plan gave it, so no move cuts
/// a larger chip than the nominal one anywhere in its layer.
#[test]
fn a_rest_scale_is_never_above_the_true_scale_in_its_layer() {
    for ball in [false, true] {
        let curves = vec![square()];
        let rc = ctx(curves.clone(), 6.0, "/setups/0/operations/0");
        let rough = plan(&pocket(false, PocketPattern::Offset), &rc).unwrap();
        let mut c = ctx(curves, 2.0, OP);
        c.heights.step_down = Some(0.75);
        let mut t = tool(6.0);
        if ball {
            t.cutter = Cutter::Ball { d: 6.0 };
        }
        let ip = Arc::new(InProcess::new(
            OP,
            stock(),
            vec![Arc::new(Cut {
                op_pointer: "/setups/0/operations/0".into(),
                tool: t,
                toolpath: rough.toolpath.clone(),
            })],
        ));
        c.material = Some(ip.clone());
        let kind = OpKind::Pocket(Pocket {
            clears: None,
            stepover: 0.4,
            pattern: PocketPattern::Offset,
            angle: 0.0,
            direction: CutDirection::Climb,
            rest: true,
            feed_modulation: true,
        });
        let p = plan(&kind, &c).unwrap();
        let region = &regions_from_loops(&[square()]).unwrap()[0];
        let nominal = feed::nominal_engagement(0.4).unwrap();
        let sampling = crate::engagement::Sampling {
            spacing: FEED_SAMPLE_SPACING,
            max_samples: MAX_FEED_SAMPLES,
        };
        // The distinct levels from the top down (the chains interleave them, piece by piece).
        let mut levels: Vec<f64> = p.toolpath.chains.iter().map(|ch| ch.points[0].z).collect();
        levels.sort_by(|a, b| b.total_cmp(a));
        levels.dedup();
        assert!(levels.len() > 1);
        let mut prev = stock().max.z;
        let mut checked = 0;
        for &z in &levels {
            for frac in [0.01, 0.5, 0.99] {
                let h = z + (prev - z) * frac;
                let sec = ip.regions_at(UnitVec3::Z, h, 0.001).unwrap();
                let mut mat = intersect(&sec, std::slice::from_ref(region)).unwrap();
                for ch in p.toolpath.chains.iter().filter(|ch| ch.points[0].z == z) {
                    let (s, after) =
                        feed::modulate(ch, UnitVec3::Z, &mat, 1.0, nominal, sampling).unwrap();
                    for (k, (&model, &truth)) in ch.feed_scale.iter().zip(&s.scales).enumerate() {
                        checked += 1;
                        assert!(
                            model <= truth + 1e-6,
                            "ball {ball} z {z} h {h} move {k}: model {model} truth {truth}"
                        );
                    }
                    mat = after;
                }
            }
            prev = z;
        }
        assert!(checked > 0);
    }
}

/// Chain levels that do not cover the chains, or name a level there is not, are an internal error, not chains left
/// at the plain feed.
#[test]
fn chain_counts_that_do_not_cover_the_chains_are_an_error() {
    let (p, c) = modulated_rest();
    let region = &regions_from_loops(&[square()]).unwrap()[0];
    let z = p.toolpath.chains[0].points[0].z;
    let n = p.toolpath.chains.len();
    let m = Modulation {
        radius: 1.0,
        stepover: 0.4,
        max_samples: MAX_FEED_SAMPLES,
    };
    let mut past = vec![0; n];
    past[n / 2] = 2;
    for (levels, level_of) in [
        (vec![z], vec![0; n - 1]),
        (vec![z], vec![0; n + 1]),
        (vec![z], vec![1; n]),
        (vec![z, z - 1.0], past),
    ] {
        let mut chains = p.toolpath.chains.clone();
        for ch in &mut chains {
            ch.feed_scale.clear();
        }
        let e = modulate_region(
            &c,
            UnitVec3::Z,
            region,
            &levels,
            &level_of,
            &mut chains,
            &m,
            &mut Tally::default(),
        )
        .unwrap_err();
        assert_eq!(e.code, code::INVALID_VALUE, "{level_of:?}");
        assert!(e.message.starts_with("internal error:"), "{}", e.message);
        assert!(chains.iter().all(|ch| ch.feed_scale.is_empty()));
    }
}

/// The 40 × 30 mm pocket from (10, 10) whose right end is a half circle: two sharp corners, on
/// the left.
fn two_corners() -> Polyline {
    Polyline::new(
        vec![
            Vertex::line(Vec2::new(10.0, 10.0)),
            Vertex::arc(Vec2::new(50.0, 10.0), 1.0),
            Vertex::line(Vec2::new(50.0, 40.0)),
            Vertex::line(Vec2::new(10.0, 40.0)),
        ],
        true,
    )
    .unwrap()
}

/// The chain's path sampled at most `step` (mm) apart, in the plane.
fn samples(ch: &Chain, step: f64) -> Vec<Vec2> {
    let d = crate::dense(ch);
    let mut out: Vec<Vec2> = d.first().map(|p| p.xy()).into_iter().collect();
    for w in d.windows(2) {
        let (a, b) = (w[0].xy(), w[1].xy());
        let n = ((b - a).length() / step).ceil().max(1.0) as usize;
        out.extend((1..=n).map(|k| a + (b - a) * (k as f64 / n as f64)));
    }
    out
}

/// The safety property of the order, measured on the paths alone: no chain is cut before a
/// chain of a higher level whose sweep (the path's discs of radius `r`) meets its own, so
/// every chain meets what level order would have left it. Returns how many pairs at different
/// levels have meeting sweeps, all in level order.
fn assert_higher_sweeps_first(chains: &[Chain], r: f64) -> usize {
    let step = 0.05;
    let pts: Vec<Vec<Vec2>> = chains.iter().map(|c| samples(c, step)).collect();
    let mut meeting = 0;
    for i in 0..chains.len() {
        for j in i + 1..chains.len() {
            let (zi, zj) = (chains[i].points[0].z, chains[j].points[0].z);
            if zi == zj {
                continue;
            }
            let near = pts[i]
                .iter()
                .any(|a| pts[j].iter().any(|b| (*a - *b).length() < 2.0 * r - step));
            if near {
                meeting += 1;
                assert!(
                    zj < zi,
                    "chain {j} at {zj} is cut after chain {i} at {zi}, whose sweep it meets"
                );
            }
        }
    }
    meeting
}

/// The same chains in level order: sorted by level from the top, stably.
fn level_order(chains: &[Chain]) -> Vec<Chain> {
    let mut out = chains.to_vec();
    out.sort_by(|a, b| b.points[0].z.total_cmp(&a.points[0].z));
    out
}

/// The XY travel between consecutive chains (end to next start), which linking makes as
/// rapids at the safe height.
fn travel(chains: &[Chain]) -> f64 {
    chains
        .windows(2)
        .map(|w| {
            let a = w[0].points.last().unwrap().xy();
            let b = w[1].points[0].xy();
            (b - a).length()
        })
        .sum()
}

/// Two corners, three levels: each corner is cut down through its levels before the tool moves
/// to the other, so the tool crosses between the corners once (level order: five times), with
/// far less travel at the safe height. Linking retracts after every chain either way.
#[test]
fn two_corners_are_each_cut_to_depth_before_the_other() {
    let (_, mut c) = after_rough(vec![two_corners()], 6.0, 2.0);
    c.heights.step_down = Some(1.0);
    for pattern in [PocketPattern::Offset, PocketPattern::Zigzag] {
        let p = plan(&pocket(true, pattern), &c).unwrap();
        let chains = &p.toolpath.chains;
        let corner = |ch: &Chain| usize::from(ch.points[0].y > 25.0);
        let switches = |chains: &[Chain]| {
            chains
                .windows(2)
                .filter(|w| corner(&w[0]) != corner(&w[1]))
                .count()
        };
        // Both corners are cut at all three levels, and nothing near the round end.
        for k in 0..2 {
            let mut z: Vec<f64> = chains
                .iter()
                .filter(|ch| corner(ch) == k)
                .map(|ch| ch.points[0].z)
                .collect();
            z.dedup();
            assert_eq!(z, [-1.0, -2.0, -3.0], "{pattern:?} corner {k}");
        }
        assert!(chains.iter().all(|ch| ch.points[0].x < 20.0));
        let levels = level_order(chains);
        assert_eq!(switches(chains), 1, "{pattern:?}");
        assert_eq!(switches(&levels), 5, "{pattern:?}");
        let (t, tl) = (travel(chains), travel(&levels));
        assert!(t < 0.5 * tl, "{pattern:?}: {t} vs {tl} in level order");
        assert_higher_sweeps_first(chains, 1.0);
    }
}

/// The order changes nothing cut: the chains are those of level order, permuted, and the
/// material after them is the same at every level and between levels.
#[test]
fn depth_first_removes_what_level_order_removes() {
    let region = &regions_from_loops(&[square()]).unwrap()[0];
    let (rough, mut c) = after_rough(vec![square()], 6.0, 2.0);
    c.heights.step_down = Some(1.0);
    for pattern in [PocketPattern::Offset, PocketPattern::Zigzag] {
        let p = plan(&pocket(true, pattern), &c).unwrap();
        let chains = &p.toolpath.chains;
        let levels = level_order(chains);
        assert_ne!(&levels, chains, "{pattern:?}: already in level order");
        // The same chains: each one of level order is in the plan exactly as often.
        for ch in &levels {
            let n = |cs: &[Chain]| cs.iter().filter(|c| *c == ch).count();
            assert_eq!(n(chains), n(&levels));
        }
        let path = |chains: Vec<Chain>| Toolpath {
            axis: UnitVec3::Z,
            chains,
            reorder: false,
            links: Vec::new(),
        };
        for z in [-3.0, -2.5, -2.0, -1.5, -1.0, -0.5] {
            let a = left_in(
                region,
                vec![
                    cut(0, 6.0, &rough.toolpath),
                    cut(1, 2.0, &path(chains.clone())),
                ],
                z,
            );
            let b = left_in(
                region,
                vec![
                    cut(0, 6.0, &rough.toolpath),
                    cut(1, 2.0, &path(levels.clone())),
                ],
                z,
            );
            assert!((a - b).abs() < 1e-9, "{pattern:?} z = {z}: {a} vs {b}");
        }
        assert!(assert_higher_sweeps_first(chains, 1.0) > 0);
    }
}

/// After a ball rough (0.5 mm levels) the leftover's pieces split and merge between levels: one
/// piece over the upper levels splits in two, and the two merge again at the bottom. The halves
/// are each cut to depth under their parent; the merged bottom piece needs both, so there the
/// order falls back to level order: it comes after every other chain. No chain is ever cut
/// before a higher one whose sweep meets its own.
#[test]
fn merging_pieces_keep_every_higher_sweep_first() {
    let curves = vec![square()];
    let rc = ctx(curves.clone(), 6.0, "/setups/0/operations/0");
    let rough = plan(&pocket(false, PocketPattern::Offset), &rc).unwrap();
    let mut c = ctx(curves, 2.0, OP);
    c.heights.step_down = Some(0.5);
    let mut t = tool(6.0);
    t.cutter = Cutter::Ball { d: 6.0 };
    c.material = Some(Arc::new(InProcess::new(
        OP,
        stock(),
        vec![Arc::new(Cut {
            op_pointer: "/setups/0/operations/0".into(),
            tool: t,
            toolpath: rough.toolpath.clone(),
        })],
    )));
    let p = plan(&pocket(true, PocketPattern::Offset), &c).unwrap();
    let chains = &p.toolpath.chains;
    let mut z: Vec<f64> = chains.iter().map(|ch| ch.points[0].z).collect();
    z.sort_by(|a, b| b.total_cmp(a));
    z.dedup();
    assert!(z.len() >= 4, "{z:?}");
    assert!(assert_higher_sweeps_first(chains, 1.0) > 0);
    // Depth-first somewhere (the split halves): not in level order.
    assert_ne!(&level_order(chains), chains);
    // The merged bottom level comes last.
    let bottom = *z.last().unwrap();
    let first_bottom = chains
        .iter()
        .position(|ch| ch.points[0].z == bottom)
        .unwrap();
    assert!(
        chains[first_bottom..]
            .iter()
            .all(|ch| ch.points[0].z == bottom)
    );
}

/// Under `keep_down` a rest pocket links the levels of a piece where its way across stays in
/// what is cut: for every link, the material left at the level's depth by the rough and the rest
/// pass's chains up to the link's own stays a tool radius off its way across (read on the
/// in-process material, not on the areas the pocket keeps), and the link goes down a level.
#[test]
fn rest_keep_down_links_run_only_through_what_is_cut() {
    let (rough, mut c) = after_rough(vec![square()], 6.0, 2.0);
    c.keep_down = true;
    let p = plan(&pocket(true, PocketPattern::Offset), &c).unwrap();
    assert!(!p.toolpath.links.is_empty());
    for l in &p.toolpath.links {
        let chain = &p.toolpath.chains[l.after];
        let end = *chain.points.last().unwrap();
        let next = p.toolpath.chains[l.after + 1].points[0];
        assert!(next.z < end.z - 1e-9);
        let upto = Toolpath {
            chains: p.toolpath.chains[..=l.after].to_vec(),
            links: Vec::new(),
            ..p.toolpath.clone()
        };
        let section = InProcess::new(
            OP,
            stock(),
            vec![cut(0, 6.0, &rough.toolpath), cut(1, 2.0, &upto)],
        )
        .regions_at(UnitVec3::Z, end.z + 0.01, 1e-3)
        .unwrap();
        let (from, to) = (Vec2::new(end.x, end.y), Vec2::new(next.x, next.y));
        for k in 0..=40 {
            let q = from + (to - from) * (k as f64 / 40.0);
            for r in &section {
                assert!(!r.contains(q), "{q:?} in material");
                let near = std::iter::once(r.outer())
                    .chain(r.holes())
                    .flat_map(|b| {
                        let mut pts = b.linearize(1e-4, 1_000_000).unwrap();
                        pts.push(pts[0]);
                        pts.windows(2)
                            .map(|w| seg_dist(q, w[0], w[1]))
                            .collect::<Vec<_>>()
                    })
                    .fold(f64::INFINITY, f64::min);
                assert!(near >= 1.0 - 2e-3, "{q:?}: material {near} away");
            }
        }
    }
}

/// The leftover pieces K a rest pass at `z` clears in `region` after `cuts` (the opening of the
/// leftover by `leftover::TOL`, crumbs left out), as a set to measure distances to.
fn kept_at(region: &Region, cuts: Vec<Arc<Cut>>, z: f64) -> leftover::Near {
    let section = InProcess::new(OP, stock(), cuts)
        .regions_at(UnitVec3::Z, z, leftover::TOL)
        .unwrap();
    let left = intersect(std::slice::from_ref(region), &section).unwrap();
    let k: Vec<Region> = rest::opening(&left, leftover::TOL)
        .unwrap()
        .into_iter()
        .filter(|p| p.area() >= rest::MIN_AREA)
        .collect();
    assert!(!k.is_empty());
    leftover::Near::new(k, &mut 1_000_000).unwrap()
}

/// The highest material within `r` of `p` on `hf`, the stock bottom where there is none.
fn top_near(hf: &crate::material::Heightfield, p: Vec2, r: f64) -> f64 {
    let (nx, ny) = hf.dims();
    let mut top = f64::NEG_INFINITY;
    for i in 0..nx {
        for j in 0..ny {
            let q = hf.centre(i, j).unwrap();
            if (q - p).length() <= r {
                top = top.max(hf.top(i, j).unwrap());
            }
        }
    }
    top
}

/// Each corner's pass starts in air: no material of the rough stands within the tool's radius
/// of its start from its level up (sampled on a 0.05 mm heightfield, as the oracle samples), so
/// it enters with a feed down through air (`enters_material` false, `material_top` its level).
/// Between its first and its last move that touch the corner's leftover K, every move does: the
/// arc of the tool-centre area's edge, o off K, is gone; only the stretch from the start to the
/// first contact and from the last contact to the end stays off K. A zigzag rest pass starts in
/// air too wherever its passes have air to start in.
#[test]
fn corner_passes_start_in_air_and_cut_k_in_between() {
    let region = &regions_from_loops(&[square()]).unwrap()[0];
    let (rough, mut c) = after_rough(vec![square()], 6.0, 2.0);
    c.heights.step_down = Some(1.0);
    let hf = InProcess::new(OP, stock(), vec![cut(0, 6.0, &rough.toolpath)])
        .heightfield(UnitVec3::Z, 0.05, 1e-3)
        .unwrap();
    for pattern in [PocketPattern::Offset, PocketPattern::Zigzag] {
        let p = plan(&pocket(true, pattern), &c).unwrap();
        let chains = &p.toolpath.chains;
        let mut from_air = 0;
        for ch in chains {
            let z = ch.points[0].z;
            if ch.enters_material {
                continue;
            }
            from_air += 1;
            assert_eq!(ch.material_top, z, "{pattern:?}");
            let top = top_near(&hf, ch.points[0].xy(), 1.0);
            assert!(top <= z + 1e-9, "{pattern:?}: {top} above the level {z}");
        }
        if pattern == PocketPattern::Zigzag {
            assert!(from_air > 0, "no zigzag pass starts in air");
            continue;
        }
        // The offset pass of each corner is one closed ring, now opened in air.
        assert_eq!(from_air, chains.len(), "every corner pass starts in air");
        assert_eq!(chains.len(), 4 * 3);
        for ch in chains {
            let z = ch.points[0].z;
            let k = kept_at(region, vec![cut(0, 6.0, &rough.toolpath)], z);
            // Whether each move's disc stays off K (sampled 0.01 mm apart, with that margin).
            let off: Vec<bool> = (0..ch.points.len() - 1)
                .map(|i| {
                    let one = Chain {
                        points: ch.points[i..=i + 1].to_vec(),
                        bends: ch.bends.get(i..=i).map(<[_]>::to_vec).unwrap_or_default(),
                        ..ch.clone()
                    };
                    samples(&one, 0.01)
                        .iter()
                        .all(|&q| k.clear_of(q, 1.0 + 0.01))
                })
                .collect();
            let first = off.iter().position(|o| !o).unwrap();
            let last = off.iter().rposition(|o| !o).unwrap();
            assert!(
                off[first..=last].iter().all(|o| !o),
                "a move off K between two that cut it: {off:?}"
            );
            // The start and the end are off K: in air beside it.
            assert!(off[0] && off[off.len() - 1], "{off:?}");
            assert!(ch.points.first() != ch.points.last(), "still closed");
        }
    }
}

/// Opening a pass in air drops only moves that cut nothing: the material after the rest pass is
/// the same, at every level and between levels, as after the closed rings it opened (a necked
/// rough tool, for which no air is claimed), with less path.
#[test]
fn opened_passes_remove_what_the_closed_rings_remove() {
    let region = &regions_from_loops(&[square()]).unwrap()[0];
    let (rough, mut c) = after_rough(vec![square()], 6.0, 2.0);
    c.heights.step_down = Some(1.0);
    for pattern in [PocketPattern::Offset, PocketPattern::Zigzag] {
        let open = plan(&pocket(true, pattern), &c).unwrap();
        let closed = plan(&pocket(true, pattern), &necked(c.clone(), &rough, 6.0)).unwrap();
        assert!(closed.toolpath.chains.iter().all(|ch| ch.enters_material));
        let (lo, lc) = (length(&open), length(&closed));
        assert!(lo < lc, "{pattern:?}: {lo} vs {lc}");
        for z in [-3.0, -2.5, -2.0, -1.5, -1.0, -0.5] {
            let after = |p: &Plan| {
                left_in(
                    region,
                    vec![cut(0, 6.0, &rough.toolpath), cut(1, 2.0, &p.toolpath)],
                    z,
                )
            };
            let (a, b) = (after(&open), after(&closed));
            assert!((a - b).abs() < 1e-6, "{pattern:?} z = {z}: {a} vs {b}");
        }
    }
}

/// A leftover with no cleared floor beside it (the rough cut elsewhere, so the whole pocket is
/// leftover) has no air to start in: every pass enters from above, from the stock top at the
/// first level, with the passes of a plan that claims no air.
#[test]
fn a_leftover_with_no_cleared_floor_enters_from_above() {
    let far = poly(&[(52.0, 42.0), (58.0, 42.0), (58.0, 48.0), (52.0, 48.0)]);
    let rough = plan(
        &pocket(false, PocketPattern::Offset),
        &ctx(vec![far], 2.0, "/setups/0/operations/0"),
    )
    .unwrap();
    let mut c = ctx(vec![square()], 6.0, OP);
    c.material = Some(Arc::new(InProcess::new(
        OP,
        stock(),
        vec![cut(0, 2.0, &rough.toolpath)],
    )));
    let p = plan(&pocket(true, PocketPattern::Offset), &c).unwrap();
    let chains = &p.toolpath.chains;
    assert!(!chains.is_empty());
    for ch in chains {
        assert!(ch.enters_material);
        if ch.points[0].z == -1.5 {
            assert_eq!(ch.material_top, 0.0);
        }
    }
    // Nothing was dropped: the passes are those of a plan that claims no air.
    let closed = plan(
        &pocket(true, PocketPattern::Offset),
        &necked(c.clone(), &rough, 2.0),
    )
    .unwrap();
    assert_eq!(chains, &closed.toolpath.chains);
}

/// The claim of air is measured against the whole section, crumbs included: a crumb (0.04 mm²,
/// far below the area a rest pass clears) standing next to where a ring would start in air
/// moves the start away, out of the crumb's reach.
#[test]
fn a_crumb_beside_the_start_keeps_the_start_away() {
    // A square ring of 1 mm moves round (0, 0)–(10, 10), counter-clockwise from the origin; the
    // material is a block below it, within the radius of its bottom side.
    let mut pts = Vec::new();
    for i in 0..10 {
        pts.push(Vec2::new(i as f64, 0.0));
    }
    for i in 0..10 {
        pts.push(Vec2::new(10.0, i as f64));
    }
    for i in 0..10 {
        pts.push(Vec2::new(10.0 - i as f64, 10.0));
    }
    for i in 0..=10 {
        pts.push(Vec2::new(0.0, 10.0 - i as f64));
    }
    let ring = Track::lines(pts);
    assert!(ring.is_closed());
    let block = || {
        regions_from_loops(&[poly(&[
            (-5.0, -5.0),
            (15.0, -5.0),
            (15.0, -0.5),
            (-5.0, -0.5),
        ])])
        .unwrap()
    };
    let r = 1.0;
    let start = |material: Vec<Region>| match leftover::open(
        &ring,
        &leftover::Near::new(material, &mut 100_000).unwrap(),
        r,
        0.2,
        false,
    ) {
        leftover::Opened::Open { track, from_air } => {
            assert!(from_air);
            track.pts[0]
        }
        other => panic!("{other:?}"),
    };
    // Without the crumb the ring starts on its left side, a little above the block's reach.
    let s0 = start(block());
    assert!(s0.x == 0.0 && s0.y > 0.5 && s0.y < 2.0, "{s0}");
    // A crumb right beside that start.
    let at = s0 + Vec2::new(-0.5, 0.0);
    let crumb = poly(&[
        (at.x - 0.1, at.y - 0.1),
        (at.x + 0.1, at.y - 0.1),
        (at.x + 0.1, at.y + 0.1),
        (at.x - 0.1, at.y + 0.1),
    ]);
    let mut material = block();
    material.extend(regions_from_loops(&[crumb]).unwrap());
    let s1 = start(material);
    let to_crumb = (s1 - at).length() - 0.1 * std::f64::consts::SQRT_2;
    assert!(
        to_crumb >= r,
        "the start {s1} is {to_crumb} mm from the crumb"
    );
    assert!(s1.x == 0.0 && s1.y > s0.y, "{s1}");
}

/// An open pass loses the air it starts and ends with, but for the lead next to its first and
/// last move in material; a zigzag may be turned round to start in air; a pass wholly in air
/// goes; an arc move is measured along its circle.
#[test]
fn open_passes_lose_their_air_ends() {
    let line = Track::lines((0..=10).map(|i| Vec2::new(i as f64, 0.0)).collect());
    let block = |x0: f64, x1: f64, y0: f64, y1: f64| {
        leftover::Near::new(
            regions_from_loops(&[poly(&[(x0, y0), (x1, y0), (x1, y1), (x0, y1)])]).unwrap(),
            &mut 100_000,
        )
        .unwrap()
    };
    let opened =
        |t: &Track, air: &leftover::Near, rev: bool| match leftover::open(t, air, 1.0, 0.2, rev) {
            leftover::Opened::Open { track, from_air } => (track, from_air),
            other => panic!("{other:?}"),
        };
    // Material under the middle: air at both ends.
    let (t, from_air) = opened(&line, &block(4.0, 6.0, -5.0, -0.5), false);
    assert!(from_air);
    assert_eq!(t.pts.first(), Some(&Vec2::new(2.8, 0.0)));
    assert_eq!(t.pts.last(), Some(&Vec2::new(7.2, 0.0)));
    // Material under the start: air only at the end; a zigzag is turned round.
    let start = block(-1.0, 2.0, -5.0, -0.5);
    let (t, from_air) = opened(&line, &start, false);
    assert!(!from_air);
    assert_eq!(t.pts.first(), Some(&Vec2::new(0.0, 0.0)));
    assert!((t.pts.last().unwrap().x - 3.2).abs() < 1e-12);
    let (t, from_air) = opened(&line, &start, true);
    assert!(from_air);
    assert!((t.pts.first().unwrap().x - 3.2).abs() < 1e-12);
    assert_eq!(t.pts.last(), Some(&Vec2::new(0.0, 0.0)));
    // Nothing within reach: the pass goes; material all along: it stays.
    assert_eq!(
        leftover::open(&line, &block(20.0, 30.0, 0.0, 1.0), 1.0, 0.2, false),
        leftover::Opened::Gone
    );
    assert_eq!(
        leftover::open(&line, &block(-1.0, 11.0, -5.0, -0.5), 1.0, 0.2, false),
        leftover::Opened::Kept
    );
    // A half circle of radius 5 over the origin: material 1.5 mm above its top misses the
    // tool; 0.9 mm above it does not.
    let arc = Track {
        pts: vec![Vec2::new(5.0, 0.0), Vec2::new(-5.0, 0.0)],
        bends: vec![crate::track::Bend2::Arc {
            center: Vec2::ZERO,
            ccw: true,
        }],
    };
    assert_eq!(
        leftover::open(&arc, &block(-1.0, 1.0, 6.5, 8.0), 1.0, 0.2, false),
        leftover::Opened::Gone
    );
    assert_eq!(
        leftover::open(&arc, &block(-1.0, 1.0, 5.9, 8.0), 1.0, 0.2, false),
        leftover::Opened::Kept
    );
}
