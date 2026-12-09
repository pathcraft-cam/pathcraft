//! The cone cutter kinds through the engine (M5.1): a job that lists a V-bit, chamfer mill and
//! engraver posts the G-code it posted without them, and every operation kind given a cutter it
//! does not cut with is `unsupported` at its `tool`, from the job's validation, from
//! `Context::from_job` and from `strategy::plan`, never planned as another shape. The end-mill
//! kinds refuse the cones; `vcarve` (M5.7) takes the V-bit only, `chamfer` (M5.5) a chamfer mill
//! or a V-bit, `engrave` (M5.3) the end mills, the V-bit and the engraver.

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
        json!({ "chamfer": { "width": 1 } }),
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
            OpKind::Chamfer(_) => 10,
            // A laser kind takes no cutter: it is left out of the list (laser_ops_tests.rs).
            OpKind::LaserLine(_) | OpKind::LaserFill(_) => 11,
            // `thread` takes the thread mill only and is not planned yet (M5.44): it is left
            // out of the list (`a_thread_operation_is_not_planned_yet`).
            OpKind::Thread(_) => 12,
        });
    }
    assert_eq!(seen, (0..11).collect::<Vec<_>>());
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
    // The oracle is given the V-bit too (`vcarve` cuts with it): the report is the same but
    // for its grid, whose margin around the stock is the widest listed tool's.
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
/// the end mill and the engraver for `chamfer`.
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
        let taken = op_kind.cutters_taken();
        let takes = |job: &pathcraft_job::Job, tool: &str| {
            op_kind.takes_cutter(&job.tool(tool).unwrap().tool.cutter)
        };
        // A context with a tool the kind cuts with.
        let own = ["flat6", "vbit"]
            .into_iter()
            .find(|t| takes(&job, t))
            .unwrap();
        job.setups[0].operations[0].tool = own.to_owned();
        let ctx = pathcraft_strategy::Context::from_job(&job, 0, 0, &|_| Some(bbox)).unwrap();
        let mut refused = 0;
        for tool in ["flat6", "vbit", "chamfer", "engraver"] {
            if takes(&job, tool) {
                continue;
            }
            refused += 1;
            job.setups[0].operations[0].tool = tool.to_owned();
            let e = pathcraft_strategy::Context::from_job(&job, 0, 0, &|_| Some(bbox)).unwrap_err();
            assert_eq!(
                e.code,
                pathcraft_strategy::code::UNSUPPORTED,
                "{kind} {tool}"
            );
            assert_eq!(e.pointer, "/setups/0/operations/0/tool");
            let cutter = job.tool(tool).unwrap().tool.cutter;
            assert!(
                e.message.ends_with(&format!(
                    "is one (cutter kind `{}`); {} cuts with {taken}",
                    cutter.kind(),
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
                    "{k} does not cut with {}s, and tool T{} ({}) is one (cutter kind `{}`); {k} \
                     cuts with {taken}",
                    c.tool.cutter.kind_name(),
                    c.tool.number,
                    c.tool.name,
                    cutter.kind(),
                    k = op_kind.name()
                )
            );
        }
        // The end-mill kinds refuse the three cones; `chamfer` the end mill and the engraver;
        // `engrave` the chamfer mill.
        let expected = match op_kind.name() {
            "chamfer" => 2,
            "engrave" => 1,
            _ => 3,
        };
        assert_eq!(refused, expected, "{kind}");
    }
}

