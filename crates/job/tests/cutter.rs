//! The cone cutter kinds in the job and tool-library formats (M5.1): round trips, validation
//! pointers, every operation kind refusing the cutters it does not cut with at its `tool` (the
//! end-mill kinds the cones; `chamfer` everything but a chamfer mill and a V-bit; `engrave`
//! the chamfer mill), and files written before them reading as they did (D27).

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
        ("chamfer", json!({ "chamfer": { "width": 1 } })),
        ("thread", json!({ "thread": { "major_d": 6, "pitch": 1 } })),
        // On this table setup they are refused at their tool axis too (tests/turning.rs); the
        // cutter check is the same.
        ("rotary_rough", json!({ "rotary_rough": {} })),
        (
            "rotary_finish",
            json!({ "rotary_finish": { "stepover": 1 } }),
        ),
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
            OpKind::Chamfer(_) => "chamfer",
            OpKind::Thread(_) => "thread",
            // A laser kind takes no cutter: it is the head check's (tests/laser_ops.rs), and
            // is left out of the list.
            OpKind::LaserLine(_) => "laser_line",
            OpKind::LaserFill(_) => "laser_fill",
            OpKind::RotaryRough(_) => "rotary_rough",
            OpKind::RotaryFinish(_) => "rotary_finish",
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
    let end_mills = [
        ("flat6", json!({ "kind": "flat", "d": 6 })),
        ("ball6", json!({ "kind": "ball", "d": 6 })),
        ("bull6", json!({ "kind": "bull", "d": 6, "r": 1 })),
    ];
    for (name, kind) in every_kind() {
        let (taken, takes): (&str, &[&str]) = match name {
            "dropcutter" | "waterline" | "zlevel" | "rotary_rough" | "rotary_finish" => (
                "flat, ball and bull-nose end mills",
                &["flat6", "ball6", "bull6"],
            ),
            "vcarve" => ("V-bits", &["vbit"]),
            "chamfer" => ("chamfer mills and V-bits", &["chamfer", "vbit"]),
            "engrave" => (
                "end mills, V-bits and engravers",
                &["flat6", "ball6", "bull6", "vbit", "engraver"],
            ),
            "thread" => ("thread mills", &[]),
            _ => ("flat end mills", &["flat6", "ball6", "bull6"]),
        };
        for (tool_id, cutter) in end_mills.iter().cloned().chain(cones()) {
            let errs = job_errors(|v| {
                let tools = v["tools"].as_array_mut().unwrap();
                tools.push(tool("ball6", 8, end_mills[1].1.clone()));
                tools.push(tool("bull6", 9, end_mills[2].1.clone()));
                let op = &mut v["setups"][0]["operations"][0];
                op["tool"] = json!(tool_id);
                op["kind"] = kind.clone();
            });
            let refusals: Vec<&DataError> = errs
                .iter()
                .filter(|e| e.location.to_string() == "/setups/0/operations/0/tool")
                .collect();
            let c: Cutter = serde_json::from_value(cutter.clone()).unwrap();
            let k: OpKind = serde_json::from_value(kind.clone()).unwrap();
            if takes.contains(&tool_id) {
                // The check passes (the strategy may narrow it further when planned).
                assert!(refusals.is_empty(), "{name} with {tool_id}: {errs:?}");
                assert!(k.takes_cutter(&c), "{name} {c:?}");
                continue;
            }
            assert!(!k.takes_cutter(&c), "{name} {c:?}");
            assert_eq!(refusals.len(), 1, "{name} with {tool_id}: {errs:?}");
            let e = refusals[0];
            assert_eq!(e.code, code::UNSUPPORTED, "{name} with {tool_id}");
            assert_eq!(
                e.message,
                format!(
                    "operation `op-1` ({name}) does not cut with {}s, and tool `{tool_id}` is \
                     one (cutter kind `{}`); {name} cuts with {taken}",
                    c.kind_name(),
                    c.kind()
                )
            );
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
    .chain([thread_mill()])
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
/// since for the operations that cut with a cone or a thread mill are named here.
#[test]
fn files_from_before_the_cone_kinds_read_unchanged() {
    const SINCE: [&str; 17] = [
        "22-vcarve-letters",
        "28-chamfered-block",
        "29-engrave-plate",
        "30-vcarve-flat-letters",
        "31-vcarve-sharp-drawing",
        "32-vcarve-flat-drawing",
        "33-engrave-barrel",
        "34-pcb-isolation",
        "36-engrave-text",
        "38-thread-block",
        "39-thread-stud",
        "42-chamfer-picked-slopes",
        "43-thread-faces",
        "44-star-plate",
        "45-chamfer-edges",
        "46-chamfer-below-stock-top",
        "47-inlay-pocket",
    ];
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

/// A single-form thread mill for M6 × 1 (M5.43).
fn thread_mill() -> Value {
    json!({
        "kind": "thread_mill", "d": 4.8, "form_angle": 60, "crest_flat": 0.125, "teeth": 1,
        "neck_d": 3.4, "neck_len": 12
    })
}

/// The job with a thread mill `thread` as its fifth tool (T6), edited by `edit`.
fn thread_job_errors(edit: impl Fn(&mut Value)) -> Vec<DataError> {
    job_errors(|v| {
        v["tools"]
            .as_array_mut()
            .unwrap()
            .push(tool("thread", 6, thread_mill()));
        edit(v);
    })
}

/// Only `thread` cuts with a thread mill (M5.44): every other kind refuses it at its `tool`,
/// with the reason, and a job that only lists one is valid. The verifier is given it
/// (`some_operation_takes`, M5.42).
#[test]
fn every_operation_kind_but_thread_refuses_a_thread_mill_with_the_reason() {
    let c: Cutter = serde_json::from_value(thread_mill()).unwrap();
    assert!(some_operation_takes(&c));
    let thread: OpKind =
        serde_json::from_value(json!({ "thread": { "major_d": 6, "pitch": 1 } })).unwrap();
    assert!(thread.takes_cutter(&c));
    assert!(thread_job_errors(|_| {}).is_empty());
    let j = {
        let mut v = job();
        v["tools"]
            .as_array_mut()
            .unwrap()
            .push(tool("thread", 6, thread_mill()));
        Job::from_json(&v.to_string(), &machines()).unwrap()
    };
    assert_eq!(j.tool("thread").unwrap().tool.cutter, c);
    let again = Job::from_json(&j.to_json(), &machines()).unwrap();
    assert_eq!(again, j);
    let mut kinds = every_kind();
    kinds.push((
        "profile",
        json!({ "profile": { "isolation": { "passes": 1 } } }),
    ));
    kinds.push(("zlevel", json!({ "zlevel": { "adaptive": {} } })));
    for (name, kind) in kinds.into_iter().filter(|(name, _)| *name != "thread") {
        let k: OpKind = serde_json::from_value(kind.clone()).unwrap();
        assert!(!k.takes_cutter(&c), "{name}");
        let errs = thread_job_errors(|v| {
            let op = &mut v["setups"][0]["operations"][0];
            op["tool"] = json!("thread");
            op["kind"] = kind.clone();
        });
        let refusals: Vec<&DataError> = errs
            .iter()
            .filter(|e| e.location.to_string() == "/setups/0/operations/0/tool")
            .collect();
        assert_eq!(refusals.len(), 1, "{name}: {errs:?}");
        assert_eq!(refusals[0].code, code::UNSUPPORTED, "{name}");
        assert_eq!(
            refusals[0].message,
            format!(
                "operation `op-1` ({name}) does not cut with thread mills, and tool `thread` is \
                 one (cutter kind `thread_mill`); {name} cuts with {}; a thread mill cuts threads \
                 (`thread`) only: its teeth are wider than its neck, which no other operation \
                 models",
                k.cutters_taken()
            )
        );
    }
}

#[test]
fn a_thread_mill_is_validated_at_its_field() {
    let at = |f: &str| format!("/tools/4/tool/{f}");
    for (field, value, want) in [
        // A neck as wide as the teeth, or wider.
        ("neck_d", json!(4.8), at("cutter/neck_d")),
        ("neck_d", json!(6), at("cutter/neck_d")),
        ("form_angle", json!(0), at("cutter/form_angle")),
        ("form_angle", json!(180), at("cutter/form_angle")),
        ("teeth", json!(0), at("cutter/teeth")),
        ("pitch", json!(1), at("cutter/pitch")),
        ("crest_r", json!(0.1), at("cutter/crest_r")),
        ("neck_len", json!(-1), at("cutter/neck_len")),
        ("d", json!(0), at("cutter/d")),
    ] {
        let errs = thread_job_errors(|v| v["tools"][4]["tool"]["cutter"][field] = value.clone());
        assert_eq!(
            located(&errs),
            vec![(code::INVALID_VALUE, want.clone())],
            "{field} {value}"
        );
    }
    // A multi-form tool's pitch must be above 0.
    for p in [json!(0), json!(-1.5)] {
        let errs = thread_job_errors(|v| {
            let c = &mut v["tools"][4]["tool"]["cutter"];
            c["teeth"] = json!(4);
            c["pitch"] = p.clone();
        });
        assert_eq!(
            located(&errs),
            vec![(code::INVALID_VALUE, at("cutter/pitch"))]
        );
    }
    let errs = thread_job_errors(|v| v["tools"][4]["tool"]["measured_d"] = json!(4.79));
    assert_eq!(
        located(&errs),
        vec![(code::INVALID_VALUE, at("measured_d"))]
    );
    // A cone's field on a thread mill is a parse error, never dropped.
    let errs = thread_job_errors(|v| v["tools"][4]["tool"]["cutter"]["angle"] = json!(60));
    assert_eq!(errs.len(), 1);
    assert_eq!(errs[0].code, code::PARSE);
}

/// A 5 mm twist drill with a 118° point (D151).
fn twist_drill() -> Value {
    json!({ "kind": "drill", "d": 5, "point_angle": 118 })
}

/// No operation takes a drill yet (D151; the `drill` operation will, roadmap M2l.23): every
/// kind, `drill` among them, refuses it at its `tool` with the reason, a job that only lists
/// one is valid, and the verifier is not given it (`some_operation_takes`).
#[test]
fn every_operation_kind_refuses_a_drill_for_now() {
    let c: Cutter = serde_json::from_value(twist_drill()).unwrap();
    assert!(!some_operation_takes(&c));
    let with_drill = |edit: &dyn Fn(&mut Value)| {
        job_errors(|v| {
            v["tools"]
                .as_array_mut()
                .unwrap()
                .push(tool("drill5", 7, twist_drill()));
            edit(v);
        })
    };
    assert!(with_drill(&|_| {}).is_empty());
    let mut kinds = every_kind();
    kinds.push((
        "profile",
        json!({ "profile": { "isolation": { "passes": 1 } } }),
    ));
    kinds.push(("zlevel", json!({ "zlevel": { "adaptive": {} } })));
    for (name, kind) in kinds {
        let k: OpKind = serde_json::from_value(kind.clone()).unwrap();
        assert!(!k.takes_cutter(&c), "{name}");
        let errs = with_drill(&|v| {
            let op = &mut v["setups"][0]["operations"][0];
            op["tool"] = json!("drill5");
            op["kind"] = kind.clone();
        });
        let refusals: Vec<&DataError> = errs
            .iter()
            .filter(|e| e.location.to_string() == "/setups/0/operations/0/tool")
            .collect();
        assert_eq!(refusals.len(), 1, "{name}: {errs:?}");
        assert_eq!(refusals[0].code, code::UNSUPPORTED, "{name}");
        assert_eq!(
            refusals[0].message,
            format!(
                "operation `op-1` ({name}) does not cut with drills, and tool `drill5` is one \
                 (cutter kind `drill`); {name} cuts with {}; no operation drills with a drill yet",
                k.cutters_taken()
            )
        );
    }
}

/// D165: a shared field the operation's kind ignores (`OpKind::ignored_fields`) is an error at
/// its pointer, naming the field and the kind; the fields a kind reads are not. Each field set
/// on each kind, one at a time.
#[test]
fn a_field_the_kind_ignores_is_refused_at_its_pointer() {
    use pathcraft_job::SharedField;
    let value = |f: SharedField| -> (&'static str, &'static str, Value) {
        match f {
            SharedField::Top => ("heights", "top", json!(21)),
            SharedField::StepDown => ("heights", "step_down", json!(1)),
            SharedField::AllowanceXy => ("heights", "allowance_xy", json!(0.1)),
            SharedField::AllowanceZ => ("heights", "allowance_z", json!(0.1)),
            SharedField::RampFeed => ("feeds", "ramp", json!(200)),
            SharedField::LeadFeed => ("feeds", "lead", json!(800)),
            SharedField::Entry => ("linking", "entry", json!({ "ramp": { "angle": 3 } })),
            SharedField::LeadIn => ("linking", "lead_in", json!({ "arc": { "r": 2 } })),
            SharedField::LeadOut => ("linking", "lead_out", json!({ "arc": { "r": 2 } })),
        }
    };
    let mut refused = 0;
    for (name, kind) in every_kind() {
        let k: OpKind = serde_json::from_value(kind.clone()).unwrap();
        for f in SharedField::ALL {
            let (group, field, v) = value(f);
            let errs = job_errors(|j| {
                let op = &mut j["setups"][0]["operations"][0];
                op["kind"] = kind.clone();
                op[group][field] = v.clone();
            });
            let at = format!("/setups/0/operations/0{}", f.pointer());
            let here: Vec<&DataError> = errs
                .iter()
                .filter(|e| e.location.to_string().starts_with(&at))
                .collect();
            if k.ignored_fields().contains(&f) {
                // One error, the table's or the kind's own check with its reason.
                assert_eq!(here.len(), 1, "{name} {}: {errs:?}", f.name());
                if here[0].code == "ignored_field" {
                    assert_eq!(
                        here[0].message,
                        format!(
                            "`{}` has no effect on a `{name}` operation, whose kind does not \
                             read it: remove it",
                            f.name()
                        )
                    );
                    assert!(!here[0].message.contains("(D"));
                    refused += 1;
                }
            } else {
                assert!(
                    here.iter().all(|e| e.code != "ignored_field"),
                    "{name} {}: {errs:?}",
                    f.name()
                );
            }
        }
    }
    // The audit's examples among them: a drill's step down, a facing's lead feed.
    assert!(refused >= 10, "{refused}");
    let errs = job_errors(|j| {
        let op = &mut j["setups"][0]["operations"][0];
        op["kind"] = json!({ "drill": {} });
        op["heights"]["step_down"] = json!(1);
        op["feeds"]["lead"] = json!(800);
    });
    let found = located(&errs);
    for at in ["/heights/step_down", "/feeds/lead"] {
        assert!(
            found.contains(&("ignored_field", format!("/setups/0/operations/0{at}"))),
            "{found:?}"
        );
    }
    let errs = job_errors(|j| j["setups"][0]["operations"][0]["feeds"]["lead"] = json!(800));
    assert!(
        located(&errs).contains(&(
            "ignored_field",
            "/setups/0/operations/0/feeds/lead".to_owned()
        )),
        "{errs:?}"
    );
}
