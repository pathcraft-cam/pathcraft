//! Indexed operations (M6.11, M6.12, architecture §12.1): a rotary setup's operations are
//! planned in their operation frames, the part mesh, the stock's box and `safe_z` turned to each
//! operation's angle, the in-process material carried from one index position to the next; linking
//! runs in each operation frame under the clearance cylinder's tangent height, keeps the job's
//! order and turns the part between index positions with a reorientation, and the IR is written
//! in the workpiece frame as `Indexed` blocks. The machine here runs GRBL, whose post has no
//! verified rotary words, so `job.run` stops at the post, writing nothing; `rotary_tests.rs`
//! posts and verifies rotary setups on a LinuxCNC machine (M6.14).
//! The keep-outs (D44) are checked on table setups too: a mounted unit's body.

use super::*;
use crate::load;
use crate::pipeline;
use crate::pipeline::tests_hook;
use crate::tests::box_stl;
use crate::tests::ctx_with;
use pathcraft_geom::Aabb3;
use pathcraft_geom::Iso3;
use pathcraft_geom::UnitVec3;
use pathcraft_geom::Vec3;
use pathcraft_ir::AxisMode;
use pathcraft_ir::Item;
use pathcraft_ir::JointHint;
use pathcraft_ir::MoveKind;
use serde_json::json;

const MACHINE: &str = include_str!("../../../machines/generic-grbl-300x300.json");

/// The generic router with a rotary axis A about +X (crates/job/tests/rotary.rs's machine).
fn router_4() -> Value {
    let mut m: Value = serde_json::from_str(MACHINE).unwrap();
    m.as_object_mut().unwrap().remove("$schema");
    m["id"] = json!("router-4");
    m["axes"].as_array_mut().unwrap().push(json!({
        "kind": "rotary", "name": "A", "dir": [1, 0, 0], "pivot": [0, 150, -40],
        "range": "continuous", "max_feed": 7200, "max_accel": 3600 }));
    m["kinematics"]["part_side"] = json!(["A"]);
    m
}

/// A block on the A axis (y −10 to 20, z −15 to 15, the WCS origin on the axis) with a part
/// inside it (y −8 to 18, z −12 to 12): facing at A = 0, then at A = 90° Z-level roughing of the
/// part leaving 1 mm, facing, and rest Z-level roughing of what is left.
fn files() -> Vec<(&'static str, Vec<u8>)> {
    let stl = box_stl(Vec3::new(0.0, -8.0, -12.0), Vec3::new(100.0, 18.0, 12.0));
    let feeds = json!({ "rpm": 18000, "cut": 1000, "plunge": 300 });
    let a90 = json!({ "indexed": { "joints": { "A": 90 } } });
    let job = json!({
        "schema": "pathcraft.job/1",
        "machine": { "inline": router_4() },
        "tools": [{ "id": "t", "tool": {
            "number": 1, "name": "flat", "cutter": { "kind": "flat", "d": 6 }, "flute_length": 30,
            "shank_d": 6, "stickout": 40, "gauge_length": 80, "flutes": 2, "center_cutting": true } }],
        "parts": [{ "id": "p", "source": { "path": "part.stl", "sha256": sha256::hex(&stl), "format": "stl" } }],
        "setups": [{
            "id": "round",
            "stock": { "shape": { "box": { "min": [0, -10, -15], "max": [100, 20, 15] } }, "material": "aluminium" },
            "wcs": { "register": "G54", "origin": { "explicit": [0, 0, 0] } },
            "workholding": { "rotary": { "joint": "A" } },
            "clearance": { "cylinder": {} },
            "verify_part": "p",
            "operations": [
                { "id": "top", "tool": "t", "kind": { "facing": {} }, "feeds": feeds,
                  "heights": { "bottom": 14 } },
                { "id": "side", "tool": "t", "kind": { "zlevel": { "stepover": 0.4 } },
                  "geometry": { "part": "p" }, "feeds": feeds, "tool_axis": a90,
                  "heights": { "step_down": 2, "allowance_xy": 1, "allowance_z": 1 } },
                { "id": "side-top", "tool": "t", "kind": { "facing": {} }, "feeds": feeds,
                  "tool_axis": a90, "heights": { "bottom": 19 } },
                { "id": "side-again", "tool": "t", "kind": { "zlevel": { "stepover": 0.4, "rest": true } },
                  "geometry": { "part": "p" }, "feeds": feeds, "tool_axis": a90,
                  "heights": { "step_down": 2 } }
            ]
        }]
    });
    vec![
        ("w/part.stl", stl),
        ("w/job.json", serde_json::to_vec_pretty(&job).unwrap()),
    ]
}

fn close(a: Vec3, b: Vec3) -> bool {
    (a - b).length() < 1e-9
}

fn boxed(min: [f64; 3], max: [f64; 3]) -> Aabb3 {
    Aabb3 {
        min: Vec3::new(min[0], min[1], min[2]),
        max: Vec3::new(max[0], max[1], max[2]),
    }
}

fn same_box(a: Aabb3, b: Aabb3) -> bool {
    close(a.min, b.min) && close(a.max, b.max)
}