/// The oracle is given the tools a program can call (`some_operation_takes`): every tool of
/// the job, since some operation cuts with each cutter kind (the V-bit and the chamfer mill
/// `chamfer`, the V-bit and the engraver `engrave`). A G-code file that calls a tool the job
/// does not define is blocked as a call of a tool without definition.
#[test]
fn the_oracle_is_given_the_tools_a_program_can_call() {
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
    assert_eq!(
        input.tools.keys().copied().collect::<Vec<_>>(),
        [1, 2, 3, 4]
    );
    let posted = invoke(&files, "job.run").unwrap()["value"]["files"][0]["text"]
        .as_str()
        .unwrap()
        .to_owned();
    let judged = crate::verified::judge(
        vec![(5, posted)],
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

/// The thread mill (M5.43): only `thread` takes it, and every other kind refuses it at its
/// `tool`, with the reason, in the job's validation, in `Context::from_job` and in
/// `strategy::plan`.
/// A job that only lists one posts the same program, and the oracle is not given it (no
/// operation can call it).
#[test]
fn every_operation_kind_refuses_a_thread_mill_with_the_reason() {
    let mill = json!({
        "id": "thread",
        "tool": {
            "number": 9, "name": "M6 x 1 thread mill",
            "cutter": {
                "kind": "thread_mill", "d": 4.8, "form_angle": 60, "crest_flat": 0.125,
                "teeth": 1, "neck_d": 3.4, "neck_len": 12
            },
            "flute_length": 2, "shank_d": 6, "stickout": 25, "gauge_length": 65,
            "flutes": 3, "center_cutting": false
        }
    });
    let reason = "; a thread mill cuts threads (`thread`) only: its teeth are wider than its \
                  neck, which no other operation models";
    let bbox = pathcraft_geom::Aabb3 {
        min: pathcraft_geom::Vec3::new(0.0, 0.0, 0.0),
        max: pathcraft_geom::Vec3::new(100.0, 60.0, 20.0),
    };
    let (_, mut v) = block_files();
    v["tools"].as_array_mut().unwrap().extend(cones());
    v["tools"].as_array_mut().unwrap().push(mill.clone());
    let mut kinds = every_kind();
    kinds.push(json!({ "profile": { "isolation": { "passes": 1 } } }));
    kinds.push(json!({ "zlevel": { "adaptive": {} } }));
    for kind in kinds {
        v["setups"][0]["operations"][0]["kind"] = kind.clone();
        let mut job: pathcraft_job::Job = serde_json::from_value(v.clone()).unwrap();
        let op_kind = job.setups[0].operations[0].kind.clone();
        let own = ["flat6", "vbit"]
            .into_iter()
            .find(|t| op_kind.takes_cutter(&job.tool(t).unwrap().tool.cutter))
            .unwrap();
        job.setups[0].operations[0].tool = own.to_owned();
        let ctx = pathcraft_strategy::Context::from_job(&job, 0, 0, &|_| Some(bbox)).unwrap();
        job.setups[0].operations[0].tool = "thread".to_owned();
        let e = pathcraft_strategy::Context::from_job(&job, 0, 0, &|_| Some(bbox)).unwrap_err();
        assert_eq!(e.code, pathcraft_strategy::code::UNSUPPORTED, "{kind}");
        assert_eq!(e.pointer, "/setups/0/operations/0/tool");
        assert!(e.message.ends_with(reason), "{kind}: {e}");
        let mut c = ctx.clone();
        c.tool = job.tool("thread").unwrap().tool.clone();
        let e = pathcraft_strategy::plan(&op_kind, &c).unwrap_err();
        assert_eq!(e.code, pathcraft_strategy::code::UNSUPPORTED, "{kind}");
        assert_eq!(e.pointer, "/setups/0/operations/0/tool");
        assert!(e.message.ends_with(reason), "{kind}: {e}");
    }
    // Through the engine: `job.validate` and `job.run` refuse it at the operation's tool.
    let files = files_with(|j| {
        j["tools"].as_array_mut().unwrap().push(mill.clone());
        j["setups"][0]["operations"][0]["tool"] = json!("thread");
    });
    for command in ["job.validate", "job.run"] {
        let e = invoke(&files, command).unwrap_err();
        assert_eq!(e.code, "invalid_job", "{command}: {e}");
        let d = e
            .diagnostics
            .iter()
            .find(|d| d.code == "unsupported")
            .unwrap_or_else(|| panic!("{command}: {:?}", e.diagnostics));
        assert_eq!(
            d.message,
            format!(
                "operation `op-1` (facing) does not cut with thread mills, and tool `thread` is \
                 one (cutter kind `thread_mill`); facing cuts with flat end mills{reason}"
            )
        );
    }
    // Listed only, it changes nothing in the program.
    let plain = invoke(&files_with(|_| {}), "job.run").unwrap();
    let with = invoke(
        &files_with(|j| j["tools"].as_array_mut().unwrap().push(mill.clone())),
        "job.run",
    )
    .unwrap();
    let text = |v: &Value| v["value"]["files"][0]["text"].as_str().unwrap().to_owned();
    assert_eq!(text(&with), text(&plain));
    assert_eq!(with["value"]["report"]["pass"], json!(true));
}

/// The job format carries the `thread` kind (M5.44's shared change) before its strategy:
/// planning one with a thread mill is `unsupported` at the operation's kind, so no thread
/// program is written or verified.
#[test]
fn a_thread_operation_is_not_planned_yet() {
    let bbox = pathcraft_geom::Aabb3 {
        min: pathcraft_geom::Vec3::new(0.0, 0.0, 0.0),
        max: pathcraft_geom::Vec3::new(100.0, 60.0, 20.0),
    };
    let (_, mut v) = block_files();
    v["tools"].as_array_mut().unwrap().push(json!({
        "id": "thread",
        "tool": {
            "number": 9, "name": "M6 x 1 thread mill",
            "cutter": {
                "kind": "thread_mill", "d": 3.2, "form_angle": 60, "crest_flat": 0.125,
                "teeth": 1, "neck_d": 2, "neck_len": 12
            },
            "flute_length": 2, "shank_d": 6, "stickout": 25, "gauge_length": 65,
            "flutes": 3, "center_cutting": false, "max_ramp_angle": 20
        }
    }));
    let op = &mut v["setups"][0]["operations"][0];
    op["tool"] = json!("thread");
    op["kind"] = json!({ "thread": { "major_d": 6, "pitch": 1 } });
    let job: pathcraft_job::Job = serde_json::from_value(v).unwrap();
    let kind = job.setups[0].operations[0].kind.clone();
    assert!(kind.takes_cutter(&job.tool("thread").unwrap().tool.cutter));
    let ctx = pathcraft_strategy::Context::from_job(&job, 0, 0, &|_| Some(bbox)).unwrap();
    let e = pathcraft_strategy::plan(&kind, &ctx).unwrap_err();
    assert_eq!(e.code, pathcraft_strategy::code::UNSUPPORTED);
    assert_eq!(e.pointer, "/setups/0/operations/0/kind");
    assert_eq!(
        e.message,
        "the thread operation is not implemented yet (M5.44)"
    );
}
