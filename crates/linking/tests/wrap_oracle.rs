//! The oracle on wrapped operations (M7.13): a job's drawing wrapped onto cylinder stock,
//! planned on the unrolled plane (`strategy::wrap`), linked on the clearance cylinder
//! (`linking::link_poses`, its feeds held to the joints' rates), written as G-code by
//! `common::write` (the post writes no `Simultaneous` block before M7.10) and judged by the
//! oracle against the reference's wrapped part (`reference::wrap::wrapped_part`, M7.7, its own
//! reading of the wrap, D33): a slot, a pocket across the seam, a ring of holes, and a cut one
//! millimetre too deep, which the oracle finds.
//!
//! The machine is the generic router with A along +X through the WCS origin (D63), the stock a
//! Ø30 × 30 mm cylinder on it from X 35 to 65, the clearance cylinder its default (`safe_r`
//! 20 mm), T1 a Ø3 flat cutter.

mod common;
use common::write;
use pathcraft_gcode::Profile;
use pathcraft_geom::Aabb3;
use pathcraft_geom::Polyline;
use pathcraft_geom::Pose;
use pathcraft_geom::UnitVec3;
use pathcraft_geom::Vec2;
use pathcraft_geom::Vec3;
use pathcraft_geom::Vertex;
use pathcraft_geom::m;
use pathcraft_ir::Item;
use pathcraft_ir::JointHint;
use pathcraft_job::Axis;
use pathcraft_job::Job;
use pathcraft_job::Machine;
use pathcraft_job::rotary::StockSolid;
use pathcraft_linking::FeedLimits;
use pathcraft_linking::PoseLinkParams;
use pathcraft_linking::limit_pose_feeds;
use pathcraft_linking::link_poses;
use pathcraft_oracle::AxisLimit;
use pathcraft_oracle::Clearance;
use pathcraft_oracle::Expectations;
use pathcraft_oracle::Limits;
use pathcraft_oracle::RapidPolicy;
use pathcraft_oracle::Report;
use pathcraft_oracle::Resolution;
use pathcraft_oracle::StockShape;
use pathcraft_oracle::VerifyInput;
use pathcraft_oracle::code;
use pathcraft_oracle::verify;
use pathcraft_reference::PartView;
use pathcraft_strategy::PosePoint;
use pathcraft_strategy::wrap;
use serde_json::Value;
use serde_json::json;
use std::collections::BTreeMap;

const MACHINE: &str = include_str!("../../../machines/generic-grbl-300x300.json");
/// The stock's radius, the wrap radius.
const R: f64 = 15.0;
/// The chord tolerance the test plans with (the dialect's `linearize_tol` in a job run).
const CHORD: f64 = 0.01;
const TURN: f64 = 2.0 * m::PI;
/// The oracle's cell (mm): coarser than the owner's 0.05 mm so that the tests run in seconds,
/// and coarser again in a debug build, where the linking, kinematics and reference crates run
/// unoptimised.
#[cfg(not(debug_assertions))]
const CELL: f64 = 0.25;
#[cfg(debug_assertions)]
const CELL: f64 = 0.5;
/// The stock the operations leave on the reference's walls and floor (mm). On a turning move
/// the oracle grows the cutter by its sweep bound, a twentieth of the cell
/// (`arc_chord_cell_fraction`: 0.0125 mm at 0.25, 0.025 mm at 0.5); a cut exactly to a wall
/// would read as that deep a gouge, so the cuts stay this far off, and a fault of 0.5 mm is
/// still far beyond both.
#[cfg(not(debug_assertions))]
const ALLOW: f64 = 0.02;
#[cfg(debug_assertions)]
const ALLOW: f64 = 0.04;

fn machine_json() -> Value {
    let mut m: Value = serde_json::from_str(MACHINE).unwrap();
    m.as_object_mut().unwrap().remove("$schema");
    m["id"] = json!("router-4");
    m["axes"].as_array_mut().unwrap().push(json!({
        "kind": "rotary", "name": "A", "dir": [1, 0, 0], "pivot": [0, 150, -40],
        "range": "continuous", "max_feed": 7200, "max_accel": 3600
    }));
    m["kinematics"]["part_side"] = json!(["A"]);
    m
}