#[test]
fn a_rotary_setups_operations_plan_in_their_frames_and_stop_at_a_post_without_rotary_words() {
    let r = Registry::new();
    let mut ctx = ctx_with(&files());
    let before = ctx.session.plan_cache.len();
    tests_hook::take();
    tests_hook::take_frames();
    let e = r
        .invoke(
            &mut ctx,
            "job.run",
            json!({ "path": "w/job.json", "output": "w/out.nc" }),
        )
        .unwrap_err();
    assert_eq!(e.code, code::UNSUPPORTED, "{e:?}");
    assert!(
        e.message.contains("grbl-1.1 has no verified rotary output"),
        "{}",
        e.message
    );
    assert!(
        matches!(&e.location, Some(Location::File { pointer: Some(p), .. })
            if p == "/setups/0/workholding/rotary"),
        "{:?}",
        e.location
    );

    // Every operation was planned, each in its own frame.
    let frames = tests_hook::take_frames();
    let ids: Vec<&str> = frames.iter().map(|f| f.op_id.as_str()).collect();
    assert_eq!(ids, ["top", "side", "side-top", "side-again"]);
    // A = 0: the workpiece frame. The clearance cylinder's default radius is the block's corner,
    // 25 mm from the axis, plus 5 mm.
    assert!(same_box(
        frames[0].stock,
        boxed([0.0, -10.0, -15.0], [100.0, 20.0, 15.0])
    ));
    assert!((frames[0].safe_z - 30.0).abs() < 1e-9);
    // A = 90°: (x, y, z) turns to (x, −z, y): the block's and the part's boxes with it.
    for f in &frames[1..] {
        assert!(
            same_box(f.stock, boxed([0.0, -15.0, -10.0], [100.0, 15.0, 20.0])),
            "{f:?}"
        );
        assert!((f.safe_z - 30.0).abs() < 1e-9);
    }
    let solid = frames[1].solid.expect("the part, turned");
    assert!(
        same_box(solid, boxed([0.0, -12.0, -8.0], [100.0, 12.0, 18.0])),
        "{solid:?}"
    );
    // The material the rest roughing at A = 90° reads starts from the stock's box there, with
    // what the two operations before it at A = 90° cut; the facing at A = 0 is in another
    // frame and not among them.
    let seen = tests_hook::take();
    let again = seen
        .iter()
        .find(|(id, _)| id == "side-again")
        .and_then(|(_, m)| m.clone())
        .expect("Z-level roughing reads the material");
    let from: Vec<&str> = again.cuts().iter().map(|c| c.op_pointer.as_str()).collect();
    assert_eq!(from, ["/setups/0/operations/1", "/setups/0/operations/2"]);
    assert!(same_box(again.stock(), frames[1].stock));
    // The facing's cut is carried from its own frame (D174).
    let carried = again.carried().expect("the facing at A = 0 is carried");
    assert_eq!(carried.positions().len(), 1);
    assert_eq!(
        carried.positions()[0].cuts()[0].op_pointer,
        "/setups/0/operations/0"
    );

    // Nothing was written; the plans were kept.
    assert!(!ctx.host.read("w/out.nc").is_ok_and(|_| true));
    assert!(ctx.session.plan_cache.len() > before);
}

/// A rest roughing first at its index position rests on what the other positions cut (D174):
/// after the facing at A = 0 it plans, and its material carries that facing. First in the
/// setup it has nothing to rest on, at any angle, and says so.
#[test]
fn rest_machining_at_an_index_position_rests_on_the_other_positions() {
    let mut f = files();
    let mut job: Value = serde_json::from_slice(&f[1].1).unwrap();
    job["setups"][0]["operations"][1]["kind"]["zlevel"]["rest"] = json!(true);
    f[1].1 = serde_json::to_vec(&job).unwrap();
    tests_hook::take();
    let g = generated(&f).unwrap();
    assert_eq!(g.program.blocks.len(), 4);
    let seen = tests_hook::take();
    let side = seen
        .iter()
        .find(|(id, _)| id == "side")
        .and_then(|(_, m)| m.clone())
        .expect("rest roughing reads the material");
    assert!(side.cuts().is_empty() && side.is_cut());
    let carried = side.carried().expect("the facing at A = 0 is carried");
    let from: Vec<Vec<&str>> = carried
        .positions()
        .iter()
        .map(|p| p.cuts().iter().map(|c| c.op_pointer.as_str()).collect())
        .collect();
    assert_eq!(from, [["/setups/0/operations/0"]]);
    assert_eq!(carried.positions()[0].to_frame(), Iso3::IDENTITY);
    // The last operation reads its own angle's cuts as they were made and the facing carried.
    let again = seen
        .iter()
        .find(|(id, _)| id == "side-again")
        .and_then(|(_, m)| m.clone())
        .unwrap();
    assert_eq!(again.cuts().len(), 2);
    assert_eq!(again.carried().unwrap().positions().len(), 1);
    // The facing took the top millimetre at A = 0 (z above 14), which at A = 90° is the
    // stock's side at y below −14: gone from the material there, but for the model's rim
    // where the facing's outer passes end flush with the stock's edges (one cell, which a
    // heightfield's bound keeps unless a cut covers it with room to spare).
    let slices = again
        .carried()
        .unwrap()
        .slices("/setups/0/operations/3", again.stock())
        .unwrap();
    assert!(!slices.is_untouched());
    eprintln!(
        "DBG {:?} cell {}",
        slices.spans_at(pathcraft_geom::Vec2::new(50.0, -14.5)),
        slices.cell()
    );
    let (lo, hi) = (again.stock().min.z, again.stock().max.z);
    let rim = slices.cell() + 1e-6;
    let strip = slices.spans_at(pathcraft_geom::Vec2::new(50.0, -14.5));
    assert!(
        strip.iter().all(|s| s[1] <= lo + rim || s[0] >= hi - rim),
        "{strip:?}"
    );
    assert_eq!(
        slices.spans_at(pathcraft_geom::Vec2::new(50.0, 0.0)).len(),
        1
    );

    // First in the setup: nothing came before it.
    let ops = job["setups"][0]["operations"].as_array().unwrap().clone();
    job["setups"][0]["operations"] = json!([ops[1], ops[0]]);
    f[1].1 = serde_json::to_vec(&job).unwrap();
    let e = generated(&f).err().expect("nothing to rest on");
    assert_eq!(e.code, code::INVALID_VALUE, "{e:?}");
    assert!(
        e.message.contains("no enabled operation comes before"),
        "{}",
        e.message
    );
}

