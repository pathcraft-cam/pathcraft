//! The cone cutter kinds through the engine (M5.1): a job that lists a V-bit, chamfer mill and
//! engraver posts the G-code it posted without them, and every operation kind given a cutter it
//! does not cut with is `unsupported` at its `tool`, from the job's validation, from
//! `Context::from_job` and from `strategy::plan`, never planned as another shape. `vcarve`
//! (M5.7) takes one cone, the V-bit; `engrave` (M5.3) takes the V-bit and the engraver besides
//! the end mills.

use super::*;
use crate::tests::block_files;
use crate::tests::ctx_with;
use pathcraft_job::OpKind;
use serde_json::json;

/// The three cone tools, numbered from 2.
fn cones() -> Vec<Value> {
    [
        (
            "vbit",
            json!({ "kind": "vbit", "d": 6.35, "angle": 90, "tip_d": 0 }),
        ),
        (
            "chamfer",
            json!({ "kind": "chamfer", "d": 12.7, "angle": 90, "tip_d": 1 }),
        ),
        (
            "engraver",
            json!({ "kind": "engraver", "d": 3.175, "angle": 30, "tip_flat": 0.2 }),
        ),
    ]
    .into_iter()
    .enumerate()
    .map(|(i, (id, cutter))| {
        json!({
            "id": id,
            "tool": {
                "number": 2 + i, "name": format!("{id} (cone)"), "cutter": cutter,
                "flute_length": 8, "shank_d": 6.35, "stickout": 20, "gauge_length": 60,
                "flutes": 2, "center_cutting": true
            }
        })
    })
    .collect()
}

/// The block job with the cone tools added and `edit` applied, beside its part.
fn files_with(edit: impl Fn(&mut Value)) -> Vec<(&'static str, Vec<u8>)> {
    let (mut files, mut job) = block_files();
    job["tools"].as_array_mut().unwrap().extend(cones());
    edit(&mut job);
    files.push((
        "corpus/block/cones.json",
        serde_json::to_vec_pretty(&job).unwrap(),
    ));
    files
}

