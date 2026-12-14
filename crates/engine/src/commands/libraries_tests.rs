//! Tests of `tools.list`, `tools.sync` and `tools.load`'s `library` (M2i.6).

use super::MAX_SYNC_INFOS;
use crate::Ctx;
use crate::Registry;
use crate::code;
use crate::commands::job::example_job_with;
use crate::libraries::LibraryFile;
use crate::libraries::assemble;
use crate::tests::ctx_with;
use serde_json::Value;
use serde_json::json;

fn flat(id: &str, flute: f64) -> Value {
    json!({
        "id": id,
        "tool": {
            "number": 9, "name": "6 mm flat", "cutter": { "kind": "flat", "d": 6 },
            "flute_length": flute, "shank_d": 6, "stickout": 30, "gauge_length": 70,
            "flutes": 2, "center_cutting": true
        },
        "presets": [{ "material": "aluminium", "rpm": 12000, "cut": 1800, "plunge": 500,
                      "step_down": 1.5, "step_over": 2.4 }]
    })
}

fn library(name: &str, tools: Vec<Value>) -> Value {
    json!({ "schema": "pathcraft.tools/1", "name": name, "tools": tools })
}

/// The example job with its `flat6` (T1, flutes of 20 mm, no presets) linked to `Shop`.
fn linked() -> Value {
    example_job_with(|j| j["tools"][0]["library"] = json!("Shop"))
}

fn invoke(ctx: &mut Ctx, id: &str, params: Value) -> Result<Value, crate::CommandError> {
    Registry::new().invoke(ctx, id, params)
}