/// A bar 10 by 8 mm in stock 20 by 16 mm on the A axis of the library's 4-axis LinuxCNC mill,
/// roughed by Z-level from A = 0 and from A = 180, the second side with `rest` or without.
fn two_sides(rest: bool) -> Vec<(&'static str, Vec<u8>)> {
    let stl = box_stl(Vec3::new(0.0, -5.0, -4.0), Vec3::new(32.0, 5.0, 4.0));
    let side = |id: &str, a: f64, rest: bool| {
        json!({ "id": id, "tool": "t", "kind": { "zlevel": { "rest": rest } },
                "geometry": { "part": "p" },
                "feeds": { "rpm": 18000, "cut": 1000, "plunge": 300 },
                "tool_axis": { "indexed": { "joints": { "A": a } } },
                "heights": { "step_down": 2 } })
    };
    let job = json!({
        "schema": "pathcraft.job/1",
        "machine": { "ref": { "id": "generic-linuxcnc-4axis-400x300" } },
        "tools": [{ "id": "t", "tool": {
            "number": 1, "name": "flat", "cutter": { "kind": "flat", "d": 6 }, "flute_length": 25,
            "shank_d": 6, "stickout": 35, "gauge_length": 75, "flutes": 2, "center_cutting": true } }],
        "parts": [{ "id": "p", "source": { "path": "bar.stl", "sha256": sha256::hex(&stl), "format": "stl" } }],
        "setups": [{
            "id": "bar",
            "stock": { "shape": { "box": { "min": [0, -10, -8], "max": [32, 10, 8] } }, "material": "aluminium" },
            "wcs": { "register": "G54", "origin": { "explicit": [0, 0, 0] } },
            "workholding": { "rotary": { "joint": "A" } },
            "clearance": { "cylinder": {} },
            "verify_part": "p",
            "operations": [side("a0", 0.0, false), side("a180", 180.0, rest)]
        }]
    });
    vec![
        ("w/bar.stl", stl),
        ("w/job.json", serde_json::to_vec_pretty(&job).unwrap()),
    ]
}