/// The setup with one operation of `kind`, wrapped about A, `depth` mm deep.
fn job(kind: Value, depth: f64) -> Job {
    let v = json!({
        "schema": "pathcraft.job/1",
        "machine": { "inline": machine_json() },
        "tools": [{ "id": "t", "tool": {
            "number": 1, "name": "flat", "cutter": { "kind": "flat", "d": 3 }, "flute_length": 20,
            "shank_d": 3, "stickout": 30, "gauge_length": 70, "flutes": 2, "center_cutting": true } }],
        "parts": [
            { "id": "d", "source": { "path": "d.dxf", "sha256": "0".repeat(64), "format": "dxf" } }
        ],
        "setups": [{
            "id": "s",
            "stock": { "shape": { "cylinder": {
                "axis": [1, 0, 0], "center": [50, 0, 0], "radius": R, "length": 30 } },
                "material": "aluminium" },
            "wcs": { "register": "G54", "origin": { "explicit": [0, 0, 0] } },
            "workholding": { "rotary": { "joint": "A" } },
            "clearance": { "cylinder": {} },
            "operations": [{ "id": "op", "tool": "t", "kind": kind,
                             "tool_axis": { "wrapped": { "joint": "A" } },
                             "geometry": { "part": "d" },
                             "feeds": { "rpm": 18000, "cut": 600, "plunge": 200 },
                             "heights": { "bottom": -depth, "allowance_xy": ALLOW, "allowance_z": ALLOW } }]
        }]
    });
    Job::from_json(&v.to_string(), &BTreeMap::new()).unwrap()
}

fn bbox(_: &str) -> Option<Aabb3> {
    Some(Aabb3 {
        min: Vec3::new(0.0, -50.0, 0.0),
        max: Vec3::new(100.0, 50.0, 0.0),
    })
}

fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Polyline {
    Polyline::new(
        [(x0, y0), (x1, y0), (x1, y1), (x0, y1)]
            .map(|(x, y)| Vertex::line(Vec2::new(x, y)))
            .to_vec(),
        true,
    )
    .unwrap()
}

fn circle(cx: f64, cy: f64, r: f64) -> Polyline {
    let v = |x: f64| Vertex {
        p: Vec2::new(x, cy),
        bulge: 1.0,
    };
    Polyline::new(vec![v(cx - r), v(cx + r)], true).unwrap()
}

fn start() -> PosePoint {
    PosePoint {
        pose: Pose::new(Vec3::new(0.0, 0.0, 30.0), UnitVec3::Z),
        hint: vec![JointHint {
            joint: "A".into(),
            deg: 0.0,
        }],
    }
}

/// The machine's feed limits, as the engine passes them (its linear axes, `max_plunge`,
/// `max_cut`), at the feed steps of three decimals.
fn feed_limits(m: &Machine) -> FeedLimits {
    FeedLimits {
        axes: m
            .axes
            .iter()
            .filter_map(|a| match a {
                Axis::Linear {
                    name,
                    dir,
                    max_feed,
                    ..
                } => Some((name.clone(), Vec3::new(dir[0], dir[1], dir[2]), *max_feed)),
                Axis::Rotary { .. } => None,
            })
            .collect(),
        max_plunge: m.feeds.max_plunge,
        max_cut: m.feeds.max_cut,
        feed_steps: 1000.0,
    }
}