fn invoke(files: &[(&'static str, Vec<u8>)], command: &str) -> Result<Value, CommandError> {
    let mut ctx = ctx_with(files);
    Registry::new().invoke(
        &mut ctx,
        command,
        json!({ "path": "corpus/block/cones.json" }),
    )
}

/// Every operation kind's tag with parameters it plans with; the match makes a new kind
/// decide here.
fn every_kind() -> Vec<Value> {
    let kinds = vec![
        json!({ "facing": {} }),
        json!({ "profile": {} }),
        json!({ "pocket": {} }),
        json!({ "adaptive": {} }),
        json!({ "drill": {} }),
        json!({ "dropcutter": { "stepover": 1 } }),
        json!({ "waterline": {} }),
        json!({ "zlevel": {} }),
        json!({ "engrave": {} }),
        json!({ "vcarve": {} }),
    ];
    let mut seen = Vec::new();
    for k in &kinds {
        let k: OpKind = serde_json::from_value(k.clone()).unwrap();
        seen.push(match k {
            OpKind::Facing(_) => 0,
            OpKind::Profile(_) => 1,
            OpKind::Pocket(_) => 2,
            OpKind::Adaptive(_) => 3,
            OpKind::Drill(_) => 4,
            OpKind::Dropcutter(_) => 5,
            OpKind::Waterline(_) => 6,
            OpKind::Zlevel(_) => 7,
            OpKind::Engrave(_) => 8,
            OpKind::Vcarve(_) => 9,
        });
    }
    assert_eq!(seen, (0..10).collect::<Vec<_>>());
    kinds
}

#[test]
fn a_job_that_lists_cone_tools_posts_the_same_program() {
    let plain = {
        let (files, _) = block_files();
        let mut ctx = ctx_with(&files);
        Registry::new()
            .invoke(
                &mut ctx,
                "job.run",
                json!({ "path": "corpus/block/job.json" }),
            )
            .unwrap()
    };
    let with = invoke(&files_with(|_| {}), "job.run").unwrap();
    assert_eq!(plain["value"]["report"]["pass"], json!(true));
    let text = |v: &Value| v["value"]["files"][0]["text"].as_str().unwrap().to_owned();
    assert_eq!(text(&with), text(&plain));
    // The oracle is given the V-bit and the engraver too (`vcarve` and `engrave` cut with
    // them): the report is the same but for its grid, whose margin around the stock is the widest listed tool's.
    let report = |v: &Value| {
        let mut r = v["value"]["report"].clone();
        r["metrics"]
            .as_object_mut()
            .unwrap()
            .remove("grid_cells")
            .unwrap();
        r
    };
    assert_eq!(report(&with), report(&plain));
}

#[test]
fn an_operation_given_a_cone_tool_is_unsupported_at_its_tool() {
    for (tool, name) in [
        ("vbit", "V-bit"),
        ("chamfer", "chamfer mill"),
        ("engraver", "engraver"),
    ] {
        let files = files_with(|j| j["setups"][0]["operations"][0]["tool"] = json!(tool));
        for command in ["job.validate", "job.run"] {
            let e = invoke(&files, command).unwrap_err();
            assert_eq!(e.code, "invalid_job", "{command}: {e}");
            let d = e
                .diagnostics
                .iter()
                .find(|d| d.code == "unsupported")
                .unwrap_or_else(|| panic!("{command}: {:?}", e.diagnostics));
            assert_eq!(
                d.location,
                Some(Location::File {
                    path: "corpus/block/cones.json".into(),
                    pointer: Some("/setups/0/operations/0/tool".into()),
                    line: None,
                    column: None
                }),
                "{command}"
            );
            assert_eq!(
                d.message,
                format!(
                    "operation `op-1` (facing) does not cut with {name}s, and tool `{tool}` is \
                     one (cutter kind `{tool}`); facing cuts with flat end mills"
                )
            );
        }
    }
}

/// The strategies' own checks, for a job that did not pass validation: `Context::from_job`
/// gives no context for an operation whose tool is a cutter its kind does not cut with, and
/// `strategy::plan` refuses a context whose tool became one, for every operation kind: the
/// cones for the end-mill kinds; the chamfer mill, the engraver and the end mill for `vcarve`;
/// the chamfer mill for `engrave`.
#[test]
fn no_strategy_plans_with_a_cutter_its_kind_does_not_take() {
    let bbox = pathcraft_geom::Aabb3 {
        min: pathcraft_geom::Vec3::new(0.0, 0.0, 0.0),
        max: pathcraft_geom::Vec3::new(100.0, 60.0, 20.0),
    };
    let (_, mut v) = block_files();
    v["tools"].as_array_mut().unwrap().extend(cones());
    for kind in every_kind() {
        v["setups"][0]["operations"][0]["kind"] = kind.clone();
        let mut job: pathcraft_job::Job = serde_json::from_value(v.clone()).unwrap();
        let op_kind = job.setups[0].operations[0].kind.clone();
        let carve = matches!(op_kind, OpKind::Vcarve(_));
        // The tool the kind cuts with, and the ones it refuses.
        let (own, refused): (&str, &[&str]) = if carve {
            ("vbit", &["flat6", "chamfer", "engraver"])
        } else if matches!(op_kind, OpKind::Engrave(_)) {
            ("flat6", &["chamfer"])
        } else {
            ("flat6", &["vbit", "chamfer", "engraver"])
        };
        // The refusals are the kind's own: every other listed tool is taken.
        for t in ["flat6", "vbit", "chamfer", "engraver"] {
            let cutter = &job.tool(t).unwrap().tool.cutter;
            assert_eq!(
                op_kind.takes_cutter(cutter),
                !refused.contains(&t),
                "{kind} {t}"
            );
        }
        job.setups[0].operations[0].tool = own.to_owned();
        let ctx = pathcraft_strategy::Context::from_job(&job, 0, 0, &|_| Some(bbox)).unwrap();
        let taken = op_kind.cutters_taken();
        for &tool in refused {
            let kind_tag = job.tool(tool).unwrap().tool.cutter.kind();
            job.setups[0].operations[0].tool = tool.to_owned();
            let e = pathcraft_strategy::Context::from_job(&job, 0, 0, &|_| Some(bbox)).unwrap_err();
            assert_eq!(
                e.code,
                pathcraft_strategy::code::UNSUPPORTED,
                "{kind} {tool}"
            );
            assert_eq!(e.pointer, "/setups/0/operations/0/tool");
            assert!(
                e.message.ends_with(&format!(
                    "is one (cutter kind `{kind_tag}`); {} cuts with {taken}",
                    op_kind.name()
                )),
                "{e}"
            );

            let mut c = ctx.clone();
            c.tool = job.tool(tool).unwrap().tool.clone();
            let e = pathcraft_strategy::plan(&op_kind, &c).unwrap_err();
            assert_eq!(
                e.code,
                pathcraft_strategy::code::UNSUPPORTED,
                "{kind} {tool}"
            );
            assert_eq!(e.pointer, "/setups/0/operations/0/tool");
            assert_eq!(
                e.message,
                format!(
                    "{k} does not cut with {}s, and tool T{} ({}) is one (cutter kind \
                     `{kind_tag}`); {k} cuts with {taken}",
                    c.tool.cutter.kind_name(),
                    c.tool.number,
                    c.tool.name,
                    k = op_kind.name()
                )
            );
        }
    }
}

/// The oracle is given the tools a program can call: the end mill, the V-bit (`vcarve`,
/// `engrave`) and the engraver (`engrave`). The chamfer mill of the job is left out (no
/// operation cuts with one), and a G-code file that calls it is blocked as a call of a tool
/// without definition.
#[test]
fn the_oracle_is_not_given_tools_no_operation_cuts_with() {
    let files = files_with(|_| {});
    let ctx = ctx_with(&files);
    let loaded = crate::load::load_job(
        &ctx,
        &crate::load::JobSource {
            path: Some("corpus/block/cones.json".into()),
            job: None,
            session: false,
        },
    )
    .unwrap();
    assert_eq!(loaded.job.tools.len(), 4);
    let mut d = Vec::new();
    let parts = crate::pipeline::load_parts(&ctx, &loaded, &mut d).unwrap();
    let c = crate::pipeline::setup_context(&loaded, 0, &parts).unwrap();
    let m = ctx.machines.get("generic-grbl-300x300").unwrap().clone();
    let start = pathcraft_geom::Pose::new(
        pathcraft_geom::Vec3::new(0.0, 0.0, 30.0),
        pathcraft_geom::UnitVec3::Z,
    );
    let (input, _) = crate::pipeline::verify_input(&loaded, &m, 0, &c, &parts, start).unwrap();
    assert_eq!(input.tools.keys().copied().collect::<Vec<_>>(), [1, 2, 4]);
    let posted = invoke(&files, "job.run").unwrap()["value"]["files"][0]["text"]
        .as_str()
        .unwrap()
        .to_owned();
    let judged = crate::verified::judge(
        vec![(3, posted)],
        &input,
        &[],
        &pathcraft_geom::Cancel::never(),
    )
    .unwrap();
    let report = judged.report();
    assert!(!report.pass);
    assert!(
        report.findings.iter().any(|f| f.code == "unknown_tool"),
        "{:?}",
        report.findings
    );
}
