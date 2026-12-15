//! The radial engagement per operation in the engine's verifications (M4.1, oracle.md §2 step
//! 3c): the pipeline gives the oracle each operation's lines and target (`pipeline::op_spans`),
//! `job.run` reports the oracle's measurement per operation, and `gcode.verify` does when the
//! files are the job's own program. The angles are checked against the closed forms of the
//! oracle's documentation (a slot, a straight cut of known radial depth); the comparison with
//! a target is the oracle's own rule (D71), not repeated here.

use crate::Ctx;
use crate::Registry;
use crate::load;
use crate::pipeline;
use crate::sha256;
use crate::tests::MemHost;
use crate::tests::dxf_loop;
use pathcraft_geom::Vec3;
use pathcraft_geom::m;
use pathcraft_ir::Item;
use pathcraft_ir::SpindleDir;
use pathcraft_job::Machine;
use pathcraft_oracle::Severity;
use pathcraft_oracle::code as oc;
use serde_json::Value;
use serde_json::json;
use std::collections::BTreeMap;

const MACHINE: &str = include_str!("../../../machines/generic-grbl-300x300.json");
const R: f64 = 3.0;
const FEEDS: &str = r#"{ "rpm": 18000, "cut": 1200, "plunge": 300 }"#;

fn feeds() -> Value {
    serde_json::from_str(FEEDS).unwrap()
}

/// A context whose host holds `files` under `j/`.
fn ctx_of(files: &[(&str, Vec<u8>)]) -> (Ctx, MemHost) {
    let host = MemHost::default();
    for (p, b) in files {
        host.0.borrow_mut().insert(format!("j/{p}"), b.clone());
    }
    let m = Machine::from_json(MACHINE).unwrap();
    (
        Ctx::new(Box::new(host.clone()), BTreeMap::from([(m.id.clone(), m)])),
        host,
    )
}

/// The block job's stock (100 x 60 x 21) with drawings at its top less 1 mm (each a closed
/// loop through its points, moved by (20, 15)), and `ops` as its operations. With `island`
/// the program is verified against an STL of the 60 x 30 plate standing on the stock's bottom,
/// else against the part derived from the drawings.
fn plate_job(drawings: &[(&str, &[(f64, f64)])], island: bool, ops: Value) -> (Ctx, MemHost) {
    let stl = crate::tests::box_stl(Vec3::new(20.0, 15.0, 0.0), Vec3::new(80.0, 45.0, 20.0));
    let (mut files, mut parts) = (Vec::new(), Vec::new());
    if island {
        files.push(("island.stl".to_owned(), stl.clone()));
        parts.push(json!({ "id": "island",
            "source": { "path": "island.stl", "sha256": sha256::hex(&stl), "format": "stl" } }));
    }
    for (id, pts) in drawings {
        let dxf = dxf_loop(pts);
        parts.push(json!({
            "id": id,
            "source": { "path": format!("{id}.dxf"), "sha256": sha256::hex(&dxf), "format": "dxf" },
            "transform": [[1, 0, 0, 20], [0, 1, 0, 15], [0, 0, 1, 20]]
        }));
        files.push((format!("{id}.dxf"), dxf));
    }
    let job = crate::commands::job::example_job_with(|v| {
        v["parts"] = json!(parts);
        v["setups"][0]["operations"] = ops.clone();
        if island {
            v["setups"][0]["verify_part"] = json!("island");
        }
    });
    files.push((
        "job.json".to_owned(),
        serde_json::to_vec_pretty(&job).unwrap(),
    ));
    let files: Vec<(&str, Vec<u8>)> = files.iter().map(|(p, b)| (p.as_str(), b.clone())).collect();
    ctx_of(&files)
}