/// `job.run` of `files` on the 4-axis LinuxCNC mill: the result and the program's lines.
fn run_on_linuxcnc(files: &[(&'static str, Vec<u8>)]) -> (Value, Vec<String>) {
    let (mut c, host) = crate::rotary_tests::ctx(files);
    let out = Registry::new()
        .invoke(
            &mut c,
            "job.run",
            json!({ "path": "w/job.json", "output": "w/bar.ngc" }),
        )
        .unwrap();
    let text = String::from_utf8(host.0.borrow()["w/bar.ngc"].clone()).unwrap();
    (out, text.lines().map(str::to_owned).collect())
}

/// The material carried from A = 0 to A = 180 (M7.36, D174): the first side clears beside the
/// bar down to the bar's far face, so the second side has only its own slab to take, and with
/// `rest` takes only that, where without it it clears beside the bar again through air. The
/// oracle passes both programs with nothing left and nothing gouged; the rest program's
/// second side runs in less than half the time.
#[test]
fn the_second_side_takes_only_what_the_first_left() {
    let (plain, plain_lines) = run_on_linuxcnc(&two_sides(false));
    let (rest, rest_lines) = run_on_linuxcnc(&two_sides(true));
    for out in [&plain, &rest] {
        let report = &out["value"]["report"];
        assert_eq!(report["pass"], true, "{report:#}");
        assert_eq!(
            report["findings"].as_array().map(Vec::len),
            Some(0),
            "{report:#}"
        );
        assert_eq!(report["metrics"]["max_gouge_mm"], 0.0);
        assert_eq!(report["metrics"]["max_leftover_mm"], 0.0);
    }
    let seconds = |out: &Value, op: usize| {
        out["value"]["cycle_time"]["ops"][op]["seconds"]
            .as_f64()
            .unwrap()
    };
    // The first side is the same program.
    assert_eq!(seconds(&plain, 0), seconds(&rest, 0));
    let (before, after) = (seconds(&plain, 1), seconds(&rest, 1));
    assert!(after < 0.5 * before, "{after} s of {before} s");
    // The feeds of the second side: without rest down to the bar's far face (z = −4 there),
    // with it no deeper than the bar's near face (z = 4), which the first side cleared to.
    let lowest = |lines: &[String]| {
        let from = lines.iter().position(|l| l == "G0 A180").unwrap();
        lines[from..]
            .iter()
            .filter(|l| l.starts_with("G1"))
            .filter_map(|l| {
                l.split_whitespace()
                    .find_map(|w| w.strip_prefix('Z'))
                    .and_then(|z| z.parse::<f64>().ok())
            })
            .fold(f64::INFINITY, f64::min)
    };
    assert_eq!(lowest(&plain_lines), -4.0);
    assert_eq!(lowest(&rest_lines), 4.0);
}

/// Four sides, each a quarter turn on: every side after the first roughs with `rest` on what
/// the sides before it left, and the oracle passes the program with the part fully machined
/// and nothing gouged: no plan trusted the carried material for more than it holds.
#[test]
fn four_sides_with_rest_pass_the_oracle() {
    let mut f = two_sides(false);
    let mut job: Value = serde_json::from_slice(&f[1].1).unwrap();
    let op = job["setups"][0]["operations"][0].clone();
    let ops: Vec<Value> = [0.0, 90.0, 180.0, 270.0]
        .into_iter()
        .enumerate()
        .map(|(i, a)| {
            let mut o = op.clone();
            o["id"] = json!(format!("a{a}"));
            o["tool_axis"]["indexed"]["joints"]["A"] = json!(a);
            o["kind"]["zlevel"]["rest"] = json!(i > 0);
            o
        })
        .collect();
    job["setups"][0]["operations"] = json!(ops);
    f[1].1 = serde_json::to_vec(&job).unwrap();
    let (out, _) = run_on_linuxcnc(&f);
    let report = &out["value"]["report"];
    assert_eq!(report["pass"], true, "{report:#}");
    assert_eq!(report["metrics"]["max_gouge_mm"], 0.0);
    let blocking: Vec<&Value> = report["findings"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|f| f["severity"] != "warn" && f["severity"] != "info")
        .collect();
    assert!(blocking.is_empty(), "{blocking:#?}");
}

/// The job of `files` with its operations replaced, loaded and generated.
fn generated(f: &[(&'static str, Vec<u8>)]) -> Result<pipeline::Generated, CommandError> {
    let ctx = ctx_with(f);
    let loaded = load::load_job(
        &ctx,
        &load::JobSource {
            path: Some("w/job.json".to_owned()),
            job: None,
            session: false,
        },
    )?;
    pipeline::generate(&ctx, &loaded, None)
}

/// The motion into the operation frame of operation `op` (the strategy's, which planned it).
fn motion(f: &[(&'static str, Vec<u8>)], op: usize) -> Iso3 {
    let job: pathcraft_job::Job = serde_json::from_slice(&f[1].1).unwrap();
    let m = pathcraft_job::Machine::from_json(&router_4().to_string()).unwrap();
    pathcraft_strategy::operation_motion(&job, Some(&m), 0, op).unwrap()
}

/// The reorientations of a program, in order.
fn reorientations(p: &pathcraft_ir::Program) -> Vec<(usize, UnitVec3, Vec<JointHint>, Vec3)> {
    p.blocks
        .iter()
        .enumerate()
        .flat_map(|(b, block)| {
            block.items.iter().filter_map(move |i| match i {
                Item::Reorient { axis, hint, to } => Some((b, *axis, hint.clone(), *to)),
                _ => None,
            })
        })
        .collect()
}

/// Two index positions: every block `Indexed`, in the job's order; one reorientation to
/// A = 90°, from where the facing at A = 0 left the tool on the cylinder's tangent height, to
/// the same operation-frame place (the joint turns alone); in each operation frame the moves keep
/// the tool axis +Z and cross only at the tangent height, and the IR validates with the joint.
#[test]
fn a_rotary_setup_is_linked_in_its_operation_frames_with_one_reorientation() {
    let f = files();
    let g = generated(&f).unwrap();
    let ids: Vec<&str> = g
        .program
        .blocks
        .iter()
        .map(|b| b.source.op_id.as_str())
        .collect();
    assert_eq!(ids, ["top", "side", "side-top", "side-again"]);
    assert!(
        g.program
            .blocks
            .iter()
            .all(|b| b.axis_mode == AxisMode::Indexed)
    );
    assert_eq!(
        pathcraft_ir::validate_with_joints(&g.program, g.start, &["A"]),
        Ok(())
    );
    assert!(close(g.start.p, Vec3::new(0.0, 0.0, 30.0)));

    let turns = reorientations(&g.program);
    assert_eq!(turns.len(), 1, "{turns:?}");
    let (block, axis, hint, to) = &turns[0];
    assert_eq!(*block, 1);
    assert_eq!(
        hint,
        &vec![JointHint {
            joint: "A".into(),
            deg: 90.0
        }]
    );
    let m90 = motion(&f, 1);
    let back = m90.inverse();
    assert!(axis.approx_eq(
        UnitVec3::new(back.vector(UnitVec3::Z.get())).unwrap(),
        1e-12
    ));
    // The facing at A = 0 (the workpiece frame) ended at q on the tangent height; after the
    // turn the tip is at q in the new operation frame.
    let last = |b: usize| {
        g.program.blocks[b]
            .items
            .iter()
            .rev()
            .find_map(|i| match i {
                Item::Move(m) => Some(m.to.p),
                _ => None,
            })
            .unwrap()
    };
    let q = last(0);
    assert!((q.z - 30.0).abs() < 1e-9, "{q}");
    assert!(close(*to, back.point(q)), "{to} {q}");
    assert!(close(m90.point(*to), q));
    // On or beyond the clearance cylinder (30 mm about X) after the turn.
    assert!(Vec3::new(0.0, to.y, to.z).length() >= 30.0 - 1e-9, "{to}");

    // In each operation frame: every move along +Z, every rapid either straight along the axis
    // or across at the tangent height.
    for (b, block) in g.program.blocks.iter().enumerate() {
        let m = motion(&f, b);
        let mut at = if b == 0 { g.start.p } else { last(b - 1) };
        at = if b == 1 { *to } else { at };
        for item in &block.items {
            let Item::Move(mv) = item else { continue };
            let axis = UnitVec3::new(m.vector(mv.to.axis.get())).unwrap();
            assert!(
                axis.approx_eq(UnitVec3::Z, 1e-9),
                "{b}: {}",
                mv.to.axis.get()
            );
            let (p0, p1) = (m.point(at), m.point(mv.to.p));
            if mv.kind == MoveKind::Rapid {
                let along = (p0.x - p1.x).abs() < 1e-9 && (p0.y - p1.y).abs() < 1e-9;
                let across = (p0.z - 30.0).abs() < 1e-9 && (p1.z - 30.0).abs() < 1e-9;
                assert!(along || across, "block {b}: rapid {p0} to {p1}");
            }
            assert!(p1.z <= 30.0 + 1e-9, "block {b}: {p1}");
            at = mv.to.p;
        }
    }
}

/// The job's order is kept, not grouped by angle: A = 90°, then A = 0, then A = 90° again turns
/// three times, the first one from the program's start at A = 0.
#[test]
fn operations_run_in_the_jobs_order_with_a_turn_at_every_change_of_angle() {
    let mut f = files();
    let mut job: Value = serde_json::from_slice(&f[1].1).unwrap();
    let ops = job["setups"][0]["operations"].as_array().unwrap().clone();
    let mut again = ops[2].clone();
    again["id"] = json!("side-top-again");
    job["setups"][0]["operations"] = json!([ops[2], ops[0], again]);
    f[1].1 = serde_json::to_vec(&job).unwrap();
    let g = generated(&f).unwrap();
    let ids: Vec<&str> = g
        .program
        .blocks
        .iter()
        .map(|b| b.source.op_id.as_str())
        .collect();
    assert_eq!(ids, ["side-top", "top", "side-top-again"]);
    let turns: Vec<(usize, f64)> = reorientations(&g.program)
        .into_iter()
        .map(|(b, _, h, _)| (b, h[0].deg))
        .collect();
    assert_eq!(turns, [(0, 90.0), (1, 0.0), (2, 90.0)]);
    // The first turn comes after the tool change, which the post needs first, and before any
    // motion of the program.
    assert!(matches!(
        g.program.blocks[0].items.get(..2),
        Some([Item::ToolChange { .. }, Item::Reorient { .. }])
    ));
    assert_eq!(
        pathcraft_ir::validate_with_joints(&g.program, g.start, &["A"]),
        Ok(())
    );
}

/// A table setup on a machine whose removable rotary unit is mounted (D44): its body, in
/// machine coordinates, is a keep-out placed through the WCS origin's (`wcs_hint`). A body
/// rising beside the stock into the rapids' way stops the rapid, at the plane's `safe_z`, naming
/// it; taken off (`rotary_mounted: false`) or below the tool's lowest pass, it does not. Without the `wcs_hint` the body cannot be placed, which is an error.
#[test]
fn a_mounted_units_body_is_a_keep_out_on_a_table_setup() {
    let table = |body_top: f64, mounted: bool, hint: bool| {
        let mut m = router_4();
        let a = m["axes"].as_array_mut().unwrap().last_mut().unwrap();
        a["removable"] = json!(true);
        // Machine coordinates; the WCS origin is at (100, 100, -50) there, so the body stands
        // from x = -10 to -6 in the WCS, along the stock's near edge where the facing goes down
        // (at x = -4, within the tool's radius of it).
        a["body"] = json!({ "box": { "min": [90, 0, -100], "max": [94, 300, body_top] } });
        if hint {
            m["wcs_hint"] = json!({ "G54": [100, 100, -50] });
        } else {
            m.as_object_mut().unwrap().remove("wcs_hint");
        }
        let feeds = json!({ "rpm": 18000, "cut": 1000, "plunge": 300 });
        let job = json!({
            "schema": "pathcraft.job/1",
            "machine": { "inline": m },
            "tools": [{ "id": "t", "tool": {
                "number": 1, "name": "flat", "cutter": { "kind": "flat", "d": 6 }, "flute_length": 30,
                "shank_d": 6, "stickout": 40, "gauge_length": 80, "flutes": 2, "center_cutting": true } }],
            "parts": [],
            "setups": [{
                "id": "flat",
                "stock": { "shape": { "box": { "min": [0, 0, -10], "max": [100, 50, 0] } }, "material": "aluminium" },
                "wcs": { "register": "G54", "origin": { "explicit": [0, 0, 0] } },
                "rotary_mounted": mounted,
                "operations": [
                    { "id": "face", "tool": "t", "kind": { "facing": {} }, "feeds": feeds,
                      "heights": { "bottom": -1 } }
                ]
            }]
        });
        vec![("w/job.json", serde_json::to_vec_pretty(&job).unwrap())]
    };
    let at = |e: &CommandError| match &e.location {
        Some(Location::File {
            pointer: Some(p), ..
        }) => p.clone(),
        other => format!("{other:?}"),
    };
    // The plane's default is 5 mm above the stock: a body up to z = 20 (WCS) stands in the way
    // of the rapid across to the facing's start.
    let e = generated(&table(-30.0, true, true))
        .err()
        .expect("the body in the way");
    assert_eq!(e.code, code::INVALID_VALUE, "{e:?}");
    assert_eq!(at(&e), "/setups/0/clearance/plane/safe_z");
    assert!(e.message.contains("body of rotary unit A"), "{}", e.message);
    // Taken off, or below the plane, it is not in the way.
    generated(&table(-30.0, false, true)).unwrap();
    // Its top at z = -1.5 in the WCS, below the facing's depth: the tool stays above it. (Up to
    // z = 0.5 the retract from the last pass, beside it, would rise out of it: refused.)
    generated(&table(-51.5, true, true)).unwrap();
    let e = generated(&table(-49.5, true, true))
        .err()
        .expect("the retract beside it");
    assert!(
        e.message.contains("(-4, 47, -1) to (-4, 47, 5)"),
        "{}",
        e.message
    );
    // Without the WCS origin's machine coordinates it cannot be placed.
    let e = generated(&table(-30.0, true, false))
        .err()
        .expect("no wcs_hint");
    assert_eq!(e.code, code::INVALID_JOB, "{e:?}");
    assert_eq!(at(&e), "/machine");
    assert!(e.message.contains("wcs_hint"), "{}", e.message);
}

/// A machine-frame fixture does not turn with the part: in every operation frame it is at its
/// machine coordinates minus the WCS origin's (`wcs_hint` (150, 150, -40)). A post rising above
/// the clearance cylinder's tangent height beside the part stops a rapid, at `safe_r`; one below
/// the stock does not.
#[test]
fn a_machine_frame_fixture_is_a_keep_out_in_every_operation_frame() {
    let with = |top: f64| {
        let mut f = files();
        let mut job: Value = serde_json::from_slice(&f[1].1).unwrap();
        // x -10 to -6 and y -50 to 50 in the WCS, up to `top`: beside the block's near end,
        // where the operations go down (at x = -4, within the tool's radius).
        job["setups"][0]["fixtures"] = json!([{ "name": "post", "frame": "machine",
            "shape": { "box": { "min": [140, 100, -140], "max": [144, 200, top - 40.0] } } }]);
        f[1].1 = serde_json::to_vec(&job).unwrap();
        generated(&f)
    };
    let e = with(40.0).err().expect("the post in the way");
    assert_eq!(e.code, code::INVALID_VALUE, "{e:?}");
    assert!(
        matches!(&e.location, Some(Location::File { pointer: Some(p), .. })
            if p == "/setups/0/clearance/cylinder/safe_r"),
        "{:?}",
        e.location
    );
    assert!(e.message.contains("fixture `post`"), "{}", e.message);
    with(-30.0).unwrap();
}

/// End to end through `gcode.verify` (M6.6, D44): the oracle verifies a rotary setup on its
/// clearance cylinder only with the rotary unit's body among its machine-frame fixtures, which
/// the engine adds (`unit_body_in_fixtures`). A hand-written program whose rapid goes down into
/// the body, a tailstock beyond the block's far end, fails with `fixture_contact` at that line;
/// the same program with the rapid stopping above the body does not touch it, and no finding
/// says the body is missing. (The program turns no joint: a rotation beside a machine-frame
/// keep-out is judged from M6.8.)
#[test]
fn a_rapid_into_the_rotary_units_body_fails_verification() {
    let mut f = files();
    let mut job: Value = serde_json::from_slice(&f[1].1).unwrap();
    // The tailstock at x 120 to 140, y -20 to 20 and z -40 to 15 in the WCS (the WCS origin
    // is at (150, 150, -40) in machine coordinates). `safe_r` stays 30: its top corners are
    // 25 mm from the axis, as the block's are.
    let a = job["machine"]["inline"]["axes"]
        .as_array_mut()
        .unwrap()
        .last_mut()
        .unwrap();
    a["body"] = json!({ "box": { "min": [270, 130, -80], "max": [290, 170, -25] } });
    f[1].1 = serde_json::to_vec(&job).unwrap();
    let program = |down: &str| {
        [
            "G21",
            "G17 G90 G94",
            "G54",
            "G0 Z35",
            "M3 S18000",
            "G0 X130 Y0",
            down,
            "G0 Z35",
            "M5",
            "M30",
        ]
        .join("\n")
            + "\n"
    };
    let verify = |down: &str| {
        let mut files = f.clone();
        files.push(("w/test.nc", program(down).into_bytes()));
        let mut ctx = ctx_with(&files);
        Registry::new()
            .invoke(
                &mut ctx,
                "gcode.verify",
                json!({ "path": "w/job.json", "gcode": ["w/test.nc"] }),
            )
            .unwrap()
    };
    let findings = |out: &Value, code: &str| -> Vec<Value> {
        out["value"]["report"]["findings"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|f| f["code"] == code)
            .cloned()
            .collect()
    };
    let into = verify("G0 Z10");
    assert_eq!(into["value"]["pass"], json!(false), "{into:#}");
    let contact: Vec<Value> = findings(&into, "fixture_contact")
        .into_iter()
        .filter(|f| f["line"] == json!(7))
        .collect();
    assert_eq!(contact.len(), 1, "{into:#}");
    assert!(
        contact[0]["message"]
            .as_str()
            .unwrap()
            .contains("body of rotary unit A"),
        "{:#}",
        contact[0]
    );
    let over = verify("G0 Z20");
    assert!(findings(&over, "fixture_contact").is_empty(), "{over:#}");
    for out in [&into, &over] {
        assert!(
            !findings(out, "unsupported_axis_mode")
                .iter()
                .any(|f| f["message"].as_str().unwrap().contains("body")),
            "{out:#}"
        );
    }
}

/// A table setup on a machine whose rotary unit is fixed (not removable, so always mounted,
/// D44): `gcode.verify` hands its body to the oracle as a machine-frame fixture too, so a rapid
/// down into it is `fixture_contact` at its line, and one stopping above it is not.
#[test]
fn a_fixed_units_body_is_verified_on_a_table_setup() {
    let mut m = router_4();
    m["wcs_hint"] = json!({ "G54": [100, 100, -50] });
    // x -10 to -6, y -100 to 200 and z up to 20 in the WCS.
    m["axes"].as_array_mut().unwrap().last_mut().unwrap()["body"] =
        json!({ "box": { "min": [90, 0, -100], "max": [94, 300, -30] } });
    let feeds = json!({ "rpm": 18000, "cut": 1000, "plunge": 300 });
    let stl = box_stl(Vec3::new(0.0, 0.0, -10.0), Vec3::new(100.0, 50.0, -1.0));
    let job = json!({
        "schema": "pathcraft.job/1",
        "machine": { "inline": m },
        "tools": [{ "id": "t", "tool": {
            "number": 1, "name": "flat", "cutter": { "kind": "flat", "d": 6 }, "flute_length": 30,
            "shank_d": 6, "stickout": 40, "gauge_length": 80, "flutes": 2, "center_cutting": true } }],
        "parts": [{ "id": "p", "source": { "path": "part.stl", "sha256": sha256::hex(&stl), "format": "stl" } }],
        "setups": [{
            "id": "flat",
            "verify_part": "p",
            "stock": { "shape": { "box": { "min": [0, 0, -10], "max": [100, 50, 0] } }, "material": "aluminium" },
            "wcs": { "register": "G54", "origin": { "explicit": [0, 0, 0] } },
            "operations": [
                { "id": "face", "tool": "t", "kind": { "facing": {} }, "feeds": feeds,
                  "heights": { "bottom": -1 } }
            ]
        }]
    });
    let verify = |down: &str| {
        let program = [
            "G21",
            "G17 G90 G94",
            "G54",
            "G0 Z25",
            "M3 S18000",
            "G0 X-8 Y10",
            down,
            "G0 Z25",
            "M5",
            "M30",
        ]
        .join("\n")
            + "\n";
        let mut ctx = ctx_with(&[
            ("w/job.json", serde_json::to_vec_pretty(&job).unwrap()),
            ("w/test.nc", program.into_bytes()),
            ("w/part.stl", stl.clone()),
        ]);
        Registry::new()
            .invoke(
                &mut ctx,
                "gcode.verify",
                json!({ "path": "w/job.json", "gcode": ["w/test.nc"] }),
            )
            .unwrap()
    };
    let contact = |out: &Value| -> Vec<Value> {
        out["value"]["report"]["findings"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|f| f["code"] == "fixture_contact")
            .cloned()
            .collect()
    };
    let into = verify("G0 Z10");
    assert_eq!(into["value"]["pass"], json!(false), "{into:#}");
    let at: Vec<Value> = contact(&into)
        .into_iter()
        .filter(|f| f["line"] == json!(7))
        .collect();
    assert_eq!(at.len(), 1, "{into:#}");
    assert!(
        at[0]["message"]
            .as_str()
            .unwrap()
            .contains("body of rotary unit A"),
        "{:#}",
        at[0]
    );
    let over = verify("G0 Z22");
    assert!(contact(&over).is_empty(), "{over:#}");
}

/// Workpiece-frame fixtures are the oracle's, not linking's: a facing whose passes run under a
/// clamp on the stock's front edge is linked, then blocked by the oracle in `job.run`
/// (`verification_failed` with `fixture_contact` naming the clamp), and no G-code is written.
#[test]
fn a_toolpath_into_a_workpiece_clamp_is_blocked_by_the_oracle() {
    let feeds = json!({ "rpm": 18000, "cut": 1000, "plunge": 300 });
    let stl = box_stl(Vec3::new(0.0, 0.0, -10.0), Vec3::new(100.0, 50.0, -1.0));
    let job = json!({
        "schema": "pathcraft.job/1",
        "machine": { "ref": { "id": "generic-grbl-300x300" } },
        "tools": [{ "id": "t", "tool": {
            "number": 1, "name": "flat", "cutter": { "kind": "flat", "d": 6 }, "flute_length": 30,
            "shank_d": 6, "stickout": 40, "gauge_length": 80, "flutes": 2, "center_cutting": true } }],
        "parts": [{ "id": "p", "source": { "path": "part.stl", "sha256": sha256::hex(&stl), "format": "stl" } }],
        "setups": [{
            "id": "flat",
            "stock": { "shape": { "box": { "min": [0, 0, -10], "max": [100, 50, 0] } }, "material": "aluminium" },
            "wcs": { "register": "G54", "origin": { "explicit": [0, 0, 0] } },
            "verify_part": "p",
            "fixtures": [{ "name": "front clamp", "shape": { "box": { "min": [30, -5, 0], "max": [50, 12, 3] } } }],
            "operations": [
                { "id": "face", "tool": "t", "kind": { "facing": {} }, "feeds": feeds,
                  "heights": { "bottom": -1 } }
            ]
        }]
    });
    let mut ctx = ctx_with(&[
        ("w/job.json", serde_json::to_vec_pretty(&job).unwrap()),
        ("w/part.stl", stl),
    ]);
    let e = Registry::new()
        .invoke(
            &mut ctx,
            "job.run",
            json!({ "path": "w/job.json", "output": "w/out.nc" }),
        )
        .unwrap_err();
    assert_eq!(e.code, crate::commands::run::VERIFICATION_FAILED, "{e:?}");
    assert!(
        e.diagnostics
            .iter()
            .any(|d| d.code == "fixture_contact" && d.message.contains("front clamp")),
        "{e:?}"
    );
    assert!(ctx.host.read("w/out.nc").is_err());
}

/// `retract: minimum` in a rotary setup (review on #611): the setup is not keep-down, so no
/// keep-down model is built, its operations link as under `full` (the same program) and the
/// oracle judges it under the strict rapid policy.
#[test]
fn a_rotary_setup_with_minimum_retracts_fully_and_is_judged_strict() {
    let full = files();
    let mut minimum = files();
    let mut job: Value = serde_json::from_slice(&minimum[1].1).unwrap();
    for op in job["setups"][0]["operations"].as_array_mut().unwrap() {
        op["linking"] = json!({ "retract": "minimum" });
    }
    minimum[1].1 = serde_json::to_vec_pretty(&job).unwrap();
    let (gf, gm) = (generated(&full).unwrap(), generated(&minimum).unwrap());
    assert_eq!(gm.program, gf.program);
    assert!(
        !gm.diagnostics
            .iter()
            .any(|d| d.code == "keep_down_material"),
        "no keep-down model is built: {:?}",
        gm.diagnostics
    );
    assert!(
        gm.diagnostics
            .iter()
            .any(|d| d.code == "minimum_retracts" && d.message.contains("rotary axis")),
        "the info says why: {:?}",
        gm.diagnostics
    );
    let ctx = ctx_with(&minimum);
    let loaded = load::load_job(
        &ctx,
        &load::JobSource {
            path: Some("w/job.json".to_owned()),
            job: None,
            session: false,
        },
    )
    .unwrap();
    assert!(!crate::keep_down::is_keep_down(&loaded.job.setups[0]));
    let machine = pipeline::machine(&ctx, &loaded).unwrap();
    let (input, _) =
        pipeline::verify_input(&loaded, machine, 0, &gm.context, &gm.parts, gm.start).unwrap();
    assert_eq!(
        input.expect.rapid_policy,
        pathcraft_oracle::RapidPolicy::Retract
    );
}

/// `view.scene` reads faces against the tool axis (M2j.8, rule 7): a rotary setup's operations
/// machine along axes of their own, so its scene gives the part's faces but not their kinds, and
/// says why. Nothing is read against +Z where +Z is not the axis.
#[test]
fn a_rotary_setups_scene_leaves_the_face_kinds_out() {
    let r = Registry::new();
    let mut ctx = ctx_with(&files());
    let v = r
        .invoke(&mut ctx, "view.scene", json!({ "path": "w/job.json" }))
        .unwrap();
    let part = &v["value"]["parts"][0];
    assert!(part["planar_faces"].is_array(), "{part}");
    assert!(part.get("face_kinds").is_none(), "{part}");
    assert!(part.get("face_axis").is_none(), "{part}");
    let notes: Vec<&Value> = v["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|d| d["code"] == "face_kinds")
        .collect();
    assert_eq!(notes.len(), 1, "{v:#}");
    assert!(
        notes[0]["message"]
            .as_str()
            .unwrap()
            .contains("rotary setup"),
        "{v:#}"
    );
}

/// A hex prism along X (apothem 10, 30 mm long, a flat face on top) as binary STL: its corners
/// every 60° about X, one at +Y.
fn hex_stl() -> (pathcraft_mesh::Mesh, Vec<u8>) {
    let r = 10.0 / pathcraft_geom::m::sin(60f64.to_radians());
    let mut vs = Vec::new();
    for x in [0.0, 30.0] {
        for k in 0..6 {
            let t = (60.0 * f64::from(k)).to_radians();
            vs.push(Vec3::new(
                x,
                r * pathcraft_geom::m::cos(t),
                r * pathcraft_geom::m::sin(t),
            ));
        }
    }
    let mut ts = Vec::new();
    for k in 0..6u32 {
        let (a, b) = (k, (k + 1) % 6);
        ts.push([a, b + 6, a + 6]);
        ts.push([a, b, b + 6]);
    }
    for k in 1..5u32 {
        ts.push([0, k + 1, k]);
        ts.push([6, 6 + k, 6 + k + 1]);
    }
    let m = pathcraft_mesh::Mesh::new(vs, ts).unwrap();
    let stl = pathcraft_mesh::stl::write_binary(&m);
    (m, stl)
}

/// In a turned operation frame the part's top is that of its vertices turned there, not of its
/// turned bounding box: a hex bar faced at A = 60° has its top at the apothem (10), where the
/// box's corner would put it at 15. Each facing, without a `bottom`, goes down to the part's
/// top in its frame from the round stock (radius 12), at every 60° index: to 10, within the
/// STL's f32 precision, never to 15 (which would leave the stock round).
#[test]
fn a_turned_parts_top_is_its_vertices_not_its_box() {
    let (mesh, stl) = hex_stl();
    let feeds = json!({ "rpm": 18000, "cut": 1000, "plunge": 300 });
    let face = |a: i32| {
        json!({ "id": format!("a{a}"), "tool": "t", "kind": { "facing": {} }, "feeds": feeds,
                "tool_axis": { "indexed": { "joints": { "A": a } } } })
    };
    let job = json!({
        "schema": "pathcraft.job/1",
        "machine": { "inline": router_4() },
        "tools": [{ "id": "t", "tool": {
            "number": 1, "name": "flat", "cutter": { "kind": "flat", "d": 6 }, "flute_length": 30,
            "shank_d": 6, "stickout": 40, "gauge_length": 80, "flutes": 2, "center_cutting": true } }],
        "parts": [{ "id": "p", "source": { "path": "part.stl", "sha256": sha256::hex(&stl), "format": "stl" } }],
        "setups": [{
            "id": "hex",
            "stock": { "shape": { "cylinder": { "axis": [1, 0, 0], "center": [15, 0, 0], "radius": 12, "length": 30 } }, "material": "aluminium" },
            "wcs": { "register": "G54", "origin": { "explicit": [0, 0, 0] } },
            "workholding": { "rotary": { "joint": "A" } },
            "clearance": { "cylinder": {} },
            "verify_part": "p",
            "operations": (0..6).map(|k| face(60 * k)).collect::<Vec<_>>()
        }]
    });
    let f = vec![
        ("w/part.stl", stl),
        ("w/job.json", serde_json::to_vec_pretty(&job).unwrap()),
    ];
    // The context at A = 60°: the exact top from the vertices, the box's from the box alone.
    let job: pathcraft_job::Job = serde_json::from_slice(&f[1].1).unwrap();
    let m = pathcraft_job::Machine::from_json(&router_4().to_string()).unwrap();
    let b = mesh.bbox();
    let bbox = |_: &str| Some(b);
    let top_by =
        |_: &str, h: &dyn Fn(Vec3) -> f64| mesh.vertices().iter().map(|&v| h(v)).reduce(f64::max);
    let exact = pathcraft_strategy::Context::from_job_parts(&job, Some(&m), 0, 1, &bbox, &top_by)
        .unwrap()
        .part_top
        .unwrap();
    assert!((exact - 10.0).abs() < 1e-5, "{exact}");
    let boxed = pathcraft_strategy::Context::from_job_on(&job, Some(&m), 0, 1, &bbox)
        .unwrap()
        .part_top
        .unwrap();
    assert!((boxed - 15.0).abs() < 1e-5, "{boxed}");
    // At A = 0 (the workpiece frame turned by nothing about Y and Z) both are the box's top.
    let at0 = pathcraft_strategy::Context::from_job_parts(&job, Some(&m), 0, 0, &bbox, &top_by)
        .unwrap()
        .part_top
        .unwrap();
    assert!((at0 - b.max.z).abs() < 1e-9, "{at0}");
    // The job plans: every facing goes down to 10 in its frame.
    let g = generated(&f).unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(g.summaries.len(), 6);
    for k in 0..6 {
        let c = pathcraft_strategy::Context::from_job_parts(&job, Some(&m), 0, k, &bbox, &top_by)
            .unwrap();
        let top = c.part_top.unwrap();
        assert!((top - 10.0).abs() < 1e-5, "A = {}: {top}", 60 * k);
    }
}
