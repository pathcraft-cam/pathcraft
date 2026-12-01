//! The cone cutter kinds in the job and tool-library formats (M5.1): round trips, validation
//! pointers, every operation kind refusing at its `tool` the ones it does not cut with (all of
//! them, but for `vcarve` with a V-bit and `engrave` with a V-bit or an engraver), and files
//! written before them reading as they did (D27).

use pathcraft_job::*;
use pathcraft_tool::Cutter;
use serde_json::Value;
use serde_json::json;
use std::collections::BTreeMap;

const MACHINE: &str = include_str!("../../../machines/generic-grbl-300x300.json");

fn machines() -> BTreeMap<String, Machine> {
    let m = Machine::from_json(MACHINE).unwrap();
    BTreeMap::from([(m.id.clone(), m)])
}

/// A tool entry with id `id` and cutter `cutter`.
fn tool(id: &str, number: u32, cutter: Value) -> Value {
    json!({
        "id": id,
        "tool": {
            "number": number, "name": id, "cutter": cutter,
            "flute_length": 8, "shank_d": 6.35, "stickout": 20, "gauge_length": 60,
            "flutes": 2, "center_cutting": true
        }
    })
}

fn cones() -> [(&'static str, Value); 3] {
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
}

fn job() -> Value {
    let mut tools = vec![tool("flat6", 1, json!({ "kind": "flat", "d": 6 }))];
    for (i, (kind, cutter)) in cones().into_iter().enumerate() {
        tools.push(tool(kind, 2 + i as u32, cutter));
    }
    json!({
        "schema": "pathcraft.job/1",
        "meta": { "name": "block" },
        "machine": { "ref": { "id": "generic-grbl-300x300" } },
        "tools": tools,
        "parts": [],
        "setups": [{
            "id": "top",
            "stock": {
                "shape": { "box": { "min": [0, 0, 0], "max": [100, 60, 21] } },
                "material": "aluminium"
            },
            "wcs": { "register": "G54", "origin": { "stock_corner": { "x": "min", "y": "min", "z": "top" } } },
            "operations": [{
                "id": "op-1",
                "tool": "flat6",
                "kind": { "facing": {} },
                "feeds": { "rpm": 18000, "cut": 1200, "plunge": 300 },
                "heights": { "bottom": 20 }
            }]
        }]
    })
}

fn job_errors(edit: impl Fn(&mut Value)) -> Vec<DataError> {
    let mut v = job();
    edit(&mut v);
    Job::from_json(&v.to_string(), &machines())
        .err()
        .unwrap_or_default()
}

fn located(errs: &[DataError]) -> Vec<(&'static str, String)> {
    errs.iter()
        .map(|e| (e.code, e.location.to_string()))
        .collect()
}

/// The operation kinds' file tags, one per kind: the match makes a new kind decide here.
fn every_kind() -> Vec<(&'static str, Value)> {
    let kinds = vec![
        ("facing", json!({ "facing": {} })),
        ("profile", json!({ "profile": {} })),
        ("pocket", json!({ "pocket": {} })),
        ("adaptive", json!({ "adaptive": {} })),
        ("drill", json!({ "drill": {} })),
        ("dropcutter", json!({ "dropcutter": { "stepover": 1 } })),
        ("waterline", json!({ "waterline": {} })),
        ("zlevel", json!({ "zlevel": {} })),
        ("engrave", json!({ "engrave": {} })),
        ("vcarve", json!({ "vcarve": {} })),
    ];
    for (name, kind) in &kinds {
        let k: OpKind = serde_json::from_value(kind.clone()).unwrap();
        let listed = match k {
            OpKind::Facing(_) => "facing",
            OpKind::Profile(_) => "profile",
            OpKind::Pocket(_) => "pocket",
            OpKind::Adaptive(_) => "adaptive",
            OpKind::Drill(_) => "drill",
            OpKind::Dropcutter(_) => "dropcutter",
            OpKind::Waterline(_) => "waterline",
            OpKind::Zlevel(_) => "zlevel",
            OpKind::Engrave(_) => "engrave",
            OpKind::Vcarve(_) => "vcarve",
        };
        assert_eq!(listed, *name);
    }
    kinds
}

#[test]
fn a_job_with_cone_tools_round_trips() {
    let j = Job::from_json(&job().to_string(), &machines()).unwrap();
    assert_eq!(
        j.tool("vbit").unwrap().tool.cutter,
        Cutter::Vbit {
            d: 6.35,
            angle: 90.0,
            tip_d: 0.0
        }
    );
    assert_eq!(
        j.tool("chamfer").unwrap().tool.cutter,
        Cutter::Chamfer {
            d: 12.7,
            angle: 90.0,
            tip_d: 1.0
        }
    );
    assert_eq!(
        j.tool("engraver").unwrap().tool.cutter,
        Cutter::Engraver {
            d: 3.175,
            angle: 30.0,
            tip_flat: 0.2
        }
    );
    let text = j.to_json();
    let again = Job::from_json(&text, &machines()).unwrap();
    assert_eq!(again, j);
    assert_eq!(again.to_json(), text);
    let written: Value = serde_json::from_str(&text).unwrap();
    for (i, (_, cutter)) in cones().into_iter().enumerate() {
        let got = &written["tools"][i + 1]["tool"]["cutter"];
        for (k, v) in cutter.as_object().unwrap() {
            assert_eq!(got[k].as_f64(), v.as_f64(), "{k}");
            assert_eq!(got[k].as_str(), v.as_str(), "{k}");
        }
    }
}

#[test]
fn a_cone_tool_is_validated_at_its_field() {
    let at = |i: usize, f: &str| format!("/tools/{i}/tool/{f}");
    for (edit, want) in [
        (("vbit", "angle", json!(180)), at(1, "cutter/angle")),
        (("vbit", "angle", json!(0)), at(1, "cutter/angle")),
        (("vbit", "tip_d", json!(-0.1)), at(1, "cutter/tip_d")),
        (("vbit", "tip_d", json!(6.35)), at(1, "cutter/tip_d")),
        (("chamfer", "d", json!(0)), at(2, "cutter/d")),
        (("chamfer", "tip_d", json!(13)), at(2, "cutter/tip_d")),
        (("engraver", "tip_flat", json!(4)), at(3, "cutter/tip_flat")),
        (("engraver", "angle", json!(-30)), at(3, "cutter/angle")),
    ] {
        let (id, field, value) = edit;
        let errs = job_errors(|v| {
            let t = v["tools"]
                .as_array_mut()
                .unwrap()
                .iter_mut()
                .find(|t| t["id"] == id)
                .unwrap();
            t["tool"]["cutter"][field] = value.clone();
        });
        assert_eq!(
            located(&errs),
            vec![(code::INVALID_VALUE, want.clone())],
            "{id}.{field}"
        );
    }
    // A measured diameter is an end mill's.
    let errs = job_errors(|v| v["tools"][1]["tool"]["measured_d"] = json!(6.3));
    assert_eq!(
        located(&errs),
        vec![(code::INVALID_VALUE, "/tools/1/tool/measured_d".to_owned())]
    );
    // A field of another kind is a parse error, never dropped.
    let errs = job_errors(|v| v["tools"][3]["tool"]["cutter"]["tip_d"] = json!(0.2));
    assert_eq!(errs.len(), 1);
    assert_eq!(errs[0].code, code::PARSE);
}

#[test]
fn every_operation_kind_refuses_the_cutters_it_does_not_cut_with_at_its_tool() {
    let refusals = |name: &str, kind: &Value, tool_id: &str| -> Vec<DataError> {
        job_errors(|v| {
            let op = &mut v["setups"][0]["operations"][0];
            op["tool"] = json!(tool_id);
            op["kind"] = kind.clone();
        })
        .into_iter()
        .filter(|e| e.location.to_string() == "/setups/0/operations/0/tool")
        .inspect(|e| assert_eq!(e.code, code::UNSUPPORTED, "{name} with {tool_id}"))
        .collect()
    };
    for (name, kind) in every_kind() {
        let taken = match name {
            "dropcutter" | "waterline" | "zlevel" => "flat, ball and bull-nose end mills",
            "vcarve" => "V-bits",
            "engrave" => "end mills, V-bits and engravers",
            _ => "flat end mills",
        };
        for (tool_id, cutter) in cones() {
            let found = refusals(name, &kind, tool_id);
            // V-carving cuts with the V-bit, and with no other cone.
            if name == "vcarve" && tool_id == "vbit" {
                assert!(found.is_empty(), "{found:?}");
                continue;
            }
            // `engrave` cuts with V-bits and engravers, and with no chamfer mill.
            if name == "engrave" && tool_id != "chamfer" {
                assert!(found.is_empty(), "{tool_id}: {found:?}");
                let k: OpKind = serde_json::from_value(kind.clone()).unwrap();
                assert!(k.takes_cutter(&serde_json::from_value(cutter).unwrap()));
                continue;
            }
            assert_eq!(found.len(), 1, "{name} with {tool_id}: {found:?}");
            let c: Cutter = serde_json::from_value(cutter.clone()).unwrap();
            assert_eq!(
                found[0].message,
                format!(
                    "operation `op-1` ({name}) does not cut with {}s, and tool `{tool_id}` is \
                     one (cutter kind `{tool_id}`); {name} cuts with {taken}",
                    c.kind_name()
                )
            );
        }
        let j: Job = serde_json::from_value({
            let mut v = job();
            v["setups"][0]["operations"][0]["kind"] = kind.clone();
            v
        })
        .unwrap();
        let op = &j.setups[0].operations[0];
        let end_mills = [
            Cutter::Flat { d: 6.0 },
            Cutter::Ball { d: 6.0 },
            Cutter::Bull { d: 6.0, r: 1.0 },
        ];
        if name == "vcarve" {
            // An end mill has no flank angle to carve a wall with.
            let found = refusals(name, &kind, "flat6");
            assert_eq!(found.len(), 1, "{found:?}");
            assert_eq!(
                found[0].message,
                "operation `op-1` (vcarve) does not cut with flat end mills, and tool `flat6` \
                 is one (cutter kind `flat`); vcarve cuts with V-bits"
            );
            for c in end_mills {
                assert!(!op.kind.takes_cutter(&c), "{c:?}");
            }
            continue;
        }
        // Its end mill passes the check (the strategy narrows it further when planned).
        assert_eq!(j.operation_cutter_problem(op), None, "{name}");
        for c in end_mills {
            assert!(op.kind.takes_cutter(&c), "{name} {c:?}");
        }
    }
    // `some_operation_takes` agrees with the kinds both ways.
    let all: Vec<Cutter> = [
        json!({ "kind": "flat", "d": 6 }),
        json!({ "kind": "ball", "d": 6 }),
        json!({ "kind": "bull", "d": 6, "r": 1 }),
    ]
    .into_iter()
    .chain(cones().into_iter().map(|(_, c)| c))
    .map(|c| serde_json::from_value(c).unwrap())
    .collect();
    let kinds: Vec<OpKind> = every_kind()
        .into_iter()
        .map(|(_, k)| serde_json::from_value(k).unwrap())
        .collect();
    for c in &all {
        assert_eq!(
            some_operation_takes(c),
            kinds.iter().any(|k| k.takes_cutter(c)),
            "{c:?}"
        );
    }
    // An unknown tool and a laser are the other checks' concern, not this one's.
    let mut j = Job::from_json(&job().to_string(), &machines()).unwrap();
    j.setups[0].operations[0].tool = "gone".to_owned();
    assert_eq!(j.operation_cutter_problem(&j.setups[0].operations[0]), None);
    // A job that has cone tools but cuts with none of them is valid.
    assert!(Job::from_json(&job().to_string(), &machines()).is_ok());
}

#[test]
fn a_library_with_cone_tools_round_trips_and_copies_into_a_job() {
    let mut tools = Vec::new();
    for (kind, cutter) in cones() {
        let mut t = tool(kind, 1, cutter);
        t["notes"] = json!("for lettering");
        tools.push(t);
    }
    let text = json!({ "schema": "pathcraft.tools/1", "tools": tools }).to_string();
    let lib = ToolLibrary::from_json(&text).unwrap();
    let written = lib.to_json();
    let again = ToolLibrary::from_json(&written).unwrap();
    assert_eq!(again, lib);
    assert_eq!(again.to_json(), written);
    let mut j = Job::from_json(&job().to_string(), &machines()).unwrap();
    j.tools.clear();
    j.tools.push(tool_entry_flat());
    for t in &lib.tools {
        j.tools.push(
            LibraryTool {
                id: format!("{}-copy", t.id),
                ..t.clone()
            }
            .entry(10 + j.tools.len() as u32),
        );
    }
    assert!(
        j.validate(&machines()).is_empty(),
        "{:?}",
        j.validate(&machines())
    );
    // A library cone tool is validated at its field.
    let mut bad: Value = serde_json::from_str(&text).unwrap();
    bad["tools"][2]["tool"]["cutter"]["angle"] = json!(200);
    let errs = ToolLibrary::from_json(&bad.to_string()).unwrap_err();
    assert_eq!(
        located(&errs),
        vec![(code::INVALID_VALUE, "/tools/2/tool/cutter/angle".to_owned())]
    );
}

fn tool_entry_flat() -> ToolEntry {
    serde_json::from_value(tool("flat6", 1, json!({ "kind": "flat", "d": 6 }))).unwrap()
}

/// D27: the change is additive. A job and a library written before the cone kinds read and
/// write as they did: the corpus jobs of that time (checked by `laser.rs` for the whole file)
/// hold only end mills, and the demo library's end mills are unchanged. The corpus jobs written
/// since for the operations that cut with a cone are named here.
#[test]
fn files_from_before_the_cone_kinds_read_unchanged() {
    const SINCE: [&str; 2] = ["22-vcarve-letters", "29-engrave-plate"];
    let corpus = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus");
    let mut read = 0;
    for dir in std::fs::read_dir(&corpus).unwrap() {
        let dir = dir.unwrap();
        if SINCE.contains(&dir.file_name().to_string_lossy().as_ref()) {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(dir.path().join("job.json")) else {
            continue;
        };
        let v: Value = serde_json::from_str(&text).unwrap();
        for t in v["tools"].as_array().unwrap() {
            let cutter = &t["tool"]["cutter"];
            let c: Cutter = serde_json::from_value(cutter.clone()).unwrap();
            assert!(c.corner_radius().is_some(), "{cutter}");
        }
        read += 1;
    }
    assert!(read >= 19, "only {read} corpus jobs found");
    let demo = demo_library();
    let ends: Vec<&str> = demo
        .tools
        .iter()
        .filter(|t| t.tool.cutter.corner_radius().is_some())
        .map(|t| t.id.as_str())
        .collect();
    assert_eq!(ends, ["flat3", "flat6.35", "ball6.35", "bull6.35r1"]);
}