const PLATE: [(f64, f64); 4] = [(0.0, 0.0), (60.0, 0.0), (60.0, 30.0), (0.0, 30.0)];
/// The finish pass's radial depth: the rough pass profiles the plate drawn this much larger.
const A: f64 = 1.8;
const ROUGH: [(f64, f64); 4] = [
    (-A, -A),
    (60.0 + A, -A),
    (60.0 + A, 30.0 + A),
    (-A, 30.0 + A),
];

/// Facing 1 mm off the stock, then the plate profiled from outside 5 mm deep in two
/// operations: a rough pass around the plate drawn 1.8 mm larger (a slot through the stock)
/// and a finish pass around the plate, which takes the 1.8 mm.
fn face_rough_finish() -> (Ctx, MemHost) {
    let profile = |id: &str, part: &str| {
        json!({ "id": id, "tool": "flat6", "kind": { "profile": {} },
                "geometry": { "part": part },
                "heights": { "bottom": -5.0, "step_down": 2.5 },
                "feeds": feeds() })
    };
    plate_job(
        &[("plate", &PLATE), ("rough", &ROUGH)],
        true,
        json!([
            { "id": "face", "tool": "flat6", "kind": { "facing": {} },
              "heights": { "bottom": -1.0 }, "feeds": feeds() },
            profile("rough", "rough"),
            profile("finish", "plate"),
        ]),
    )
}

fn run(ctx: &mut Ctx, id: &str, params: Value) -> Value {
    Registry::new()
        .invoke(ctx, id, params)
        .unwrap_or_else(|e| panic!("{id}: {e}\n{:#?}", e.diagnostics))
}

/// The engagement entry of operation `name`.
fn entry<'a>(report: &'a Value, name: &str) -> &'a Value {
    report["engagement"]["operations"]
        .as_array()
        .unwrap()
        .iter()
        .find(|o| o["name"] == json!(name))
        .unwrap_or_else(|| panic!("no engagement entry for {name}: {report:#}"))
}

/// The ring of the oracle's measurement for this report's cells: its radius `R + e` and its
/// step (degrees), `180°/n` with `n = ⌈4π·(R + e)/cell⌉` (oracle.md §2 step 3c).
fn ring(report: &Value) -> (f64, f64) {
    let e = report["engagement"]["edge_offset_mm"].as_f64().unwrap();
    let cell = report["metrics"]["cell_mm"].as_f64().unwrap();
    assert!(
        (e - cell * std::f64::consts::SQRT_2 / 2.0).abs() < 1e-12,
        "{e} {cell}"
    );
    let n = (4.0 * std::f64::consts::PI * (R + e) / cell).ceil();
    (R + e, 180.0 / n)
}

/// What the oracle reads for a straight cut of radial depth `a`: `arccos((R − a)/(R + e))`, up
/// to one ring step low, and up to half a cell diagonal of arc at each end of the engaged arc
/// (plus a ring step) high (oracle.md §2 step 3c, "Why the edge offset").
fn closed_form(report: &Value, a: f64) -> (f64, f64) {
    let (re, step) = ring(report);
    let e = re - R;
    let deg = m::acos((R - a) / re).to_degrees();
    (deg - step, deg + (2.0 * e / re).to_degrees() + step)
}

/// The run of `ops` (the result's lines per operation) that holds the maximum's line.
fn holds(ops: &Value, name: &str, max: &Value) -> bool {
    ops.as_array().unwrap().iter().any(|r| {
        r["op"] == json!(name)
            && r["file"] == max["file"]
            && r["first"].as_u64() <= max["line"].as_u64()
            && max["line"].as_u64() <= r["last"].as_u64()
    })
}

