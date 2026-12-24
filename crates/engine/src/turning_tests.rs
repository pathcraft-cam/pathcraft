//! Tool axes that turn while they cut (M7.5, architecture §12.1): a job with a wrapped drawing
//! or a rotary operation on a simultaneous axis is valid (`job.validate`), and generating it is
//! still `unsupported_axis_mode` at the operation's tool axis, with nothing written: wrapping,
//! the rotary strategies and the post's simultaneous blocks land in later packages (M7.10–M7.15).
//! The machine is the library's 4-axis LinuxCNC mill, whose post has verified rotary words, so
//! the refusal is the planner's and not the post's.

use super::*;
use crate::rotary_tests::ctx;
use crate::rotary_tests::square_bar;
use crate::tests::dxf_loop;
use serde_json::json;

/// The square bar's setup on cylinder stock of radius 15 on the A axis, its operations replaced
/// by `op`; a drawing `d` beside the bar's solid `p`.
fn files(op: Value) -> Vec<(&'static str, Vec<u8>)> {
    let dxf = dxf_loop(&[(2.0, 2.0), (18.0, 2.0), (18.0, 30.0), (2.0, 30.0)]);
    let sha = sha256::hex(&dxf);
    let mut f = square_bar(|j| {
        j["parts"].as_array_mut().unwrap().push(json!({
            "id": "d", "source": { "path": "d.dxf", "sha256": sha, "format": "dxf" } }));
        let s = &mut j["setups"][0];
        s["stock"]["shape"] = json!({ "cylinder": {
            "axis": [1, 0, 0], "center": [10, 0, 0], "radius": 15, "length": 20 } });
        s["operations"] = json!([op.clone()]);
    });
    f.push(("w/d.dxf", dxf));
    f
}

fn wrapped() -> Value {
    json!({ "id": "slot", "tool": "t", "kind": { "profile": {} },
            "tool_axis": { "wrapped": { "joint": "A" } }, "geometry": { "part": "d" },
            "feeds": { "rpm": 18000, "cut": 1000, "plunge": 300 }, "heights": { "bottom": -1 } })
}

fn rotary(kind: Value) -> Value {
    json!({ "id": "turn", "tool": "t", "kind": kind,
            "tool_axis": { "simultaneous": { "policy": "radial" } }, "geometry": { "part": "p" },
            "feeds": { "rpm": 18000, "cut": 1000, "plunge": 300 } })
}

fn validate(f: &[(&'static str, Vec<u8>)]) -> Result<Value, CommandError> {
    let (mut c, _) = ctx(f);
    Registry::new().invoke(&mut c, "job.validate", json!({ "path": "w/job.json" }))
}

#[test]
fn turning_axes_validate_and_generation_is_unsupported_axis_mode() {
    for op in [
        wrapped(),
        rotary(json!({ "rotary_finish": { "stepover": 1 } })),
        rotary(json!({ "rotary_rough": {} })),
    ] {
        let f = files(op.clone());
        // Valid: `job.validate` answers with the job's summary, not an error.
        let v = validate(&f).unwrap();
        assert_eq!(v["diagnostics"], json!([]), "{op}: {v:#}");
        let (mut c, host) = ctx(&f);
        let e = Registry::new()
            .invoke(
                &mut c,
                "job.run",
                json!({ "path": "w/job.json", "output": "w/out.ngc" }),
            )
            .unwrap_err();
        assert_eq!(e.code, code::UNSUPPORTED_AXIS_MODE, "{op}: {e:?}");
        let axis = if op["tool_axis"].get("wrapped").is_some() {
            "/setups/0/operations/0/tool_axis/wrapped"
        } else {
            "/setups/0/operations/0/tool_axis/simultaneous"
        };
        assert!(
            matches!(&e.location, Some(Location::File { pointer: Some(p), .. })
                if p == axis),
            "{op}: {:?}",
            e.location
        );
        assert!(!host.0.borrow().contains_key("w/out.ngc"), "{op}");
    }
}

/// Rule 7: `view.scene` never places an operation whose axis turns as it cuts at an angle along
/// +Z. The setup's rotary view lists the indexed operation and leaves the wrapped and rotary
/// ones unplaced; asking for the frame of one is `unsupported_axis_mode` at its tool axis.
#[test]
fn the_scene_leaves_turning_operations_unplaced() {
    let mut f = files(wrapped());
    let mut job: Value = serde_json::from_slice(&f[1].1).unwrap();
    let ops = job["setups"][0]["operations"].as_array_mut().unwrap();
    ops.push(rotary(json!({ "rotary_finish": { "stepover": 1 } })));
    ops.push(json!({ "id": "a90", "tool": "t", "kind": { "facing": {} },
        "tool_axis": { "indexed": { "joints": { "A": 90 } } },
        "feeds": { "rpm": 18000, "cut": 1000, "plunge": 300 }, "heights": { "bottom": 12 } }));
    assert_eq!(f[1].0, "w/job.json");
    f[1].1 = serde_json::to_vec_pretty(&job).unwrap();
    let (mut c, _) = ctx(&f);
    let r = Registry::new();
    let v = r
        .invoke(&mut c, "view.scene", json!({ "path": "w/job.json" }))
        .unwrap();
    let placed: Vec<&str> = v["value"]["rotary"]["operations"]
        .as_array()
        .unwrap()
        .iter()
        .map(|o| o["op"].as_str().unwrap())
        .collect();
    assert_eq!(placed, ["a90"], "{v:#}");
    for (op, at) in [("slot", "wrapped"), ("turn", "simultaneous")] {
        let e = r
            .invoke(
                &mut c,
                "view.scene",
                json!({ "path": "w/job.json", "op": op }),
            )
            .unwrap_err();
        assert_eq!(e.code, code::UNSUPPORTED_AXIS_MODE, "{op}: {e:?}");
        let want = format!(
            "/setups/0/operations/{}/tool_axis/{at}",
            usize::from(op == "turn")
        );
        assert!(
            matches!(&e.location, Some(Location::File { pointer: Some(p), .. }) if *p == want),
            "{op}: {:?}",
            e.location
        );
    }
}