fn codes(v: &Value) -> Vec<&str> {
    v["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| d["code"].as_str().unwrap())
        .collect()
}

#[test]
fn sync_refreshes_a_linked_tool_and_says_each_value() {
    let mut ctx = ctx_with(&[]);
    let v = invoke(
        &mut ctx,
        "tools.sync",
        json!({ "job": linked(), "libraries": [library("Shop", vec![flat("flat6", 22.0)])] }),
    )
    .unwrap();
    assert_eq!(
        v["value"]["changes"],
        json!([{
            "tool": "flat6", "library": "Shop", "library_id": "flat6",
            "fields": ["/tool/flute_length", "/presets"]
        }])
    );
    assert_eq!(v["value"]["missing"], json!([]));
    let tool = &v["value"]["job"]["tools"][0];
    assert_eq!(tool["tool"]["flute_length"], json!(22.0));
    // The job's T number, id and link stay.
    assert_eq!(tool["tool"]["number"], json!(1));
    assert_eq!(tool["id"], json!("flat6"));
    assert_eq!(tool["library"], json!("Shop"));
    assert_eq!(tool["presets"][0]["cut"], json!(1800.0));
    assert_eq!(codes(&v), [code::TOOL_SYNCED, code::TOOL_SYNCED]);
    let d = &v["diagnostics"][0];
    assert_eq!(d["severity"], json!("info"));
    assert_eq!(
        d["message"],
        json!("tool `flat6` from library `Shop`: flute_length 20.0 → 22.0")
    );
    assert_eq!(
        d["location"]["pointer"],
        json!("/job/tools/0/tool/flute_length")
    );
    assert_eq!(
        v["diagnostics"][1]["message"],
        json!("tool `flat6` from library `Shop`: the preset for aluminium added")
    );
}

#[test]
fn sync_changes_nothing_when_nothing_differs() {
    let mut ctx = ctx_with(&[]);
    let job = example_job_with(|j| {
        j["tools"][0] = flat("flat6", 20.0);
        j["tools"][0]["tool"]["number"] = json!(1);
        j["tools"][0]["library"] = json!("Shop");
    });
    let libs = json!([library("Shop", vec![flat("flat6", 20.0)])]);
    let v = invoke(
        &mut ctx,
        "tools.sync",
        json!({ "job": job, "libraries": libs }),
    )
    .unwrap();
    assert_eq!(v["value"]["changes"], json!([]));
    assert_eq!(codes(&v), [code::NO_CHANGE]);

    // In the session: no undo step, the job not modified.
    invoke(&mut ctx, "job.open", json!({ "job": job })).unwrap();
    let v = invoke(
        &mut ctx,
        "tools.sync",
        json!({ "session": true, "libraries": libs }),
    )
    .unwrap();
    assert_eq!(v["value"]["edit"]["changed"], json!([]));
    assert_eq!(v["value"]["edit"]["undo"], json!(0));
    assert_eq!(codes(&v), [code::NO_CHANGE]);
}

#[test]
fn sync_in_the_session_is_one_undo_step() {
    let mut ctx = ctx_with(&[]);
    let job = example_job_with(|j| {
        j["tools"][0]["library"] = json!("Shop");
        let mut second = flat("flat6-2", 20.0);
        second["tool"]["number"] = json!(2);
        second["library"] = json!("Shop");
        second["library_id"] = json!("flat6");
        j["tools"].as_array_mut().unwrap().push(second);
    });
    invoke(&mut ctx, "job.open", json!({ "job": job })).unwrap();
    let v = invoke(
        &mut ctx,
        "tools.sync",
        json!({ "session": true, "libraries": [library("Shop", vec![flat("flat6", 22.0)])] }),
    )
    .unwrap();
    assert_eq!(v["value"]["changes"].as_array().unwrap().len(), 2);
    assert_eq!(v["value"]["changes"][1]["tool"], json!("flat6-2"));
    assert_eq!(v["value"]["changes"][1]["library_id"], json!("flat6"));
    let edit = &v["value"]["edit"];
    assert_eq!(
        (&edit["undo"], &edit["modified"]),
        (&json!(1), &json!(true))
    );
    assert!(
        edit["changed"]
            .as_array()
            .unwrap()
            .contains(&json!("/tools/1/tool/flute_length"))
    );
    // Locations point into the open job.
    assert_eq!(
        v["diagnostics"][0]["location"],
        json!({ "kind": "job", "pointer": "/tools/0/tool/flute_length" })
    );
    let got = invoke(&mut ctx, "job.get", json!({})).unwrap();
    assert_eq!(
        got["value"]["job"]["tools"][1]["tool"]["flute_length"],
        json!(22.0)
    );
    assert_eq!(got["value"]["job"]["tools"][1]["tool"]["number"], json!(2));
    invoke(&mut ctx, "job.undo", json!({})).unwrap();
    let got = invoke(&mut ctx, "job.get", json!({})).unwrap();
    assert_eq!(
        got["value"]["job"]["tools"][0]["tool"]["flute_length"],
        json!(20.0)
    );
    assert_eq!(
        got["value"]["job"]["tools"][1]["tool"]["flute_length"],
        json!(20.0)
    );
}

#[test]
fn sync_names_a_missing_library_and_a_missing_tool_and_keeps_the_copies() {
    let mut ctx = ctx_with(&[]);
    let job = example_job_with(|j| {
        j["tools"][0]["library"] = json!("Elsewhere");
        let mut second = flat("gone", 20.0);
        second["tool"]["number"] = json!(2);
        second["library"] = json!("Shop");
        j["tools"].as_array_mut().unwrap().push(second);
    });
    let v = invoke(
        &mut ctx,
        "tools.sync",
        json!({ "job": job, "libraries": [library("Shop", vec![flat("flat6", 22.0)])] }),
    )
    .unwrap();
    assert_eq!(v["value"]["changes"], json!([]));
    assert_eq!(v["value"]["missing"], json!(["Elsewhere"]));
    assert_eq!(
        codes(&v),
        [
            code::LIBRARY_MISSING,
            code::LIBRARY_TOOL_MISSING,
            code::NO_CHANGE
        ]
    );
    assert!(
        v["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .all(|d| d["severity"] == json!("info"))
    );
    assert_eq!(
        v["diagnostics"][0]["message"],
        json!("the tool library `Elsewhere` is not at hand: tool `flat6` keep(s) the job's copy")
    );
    assert_eq!(
        v["diagnostics"][1]["message"],
        json!("the tool library `Shop` has no tool `gone`: tool `gone` keeps the job's copy")
    );
    assert_eq!(
        v["value"]["job"]["tools"][0]["tool"]["flute_length"],
        json!(20.0)
    );
    assert_eq!(
        v["value"]["job"]["tools"][1]["tool"]["flute_length"],
        json!(20.0)
    );
}

#[test]
fn a_library_tool_the_job_cannot_use_is_left_with_a_warning_and_the_others_refresh() {
    let mut ctx = ctx_with(&[]);
    let job = example_job_with(|j| {
        j["tools"][0]["library"] = json!("Shop");
        let mut second = flat("spare", 20.0);
        second["tool"]["number"] = json!(2);
        second["library"] = json!("Shop");
        j["tools"].as_array_mut().unwrap().push(second);
    });
    // The facing operation cuts with `flat6`; the library made it a thread mill.
    let mut mill = flat("flat6", 20.0);
    mill["tool"]["cutter"] = json!({
        "kind": "thread_mill", "d": 4.8, "form_angle": 60, "crest_flat": 0.125,
        "teeth": 1, "neck_d": 3.4, "neck_len": 12
    });
    mill["tool"]["flute_length"] = json!(2);
    mill["tool"]["center_cutting"] = json!(false);
    let libs = json!([library("Shop", vec![mill, flat("spare", 25.0)])]);
    let v = invoke(
        &mut ctx,
        "tools.sync",
        json!({ "job": job, "libraries": libs }),
    )
    .unwrap();
    assert_eq!(v["value"]["changes"].as_array().unwrap().len(), 1, "{v}");
    assert_eq!(v["value"]["changes"][0]["tool"], json!("spare"));
    let warning = &v["diagnostics"][0];
    assert_eq!(warning["code"], json!(code::TOOL_NOT_SYNCED));
    assert_eq!(warning["severity"], json!("warning"));
    assert!(warning["message"].as_str().unwrap().starts_with(
        "tool `flat6` is not refreshed from library `Shop`: the job would not be valid"
    ));
    assert_eq!(warning["location"]["pointer"], json!("/job/tools/0"));
    let tools = &v["value"]["job"]["tools"];
    assert_eq!(tools[0]["tool"]["cutter"]["kind"], json!("flat"));
    assert_eq!(tools[1]["tool"]["flute_length"], json!(25.0));
}

#[test]
fn sync_writes_the_job_file_only_when_a_tool_changed() {
    let job_text = serde_json::to_vec(&linked()).unwrap();
    let mut ctx = ctx_with(&[("job.json", job_text.clone())]);
    let same = json!([library("Shop", vec![])]);
    let v = invoke(
        &mut ctx,
        "tools.sync",
        json!({ "path": "job.json", "output": "job.json", "libraries": same }),
    )
    .unwrap();
    assert!(v["value"].get("written").is_none() && v["value"].get("job").is_none());
    assert_eq!(ctx.host.read("job.json").unwrap(), job_text);
    // Another file is a copy, written either way.
    let v = invoke(
        &mut ctx,
        "tools.sync",
        json!({ "path": "job.json", "output": "copy.json", "libraries": same }),
    )
    .unwrap();
    assert_eq!(v["value"]["written"]["path"], json!("copy.json"));

    let v = invoke(
        &mut ctx,
        "tools.sync",
        json!({
            "path": "job.json", "output": "job.json",
            "libraries": [library("Shop", vec![flat("flat6", 22.0)])]
        }),
    )
    .unwrap();
    assert_eq!(v["value"]["written"]["path"], json!("job.json"));
    assert_eq!(
        v["diagnostics"][0]["location"],
        json!({ "kind": "file", "path": "job.json", "pointer": "/tools/0/tool/flute_length" })
    );
    let written: Value = serde_json::from_slice(&ctx.host.read("job.json").unwrap()).unwrap();
    assert_eq!(written["tools"][0]["tool"]["flute_length"], json!(22.0));
    // A second run finds nothing to do.
    let v = invoke(
        &mut ctx,
        "tools.sync",
        json!({
            "path": "job.json", "output": "job.json",
            "libraries": [library("Shop", vec![flat("flat6", 22.0)])]
        }),
    )
    .unwrap();
    assert_eq!(codes(&v), [code::NO_CHANGE]);
}

#[test]
fn sync_caps_its_infos_and_counts_the_rest() {
    let mut ctx = ctx_with(&[]);
    let n = MAX_SYNC_INFOS + 5;
    let job = example_job_with(|j| {
        for i in 0..n {
            let mut t = flat(&format!("t{i}"), 20.0);
            t["tool"]["number"] = json!(i + 2);
            t["library"] = json!("Shop");
            j["tools"].as_array_mut().unwrap().push(t);
        }
    });
    let tools: Vec<Value> = (0..n).map(|i| flat(&format!("t{i}"), 21.0)).collect();
    let v = invoke(
        &mut ctx,
        "tools.sync",
        json!({ "job": job, "libraries": [library("Shop", tools)] }),
    )
    .unwrap();
    assert_eq!(v["value"]["changes"].as_array().unwrap().len(), n);
    let d = v["diagnostics"].as_array().unwrap();
    assert_eq!(d.len(), MAX_SYNC_INFOS + 1);
    assert_eq!(
        d[MAX_SYNC_INFOS]["message"],
        json!("and 5 more changed values; `changes` lists every one")
    );
}

#[test]
fn sync_refuses_bad_params() {
    let mut ctx = ctx_with(&[]);
    let err = |ctx: &mut Ctx, p: Value| invoke(ctx, "tools.sync", p).unwrap_err();
    assert_eq!(err(&mut ctx, json!({})).code, code::INVALID_PARAMS);
    assert_eq!(
        err(&mut ctx, json!({ "session": true })).code,
        code::NO_OPEN_JOB
    );
    assert_eq!(err(&mut ctx, json!({ "path": "nope.json" })).code, code::IO);
    let e = err(
        &mut ctx,
        json!({ "job": linked(), "libraries": [library("A", vec![]), library("A", vec![])] }),
    );
    assert_eq!(e.code, code::INVALID_PARAMS);
    assert!(
        e.message.contains("two libraries are called `A`"),
        "{}",
        e.message
    );
    let e = err(
        &mut ctx,
        json!({ "job": linked(), "libraries": [library("A", vec![json!({ "id": "x" })])] }),
    );
    assert_eq!(e.code, code::INVALID_TOOL_LIBRARY);
    let many: Vec<Value> = (0..=crate::libraries::MAX_LIBRARY_FILES)
        .map(|i| library(&format!("L{i}"), vec![]))
        .collect();
    let e = err(&mut ctx, json!({ "job": linked(), "libraries": many }));
    assert_eq!(e.code, code::INVALID_PARAMS);
    let e = err(
        &mut ctx,
        json!({ "job": { "schema": "nope" }, "libraries": [] }),
    );
    assert_eq!(e.code, code::INVALID_JOB);
}

/// A context whose front end loaded two libraries.
fn ctx_with_libraries() -> Ctx {
    let mut ctx = ctx_with(&[]);
    let file = |source: &str, v: Value| LibraryFile {
        source: source.to_owned(),
        bytes: Ok(v.to_string().into_bytes()),
    };
    ctx.tool_libraries = assemble(vec![
        file(
            "/c/tool-libraries/shop.json",
            library("Shop", vec![flat("flat6", 22.0)]),
        ),
        file("/c/tool-libraries/bench.json", library("Bench", vec![])),
    ])
    .libraries;
    ctx
}

#[test]
fn the_loaded_libraries_are_listed_read_and_synced_from() {
    let mut ctx = ctx_with_libraries();
    let v = invoke(&mut ctx, "tools.list", json!({})).unwrap();
    assert_eq!(
        v["value"],
        json!([
            { "name": "Bench", "source": "/c/tool-libraries/bench.json", "tools": 0, "lasers": 0 },
            { "name": "Shop", "source": "/c/tool-libraries/shop.json", "tools": 1, "lasers": 0 }
        ])
    );
    let v = invoke(&mut ctx, "tools.load", json!({ "library": "Shop" })).unwrap();
    assert_eq!(v["value"]["library"]["name"], json!("Shop"));
    assert_eq!(v["value"]["library"]["tools"][0]["id"], json!("flat6"));
    assert_eq!(v["value"]["demo"], json!(false));
    let e = invoke(&mut ctx, "tools.load", json!({ "library": "shop" })).unwrap_err();
    assert_eq!(e.code, code::UNKNOWN_REFERENCE);
    assert!(e.message.contains("`Bench`, `Shop`"), "{}", e.message);
    let e = invoke(
        &mut ctx,
        "tools.load",
        json!({ "library": "Shop", "text": "{}" }),
    )
    .unwrap_err();
    assert_eq!(e.code, code::INVALID_PARAMS);

    // Without `libraries`, the loaded ones are the source.
    let v = invoke(&mut ctx, "tools.sync", json!({ "job": linked() })).unwrap();
    assert_eq!(
        v["value"]["job"]["tools"][0]["tool"]["flute_length"],
        json!(22.0)
    );
    // An empty `libraries` replaces them: the library is then missing.
    let v = invoke(
        &mut ctx,
        "tools.sync",
        json!({ "job": linked(), "libraries": [] }),
    )
    .unwrap();
    assert_eq!(v["value"]["missing"], json!(["Shop"]));
}

/// M2i.9: `job.new`'s `libraries` become the job's `libraries`, names only (no tool comes in).
/// Each name's form is checked (`invalid_value` at the param: empty, too long, twice, too
/// many); a name that is not a library loaded here is refused when the front end loaded some,
/// and taken when it loaded none (the desktop app, which checks its own). Never dropped.
#[test]
fn job_new_takes_the_libraries_the_job_uses() {
    let new = |ctx: &mut Ctx, libraries: Value| {
        invoke(
            ctx,
            "job.new",
            json!({ "machine": "generic-grbl-300x300", "libraries": libraries, "discard": true }),
        )
    };
    let at = |e: &crate::CommandError| match &e.location {
        Some(crate::Location::Param { pointer }) => pointer.clone(),
        other => format!("{other:?}"),
    };
    // No libraries loaded: the names are taken as they are.
    let mut ctx = ctx_with(&[]);
    new(&mut ctx, json!(["Shop", "Router bits"])).expect("job.new");
    let job = invoke(&mut ctx, "job.get", json!({})).expect("job.get")["value"]["job"].clone();
    assert_eq!(job["libraries"], json!(["Shop", "Router bits"]));
    assert_eq!(job["tools"], json!([]));
    // Without them: no `libraries`, the same tools.
    new(&mut ctx, json!([])).expect("job.new");
    let plain = invoke(&mut ctx, "job.get", json!({})).expect("job.get")["value"]["job"].clone();
    assert!(plain.get("libraries").is_none(), "{plain}");
    assert_eq!(plain["tools"], job["tools"]);
    // Each form error.
    let long = "x".repeat(pathcraft_job::MAX_NAME_CHARS + 1);
    let many: Vec<String> = (0..=pathcraft_job::MAX_JOB_LIBRARIES)
        .map(|i| format!("L{i}"))
        .collect();
    for (bad, pointer) in [
        (json!(["Shop", ""]), "/libraries/1"),
        (json!(["  "]), "/libraries/0"),
        (json!([long]), "/libraries/0"),
        (json!(["Shop", "Bench", "Shop"]), "/libraries/2"),
        (json!(many), "/libraries"),
    ] {
        let e = new(&mut ctx, bad.clone()).expect_err("refused");
        assert_eq!(e.code, code::INVALID_VALUE, "{bad}");
        assert_eq!(at(&e), pointer, "{bad}");
    }
    // Libraries loaded here (CLI, MCP): one that is not among them is refused, by name.
    let file = |name: &str| LibraryFile {
        source: format!("tool-libraries/{name}.json"),
        bytes: Ok(library(name, vec![]).to_string().into_bytes()),
    };
    ctx.tool_libraries = assemble(vec![file("Shop")]).libraries;
    new(&mut ctx, json!(["Shop"])).expect("a loaded library");
    let e = new(&mut ctx, json!(["Shop", "Lathe"])).expect_err("unknown");
    assert_eq!(e.code, code::INVALID_VALUE);
    assert!(e.message.contains("`Lathe`"), "{}", e.message);
    assert_eq!(at(&e), "/libraries/1");
    // The same name with no libraries loaded: taken.
    ctx.tool_libraries.clear();
    new(&mut ctx, json!(["Shop", "Lathe"])).expect("taken");
    // A name the job's own rules refuse beyond its form (a control character): the job's
    // `invalid_job`, at the param, not at a job pointer.
    let e = new(&mut ctx, json!(["Sh\u{7}op"])).expect_err("refused");
    assert_eq!(e.code, code::INVALID_JOB);
    assert_eq!(at(&e), "/libraries/0");
}

/// The lead's N4 on #600: on the CLI's path, with libraries of tools loaded, a new job that
/// uses them still has no tools: names only.
#[test]
fn job_new_with_loaded_libraries_brings_no_tools() {
    let mut ctx = ctx_with_libraries();
    let v = invoke(
        &mut ctx,
        "job.new",
        json!({ "machine": "generic-grbl-300x300", "libraries": ["Shop", "Bench"] }),
    )
    .expect("job.new");
    let job = invoke(&mut ctx, "job.get", json!({})).expect("job.get")["value"]["job"].clone();
    assert_eq!(job["libraries"], json!(["Shop", "Bench"]), "{v}");
    assert_eq!(job["tools"], json!([]));
    // Shop has a tool: it stays in the library.
    assert!(
        ctx.tool_libraries
            .iter()
            .any(|l| l.name == "Shop" && !l.library.tools.is_empty())
    );
}
