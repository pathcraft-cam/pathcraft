//! The laser in the formats, through the engine (M5.10): a job that lists a laser posts the
//! G-code it posted without one, and a spindle operation given the laser is `unsupported` at
//! its `tool`, from the job's validation and from the strategies' own check.

use super::*;
use crate::tests::block_files;
use crate::tests::ctx_with;
use serde_json::json;

fn laser() -> Value {
    json!({
        "id": "diode",
        "laser": { "name": "5 W diode", "spot_d": 0.2, "focus_distance": 20 }
    })
}

/// The files of the block job with `edit` applied to the job, beside its part.
fn files_with(edit: impl Fn(&mut Value)) -> Vec<(&'static str, Vec<u8>)> {
    let (mut files, mut job) = block_files();
    edit(&mut job);
    files.push((
        "corpus/block/laser.json",
        serde_json::to_vec_pretty(&job).unwrap(),
    ));
    files
}

fn run(files: &[(&'static str, Vec<u8>)]) -> Result<Value, CommandError> {
    let mut ctx = ctx_with(files);
    Registry::new().invoke(
        &mut ctx,
        "job.run",
        json!({ "path": "corpus/block/laser.json" }),
    )
}

#[test]
fn a_job_that_lists_a_laser_posts_the_same_program() {
    let plain = run(&files_with(|_| {})).unwrap();
    let with = run(&files_with(|j| j["lasers"] = json!([laser()]))).unwrap();
    assert_eq!(plain["value"]["report"]["pass"], json!(true));
    let text = |v: &Value| v["value"]["files"][0]["text"].as_str().unwrap().to_owned();
    assert!(text(&plain).ends_with("M30\n"));
    assert_eq!(text(&with), text(&plain));
    assert_eq!(with["value"]["report"], plain["value"]["report"]);
}

#[test]
fn a_spindle_operation_given_a_laser_is_unsupported_at_its_tool() {
    let files = files_with(|j| {
        j["lasers"] = json!([laser()]);
        j["setups"][0]["operations"][0]["tool"] = json!("diode");
    });
    let op_id = {
        let (_, job) = block_files();
        job["setups"][0]["operations"][0]["id"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    for command in ["job.validate", "job.run"] {
        let mut ctx = ctx_with(&files);
        let e = Registry::new()
            .invoke(
                &mut ctx,
                command,
                json!({ "path": "corpus/block/laser.json" }),
            )
            .unwrap_err();
        assert_eq!(e.code, "invalid_job", "{command}: {e}");
        let d = e
            .diagnostics
            .iter()
            .find(|d| d.code == "unsupported")
            .unwrap_or_else(|| panic!("{command}: {:?}", e.diagnostics));
        assert_eq!(
            d.location,
            Some(Location::File {
                path: "corpus/block/laser.json".into(),
                pointer: Some("/setups/0/operations/0/tool".into()),
                line: None,
                column: None
            }),
            "{command}"
        );
        assert_eq!(
            d.message,
            format!(
                "operation `{op_id}` (facing) is a spindle operation and `diode` is a laser; \
                 choose a cutting tool for it"
            )
        );
    }
}

/// The strategies' own check (`Context::from_job`), for a job that did not pass validation:
/// no context, so no toolpath, for a spindle operation whose tool is a laser.
#[test]
fn no_strategy_plans_a_spindle_operation_with_a_laser() {
    let (_, mut v) = block_files();
    v["lasers"] = json!([laser()]);
    let mut job: pathcraft_job::Job = serde_json::from_value(v).unwrap();
    job.setups[0].operations[0].tool = "diode".to_owned();
    let bbox = pathcraft_geom::Aabb3 {
        min: pathcraft_geom::Vec3::new(0.0, 0.0, 0.0),
        max: pathcraft_geom::Vec3::new(100.0, 60.0, 20.0),
    };
    let e = pathcraft_strategy::Context::from_job(&job, 0, 0, &|_| Some(bbox)).unwrap_err();
    assert_eq!(e.code, pathcraft_strategy::code::UNSUPPORTED);
    assert_eq!(e.pointer, "/setups/0/operations/0/tool");
    assert!(
        e.message
            .contains("is a spindle operation and `diode` is a laser"),
        "{e}"
    );
}

/// `machine.list` says which machines have a laser head (M2m.3): the app offers a laser of
/// the job on those only. A machine without one leaves the key out.
#[test]
fn machine_list_says_which_machines_have_a_laser() {
    let laser = Machine::from_json(include_str!(
        "../../../machines/generic-grbl-dc-laser-400x400.json"
    ))
    .unwrap();
    let plain =
        Machine::from_json(include_str!("../../../machines/generic-grbl-300x300.json")).unwrap();
    let mut ctx = Ctx::new(
        Box::new(crate::tests::MemHost::default()),
        BTreeMap::from([(laser.id.clone(), laser), (plain.id.clone(), plain)]),
    );
    let v = Registry::new()
        .invoke(&mut ctx, "machine.list", json!({}))
        .unwrap();
    let list = v["value"].as_array().unwrap();
    let of = |id: &str| list.iter().find(|m| m["id"] == id).unwrap()["laser"].clone();
    assert_eq!(of("generic-grbl-dc-laser-400x400"), json!(true));
    assert_eq!(of("generic-grbl-300x300"), Value::Null);
}