/// The oracle's input for the setup: the reference's wrapped part of `reference_job` (the job
/// as written, which a faulty plan may not follow), the stock cylinder, the machine's chain
/// and limits.
fn input(reference_job: &Job, curves: &[Polyline], safe_r: f64) -> VerifyInput {
    let none = BTreeMap::new();
    let m = reference_job.resolve_machine(&none).unwrap();
    let parts = |id: &str| {
        (id == "d").then_some(PartView {
            curves: Some(curves),
            top: 0.0,
            solid: None,
        })
    };
    let part = pathcraft_reference::wrap::wrapped_part(reference_job, 0, m, &parts)
        .unwrap_or_else(|e| panic!("the reference's part: {e:?}"));
    let s = &reference_job.setups[0];
    let mut tools = BTreeMap::new();
    let tool = reference_job.tool("t").unwrap().tool.clone();
    tools.insert(tool.number, tool);
    let axes = m
        .axes
        .iter()
        .map(|a| match a {
            Axis::Linear { name, max_feed, .. } | Axis::Rotary { name, max_feed, .. } => {
                AxisLimit {
                    name: name.chars().next().unwrap(),
                    min: None,
                    max: None,
                    max_feed: *max_feed,
                }
            }
        })
        .collect();
    VerifyInput {
        part,
        stock: StockShape::Cylinder {
            base: Vec3::new(35.0, 0.0, 0.0),
            axis: UnitVec3::X,
            radius: R,
            length: 30.0,
        },
        dialect: Profile::grbl_1_1().with_arc_tolerance(Some(0.002)),
        tools,
        kinematics: m.setup_chain(&s.workholding, None).unwrap(),
        limits: Limits {
            axes,
            max_cut_feed: m.feeds.max_cut,
            rpm_min: 1000.0,
            rpm_max: 30000.0,
            wcs_origin: Some(Vec3::ZERO),
        },
        expect: Expectations {
            allowance_xy: 0.0,
            allowance_z: 0.0,
            scallop_max: 0.01,
            clearance: Clearance::Cylinder {
                point: Vec3::ZERO,
                axis: UnitVec3::X,
                radius: safe_r,
                unit_body_in_fixtures: true,
            },
            rapid_policy: RapidPolicy::Retract,
            ignore_regions: vec![],
            faces: None,
            target_triangles: None,
        },
        resolution: Resolution { cell: CELL },
        start: Vec3::new(0.0, 0.0, 30.0),
        tessellation_tol: None,
        fixtures: vec![],
    }
}

/// Plans `planned` (the job a strategy runs) wrapped, links it and writes it; judges it
/// against `judged`'s reference part. Returns the lines, the line of every item, the items and
/// the report.
fn run(
    planned: &Job,
    judged: &Job,
    curves: Vec<Polyline>,
) -> (Vec<String>, Vec<usize>, Vec<Item>, Report) {
    let none = BTreeMap::new();
    let m = planned.resolve_machine(&none).unwrap();
    let (mut ctx, w) = wrap::unrolled_context(planned, m, 0, 0, &bbox).unwrap();
    ctx.planar = Some(curves.clone());
    let op = &planned.setups[0].operations[0];
    let plan = wrap::plan_wrapped(&op.kind, &ctx, &w, CHORD).unwrap();
    let s = &planned.setups[0];
    let chain = m.setup_chain(&s.workholding, None).unwrap();
    let stock = StockSolid::of(&s.stock.shape).unwrap();
    let radii = planned.cylinder_radii(0, m, &stock).unwrap().unwrap();
    let tool = &planned.tool("t").unwrap().tool;
    let p = PoseLinkParams {
        op_pointer: "/setups/0/operations/0".into(),
        clearance_pointer: "/setups/0/clearance/cylinder/safe_r".into(),
        safe_r: radii.safe_r,
        feeds: op.feeds,
        linking: op.linking.clone(),
        ramp_limit: tool.ramp_limit(),
        wrap_radius: Some(w.radius),
    };
    let mut l = link_poses(&plan.toolpath, &p, &chain, &start()).unwrap();
    limit_pose_feeds(&mut l.items, &start(), &chain, &feed_limits(m)).unwrap();
    let (lines, at) = write(&l.items, &start(), &chain);
    let inp = input(judged, &curves, radii.safe_r);
    let mut text = lines.join("\n");
    text.push('\n');
    let r = verify(text.as_bytes(), &inp);
    (lines, at, l.items, r)
}

/// The blocking findings, less those of oracle issue #160: the oracle reports `rapid_clearance`
/// for a rapid along the tool axis alone (a `G0` with only a Z word) over the part wherever A
/// is not a multiple of 90°, which oracle.md §2 step 3 leaves to the standoff. Every other
/// finding is kept, a rapid that moves anything but Z among them.
fn blocks(r: &Report, lines: &[String]) -> Vec<String> {
    let along_axis = |line: usize| {
        line.checked_sub(1)
            .and_then(|i| lines.get(i))
            .is_some_and(|l| {
                let w: Vec<&str> = l.split_whitespace().collect();
                w.len() == 2 && w[0] == "G0" && w[1].starts_with('Z')
            })
    };
    r.blocking()
        .filter(|f| !(f.code == code::RAPID_CLEARANCE && along_axis(f.line)))
        .map(|f| format!("{}@{}: {}", f.code, f.line, f.message))
        .collect()
}