/// `job.run` gives the oracle every operation's lines: the report has one engagement entry per
/// operation, in program order, each maximum on a line of its own operation. The rough
/// profile slots (exactly 180°: the ring's points sit mid-interval); the finish profile takes
/// 1.8 mm (0.6 R) radially and reads `arccos(0.4)` = 66.4° as the oracle reads it; the first
/// facing pass, flush with the stock's edge, cuts the tool's full width beside air, the
/// closed form at `a = 2R`. No kind of the job format declares a target, so none is compared.
#[test]
fn job_run_reports_each_operations_engagement_at_its_closed_form() {
    let (mut ctx, _) = face_rough_finish();
    let v = run(&mut ctx, "job.run", json!({ "path": "j/job.json" }));
    let report = &v["value"]["report"];
    assert_eq!(report["pass"], json!(true), "{report:#}");
    let names: Vec<&str> = report["engagement"]["operations"]
        .as_array()
        .unwrap()
        .iter()
        .map(|o| o["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["face", "rough", "finish"]);
    // Every cutting move is on an operation's lines (the preamble and the end cut nothing).
    assert!(report["engagement"].get("outside_operations").is_none());
    let ops = &v["value"]["ops"];
    for name in names {
        let o = entry(report, name);
        assert!(o["cutting_moves"].as_u64().unwrap() > 0, "{name}");
        assert!(holds(ops, name, &o["max"]), "{name}: {o:#}\n{ops:#}");
        assert!(o.get("target_deg").is_none() && o.get("limit_deg").is_none());
    }
    assert_eq!(entry(report, "rough")["max"]["deg"], json!(180.0));
    let finish = entry(report, "finish")["max"]["deg"].as_f64().unwrap();
    let (lo, hi) = closed_form(report, A);
    assert!(
        (lo..=hi).contains(&finish),
        "finish {finish}° not in {lo}..{hi}"
    );
    // 66.4° true; the reading is that of a cutter half a cell diagonal larger.
    assert!(finish > m::acos(0.4).to_degrees(), "{finish}");
    let face = entry(report, "face")["max"]["deg"].as_f64().unwrap();
    let (lo, hi) = closed_form(report, 2.0 * R);
    assert!((lo..=hi).contains(&face), "face {face}° not in {lo}..{hi}");
    assert_eq!(report["counts"].get(oc::ENGAGEMENT_OVER_TARGET), None);
}

/// Adaptive clearing (`strategy::adaptive`, whose kind the job format gets with M4.11) in the
/// pipeline: its chains linked, posted and judged with the span of its lines and its target, as
/// `pipeline::op_spans` gives it once the kind declares one. The report carries the target and
/// the limit (target + 5°, D71), and the program passes without `engagement_over_target`.
/// With a target too low for what it cuts, the oracle's own rule warns at the maximum, and the
/// program still passes (a warning, D71).
#[test]
fn an_adaptive_operations_target_reaches_the_oracle() {
    let pocket = [(0.0, 0.0), (24.0, 0.0), (24.0, 16.0), (0.0, 16.0)];
    let (ctx, _) = plate_job(
        &[("plate", &pocket)],
        false,
        json!([{ "id": "adaptive", "tool": "flat6", "kind": { "pocket": {} },
                 "geometry": { "part": "plate" },
                 "heights": { "bottom": -3.0, "step_down": 2.0 }, "feeds": feeds() }]),
    );
    let loaded = load::load_job(
        &ctx,
        &load::JobSource {
            path: Some("j/job.json".into()),
            job: None,
            session: false,
        },
    )
    .unwrap();
    let mut g = pipeline::generate(&ctx, &loaded, None).unwrap();
    // The operation's block planned by adaptive clearing instead of the pocket strategy.
    let op = &loaded.job.setups[0].operations[0];
    let bbox = |id: &str| g.parts.get(id).map(load::PartGeom::bbox);
    let mut c = pathcraft_strategy::Context::from_job(&loaded.job, 0, 0, &bbox).unwrap();
    c.planar = pipeline::planar_in_workpiece(&g.parts["plate"], c.wcs_origin).unwrap();
    let a = pathcraft_strategy::adaptive::Adaptive::for_tool(2.0 * R);
    let (plan, planned) = pathcraft_strategy::adaptive::plan_with_report(&a, &c).unwrap();
    assert!(planned.max_engagement_deg <= a.target_engagement_deg);
    let params = pathcraft_linking::LinkParams {
        op_pointer: c.op_pointer.clone(),
        clearance_pointer: format!("{}/clearance/plane/safe_z", c.setup_pointer),
        safe_z: c.safe_z,
        feeds: op.feeds,
        linking: op.linking.clone(),
        ramp_limit: c.tool.ramp_limit(),
        tool_radius: c.tool.effective_diameter() / 2.0,
    };
    let linked = pathcraft_linking::link(&plan.toolpath, &params, g.start).unwrap();
    let block = &mut g.program.blocks[0];
    let first_move = block
        .items
        .iter()
        .position(|i| matches!(i, Item::Move(_)))
        .unwrap();
    block.items.truncate(first_move);
    block.items.extend(linked.items);
    block.items.push(Item::Spindle {
        rpm: 0.0,
        dir: SpindleDir::Off,
    });
    pathcraft_ir::validate(&g.program, g.start).unwrap();
    let machine = pipeline::machine(&ctx, &loaded).unwrap();
    let (posted, _) = pipeline::post_mapped(&loaded, machine, &g).unwrap();
    let (input, _) =
        pipeline::verify_input(&loaded, machine, 0, &g.context, &g.parts, g.start).unwrap();
    let ops = pipeline::op_lines(&g.program, &posted.lines);
    let spans = pipeline::op_spans(&ops, &loaded.job.setups[0].operations);
    assert_eq!(spans.len(), 1);
    assert_eq!(
        spans[0].target_deg, None,
        "the pocket kind declares no target"
    );
    let judge = |target: f64| {
        let mut spans = spans.clone();
        spans[0].target_deg = Some(target);
        let files = posted
            .files
            .iter()
            .map(|f| (f.tool, f.text.clone()))
            .collect();
        crate::verified::judge(files, &input, &spans, &crate::Cancel::never())
            .unwrap()
            .into_report_and_stock()
            .0
    };
    let report = judge(a.target_engagement_deg);
    assert!(report.pass, "{}", report.to_json());
    let e = report.engagement.as_ref().unwrap();
    let o = &e.operations[0];
    assert_eq!(o.name.as_deref(), Some("adaptive"));
    assert_eq!(
        (o.target_deg, o.limit_deg),
        (Some(90.0), Some(95.0)),
        "{o:?}"
    );
    let max = o.max.unwrap();
    assert!(max.deg <= 95.0 && o.moves_over_limit == 0, "{o:?}");
    assert_eq!(report.count(oc::ENGAGEMENT_OVER_TARGET), 0);
    // A target below what it cuts: one warning, at the maximum, naming the moves over it.
    let low = 20.0;
    assert!(max.deg > low + 5.0, "{max:?}");
    let report = judge(low);
    assert!(report.pass, "a warning, not a block: {}", report.to_json());
    assert_eq!(report.count(oc::ENGAGEMENT_OVER_TARGET), 1);
    let o = &report.engagement.as_ref().unwrap().operations[0];
    assert_eq!(o.limit_deg, Some(low + 5.0));
    assert!(o.moves_over_limit > 0);
    let f = report.with_code(oc::ENGAGEMENT_OVER_TARGET).next().unwrap();
    assert_eq!(f.severity, Severity::Warn);
    let max = o.max.unwrap();
    assert_eq!((f.file, f.line), (max.file, max.line));
    // The engine reports it as a warning on the operation's line.
    let d = pipeline::report_diagnostics(&report, &["T1".to_owned()]);
    let w = d
        .iter()
        .find(|d| d.code == oc::ENGAGEMENT_OVER_TARGET)
        .unwrap();
    assert_eq!(w.severity, crate::Severity::Warning);
    assert!(
        ops.iter()
            .any(|r| r.op == "adaptive" && r.first <= max.line && max.line <= r.last)
    );
}

/// `gcode.verify` measures per operation when the files are the program the job posts for the
/// setup, byte for byte: the same engagement section and lines as `job.run`. A file that is
/// not (here one comment changed) is verified all the same, its engagement the whole
/// program's, with the info `lines_not_attributed` saying why.
#[test]
fn gcode_verify_attributes_lines_only_for_the_jobs_own_program() {
    let (mut ctx, host) = face_rough_finish();
    let v = run(
        &mut ctx,
        "job.run",
        json!({ "path": "j/job.json", "output": "j/out.nc" }),
    );
    let ran = &v["value"]["report"];
    let text = String::from_utf8(host.0.borrow()["j/out.nc"].clone()).unwrap();
    // A fresh session: nothing of the run is cached.
    let (mut ctx, host) = face_rough_finish();
    host.0
        .borrow_mut()
        .insert("j/out.nc".into(), text.clone().into_bytes());
    let notes = |v: &Value| -> Vec<String> {
        v["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|d| d["code"] == json!(pipeline::LINES_NOT_ATTRIBUTED))
            .map(|d| d["message"].as_str().unwrap().to_owned())
            .collect()
    };
    let params = |file: &str| json!({ "gcode": [file], "path": "j/job.json" });
    let own = run(&mut ctx, "gcode.verify", params("j/out.nc"));
    assert_eq!(own["value"]["pass"], json!(true));
    assert_eq!(own["value"]["report"]["engagement"], ran["engagement"]);
    assert_eq!(own["value"]["ops"], v["value"]["ops"]);
    assert!(notes(&own).is_empty(), "{:?}", notes(&own));
    // Per operation in the cycle time too.
    assert_eq!(
        own["value"]["cycle_time"]["ops"].as_array().map(Vec::len),
        Some(3)
    );
    let edited = text.replacen("(PathCraft job: block)", "(edited by hand)", 1);
    assert_ne!(edited, text);
    host.0
        .borrow_mut()
        .insert("j/edited.nc".into(), edited.into_bytes());
    let other = run(&mut ctx, "gcode.verify", params("j/edited.nc"));
    assert_eq!(other["value"]["pass"], json!(true));
    let e = &other["value"]["report"]["engagement"];
    assert_eq!(e["operations"], json!([]));
    let whole = &e["outside_operations"];
    let (rough, max) = (entry(ran, "rough"), &whole["max"]);
    assert_eq!(max["deg"], rough["max"]["deg"], "{e:#}");
    let moves: u64 = ["face", "rough", "finish"]
        .iter()
        .map(|n| entry(ran, n)["cutting_moves"].as_u64().unwrap())
        .sum();
    assert_eq!(whole["cutting_moves"].as_u64(), Some(moves));
    assert!(other["value"].get("ops").is_none());
    let n = notes(&other);
    assert_eq!(n.len(), 1, "{n:?}");
    assert!(
        n[0].contains("file 1 (j/edited.nc) is not the file"),
        "{}",
        n[0]
    );
    // A job whose program cannot be made (a facing stepover the strategy refuses as too many
    // passes) still has its files verified, without operations.
    let job: Value = serde_json::from_slice(&host.0.borrow()["j/job.json"]).unwrap();
    let mut broken = job.clone();
    broken["setups"][0]["operations"][0]["kind"]["facing"]["stepover"] = json!(1e-9);
    host.0
        .borrow_mut()
        .insert("j/broken.json".into(), serde_json::to_vec(&broken).unwrap());
    let v = run(
        &mut ctx,
        "gcode.verify",
        json!({ "gcode": ["j/out.nc"], "path": "j/broken.json" }),
    );
    assert_eq!(v["value"]["pass"], json!(true));
    assert_eq!(v["value"]["report"]["engagement"]["operations"], json!([]));
    let n = notes(&v);
    assert_eq!(n.len(), 1, "{v:#}");
    assert!(n[0].contains("could not be made"), "{}", n[0]);
}