/// A slot 6 mm wide and 1 mm deep, wrapped 12 mm (46°) round the stock: a pocket of the narrow
/// region, its passes helices about the axis. The oracle passes it against the reference.
#[test]
fn a_wrapped_slot_passes_the_oracle() {
    let j = job(json!({ "pocket": {} }), 1.0);
    let (lines, _, _, r) = run(&j, &j, vec![rect(47.0, 0.0, 53.0, 12.0)]);
    let left = blocks(&r, &lines);
    assert!(left.is_empty(), "{left:?}\n{}", lines.join("\n"));
    assert!(r.metrics.tri_dexel);
    assert!(r.metrics.removed_volume_mm3 > 0.0);
    assert_eq!(r.count(code::GOUGE), 0);
}

/// A pocket across the seam (σ = π·r_w, A at 180°): one region on the unrolled plane, cut on
/// both sides of the seam. The oracle passes it.
#[test]
fn a_pocket_across_the_seam_passes_the_oracle() {
    let j = job(json!({ "pocket": {} }), 1.0);
    let seam = m::PI * R;
    let (lines, _, _, r) = run(&j, &j, vec![rect(40.0, seam - 6.0, 52.0, seam + 6.0)]);
    let left = blocks(&r, &lines);
    assert!(left.is_empty(), "{left:?}\n{}", lines.join("\n"));
    assert_eq!(r.count(code::GOUGE), 0);
    // The joint stands both below and above 180° while it cuts.
    let angles: Vec<f64> = lines
        .iter()
        .filter_map(|l| l.split(' ').find_map(|w| w.strip_prefix('A')))
        .filter_map(|a| a.parse::<f64>().ok())
        .collect();
    assert!(angles.iter().any(|&a| a < 180.0 && a > 150.0), "{angles:?}");
    assert!(angles.iter().any(|&a| a > 180.0 && a < 210.0), "{angles:?}");
}

/// A ring of six Ø3 holes round the stock, drilled radially with the Ø3 tool. The oracle
/// passes it.
#[test]
fn a_ring_of_holes_passes_the_oracle() {
    let j = job(json!({ "drill": {} }), 2.0);
    let step = TURN * R / 6.0;
    let holes: Vec<Polyline> = (0..6).map(|k| circle(50.0, k as f64 * step, 1.5)).collect();
    let (lines, _, _, r) = run(&j, &j, holes);
    let left = blocks(&r, &lines);
    assert!(left.is_empty(), "{left:?}\n{}", lines.join("\n"));
    assert_eq!(r.count(code::GOUGE), 0);
    // Six plunges, each at its own angle.
    let mut angles: Vec<String> = lines
        .iter()
        .filter(|l| l.starts_with("G0") && l.contains(" A"))
        .filter_map(|l| l.split(' ').find(|w| w.starts_with('A')).map(str::to_owned))
        .collect();
    angles.dedup();
    assert!(angles.len() >= 5, "{angles:?}");
}

/// The slot planned 1.5 mm deep where the job asks for 1: the oracle finds the gouge into the
/// reference's floor at the cuts, so these tests do judge the wrapped cut against it.
#[test]
fn a_slot_cut_too_deep_is_a_gouge() {
    let planned = job(json!({ "pocket": {} }), 1.5);
    let judged = job(json!({ "pocket": {} }), 1.0);
    let (lines, at, items, r) = run(&planned, &judged, vec![rect(47.0, 0.0, 53.0, 12.0)]);
    let gouges: Vec<usize> = r.with_code(code::GOUGE).map(|f| f.line).collect();
    assert!(
        !gouges.is_empty(),
        "{:?}\n{}",
        blocks(&r, &lines),
        lines.join("\n")
    );
    let cuts: Vec<usize> = items
        .iter()
        .zip(&at)
        .filter(|(i, _)| {
            matches!(i, Item::Move(mv) if matches!(mv.kind, pathcraft_ir::MoveKind::Feed { .. }))
        })
        .map(|(_, &l)| l)
        .collect();
    assert!(
        gouges.iter().filter(|&&l| l != 0).all(|l| cuts.contains(l)),
        "{gouges:?}"
    );
}
