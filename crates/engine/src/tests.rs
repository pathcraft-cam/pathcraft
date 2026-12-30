use super::*;
use pathcraft_geom::Vec3;
use pathcraft_ir::Item;
use pathcraft_ir::SpindleDir;
use pathcraft_mesh::Mesh;
use serde_json::json;
use std::cell::RefCell;
use std::rc::Rc;

const MACHINE: &str = include_str!("../../../machines/generic-grbl-300x300.json");

/// An in-memory host; files are shared so a test can look at what was written.
#[derive(Clone, Default)]
pub(crate) struct MemHost(pub(crate) Rc<RefCell<BTreeMap<String, Vec<u8>>>>);

impl Host for MemHost {
    fn read(&self, path: &str) -> Result<Vec<u8>, String> {
        self.0
            .borrow()
            .get(path)
            .cloned()
            .ok_or_else(|| "no such file".to_owned())
    }
    fn absent(&self, path: &str) -> bool {
        !self.0.borrow().contains_key(path)
    }
    fn write(&mut self, path: &str, bytes: &[u8]) -> Result<(), String> {
        self.0.borrow_mut().insert(path.to_owned(), bytes.to_vec());
        Ok(())
    }
}

pub(crate) fn ctx_with(files: &[(&str, Vec<u8>)]) -> Ctx {
    let host = MemHost::default();
    for (p, b) in files {
        host.0.borrow_mut().insert((*p).to_owned(), b.clone());
    }
    let m = Machine::from_json(MACHINE).unwrap();
    Ctx::new(Box::new(host), BTreeMap::from([(m.id.clone(), m)]))
}

/// A box part (closed, 12 triangles) as binary STL.
pub(crate) fn box_stl(min: Vec3, max: Vec3) -> Vec<u8> {
    let c = |i: usize| {
        Vec3::new(
            if i & 1 == 0 { min.x } else { max.x },
            if i & 2 == 0 { min.y } else { max.y },
            if i & 4 == 0 { min.z } else { max.z },
        )
    };
    let vertices = (0..8).map(c).collect();
    let triangles = vec![
        [0, 2, 3],
        [0, 3, 1],
        [4, 5, 7],
        [4, 7, 6],
        [0, 1, 5],
        [0, 5, 4],
        [2, 6, 7],
        [2, 7, 3],
        [0, 4, 6],
        [0, 6, 2],
        [1, 3, 7],
        [1, 7, 5],
    ];
    pathcraft_mesh::stl::write_binary(&Mesh::new(vertices, triangles).unwrap())
}

/// The docs' example job, its part as `corpus/block/part.stl` with the right hash.
pub(crate) fn block_files() -> (Vec<(&'static str, Vec<u8>)>, Value) {
    let stl = box_stl(Vec3::new(0.0, 0.0, 0.0), Vec3::new(100.0, 60.0, 20.0));
    let hash = sha256::hex(&stl);
    let job = commands::job::example_job_with(|v| v["parts"][0]["source"]["sha256"] = json!(hash));
    let job_text = serde_json::to_vec_pretty(&job).unwrap();
    (
        vec![
            ("corpus/block/part.stl", stl),
            ("corpus/block/job.json", job_text),
        ],
        job,
    )
}

#[test]
fn documented_examples_run() {
    let r = Registry::new();
    for e in r.entries() {
        for ex in &e.docs.examples {
            let mut ctx = ctx_with(&[]);
            for c in &ex.before {
                if let Err(err) = r.invoke(&mut ctx, &c.command, c.params.clone()) {
                    panic!("{}: {}: {} failed: {err:?}", e.id, ex.title, c.command);
                }
            }
            let got = r.invoke(&mut ctx, e.id, ex.params.clone());
            match (&ex.expect, got) {
                (Expect::Ok(None), Ok(_)) => {}
                (Expect::Ok(Some(want)), Ok(v)) => {
                    assert_eq!(&v["value"], want, "{}: {}", e.id, ex.title)
                }
                (Expect::Error(code), Err(err)) => {
                    assert_eq!(&err.code, code, "{}: {}: {err:?}", e.id, ex.title)
                }
                (want, got) => panic!("{}: {}: expected {want:?}, got {got:?}", e.id, ex.title),
            }
        }
    }
}

/// M5.35: every command's docs are complete (`commands::meta::doc_problems`): a summary, a body
/// naming every error code its examples show, an example, and a description for every
/// parameter. The MCP tool descriptions and the docs site are made from them.
#[test]
fn every_command_is_fully_documented() {
    let problems: Vec<String> = Registry::new()
        .entries()
        .flat_map(commands::meta::doc_problems)
        .collect();
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

/// A command whose docs lack something, for the completeness check.
struct Undocumented;

/// A step of the undocumented command: one variant described, its field not.
#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
#[allow(dead_code)]
enum UndocumentedStep {
    /// Move by a vector.
    Move { by: f64 },
    /// Turn.
    Turn {
        /// Degrees.
        degrees: f64,
    },
}

#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
#[serde(tag = "op", rename_all = "snake_case")]
#[allow(dead_code)]
enum UndocumentedTagged {
    /// Remove.
    Remove {
        /// Where.
        path: String,
    },
}

#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
#[allow(dead_code)]
struct UndocumentedParams {
    /// Described.
    described: String,
    bare: Option<u32>,
    steps: Vec<UndocumentedStep>,
    /// Tagged, its tag describing itself.
    tagged: UndocumentedTagged,
}

impl Command for Undocumented {
    const ID: &'static str = "test.undocumented";
    type Params = UndocumentedParams;
    type Output = ();
    fn docs() -> CommandDocs {
        CommandDocs {
            summary: " ".into(),
            body: String::new(),
            read_only: true,
            examples: vec![],
        }
    }
    fn run(_: &mut Ctx, _: Self::Params) -> Result<Output<()>, CommandError> {
        Ok(Output::new(()))
    }
}

#[test]
fn the_docs_check_refuses_what_is_missing() {
    let mut r = Registry {
        entries: BTreeMap::new(),
    };
    r.add::<Undocumented>();
    let e = r.get(Undocumented::ID).unwrap();
    let p = commands::meta::doc_problems(e);
    let has = |s: &str| p.iter().any(|x| x.contains(s));
    assert!(has("no summary"), "{p:#?}");
    assert!(has("no body"), "{p:#?}");
    assert!(has("no example"), "{p:#?}");
    assert!(has("`/properties/bare` has no description"), "{p:#?}");
    assert!(has("`/properties/steps` has no description"), "{p:#?}");
    // A variant's field needs a description; its key (`move`) and a tag (`op`) do not.
    assert!(
        has("/oneOf/0/properties/move/properties/by` has no description"),
        "{p:#?}"
    );
    assert!(!has("/properties/move`"), "{p:#?}");
    assert!(!has("/properties/op`"), "{p:#?}");
    assert!(!has("described"), "{p:#?}");
    assert!(!has("degrees"), "{p:#?}");
    assert_eq!(p.len(), 6, "{p:#?}");

    // An error code an example shows must be named in the summary or body.
    let mut docs = Registry::new().get("job.get").unwrap().docs.clone();
    docs.body = docs.body.replace("`no_open_job`", "the error");
    let entry = Entry {
        id: "job.get",
        docs,
        params_schema: json!({ "type": "object" }),
        output_schema: json!({}),
        invoke: |_, _| Ok(Value::Null),
    };
    assert_eq!(
        commands::meta::doc_problems(&entry),
        ["job.get: an example fails with `no_open_job`, which the summary and body do not name"]
    );
}

/// AGENTS.md rule 3 and architecture §13: every command survives empty and garbage params.
#[test]
fn every_command_survives_empty_and_garbage_params() {
    let r = Registry::new();
    let garbage = [
        Value::Null,
        json!({}),
        json!([]),
        json!(42),
        json!("text"),
        json!({ "path": 7 }),
        json!({ "path": "" }),
        json!({ "job": {} }),
        json!({ "job": [1, 2] }),
        json!({ "job": "x", "path": "y" }),
        json!({ "id": null }),
        json!({ "nonsense": true }),
        json!({ "path": "\u{0}../../etc/passwd" }),
    ];
    for e in r.entries() {
        for g in &garbage {
            let mut ctx = ctx_with(&[]);
            // Any result is fine; a panic fails the test.
            let _ = r.invoke(&mut ctx, e.id, g.clone());
        }
    }
    let mut ctx = ctx_with(&[]);
    assert_eq!(
        r.invoke(&mut ctx, "no.such", json!({})).unwrap_err().code,
        "unknown_command"
    );
}

#[test]
fn command_list_and_describe() {
    let r = Registry::new();
    let mut ctx = ctx_with(&[]);
    let list = r.invoke(&mut ctx, "command.list", json!({})).unwrap();
    let ids: Vec<&str> = list["value"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["id"].as_str().unwrap())
        .collect();
    assert_eq!(
        ids,
        [
            "command.describe",
            "command.list",
            "gcode.verify",
            "job.close",
            "job.edit",
            "job.get",
            "job.nest",
            "job.new",
            "job.open",
            "job.redo",
            "job.references",
            "job.rename",
            "job.run",
            "job.save",
            "job.undo",
            "job.validate",
            "machine.add",
            "machine.check",
            "machine.dialects",
            "machine.get",
            "machine.list",
            "op.add",
            "op.move",
            "op.region",
            "op.remove",
            "op.update",
            "part.import",
            "part.pose",
            "part.replace",
            "part.transform",
            "sim.advance",
            "sim.render_png",
            "sim.stock",
            "toolpath.generate",
            "toolpath.plans",
            "tools.check",
            "tools.list",
            "tools.load",
            "tools.save",
            "tools.sync",
            "view.scene"
        ]
    );
    let d = r
        .invoke(&mut ctx, "command.describe", json!({ "id": "part.import" }))
        .unwrap();
    assert_eq!(d["value"]["params_schema"]["required"], json!(["path"]));
    assert_eq!(d["value"]["docs"]["read_only"], json!(true));
}

#[test]
fn job_validate_locates_problems_in_the_file() {
    let (mut files, mut job) = block_files();
    job["setups"][0]["workholding"] = json!({ "rotary": { "joint": "A" } });
    files.push(("bad.json", serde_json::to_vec(&job).unwrap()));
    let r = Registry::new();
    let mut ctx = ctx_with(&files);
    let ok = r
        .invoke(
            &mut ctx,
            "job.validate",
            json!({ "path": "corpus/block/job.json" }),
        )
        .unwrap();
    assert_eq!(
        ok["value"],
        json!({ "machine": "generic-grbl-300x300", "tools": 1, "parts": 1, "setups": 1, "operations": 1 })
    );
    let e = r
        .invoke(&mut ctx, "job.validate", json!({ "path": "bad.json" }))
        .unwrap_err();
    assert_eq!(e.code, "invalid_job");
    // The 3-axis machine has no axis A.
    let d = e
        .diagnostics
        .iter()
        .find(|d| d.code == "unknown_reference")
        .expect("the missing joint");
    assert_eq!(
        d.location,
        Some(Location::File {
            path: "bad.json".into(),
            pointer: Some("/setups/0/workholding/rotary/joint".into()),
            line: None,
            column: None
        })
    );
    files.push((
        "syntax.json",
        b"{ \"schema\": \"pathcraft.job/1\",\n  oops }".to_vec(),
    ));
    let mut ctx = ctx_with(&files);
    let e = r
        .invoke(&mut ctx, "job.validate", json!({ "path": "syntax.json" }))
        .unwrap_err();
    assert!(
        matches!(
            e.diagnostics[0].location,
            Some(Location::File { line: Some(2), .. })
        ),
        "{e:?}"
    );
}

#[test]
fn part_import_reports_the_bounding_box() {
    let r = Registry::new();
    let mut ctx = ctx_with(&[("p.stl", box_stl(Vec3::ZERO, Vec3::new(1.0, 2.0, 3.0)))]);
    let v = r
        .invoke(
            &mut ctx,
            "part.import",
            json!({ "path": "p.stl", "units_in_file": "inch" }),
        )
        .unwrap();
    assert_eq!(
        v["value"]["bbox"]["max"],
        json!([25.4, 50.8, 76.19999999999999])
    );
    assert_eq!(v["value"]["triangles"], json!(12));
    assert_eq!(v["value"]["units_in_file"], json!("inch"));
    assert_eq!(v["diagnostics"][0]["code"], json!("bounding_box"));
    assert!(ctx.session.parts.contains_key("p.stl"));
    // Without units an STL is read as mm: it states none.
    let v = r
        .invoke(&mut ctx, "part.import", json!({ "path": "p.stl" }))
        .unwrap();
    assert_eq!(v["value"]["bbox"]["max"], json!([1.0, 2.0, 3.0]));
    assert_eq!(v["value"]["units_in_file"], json!("mm"));
    let mut ctx = ctx_with(&[("bad.stl", b"solid x\nfacet oops".to_vec())]);
    let e = r
        .invoke(&mut ctx, "part.import", json!({ "path": "bad.stl" }))
        .unwrap_err();
    assert_eq!(e.code, "import_failed");
}

#[test]
fn toolpath_generate_end_to_end() {
    let (files, _) = block_files();
    let r = Registry::new();
    let mut ctx = ctx_with(&files);
    let v = r
        .invoke(
            &mut ctx,
            "toolpath.generate",
            json!({ "path": "corpus/block/job.json" }),
        )
        .unwrap();
    assert_eq!(v["value"]["setup"], json!("top"));
    assert_eq!(v["value"]["safe_z"], json!(5.0));
    let op = &v["value"]["operations"][0];
    assert_eq!(op["chains"], json!(1));
    // 16 passes of 108 mm plus 15 steps of 3.6 mm, plus the 2 mm plunge.
    assert!(
        (op["feed_length"].as_f64().unwrap() - (16.0 * 108.0 + 15.0 * 3.6 + 2.0)).abs() < 1e-9,
        "{op}"
    );
    let program = ctx.session.programs.get("corpus/block/job.json").unwrap();
    assert!(matches!(
        program.blocks[0].items[0],
        Item::ToolChange { number: 1, .. }
    ));
    assert!(matches!(program.blocks[0].items[2], Item::Dwell { seconds } if seconds == 3.0));
    assert!(matches!(
        program.blocks[0].items.last(),
        Some(Item::Spindle {
            dir: SpindleDir::Off,
            ..
        })
    ));
    // The bounding-box diagnostic comes through.
    assert_eq!(v["diagnostics"][0]["code"], json!("bounding_box"));
}

/// The spindle keeps running from one operation to the next with the same tool, speed and
/// direction: no second start and no second spin-up dwell. A speed change or a tool change
/// starts it again, and waits for it.
#[test]
fn the_spindle_restarts_only_when_tool_or_speed_changes() {
    let (mut files, mut job) = block_files();
    let op = job["setups"][0]["operations"][0].clone();
    let mut tool = job["tools"][0].clone();
    tool["id"] = json!("flat6b");
    tool["tool"]["number"] = json!(2);
    job["tools"].as_array_mut().unwrap().push(tool);
    let mut ops = vec![op.clone()];
    for (id, rpm, tool) in [
        ("same", 18000, "flat6"),
        ("faster", 20000, "flat6"),
        ("other", 20000, "flat6b"),
    ] {
        let mut o = op.clone();
        o["id"] = json!(id);
        o["tool"] = json!(tool);
        o["feeds"]["rpm"] = json!(rpm);
        ops.push(o);
    }
    job["setups"][0]["operations"] = json!(ops);
    files[1].1 = serde_json::to_vec_pretty(&job).unwrap();
    let mut ctx = ctx_with(&files);
    Registry::new()
        .invoke(
            &mut ctx,
            "toolpath.generate",
            json!({ "path": "corpus/block/job.json" }),
        )
        .unwrap();
    let program = ctx.session.programs.get("corpus/block/job.json").unwrap();
    let starts = |b: usize| -> Vec<String> {
        program.blocks[b]
            .items
            .iter()
            .filter_map(|i| match i {
                Item::ToolChange { number, .. } => Some(format!("T{number}")),
                Item::Spindle { rpm, dir } => Some(format!("{dir:?} {rpm}")),
                Item::Dwell { seconds } => Some(format!("dwell {seconds}")),
                _ => None,
            })
            .collect()
    };
    assert_eq!(starts(0), ["T1", "Cw 18000", "dwell 3"]);
    assert!(starts(1).is_empty(), "{:?}", starts(1));
    assert_eq!(starts(2), ["Cw 20000", "dwell 3"]);
    assert_eq!(starts(3), ["T2", "Cw 20000", "dwell 3", "Off 0"]);
}

#[test]
fn toolpath_generate_refuses_a_changed_part_and_unsafe_heights() {
    let (mut files, mut job) = block_files();
    files[0].1.push(0); // the STL changes after the job recorded its hash
    let r = Registry::new();
    let mut ctx = ctx_with(&files);
    let e = r
        .invoke(
            &mut ctx,
            "toolpath.generate",
            json!({ "path": "corpus/block/job.json" }),
        )
        .unwrap_err();
    assert_eq!(e.code, "part_changed");

    let (files, _) = block_files();
    job["parts"][0]["source"]["sha256"] = json!(sha256::hex(&files[0].1));
    job["parts"][0]["source"]["path"] = json!("corpus/block/part.stl");
    job["setups"][0]["operations"][0]["heights"] = json!({ "bottom": -2 });
    let mut ctx = ctx_with(&files);
    let e = r
        .invoke(&mut ctx, "toolpath.generate", json!({ "job": job }))
        .unwrap_err();
    assert_eq!(e.code, "invalid_value");
    assert_eq!(
        e.location,
        Some(Location::Param {
            pointer: "/job/setups/0/operations/0/heights/bottom".into()
        })
    );
}

/// The command interface (ids, docs, schemas) is snapshot-tested (§9). Regenerate after an
/// intended change with `PATHCRAFT_BLESS=1 cargo test -p pathcraft-engine`.
#[test]
fn command_interface_snapshot() {
    let r = Registry::new();
    let all: Vec<Value> = r
        .entries()
        .map(|e| json!({ "id": e.id, "docs": e.docs, "params_schema": e.params_schema, "output_schema": e.output_schema }))
        .collect();
    let mut text = serde_json::to_string_pretty(&all).unwrap();
    text.push('\n');
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../schemas/commands.json");
    if std::env::var_os("PATHCRAFT_BLESS").is_some() {
        std::fs::write(&path, &text).unwrap();
    }
    let committed = std::fs::read_to_string(&path).unwrap_or_default();
    assert!(
        committed == text,
        "schemas/commands.json is out of date; regenerate with PATHCRAFT_BLESS=1"
    );
}

#[test]
fn job_run_end_to_end_passes_the_oracle_and_writes() {
    let (files, _) = block_files();
    let r = Registry::new();
    let host = MemHost::default();
    for (p, b) in &files {
        host.0.borrow_mut().insert((*p).to_owned(), b.clone());
    }
    let m = Machine::from_json(MACHINE).unwrap();
    let mut ctx = Ctx::new(Box::new(host.clone()), BTreeMap::from([(m.id.clone(), m)]));
    let res = r.invoke(
        &mut ctx,
        "job.run",
        json!({ "path": "corpus/block/job.json", "output": "out.nc" }),
    );
    let v = match res {
        Ok(v) => v,
        Err(e) => panic!(
            "{}\n{}",
            e,
            serde_json::to_string_pretty(&e.diagnostics).unwrap()
        ),
    };
    let metrics = &v["value"]["report"]["metrics"];
    assert_eq!(v["value"]["report"]["pass"], json!(true));
    // 100 x 60 x 1 mm faced: the oracle measures exactly that, with no gouge.
    assert_eq!(metrics["coverage_pct"], json!(100.0));
    assert!((metrics["removed_volume_mm3"].as_f64().unwrap() - 6000.0).abs() < 1e-6);
    assert_eq!(metrics["max_gouge_mm"], json!(0.0));
    let written = host.0.borrow().get("out.nc").cloned().unwrap();
    assert_eq!(
        v["value"]["files"][0]["sha256"],
        json!(sha256::hex(&written))
    );
}

/// A DXF in mm with one closed LWPOLYLINE through `pts`.
pub(crate) fn dxf_loop(pts: &[(f64, f64)]) -> Vec<u8> {
    let mut t = String::from(
        "0\nSECTION\n2\nHEADER\n9\n$INSUNITS\n70\n4\n0\nENDSEC\n0\nSECTION\n2\nENTITIES\n",
    );
    t += &format!("0\nLWPOLYLINE\n8\n0\n90\n{}\n70\n1\n", pts.len());
    for (x, y) in pts {
        t += &format!("10\n{x}\n20\n{y}\n");
    }
    t += "0\nENDSEC\n0\nEOF\n";
    t.into_bytes()
}

/// M2c.9: `part.import` without `units_in_file` reads a drawing in the units it states (DXF
/// `$INSUNITS`); given units that contradict the file are still an error, and the job's part
/// is read in its own `units_in_file` (here mm, against an inch file: an error).
#[test]
fn part_import_follows_the_units_a_drawing_states() {
    let r = Registry::new();
    let mm = dxf_loop(&[(0.0, 0.0), (2.0, 0.0), (2.0, 1.0), (0.0, 1.0)]);
    let inch = String::from_utf8(mm.clone())
        .unwrap()
        .replacen("$INSUNITS\n70\n4\n", "$INSUNITS\n70\n1\n", 1)
        .into_bytes();
    assert_ne!(inch, mm);
    let mut ctx = ctx_with(&[("mm.dxf", mm), ("inch.dxf", inch)]);
    let v = r
        .invoke(&mut ctx, "part.import", json!({ "path": "inch.dxf" }))
        .unwrap();
    assert_eq!(v["value"]["units_in_file"], json!("inch"));
    assert_eq!(v["value"]["bbox"]["max"], json!([50.8, 25.4, 0.0]));
    let v = r
        .invoke(&mut ctx, "part.import", json!({ "path": "mm.dxf" }))
        .unwrap();
    assert_eq!(v["value"]["units_in_file"], json!("mm"));
    assert_eq!(v["value"]["bbox"]["max"], json!([2.0, 1.0, 0.0]));
    let e = r
        .invoke(
            &mut ctx,
            "part.import",
            json!({ "path": "inch.dxf", "units_in_file": "mm" }),
        )
        .unwrap_err();
    assert_eq!(e.code, "import_failed");
    assert!(e.message.contains("the file is in inch"), "{e}");
}

/// The block job with a 2D drawing (a 60 x 30 rectangle, moved by `transform`) profiled from
/// outside 5 mm deep, verified against an STL of the island when `verify` is set.
fn plate_job(transform: Option<Value>, verify: bool) -> (Ctx, MemHost) {
    let dxf = dxf_loop(&[(0.0, 0.0), (60.0, 0.0), (60.0, 30.0), (0.0, 30.0)]);
    let stl = box_stl(Vec3::new(20.0, 15.0, 0.0), Vec3::new(80.0, 45.0, 21.0));
    let (dh, sh) = (sha256::hex(&dxf), sha256::hex(&stl));
    let job = commands::job::example_job_with(|v| {
        v["parts"] = json!([
            { "id": "plate", "source": { "path": "plate.dxf", "sha256": dh, "format": "dxf" },
              "transform": transform.clone().unwrap_or(json!([[1,0,0,20],[0,1,0,15],[0,0,1,21]])) },
            { "id": "island", "source": { "path": "island.stl", "sha256": sh, "format": "stl" } }
        ]);
        v["setups"][0]["operations"][0]["kind"] = json!({ "profile": {} });
        v["setups"][0]["operations"][0]["geometry"] = json!({ "part": "plate" });
        v["setups"][0]["operations"][0]["heights"] = json!({ "bottom": -5.0, "step_down": 2.5 });
        if verify {
            v["setups"][0]["verify_part"] = json!("island");
        }
    });
    let host = MemHost::default();
    for (p, b) in [
        ("j/plate.dxf", dxf),
        ("j/island.stl", stl),
        ("j/job.json", serde_json::to_vec_pretty(&job).unwrap()),
    ] {
        host.0.borrow_mut().insert(p.to_owned(), b);
    }
    let m = Machine::from_json(MACHINE).unwrap();
    (
        Ctx::new(Box::new(host.clone()), BTreeMap::from([(m.id.clone(), m)])),
        host,
    )
}

/// M1.6: a DXF part is read, placed by its transform and profiled; the program is verified
/// against the setup's `verify_part` (D30).
#[test]
fn job_run_profiles_a_dxf_part() {
    let (mut ctx, host) = plate_job(None, true);
    let v = Registry::new()
        .invoke(
            &mut ctx,
            "job.run",
            json!({ "path": "j/job.json", "output": "out.nc" }),
        )
        .unwrap_or_else(|e| {
            panic!(
                "{e}\n{}",
                serde_json::to_string_pretty(&e.diagnostics).unwrap()
            )
        });
    assert_eq!(v["value"]["report"]["pass"], json!(true), "{v:#}");
    assert_eq!(v["value"]["report"]["metrics"]["max_gouge_mm"], json!(0.0));
    let text = String::from_utf8(host.0.borrow().get("out.nc").cloned().unwrap()).unwrap();
    // The cut runs 3 mm outside the rectangle (20..80 x 15..45 in the job frame, WCS at the
    // stock corner), down to 5 mm below the top.
    let mut xs = Vec::new();
    for line in text
        .lines()
        .filter(|l| l.starts_with("G1") || l.starts_with("G2") || l.starts_with("G3"))
    {
        for w in line.split_whitespace() {
            if let Some(x) = w.strip_prefix('X') {
                xs.push(x.parse::<f64>().unwrap());
            }
        }
    }
    let (lo, hi) = xs
        .iter()
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), &x| {
            (a.min(x), b.max(x))
        });
    assert!(
        (lo - 17.0).abs() < 2e-3 && (hi - 83.0).abs() < 2e-3,
        "{lo} {hi}"
    );
    assert!(text.contains("Z-5"), "{text}");
}

/// Without `verify_part`, a setup cut only from a drawing is verified against the part derived
/// from it (D30, M1.16), and the run says so.
#[test]
fn a_drawing_alone_is_verified_against_a_derived_part() {
    let (mut ctx, host) = plate_job(None, false);
    let v = Registry::new()
        .invoke(
            &mut ctx,
            "job.run",
            json!({ "path": "j/job.json", "output": "out.nc" }),
        )
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(v["value"]["report"]["pass"], json!(true));
    assert_eq!(v["value"]["report"]["metrics"]["part_closed"], json!(true));
    assert_eq!(v["value"]["report"]["metrics"]["max_gouge_mm"], json!(0.0));
    let notes: Vec<&str> = v["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|d| d["code"] == json!("verify_part"))
        .map(|d| d["message"].as_str().unwrap())
        .collect();
    assert_eq!(notes.len(), 1);
    assert!(
        notes[0].contains("derived from the drawing"),
        "{}",
        notes[0]
    );
    // The profile only cuts a ring around the plate; the rest of the waste stays, which the
    // derived part (everything outside the plate removed to the bottom) reports as leftover.
    assert!(host.0.borrow().contains_key("out.nc"));
}

/// A pocket around a round island, and the island drilled through its middle, verified against
/// the derived part: closed, no gouge.
#[test]
fn pocket_and_drill_pass_against_the_derived_part() {
    let mut dxf = String::from_utf8(dxf_loop(&[
        (0.0, 0.0),
        (60.0, 0.0),
        (60.0, 30.0),
        (0.0, 30.0),
    ]))
    .unwrap();
    dxf = dxf.replace(
        "0\nENDSEC\n0\nEOF\n",
        "0\nCIRCLE\n8\n0\n10\n30\n20\n15\n40\n6\n0\nENDSEC\n0\nEOF\n",
    );
    let dxf = dxf.into_bytes();
    let hash = sha256::hex(&dxf);
    let job = commands::job::example_job_with(|v| {
        v["parts"] = json!([{ "id": "plate", "source": { "path": "plate.dxf", "sha256": hash, "format": "dxf" },
            "transform": [[1,0,0,20],[0,1,0,15],[0,0,1,21]] }]);
        v["setups"][0]["operations"] = json!([
            { "id": "pocket", "tool": "flat6", "kind": { "pocket": {} },
              "heights": { "bottom": -3.0 }, "feeds": { "rpm": 18000, "cut": 1200, "plunge": 300 },
              "linking": { "entry": { "helix": { "r": 2.0, "angle": 3.0 } } } },
            { "id": "drill", "tool": "flat6", "kind": { "drill": {} },
              "heights": { "bottom": -10.0 }, "feeds": { "rpm": 18000, "cut": 1200, "plunge": 300 } }
        ]);
    });
    let mut ctx = ctx_with(&[
        ("j/plate.dxf", dxf),
        ("j/job.json", serde_json::to_vec_pretty(&job).unwrap()),
    ]);
    let v = Registry::new()
        .invoke(&mut ctx, "job.run", json!({ "path": "j/job.json" }))
        .unwrap_or_else(|e| panic!("{e}\n{:#?}", e.diagnostics));
    let r = &v["value"]["report"];
    assert_eq!(r["pass"], json!(true), "{r:#}");
    assert_eq!(r["metrics"]["part_closed"], json!(true));
    assert_eq!(r["metrics"]["max_gouge_mm"], json!(0.0));
}

/// The derived part catches a program that cuts into the plate: the program made for the plate
/// verified against the same plate drawn 5 mm further left gouges it.
#[test]
fn the_derived_part_catches_a_cut_into_the_plate() {
    let (mut ctx, host) = plate_job(None, false);
    Registry::new()
        .invoke(
            &mut ctx,
            "job.run",
            json!({ "path": "j/job.json", "output": "out.nc" }),
        )
        .unwrap();
    let program = host.0.borrow().get("out.nc").cloned().unwrap();
    let (mut ctx, host) = plate_job(
        Some(json!([[1, 0, 0, 15], [0, 1, 0, 15], [0, 0, 1, 21]])),
        false,
    );
    host.0.borrow_mut().insert("out.nc".into(), program);
    let v = Registry::new()
        .invoke(
            &mut ctx,
            "gcode.verify",
            json!({ "path": "j/job.json", "gcode": ["out.nc"] }),
        )
        .unwrap();
    assert_eq!(v["value"]["pass"], json!(false));
    let gouge = v["value"]["report"]["metrics"]["max_gouge_mm"]
        .as_f64()
        .unwrap();
    assert!((gouge - 5.0).abs() < 0.05, "{gouge}");
}

/// Line leads on a profile: straight on along the end moves, through the waste, verified.
#[test]
fn line_leads_pass_verification() {
    let (mut ctx, host) = plate_job(None, true);
    let mut job: Value =
        serde_json::from_slice(&host.0.borrow().get("j/job.json").cloned().unwrap()).unwrap();
    job["setups"][0]["operations"][0]["linking"] = json!({ "lead_in": { "line": { "length": 5.0 } }, "lead_out": { "line": { "length": 5.0 } } });
    host.0
        .borrow_mut()
        .insert("j/job.json".into(), serde_json::to_vec(&job).unwrap());
    let v = Registry::new()
        .invoke(&mut ctx, "job.run", json!({ "path": "j/job.json" }))
        .unwrap_or_else(|e| panic!("{e}\n{:#?}", e.diagnostics));
    assert_eq!(v["value"]["report"]["pass"], json!(true));
    assert_eq!(v["value"]["report"]["metrics"]["max_gouge_mm"], json!(0.0));
    // A lead longer than the room (here the 50 mm the strategy measures up to) is refused,
    // with the room in the message.
    job["setups"][0]["operations"][0]["linking"] =
        json!({ "lead_in": { "line": { "length": 80.0 } } });
    host.0
        .borrow_mut()
        .insert("j/job.json".into(), serde_json::to_vec(&job).unwrap());
    let e = Registry::new()
        .invoke(&mut ctx, "job.run", json!({ "path": "j/job.json" }))
        .unwrap_err();
    assert!(e.message.contains("room for"), "{e}");
}

/// A profile `on` the curves is verified against the part derived from the band the tool
/// sweeps along them.
#[test]
fn a_profile_on_the_curves_passes_against_the_derived_part() {
    let (mut ctx, host) = plate_job(None, false);
    let mut job: Value =
        serde_json::from_slice(&host.0.borrow().get("j/job.json").cloned().unwrap()).unwrap();
    job["setups"][0]["operations"][0]["kind"] = json!({ "profile": { "side": "on" } });
    host.0
        .borrow_mut()
        .insert("j/job.json".into(), serde_json::to_vec(&job).unwrap());
    let v = Registry::new()
        .invoke(&mut ctx, "job.run", json!({ "path": "j/job.json" }))
        .unwrap_or_else(|e| panic!("{e}\n{:#?}", e.diagnostics));
    let r = &v["value"]["report"];
    assert_eq!(r["pass"], json!(true), "{r:#}");
    assert_eq!(r["metrics"]["max_gouge_mm"], json!(0.0));
    assert!(
        v["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .any(|d| d["code"] == json!("verify_part")
                && d["message"].as_str().unwrap().contains("derived"))
    );
}

/// A drawing can turn about Z, mirror in its plane, scale and move; a tilt or a stretch is an
/// error at the transform, and a singular transform an invalid job.
#[test]
fn a_drawing_transform_must_keep_it_level() {
    // A tilt or a stretch is valid for a solid but not for a drawing.
    for (t, want) in [
        (
            json!([[0, 0, 0, 80], [0, 1, 0, 15], [0, 0, 1, 21]]),
            code::INVALID_JOB,
        ),
        (
            json!([[1, 0, 0, 20], [0, 0, -1, 15], [0, 1, 0, 21]]),
            code::UNSUPPORTED,
        ),
        (
            json!([[2, 0, 0, 20], [0, 1, 0, 15], [0, 0, 1, 21]]),
            code::UNSUPPORTED,
        ),
    ] {
        let (mut ctx, _) = plate_job(Some(t.clone()), true);
        let e = Registry::new()
            .invoke(&mut ctx, "job.run", json!({ "path": "j/job.json" }))
            .unwrap_err();
        assert_eq!(e.code, want, "{t}: {e}");
        let at = format!("{:?}{:?}", e.location, e.diagnostics);
        assert!(at.contains("/parts/0/transform"), "{at}");
    }
    // A quarter turn and a move are fine to place, but the turned drawing no longer matches the
    // island STL: the oracle sees the cut run into it and nothing is written.
    let (mut ctx, host) = plate_job(
        Some(json!([[0, -1, 0, 50], [1, 0, 0, 0], [0, 0, 1, 21]])),
        true,
    );
    let e = Registry::new()
        .invoke(
            &mut ctx,
            "job.run",
            json!({ "path": "j/job.json", "output": "out.nc" }),
        )
        .unwrap_err();
    assert_eq!(e.code, "verification_failed", "{e}");
    assert!(e.diagnostics.iter().any(|d| d.code == "gouge"));
    assert!(host.0.borrow().get("out.nc").is_none());
}

/// D43: a mirrored drawing is placed and verified like any other. Mirrored about x = 50 the
/// 60 × 30 plate lands exactly where the unmirrored one does, so it passes against the same
/// island STL and cuts the same outline.
#[test]
fn job_run_profiles_a_mirrored_dxf_part() {
    let run = |t: Value| {
        let (mut ctx, host) = plate_job(Some(t), true);
        let v = Registry::new()
            .invoke(
                &mut ctx,
                "job.run",
                json!({ "path": "j/job.json", "output": "out.nc" }),
            )
            .unwrap_or_else(|e| panic!("{e}\n{:?}", e.diagnostics));
        assert_eq!(v["value"]["report"]["pass"], json!(true), "{v:#}");
        let text = String::from_utf8(host.0.borrow().get("out.nc").cloned().unwrap()).unwrap();
        let mut xs: Vec<i64> = text
            .lines()
            .filter(|l| l.starts_with("G1"))
            .flat_map(|l| {
                l.split_whitespace()
                    .filter_map(|w| w.strip_prefix('X'))
                    .map(|x| (x.parse::<f64>().unwrap() * 1000.0).round() as i64)
                    .collect::<Vec<_>>()
            })
            .collect();
        xs.sort_unstable();
        xs.dedup();
        (xs.first().copied(), xs.last().copied())
    };
    let plain = run(json!([[1, 0, 0, 20], [0, 1, 0, 15], [0, 0, 1, 21]]));
    let mirrored = run(json!([[-1, 0, 0, 80], [0, 1, 0, 15], [0, 0, 1, 21]]));
    assert_eq!(plain, mirrored);
}

/// part.import reads SVG too; a broken drawing is an import error with a line, never a panic.
#[test]
fn part_import_reads_an_svg() {
    let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" width="50mm" height="20mm" viewBox="0 0 50 20"><rect x="5" y="5" width="40" height="10"/><circle cx="25" cy="10" r="3"/></svg>"#;
    let mut ctx = ctx_with(&[
        ("p.svg", svg.to_vec()),
        ("bad.svg", b"<svg><path d=\"M 0 0 L".to_vec()),
    ]);
    let v = Registry::new()
        .invoke(&mut ctx, "part.import", json!({ "path": "p.svg" }))
        .unwrap();
    assert_eq!(v["value"]["curves"], json!(2));
    let e = Registry::new()
        .invoke(&mut ctx, "part.import", json!({ "path": "bad.svg" }))
        .unwrap_err();
    assert_eq!(e.code, code::IMPORT_FAILED, "{e}");
}

/// part.import reads drawings: curves and a flat bounding box.
#[test]
fn part_import_reads_a_dxf() {
    let dxf = dxf_loop(&[(0.0, 0.0), (60.0, 0.0), (60.0, 30.0), (0.0, 30.0)]);
    let mut ctx = ctx_with(&[("p.DXF", dxf)]);
    let v = Registry::new()
        .invoke(&mut ctx, "part.import", json!({ "path": "p.DXF" }))
        .unwrap();
    assert_eq!(v["value"]["curves"], json!(1));
    assert!(v["value"].get("triangles").is_none());
    assert_eq!(v["value"]["bbox"]["size"], json!([60.0, 30.0, 0.0]));
    assert!(matches!(
        ctx.session.parts.get("p.DXF"),
        Some(PartGeom::Drawing { curves, .. }) if curves.len() == 1
    ));
}

/// A context with the block job, its part and whatever extra files a test adds.
pub(crate) fn block_ctx(extra: &[(&str, Vec<u8>)]) -> (Ctx, MemHost) {
    let (mut files, _) = block_files();
    files.extend(extra.iter().cloned());
    let host = MemHost::default();
    for (p, b) in &files {
        host.0.borrow_mut().insert((*p).to_owned(), b.clone());
    }
    let m = Machine::from_json(MACHINE).unwrap();
    (
        Ctx::new(Box::new(host.clone()), BTreeMap::from([(m.id.clone(), m)])),
        host,
    )
}

fn posted_text() -> String {
    let (mut ctx, _) = block_ctx(&[]);
    let v = Registry::new()
        .invoke(
            &mut ctx,
            "job.run",
            json!({ "path": "corpus/block/job.json" }),
        )
        .unwrap();
    v["value"]["files"][0]["text"].as_str().unwrap().to_owned()
}

fn verify_text(text: &str) -> Value {
    let (mut ctx, _) = block_ctx(&[("in.nc", text.as_bytes().to_vec())]);
    Registry::new()
        .invoke(
            &mut ctx,
            "gcode.verify",
            json!({ "gcode": ["in.nc"], "path": "corpus/block/job.json" }),
        )
        .unwrap()
}

/// The first blocking finding: (code, line).
fn first_block(v: &Value) -> (String, u64) {
    let d = v["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["severity"] == json!("error"))
        .unwrap();
    (
        d["code"].as_str().unwrap().to_owned(),
        d["location"]["line"].as_u64().unwrap(),
    )
}

#[test]
fn job_run_is_deterministic_and_returns_the_text_without_output() {
    let a = posted_text();
    assert_eq!(a, posted_text());
    assert!(a.starts_with("(PathCraft job: block)\n"));
    assert!(a.ends_with("G0 Z5\nM5\nM9\nM30\n"), "{a}");
}

#[test]
fn gcode_verify_passes_the_posted_program_and_catches_injected_faults() {
    let good = posted_text();
    assert_eq!(verify_text(&good)["value"]["pass"], json!(true));
    let line_of = |t: &str, needle: &str| t.lines().position(|l| l == needle).unwrap() as u64 + 1;

    // (c) a missing G21.
    let bad = good.replacen("G21\n", "", 1);
    let v = verify_text(&bad);
    assert_eq!(v["value"]["pass"], json!(false));
    assert_eq!(first_block(&v).0, "preamble");

    // (d) F above max_cut (4000 mm/min).
    let bad = good.replacen("F1200", "F5000", 1);
    let v = verify_text(&bad);
    assert_eq!(v["value"]["pass"], json!(false));
    let codes: Vec<&str> = v["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|d| d["severity"] == json!("error"))
        .map(|d| d["code"].as_str().unwrap())
        .collect();
    assert!(codes.contains(&"feed_limit"), "{codes:?}");

    // (b) a rapid through the stock: the first pass at cutting depth as G0. (A rapid descent
    // at the pass start is no fault: the start is outside the stock, so it moves in air.)
    let bad = good.replacen("G1 X104 F1200\n", "G0 X104\n", 1);
    let v = verify_text(&bad);
    assert_eq!(v["value"]["pass"], json!(false));
    let blocks: Vec<(String, u64)> = v["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|d| d["severity"] == json!("error"))
        .map(|d| {
            (
                d["code"].as_str().unwrap().to_owned(),
                d["location"]["line"].as_u64().unwrap_or(0),
            )
        })
        .collect();
    let line = line_of(&bad, "G0 X104");
    assert!(
        blocks
            .iter()
            .any(|(c, l)| (c == "rapid_contact" || c == "rapid_clearance") && *l == line),
        "{blocks:?}"
    );

    // (a) a feed move 0.5 mm into the part (the faced level is the part top at -1).
    // Z is modal: go back to the faced level right after, so only this move gouges.
    let bad = good.replacen("G1 X104 F1200\n", "G1 X104 Z-1.5 F1200\nG1 Z-1\n", 1);
    let v = verify_text(&bad);
    assert_eq!(v["value"]["pass"], json!(false));
    let line = line_of(&bad, "G1 X104 Z-1.5 F1200");
    let gouge = v["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .any(|d| d["code"] == json!("gouge") && d["location"]["line"] == json!(line));
    let summary: Vec<String> = v["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|d| d["severity"] != json!("info"))
        .map(|d| {
            format!(
                "{} {} line {} {}",
                d["severity"], d["code"], d["location"]["line"], d["message"]
            )
        })
        .collect();
    assert!(gouge, "line {line}:\n{}", summary.join("\n"));
}

#[test]
fn a_setup_fixture_in_the_tool_path_fails_the_run() {
    // A clamp along the stock's y = 0 edge, in the job frame; the facing passes reach y = 0.
    let run = |y_max: f64| {
        let (mut files, job) = block_files();
        let mut job = job;
        job["setups"][0]["fixtures"] = json!([{
            "name": "clamp",
            "shape": { "box": { "min": [40, -10, 0], "max": [50, y_max, 25] } }
        }]);
        files.retain(|f| f.0 != "corpus/block/job.json");
        files.push(("corpus/block/job.json", serde_json::to_vec(&job).unwrap()));
        let mut ctx = ctx_with(&files);
        Registry::new().invoke(
            &mut ctx,
            "job.run",
            json!({ "path": "corpus/block/job.json" }),
        )
    };
    let clear = run(-0.5).unwrap();
    assert_eq!(clear["value"]["report"]["pass"], json!(true), "{clear}");
    let e = run(0.5).unwrap_err();
    assert_eq!(e.code, "verification_failed");
    assert!(
        e.diagnostics.iter().any(|d| d.code == "fixture_contact"),
        "{:?}",
        e.diagnostics
    );
}

/// The block job with its 6 mm tool made `cutter`, written as `corpus/block/job.json`.
fn block_with_cutter(cutter: Value) -> (Ctx, MemHost) {
    let (_, mut job) = block_files();
    job["tools"][0]["tool"]["cutter"] = cutter;
    block_ctx(&[("corpus/block/job.json", serde_json::to_vec(&job).unwrap())])
}

/// A ball or bull-nose end mill on a facing operation: the strategy refuses it at the
/// operation's tool, and nothing is written (roadmap M3.2).
#[test]
fn facing_with_a_ball_or_bull_nose_end_mill_is_unsupported() {
    for (cutter, kind) in [
        (json!({ "kind": "ball", "d": 6 }), "ball end mill"),
        (
            json!({ "kind": "bull", "d": 6, "r": 1 }),
            "bull-nose end mill",
        ),
    ] {
        let (mut ctx, host) = block_with_cutter(cutter);
        let before = host.0.borrow().len();
        let e = Registry::new()
            .invoke(
                &mut ctx,
                "job.run",
                json!({ "path": "corpus/block/job.json", "output": "out.nc" }),
            )
            .unwrap_err();
        assert_eq!(e.code, "unsupported", "{e:?}");
        assert!(
            e.message.starts_with(&format!(
                "facing cuts with a flat end mill only: tool T1 (6 mm flat) is a {kind}"
            )),
            "{}",
            e.message
        );
        assert!(
            matches!(&e.location, Some(Location::File { pointer: Some(p), .. })
                if p == "/setups/0/operations/0/tool"),
            "{:?}",
            e.location
        );
        assert_eq!(host.0.borrow().len(), before, "nothing was written");
    }
}

/// The block facing program, posted for a flat end mill, verified as if a ball or bull-nose
/// cutter ran it (M3.3): the oracle judges the round tip, nothing blocks, and it reports the
/// material the tip leaves between the passes and along the edges, and the measured scallop.
#[test]
fn the_verifier_judges_a_flat_program_run_with_a_ball_or_bull_nose_end_mill() {
    let program = posted_text();
    for cutter in [
        json!({ "kind": "ball", "d": 6 }),
        json!({ "kind": "bull", "d": 6, "r": 1 }),
    ] {
        let (mut ctx, _) = block_with_cutter(cutter.clone());
        ctx.host.write("in.nc", program.as_bytes()).unwrap();
        let v = Registry::new()
            .invoke(
                &mut ctx,
                "gcode.verify",
                json!({ "gcode": ["in.nc"], "path": "corpus/block/job.json" }),
            )
            .unwrap();
        let diagnostics = v["diagnostics"].as_array().unwrap();
        assert!(
            diagnostics.iter().all(|d| d["severity"] != json!("error")),
            "{cutter}: {v}"
        );
        assert_eq!(v["value"]["pass"], json!(true), "{cutter}: {v}");
        assert!(
            diagnostics
                .iter()
                .any(|d| d["code"] == json!("unexpected_leftover")),
            "{cutter}: {v}"
        );
        let scallop = v["value"]["report"]["metrics"]["scallop_mm"].as_f64();
        assert!(scallop.is_some_and(|s| s > 0.0), "{cutter}: {v}");
    }
}

#[test]
fn nothing_is_written_when_verification_fails() {
    let good = posted_text();
    let bad = good.replacen("G21\n", "", 1);
    let (mut ctx, host) = block_ctx(&[]);
    let (_, job) = block_files();
    // A report that blocks, from the oracle itself.
    let loaded = load::load_job(
        &ctx,
        &load::JobSource {
            path: Some("corpus/block/job.json".into()),
            job: None,
            session: false,
        },
    )
    .unwrap();
    let mut d = Vec::new();
    let parts = pipeline::load_parts(&ctx, &loaded, &mut d).unwrap();
    let c = pipeline::setup_context(&loaded, None, 0, &parts).unwrap();
    let m = ctx.machines.get("generic-grbl-300x300").unwrap().clone();
    let start = pathcraft_geom::Pose::new(Vec3::new(0.0, 0.0, 5.0), pathcraft_geom::UnitVec3::Z);
    let (input, _) = pipeline::verify_input(&loaded, &m, 0, &c, &parts, start).unwrap();
    // The oracle's verdict on the bad text blocks: no `Verified`, nothing written.
    let judged = crate::verified::judge(vec![(1, bad)], &input, &[], &Cancel::never()).unwrap();
    assert!(!judged.report().pass);
    assert!(judged.verified().is_none());
    let e = commands::run::write_if_verified(&mut ctx, &judged, Some("out.nc")).unwrap_err();
    assert_eq!(e.code, "verification_failed");
    assert!(!e.diagnostics.is_empty());
    assert!(host.0.borrow().get("out.nc").is_none());
    // The same path with the good text writes exactly the text the oracle judged.
    let judged =
        crate::verified::judge(vec![(1, good.clone())], &input, &[], &Cancel::never()).unwrap();
    let verified = judged.verified().unwrap();
    assert_eq!(verified.files(), &[(1, good.clone())]);
    commands::run::write_if_verified(&mut ctx, &judged, Some("out.nc")).unwrap();
    assert_eq!(
        host.0.borrow().get("out.nc").map(|b| b.as_slice()),
        Some(good.as_bytes())
    );
    let _ = job;
}

fn decode_png(bytes: &[u8]) -> (u32, u32, Vec<u8>) {
    let mut d = png::Decoder::new(std::io::Cursor::new(bytes.to_vec()))
        .read_info()
        .unwrap();
    let mut buf = vec![0; d.output_buffer_size().unwrap()];
    let info = d.next_frame(&mut buf).unwrap();
    assert_eq!(info.color_type, png::ColorType::Rgb);
    buf.truncate(info.buffer_size());
    (info.width, info.height, buf)
}

fn pixel(rgb: &[u8], w: u32, x: u32, y: u32) -> [u8; 3] {
    let k = ((y * w + x) * 3) as usize;
    [rgb[k], rgb[k + 1], rgb[k + 2]]
}

#[test]
fn sim_render_png_draws_the_oracle_stock_deterministically() {
    let (mut ctx, host) = block_ctx(&[]);
    let r = Registry::new();
    let params = json!({ "path": "corpus/block/job.json", "output": "out.png", "size": 400 });
    let v = r
        .invoke(&mut ctx, "sim.render_png", params.clone())
        .unwrap();
    let value = &v["value"];
    assert_eq!(value["pass"], json!(true));
    assert_eq!(value["report"]["pass"], json!(true));
    let bytes = host.0.borrow().get("out.png").cloned().unwrap();
    assert_eq!(value["sha256"], json!(sha256::hex(&bytes)));
    assert!(value.get("png_base64").is_none());
    let (w, h, rgb) = decode_png(&bytes);
    assert_eq!(
        (json!(w), json!(h)),
        (value["width"].clone(), value["height"].clone())
    );
    assert_eq!(w, 400, "the longer side gets `size` pixels");
    assert!(h < w && h > 200, "{w} x {h}");
    // The middle of the stock is faced flat: the cut colour, lit by the elevation alone.
    let mid = pixel(&rgb, w, w / 2, h / 2);
    assert!(mid[2] > mid[0], "cut stock is blue: {mid:?}");
    let flat = pixel(&rgb, w, w / 2 + 10, h / 2 + 5);
    assert_eq!(mid, flat);
    // The corner is outside the stock (the tool-radius margin): background.
    assert_eq!(pixel(&rgb, w, 0, 0), [40, 44, 52]);
    // Same inputs, same bytes; without `output` the PNG comes back in base64.
    let again = r.invoke(&mut ctx, "sim.render_png", params).unwrap();
    assert_eq!(again["value"]["sha256"], value["sha256"]);
    let inline = r
        .invoke(
            &mut ctx,
            "sim.render_png",
            json!({ "path": "corpus/block/job.json", "size": 400 }),
        )
        .unwrap();
    assert_eq!(inline["value"]["sha256"], value["sha256"]);
    assert_eq!(inline["value"]["png_base64"], json!(base64::encode(&bytes)));
    // No G-code is written.
    assert_eq!(
        host.0
            .borrow()
            .keys()
            .filter(|k| k.ends_with(".nc"))
            .count(),
        0
    );
}

#[test]
fn sim_render_png_of_gcode_files_shows_a_failing_program() {
    let good = posted_text();
    // A feed move 0.5 mm into the part: the oracle blocks it, and the render still draws it.
    let bad = good.replacen("G1 X104 F1200\n", "G1 X104 Z-1.5 F1200\nG1 Z-1\n", 1);
    let (mut ctx, host) =
        block_ctx(&[("good.nc", good.into_bytes()), ("bad.nc", bad.into_bytes())]);
    let r = Registry::new();
    let render = |ctx: &mut Ctx, file: &str| {
        r.invoke(
            ctx,
            "sim.render_png",
            json!({ "path": "corpus/block/job.json", "gcode": [file], "output": format!("{file}.png"), "size": 300 }),
        )
        .unwrap()
    };
    let g = render(&mut ctx, "good.nc");
    let b = render(&mut ctx, "bad.nc");
    assert_eq!(g["value"]["pass"], json!(true));
    assert_eq!(b["value"]["pass"], json!(false));
    assert!(
        b["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .any(|d| d["code"] == json!("gouge"))
    );
    let files = host.0.borrow();
    let (w, h, good_px) = decode_png(&files["good.nc.png"]);
    let (w2, h2, bad_px) = decode_png(&files["bad.nc.png"]);
    assert_eq!((w, h), (w2, h2));
    assert_ne!(good_px, bad_px, "the gouge is visible");
    // The setup's own program renders the same as its posted text read back.
    drop(files);
    let own = r
        .invoke(
            &mut ctx,
            "sim.render_png",
            json!({ "path": "corpus/block/job.json", "size": 300 }),
        )
        .unwrap();
    assert_eq!(own["value"]["sha256"], g["value"]["sha256"]);
}

#[test]
fn sim_render_png_refuses_bad_params() {
    let (mut ctx, _) = block_ctx(&[]);
    let r = Registry::new();
    for (params, code, pointer) in [
        (
            json!({ "path": "corpus/block/job.json", "size": 4097 }),
            "invalid_params",
            "/size",
        ),
        (
            json!({ "path": "corpus/block/job.json", "tools": [1] }),
            "invalid_params",
            "/tools",
        ),
        (
            json!({ "path": "corpus/block/job.json", "gcode": ["a.nc"], "tools": [1, 2] }),
            "invalid_params",
            "/tools",
        ),
    ] {
        let e = r.invoke(&mut ctx, "sim.render_png", params).unwrap_err();
        assert_eq!(e.code, code);
        assert_eq!(
            e.location,
            Some(Location::Param {
                pointer: pointer.into()
            })
        );
    }
    let e = r
        .invoke(
            &mut ctx,
            "sim.render_png",
            json!({ "path": "corpus/block/job.json", "gcode": ["missing.nc"] }),
        )
        .unwrap_err();
    assert_eq!(e.code, "io");
}

fn f32s(b64: &Value) -> Vec<f32> {
    base64::decode(b64.as_str().unwrap())
        .unwrap()
        .chunks(4)
        .map(|c| f32::from_le_bytes(c.try_into().unwrap()))
        .collect()
}

/// M2.4: the 3D view's data, before and after a toolpath exists, for a file and the session.
#[test]
fn view_scene_sends_part_stock_and_the_last_toolpath() {
    let (files, _) = block_files();
    let r = Registry::new();
    let mut ctx = ctx_with(&files);
    let params = json!({ "path": "corpus/block/job.json" });
    let v = r.invoke(&mut ctx, "view.scene", params.clone()).unwrap();
    let s = &v["value"];
    assert_eq!(s["setup"], json!("top"));
    assert_eq!(s["frame"], json!("workpiece"));
    // The WCS is the stock's top min corner: stock and part move by minus it.
    assert_eq!(s["wcs_origin"], json!([0.0, 0.0, 21.0]));
    assert_eq!(
        s["stock"],
        json!({ "min": [0.0, 0.0, -21.0], "max": [100.0, 60.0, 0.0] })
    );
    let part = &s["parts"][0];
    assert_eq!(part["kind"], json!("solid"));
    assert_eq!(part["triangles"], json!(12));
    let verts = f32s(&part["vertices_f32"]);
    assert_eq!(verts.len(), 8 * 3);
    assert!(verts.chunks(3).all(|p| p[2] == -21.0 || p[2] == -1.0));
    let tris = base64::decode(part["triangles_u32"].as_str().unwrap()).unwrap();
    assert_eq!(tris.len(), 12 * 3 * 4);
    assert!(s.get("toolpath").is_none());
    assert!(
        v["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .any(|d| d["code"] == "no_toolpath")
    );

    r.invoke(&mut ctx, "toolpath.generate", params.clone())
        .unwrap();
    let v = r.invoke(&mut ctx, "view.scene", params).unwrap();
    let t = &v["value"]["toolpath"];
    let n = t["segments"].as_u64().unwrap() as usize;
    assert!(n > 30, "{t}");
    let pts = f32s(&t["points_f32"]);
    assert_eq!(pts.len(), (n + 1) * 6);
    // Starts at the start pose (safe_z 5 above the WCS origin), axis +Z everywhere.
    assert_eq!(&pts[..6], &[0.0, 0.0, 5.0, 0.0, 0.0, 1.0]);
    assert!(pts.chunks(6).all(|p| p[3..] == [0.0, 0.0, 1.0]));
    let classes = base64::decode(t["classes_u8"].as_str().unwrap()).unwrap();
    assert_eq!(classes.len(), n);
    let totals = t["classes"].as_array().unwrap();
    assert_eq!(totals.len(), preview::MoveClass::ALL.len());
    let sum: u64 = totals.iter().map(|c| c["segments"].as_u64().unwrap()).sum();
    assert_eq!(sum as usize, n);
    assert_eq!(totals[0]["class"], json!("rapid"));
    assert!(totals[1]["segments"].as_u64().unwrap() > 0, "cut");
    // The facing's feed length as `toolpath.generate` reports it, as chords.
    let cut_len: f64 = totals
        .iter()
        .skip(1)
        .map(|c| c["length"].as_f64().unwrap())
        .sum();
    assert!(
        (cut_len - (16.0 * 108.0 + 15.0 * 3.6 + 2.0)).abs() < 1e-6,
        "{cut_len}"
    );
    assert_eq!(t["blocks"][0]["op"], json!("op-1"));
    assert_eq!(t["blocks"][0]["count"].as_u64().unwrap() as usize, n);

    // The same file open in the session: programs are kept by the job's file, so it is the
    // same program.
    r.invoke(
        &mut ctx,
        "job.open",
        json!({ "path": "corpus/block/job.json" }),
    )
    .unwrap();
    let v = r
        .invoke(&mut ctx, "view.scene", json!({ "session": true }))
        .unwrap();
    assert_eq!(v["value"]["toolpath"]["segments"].as_u64(), Some(n as u64));
    // An inline job has none.
    let (_, job) = block_files();
    let v = r
        .invoke(&mut ctx, "view.scene", json!({ "job": job }))
        .unwrap_err();
    // Its part path is relative to nothing, so the part does not load.
    assert_eq!(v.code, "io");
    // A limit below the program's size is an error, not a shortened preview.
    r.invoke(&mut ctx, "toolpath.generate", json!({ "session": true }))
        .unwrap();
    let e = r
        .invoke(
            &mut ctx,
            "view.scene",
            json!({ "session": true, "max_segments": 10 }),
        )
        .unwrap_err();
    assert_eq!(e.code, "invalid_toolpath");
    assert_eq!(
        e.location,
        Some(Location::Op {
            op_id: "op-1".into()
        })
    );
}

/// M2b.10: a setup without operations still has its stock and origin, in its workpiece frame,
/// and no toolpath; a program left in the session from before the operations went is not shown.
#[test]
fn view_scene_without_operations_shows_the_stock_in_the_workpiece_frame() {
    let (files, _) = block_files();
    let r = Registry::new();
    let mut ctx = ctx_with(&files);
    r.invoke(
        &mut ctx,
        "job.open",
        json!({ "path": "corpus/block/job.json" }),
    )
    .unwrap();
    let with_op = r
        .invoke(&mut ctx, "view.scene", json!({ "session": true }))
        .unwrap();
    r.invoke(&mut ctx, "toolpath.generate", json!({ "session": true }))
        .unwrap();
    r.invoke(&mut ctx, "op.remove", json!({ "id": "op-1" }))
        .unwrap();
    let v = r
        .invoke(&mut ctx, "view.scene", json!({ "session": true }))
        .unwrap();
    let s = &v["value"];
    assert_eq!(s["setup"], json!("top"));
    assert_eq!(s["frame"], json!("workpiece"));
    // The same stock, origin and part as with the operation.
    for key in ["wcs_origin", "stock", "parts"] {
        assert_eq!(s[key], with_op["value"][key], "{key}");
    }
    assert_eq!(s["wcs_origin"], json!([0.0, 0.0, 21.0]));
    assert_eq!(
        s["stock"],
        json!({ "min": [0.0, 0.0, -21.0], "max": [100.0, 60.0, 0.0] })
    );
    assert_eq!(s["parts"][0]["bbox"]["max"], json!([100.0, 60.0, -1.0]));
    assert!(s.get("toolpath").is_none());
    let codes: Vec<&str> = v["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| d["code"].as_str().unwrap())
        .collect();
    // The import's own note on the part, then why there is no toolpath.
    assert_eq!(codes, ["bounding_box", "no_toolpath"], "{v}");
    assert!(
        v["diagnostics"][1]["message"]
            .as_str()
            .unwrap()
            .contains("no operations now")
    );
    // Another origin moves stock and part with it.
    r.invoke(
        &mut ctx,
        "job.edit",
        json!({ "patch": [{ "op": "replace", "path": "/setups/0/wcs/origin",
                            "value": "stock_top_center" }] }),
    )
    .unwrap();
    let v = r
        .invoke(&mut ctx, "view.scene", json!({ "session": true }))
        .unwrap();
    assert_eq!(v["value"]["wcs_origin"], json!([50.0, 30.0, 21.0]));
    assert_eq!(
        v["value"]["stock"],
        json!({ "min": [-50.0, -30.0, -21.0], "max": [50.0, 30.0, 0.0] })
    );
    for bad in [
        json!({ "session": true, "tolerance": -1 }),
        json!({ "session": true, "max_segments": 0 }),
    ] {
        assert_eq!(
            r.invoke(&mut ctx, "view.scene", bad).unwrap_err().code,
            "invalid_params"
        );
    }
}

/// M2b.10: a job without a setup shows its parts in the job frame, without stock or toolpath,
/// and says why; naming a setup it does not have is still an error.
#[test]
fn view_scene_without_a_setup_shows_the_parts_in_the_job_frame() {
    let (files, _) = block_files();
    let r = Registry::new();
    let mut ctx = ctx_with(&files);
    r.invoke(
        &mut ctx,
        "job.open",
        json!({ "path": "corpus/block/job.json" }),
    )
    .unwrap();
    r.invoke(&mut ctx, "toolpath.generate", json!({ "session": true }))
        .unwrap();
    r.invoke(
        &mut ctx,
        "job.edit",
        json!({ "patch": [{ "op": "remove", "path": "/setups/0" }] }),
    )
    .unwrap();
    let v = r
        .invoke(&mut ctx, "view.scene", json!({ "session": true }))
        .unwrap();
    let s = &v["value"];
    assert_eq!(s["setup"], json!(""));
    assert_eq!(s["frame"], json!("job"));
    assert_eq!(s["wcs_origin"], json!([0.0, 0.0, 0.0]));
    assert!(s.get("stock").is_none());
    assert!(s.get("toolpath").is_none());
    assert_eq!(s["parts"][0]["kind"], json!("solid"));
    assert_eq!(s["parts"][0]["bbox"]["max"], json!([100.0, 60.0, 20.0]));
    assert_eq!(f32s(&s["parts"][0]["vertices_f32"]).len(), 8 * 3);
    // The import's note on the part, then why there is no stock; no `no_toolpath`.
    assert_eq!(v["diagnostics"][0]["code"], json!("bounding_box"));
    assert_eq!(
        v["diagnostics"][1],
        json!({
            "severity": "info",
            "code": "job_frame",
            "message": "the job has no setup, so there is no stock or workpiece frame; the parts are shown in the job frame",
            "location": { "kind": "job", "pointer": "/setups" },
        })
    );
    assert_eq!(v["diagnostics"].as_array().map(Vec::len), Some(2));
    let e = r
        .invoke(
            &mut ctx,
            "view.scene",
            json!({ "session": true, "setup": "top" }),
        )
        .unwrap_err();
    assert_eq!(e.code, "unknown_reference");
    // A job with two setups still needs one named.
    r.invoke(&mut ctx, "job.undo", json!({})).unwrap();
    r.invoke(
        &mut ctx,
        "job.edit",
        json!({ "patch": [{ "op": "copy", "from": "/setups/0", "path": "/setups/-" },
                          { "op": "replace", "path": "/setups/1/id", "value": "bottom" },
                          { "op": "replace", "path": "/setups/1/operations", "value": [] }] }),
    )
    .unwrap();
    let e = r
        .invoke(&mut ctx, "view.scene", json!({ "session": true }))
        .unwrap_err();
    assert_eq!(e.code, "invalid_params");
    let v = r
        .invoke(
            &mut ctx,
            "view.scene",
            json!({ "session": true, "setup": "bottom" }),
        )
        .unwrap();
    assert_eq!(v["value"]["frame"], json!("workpiece"));
}

fn u32s(b64: &Value) -> Vec<u32> {
    base64::decode(b64.as_str().unwrap())
        .unwrap()
        .chunks(4)
        .map(|c| u32::from_le_bytes(c.try_into().unwrap()))
        .collect()
}

/// M2b.6: after `job.run`, every toolpath segment of `view.scene` names the G-code line that
/// wrote it (the 3D view's picked segment shows that line), and a drawing says which chords
/// belong to which curve (a picked contour is a `geometry.select` curve index).
#[test]
fn view_scene_names_each_segments_gcode_line_and_each_curves_chords() {
    let files = [
        (
            "c/job.json",
            include_bytes!("../../../corpus/07-pocket-rect/job.json").to_vec(),
        ),
        (
            "c/part.dxf",
            include_bytes!("../../../corpus/07-pocket-rect/part.dxf").to_vec(),
        ),
    ];
    let r = Registry::new();
    let mut ctx = ctx_with(&files);
    let params = json!({ "path": "c/job.json" });
    let run = r.invoke(&mut ctx, "job.run", params.clone()).unwrap();
    let text = run["value"]["files"][0]["text"]
        .as_str()
        .unwrap()
        .to_owned();
    let program: Vec<&str> = text.lines().collect();
    let v = r.invoke(&mut ctx, "view.scene", params.clone()).unwrap();
    let s = &v["value"];

    let part = &s["parts"][0];
    assert_eq!(part["kind"], json!("drawing"));
    let per_curve: Vec<u64> = part["curve_lines"]
        .as_array()
        .unwrap()
        .iter()
        .map(|n| n.as_u64().unwrap())
        .collect();
    assert!(!per_curve.is_empty() && per_curve.iter().all(|&n| n > 0));
    assert_eq!(
        per_curve.iter().sum::<u64>(),
        part["lines"].as_u64().unwrap()
    );

    let t = &s["toolpath"];
    let n = t["segments"].as_u64().unwrap() as usize;
    let g = &t["gcode"];
    assert_eq!(g["files"], json!([{ "first": 0, "file": 0, "name": "T1" }]));
    let lines = u32s(&g["lines_u32"]);
    assert_eq!(lines.len(), n);
    // Every segment's line is a motion line of the posted file, in program order.
    let mut last = 0;
    for (i, &l) in lines.iter().enumerate() {
        assert!(l > 0, "segment {i} has no line");
        let word = program[l as usize - 1].split(' ').next().unwrap();
        assert!(
            ["G0", "G1", "G2", "G3"].contains(&word),
            "{i}: {}",
            program[l as usize - 1]
        );
        assert!(l >= last, "segment {i}: line {l} after {last}");
        last = l;
    }
    // Every feed line of the program is some segment's line; an arc the post wrote as several
    // G2/G3 lines (the helical entry) is named by its first.
    let named: std::collections::BTreeSet<u32> = lines.iter().copied().collect();
    let arc = |l: &str| l.starts_with("G2 ") || l.starts_with("G3 ");
    for (k, line) in program.iter().enumerate() {
        let continues_arc = arc(line) && k > 0 && arc(program[k - 1]);
        if (line.starts_with("G1 ") || arc(line)) && !continues_arc {
            assert!(named.contains(&(k as u32 + 1)), "line {} {line}", k + 1);
        }
    }
    assert!(program.iter().any(|l| arc(l)), "the pocket has arcs");

    // `toolpath.generate` posts nothing: its program has no lines.
    r.invoke(&mut ctx, "toolpath.generate", params.clone())
        .unwrap();
    let v = r.invoke(&mut ctx, "view.scene", params).unwrap();
    assert!(v["value"]["toolpath"]["segments"].as_u64().is_some());
    assert!(v["value"]["toolpath"].get("gcode").is_none());
}

/// M2b.12: `job.run` and `sim.render_png` say which lines each operation wrote, so a front end
/// names the operation of a finding: the two-tool corpus job (one file per tool) has one run
/// per operation, each in its tool's file, within the file, in program order, and covering
/// the cutting moves but not the preamble; a failing program's blocking findings (a clamp
/// in the facing passes' way) each lie in a run of the operation that hits it.
#[test]
fn job_run_and_sim_render_png_name_the_lines_of_each_operation() {
    let files = [
        (
            "c/job.json",
            include_bytes!("../../../corpus/05-two-tools/job.json").to_vec(),
        ),
        (
            "c/part.stl",
            include_bytes!("../../../corpus/05-two-tools/part.stl").to_vec(),
        ),
    ];
    let r = Registry::new();
    let mut ctx = ctx_with(&files);
    let params = json!({ "path": "c/job.json" });
    let run = r.invoke(&mut ctx, "job.run", params.clone()).unwrap();
    let texts: Vec<String> = run["value"]["files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["text"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(texts.len(), 2);
    let ops = run["value"]["ops"].as_array().unwrap();
    let runs: Vec<(&str, usize, usize, usize)> = ops
        .iter()
        .map(|o| {
            let n = |k: &str| o[k].as_u64().unwrap() as usize;
            (o["op"].as_str().unwrap(), n("file"), n("first"), n("last"))
        })
        .collect();
    assert_eq!(
        runs.iter().map(|r| (r.0, r.1)).collect::<Vec<_>>(),
        [("rough", 0), ("finish", 1)],
        "{ops:?}"
    );
    for &(op, file, first, last) in &runs {
        let lines: Vec<&str> = texts[file].lines().collect();
        assert!(1 <= first && first <= last && last <= lines.len(), "{op}");
        // The header and preamble come before the operation's lines; its cuts are in them.
        assert!(
            lines[..first - 1].iter().any(|l| l.starts_with("G21")),
            "{op}"
        );
        assert!(
            lines[first - 1..last].iter().any(|l| l.starts_with("G1")),
            "{op}"
        );
    }
    // The same runs for the same program from sim.render_png.
    let render = r
        .invoke(
            &mut ctx,
            "sim.render_png",
            json!({ "path": "c/job.json", "size": 1 }),
        )
        .unwrap();
    assert_eq!(&render["value"]["ops"], &run["value"]["ops"]);

    // A clamp in the way: job.run fails, sim.render_png reports and names the operation.
    let (mut files, mut job) = block_files();
    job["setups"][0]["fixtures"] = json!([{
        "name": "clamp",
        "shape": { "box": { "min": [40, -10, 0], "max": [50, 0.5, 25] } }
    }]);
    files.retain(|f| f.0 != "corpus/block/job.json");
    files.push(("corpus/block/job.json", serde_json::to_vec(&job).unwrap()));
    let mut ctx = ctx_with(&files);
    let params = json!({ "path": "corpus/block/job.json" });
    let e = r.invoke(&mut ctx, "job.run", params).unwrap_err();
    assert_eq!(e.code, "verification_failed");
    let params = json!({ "path": "corpus/block/job.json", "size": 1 });
    let v = r.invoke(&mut ctx, "sim.render_png", params).unwrap();
    // The error counts every blocking finding, listed or not (the report lists the worst of
    // each kind), as the report's counts do.
    let report = &v["value"]["report"];
    let blocking: u64 = report["counts"]
        .as_object()
        .unwrap()
        .iter()
        .filter(|(code, _)| {
            report["findings"]
                .as_array()
                .unwrap()
                .iter()
                .any(|f| f["code"] == json!(code) && f["severity"] == json!("block"))
        })
        .map(|(_, n)| n.as_u64().unwrap())
        .sum();
    assert!(blocking > 0);
    assert_eq!(
        e.message,
        format!("the oracle found {blocking} blocking problem(s); no file was written")
    );
    let op = job["setups"][0]["operations"][0]["id"].as_str().unwrap();
    let ops = v["value"]["ops"].as_array().unwrap();
    assert!(
        !ops.is_empty() && ops.iter().all(|o| o["op"] == json!(op)),
        "{ops:?}"
    );
    let blocks: Vec<&Value> = v["value"]["report"]["findings"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|f| f["severity"] == json!("block") && f["line"].as_u64() > Some(0))
        .collect();
    assert!(!blocks.is_empty());
    for f in blocks {
        assert!(
            ops.iter().any(|o| o["file"] == f["file"]
                && o["first"].as_u64() <= f["line"].as_u64()
                && f["line"].as_u64() <= o["last"].as_u64()),
            "{f} in {ops:?}"
        );
    }
    // G-code files: the job's own program names its operations' lines (M4.1); a file from
    // elsewhere (here the same program edited) belongs to no operation: no `ops`.
    let text = posted_text();
    let edited = text.replacen("G0 Z5\n", "G0 Z6\n", 1);
    assert_ne!(edited, text);
    let (mut ctx, _) = block_ctx(&[
        ("in.nc", text.into_bytes()),
        ("edited.nc", edited.into_bytes()),
    ]);
    let render = |ctx: &mut Ctx, file: &str| {
        r.invoke(
            ctx,
            "sim.render_png",
            json!({ "path": "corpus/block/job.json", "gcode": [file], "size": 1 }),
        )
        .unwrap()
    };
    let own = render(&mut ctx, "in.nc");
    let ops = own["value"]["ops"].as_array().unwrap();
    assert!(!ops.is_empty() && ops.iter().all(|o| o["op"] == json!("op-1")));
    assert!(render(&mut ctx, "edited.nc")["value"].get("ops").is_none());
}

/// The drill-grid corpus job with its WCS origin on the first hole, so the first cut is at
/// X0 Y0, where the program believes the tool starts.
fn drill_job_with_the_first_hole_at_the_origin() -> Value {
    let mut job: Value =
        serde_json::from_slice(include_bytes!("../../../corpus/09-drill-grid/job.json")).unwrap();
    job["setups"][0]["wcs"]["origin"] = json!({ "explicit": [10, 10, 15] });
    job
}

fn run_drill_job(job: &Value) -> Result<Value, CommandError> {
    let files = [
        ("d/job.json", serde_json::to_vec(job).unwrap()),
        (
            "d/part.dxf",
            include_bytes!("../../../corpus/09-drill-grid/part.dxf").to_vec(),
        ),
    ];
    let mut ctx = ctx_with(&files);
    Registry::new().invoke(&mut ctx, "job.run", json!({ "path": "d/job.json" }))
}

/// M2l.7: a drill tool larger than the selected holes is refused before anything is planned,
/// naming both diameters and the contour, and each hole is a diagnostic at its curve; before,
/// the program was computed and the verifier reported gouges with no cause.
#[test]
fn a_drill_larger_than_its_holes_is_refused_naming_both_diameters() {
    let mut job: Value =
        serde_json::from_slice(include_bytes!("../../../corpus/09-drill-grid/job.json")).unwrap();
    job["tools"][0]["tool"]["cutter"]["d"] = json!(6.75);
    let e = run_drill_job(&job).unwrap_err();
    assert_eq!(e.code, "hole_smaller_than_tool");
    assert!(
        e.message.starts_with(
            "the tool cuts 6.75 mm, larger than 12 selected holes, the first of them contour"
        ) && e.message.contains("(diameter 6.5 mm)"),
        "{}",
        e.message
    );
    assert_eq!(e.diagnostics.len(), 12);
    assert!(
        e.diagnostics.iter().all(
            |d| matches!(d.location, Some(Location::Curves { ref curves, .. }) if curves.len() == 1)
        ),
        "{:?}",
        e.diagnostics
    );
}

/// The motion lines of a posted file: every G0 has X/Y words or a Z word, never both, and the
/// first motion after the retract along Z is a G0 with both X and Y.
fn assert_file_starts_safely(text: &str) {
    let motion: Vec<&str> = text
        .lines()
        .filter(|l| {
            ["G0 ", "G1 ", "G2 ", "G3 "]
                .iter()
                .any(|g| l.starts_with(g))
        })
        .collect();
    for l in &motion {
        if let Some(rest) = l.strip_prefix("G0 ") {
            assert!(
                !(rest.contains('Z') && (rest.contains('X') || rest.contains('Y'))),
                "`{l}` moves in XY and Z at once"
            );
        }
    }
    assert!(motion[0].starts_with("G0 Z"), "{}", motion[0]);
    assert!(
        motion[1].starts_with("G0 X") && motion[1].contains(" Y") && !motion[1].contains('Z'),
        "the first motion is `{}`",
        motion[1]
    );
}

/// Regression (safety, reproducer A): a file knows nothing about the machine's XY when it
/// starts. With the first hole at the WCS origin the program wrote `G0 X0 Y0 Z2` as its first
/// move, a rapid in XY and Z from wherever the machine stood, and the oracle (which starts every
/// file above the origin) passed it. The file goes to the hole at the clearance height first.
#[test]
fn a_first_cut_at_the_origin_is_reached_in_xy_at_the_clearance_height() {
    let v = run_drill_job(&drill_job_with_the_first_hole_at_the_origin()).unwrap();
    let text = v["value"]["files"][0]["text"].as_str().unwrap();
    assert!(
        text.contains("G0 Z5\nM3 S18000\nG4 P3\nG0 X0 Y0\nG0 Z2\nG1 Z-3 F300\n"),
        "{text}"
    );
    assert_file_starts_safely(text);
}

/// Regression (safety, reproducer B): a second tool whose first hole is where the first tool
/// stopped. Linking writes no XY rapid there, the second file wrote `G0 X.. Y.. Z2`, and the
/// valid job was rejected (`rapid_clearance`). Each file reaches its XY at the clearance height.
#[test]
fn a_second_tool_starting_where_the_first_stopped_is_placed_in_xy_first() {
    let mut job = drill_job_with_the_first_hole_at_the_origin();
    let mut t2 = job["tools"][0].clone();
    t2["id"] = json!("drill6_5b");
    t2["tool"]["number"] = json!(2);
    job["tools"].as_array_mut().unwrap().push(t2);
    let mut op2 = job["setups"][0]["operations"][0].clone();
    op2["id"] = json!("drill2");
    op2["tool"] = json!("drill6_5b");
    job["setups"][0]["operations"]
        .as_array_mut()
        .unwrap()
        .push(op2);
    let v = run_drill_job(&job).unwrap_or_else(|e| panic!("{e}: {:?}", e.diagnostics));
    let files = v["value"]["files"].as_array().unwrap();
    assert_eq!(files.len(), 2);
    for f in files {
        assert_file_starts_safely(f["text"].as_str().unwrap());
    }
    assert_eq!(v["value"]["report"]["pass"], json!(true));
}

/// Regression (safety): a setup that comes back to an earlier tool. The post writes a file per
/// tool change, three here (T1, T2, T1), and `job.run` named them by T number alone: the third
/// write replaced the first, so the disk held two of the three files the oracle passed, and the
/// roughing was gone. Every file has its own path, in the order to run them, and holds exactly
/// the text the oracle judged.
#[test]
fn a_job_that_comes_back_to_a_tool_writes_every_file_to_its_own_path() {
    let mut job: Value =
        serde_json::from_slice(include_bytes!("../../../corpus/05-two-tools/job.json")).unwrap();
    let ops = job["setups"][0]["operations"].as_array_mut().unwrap();
    let mut again = ops[1].clone();
    again["id"] = json!("finish-again");
    again["tool"] = ops[0]["tool"].clone();
    ops.push(again);
    let host = MemHost::default();
    host.0
        .borrow_mut()
        .insert("c/job.json".to_owned(), serde_json::to_vec(&job).unwrap());
    host.0.borrow_mut().insert(
        "c/part.stl".to_owned(),
        include_bytes!("../../../corpus/05-two-tools/part.stl").to_vec(),
    );
    let disk = Rc::clone(&host.0);
    let m = Machine::from_json(MACHINE).unwrap();
    let mut ctx = Ctx::new(Box::new(host), BTreeMap::from([(m.id.clone(), m)]));
    let r = Registry::new();
    // The verified sequence, as text.
    let texts: Vec<String> = r
        .invoke(&mut ctx, "job.run", json!({ "path": "c/job.json" }))
        .unwrap()["value"]["files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["text"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(texts.len(), 3);
    assert_ne!(texts[0], texts[2]);
    let v = r
        .invoke(
            &mut ctx,
            "job.run",
            json!({ "path": "c/job.json", "output": "c/out.nc" }),
        )
        .unwrap();
    let files = v["value"]["files"].as_array().unwrap();
    let tools: Vec<u64> = files.iter().map(|f| f["tool"].as_u64().unwrap()).collect();
    assert_eq!(tools, [1, 2, 1]);
    let paths: Vec<&str> = files.iter().map(|f| f["path"].as_str().unwrap()).collect();
    assert_eq!(paths, ["c/out.1.T1.nc", "c/out.2.T2.nc", "c/out.3.T1.nc"]);
    // Each file carries the name its path and the report use, for the front ends to show.
    let names: Vec<&str> = files.iter().map(|f| f["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["1.T1", "2.T2", "3.T1"]);
    let reported: Vec<&str> = v["value"]["report"]["files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["name"].as_str().unwrap())
        .collect();
    assert_eq!(reported, names);
    let disk = disk.borrow();
    let written: Vec<&String> = disk.keys().filter(|k| k.starts_with("c/out")).collect();
    assert_eq!(
        written, paths,
        "exactly the files of the result are on disk"
    );
    for ((path, text), f) in paths.iter().zip(&texts).zip(files) {
        let bytes = &disk[*path];
        assert_eq!(bytes.as_slice(), text.as_bytes(), "{path}");
        assert_eq!(f["sha256"], json!(sha256::hex(bytes)), "{path}");
        assert_eq!(f["lines"], json!(text.lines().count()), "{path}");
    }
}

/// A job whose tools each have one file keeps the names by T number alone.
#[test]
fn the_files_of_a_two_tool_job_keep_their_names() {
    let files = [
        (
            "c/job.json",
            include_bytes!("../../../corpus/05-two-tools/job.json").to_vec(),
        ),
        (
            "c/part.stl",
            include_bytes!("../../../corpus/05-two-tools/part.stl").to_vec(),
        ),
    ];
    let mut ctx = ctx_with(&files);
    let v = Registry::new()
        .invoke(
            &mut ctx,
            "job.run",
            json!({ "path": "c/job.json", "output": "c/out.nc" }),
        )
        .unwrap();
    let files = v["value"]["files"].as_array().unwrap();
    let paths: Vec<&str> = files.iter().map(|f| f["path"].as_str().unwrap()).collect();
    assert_eq!(paths, ["c/out.T1.nc", "c/out.T2.nc"]);
    let names: Vec<&str> = files.iter().map(|f| f["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["T1", "T2"]);
}

/// An operation with the given allowances for the D82 tests.
fn op_with_allowance(
    id: &str,
    enabled: bool,
    xy: Option<f64>,
    z: Option<f64>,
) -> pathcraft_job::Operation {
    let mut heights = json!({ "bottom": -2.0 });
    if let Some(xy) = xy {
        heights["allowance_xy"] = json!(xy);
    }
    if let Some(z) = z {
        heights["allowance_z"] = json!(z);
    }
    serde_json::from_value(json!({
        "id": id,
        "enabled": enabled,
        "tool": "t1",
        "kind": { "pocket": {} },
        "feeds": { "rpm": 18000, "cut": 500, "plunge": 150 },
        "heights": heights,
    }))
    .unwrap()
}

#[test]
fn a_setup_with_a_finishing_pass_is_judged_at_the_finishing_allowance() {
    // D82: a roughing allowance is for the finish that follows, so the final stock is judged
    // with the smallest allowance of the enabled operations; none given counts as 0.
    let ops = [
        op_with_allowance("rough", true, Some(2.0), Some(0.5)),
        op_with_allowance("finish", true, None, None),
    ];
    assert_eq!(pipeline::final_allowance(&ops, |h| h.allowance_xy), 0.0);
    assert_eq!(pipeline::final_allowance(&ops, |h| h.allowance_z), 0.0);
    let ops = [
        op_with_allowance("rough", true, Some(2.0), Some(0.5)),
        op_with_allowance("semi", true, Some(0.3), Some(0.2)),
    ];
    assert_eq!(pipeline::final_allowance(&ops, |h| h.allowance_xy), 0.3);
    assert_eq!(pipeline::final_allowance(&ops, |h| h.allowance_z), 0.2);
}

#[test]
fn a_disabled_operations_allowance_is_ignored() {
    let ops = [
        op_with_allowance("rough", true, Some(2.0), Some(0.5)),
        op_with_allowance("finish", false, Some(0.0), Some(0.0)),
    ];
    assert_eq!(pipeline::final_allowance(&ops, |h| h.allowance_xy), 2.0);
    assert_eq!(pipeline::final_allowance(&ops, |h| h.allowance_z), 0.5);
    // Nothing enabled: 0.
    let ops = [op_with_allowance("rough", false, Some(2.0), Some(0.5))];
    assert_eq!(pipeline::final_allowance(&ops, |h| h.allowance_xy), 0.0);
    assert_eq!(pipeline::final_allowance(&[], |h| h.allowance_z), 0.0);
}

#[test]
fn a_roughing_only_setup_keeps_its_allowance() {
    let ops = [
        op_with_allowance("rough", true, Some(0.4), Some(0.4)),
        op_with_allowance("rough2", true, Some(0.4), Some(0.25)),
    ];
    assert_eq!(pipeline::final_allowance(&ops, |h| h.allowance_xy), 0.4);
    assert_eq!(pipeline::final_allowance(&ops, |h| h.allowance_z), 0.25);
}

/// M2l.16: `machine.list`'s `heads` says which machines have a laser, for the front ends to grey
/// laser operations on the others.
#[test]
fn machine_list_heads_name_the_laser() {
    let r = Registry::new();
    let laser = Machine::from_json(include_str!(
        "../../../machines/generic-grbl-dc-laser-400x400.json"
    ))
    .unwrap();
    let plain = Machine::from_json(MACHINE).unwrap();
    let mut ctx = Ctx::new(
        Box::new(MemHost::default()),
        BTreeMap::from([(laser.id.clone(), laser), (plain.id.clone(), plain)]),
    );
    let v = r.invoke(&mut ctx, "machine.list", json!({})).unwrap();
    let list = v["value"].as_array().unwrap();
    let of = |id: &str| list.iter().find(|m| m["id"] == id).unwrap().clone();
    assert_eq!(
        of("generic-grbl-dc-laser-400x400")["heads"],
        json!(["spindle", "laser"])
    );
    assert_eq!(of("generic-grbl-300x300")["heads"], json!(["spindle"]));
}

/// The fields of `value` that `schema` requires are there, through `$ref`s into `defs`, object
/// properties and array items: what a field left out when empty must not be (M2l.16 review).
fn required_present(value: &Value, schema: &Value, defs: &Value, at: &str, out: &mut Vec<String>) {
    if let Some(r) = schema["$ref"].as_str() {
        let name = r.trim_start_matches("#/$defs/");
        return required_present(value, &defs[name], defs, at, out);
    }
    if let Some(obj) = value.as_object() {
        for k in schema["required"].as_array().into_iter().flatten() {
            let k = k.as_str().unwrap_or_default();
            if !obj.contains_key(k) {
                out.push(format!("{at}/{k}"));
            }
        }
        for (k, v) in obj {
            let sub = &schema["properties"][k];
            if !sub.is_null() {
                required_present(v, sub, defs, &format!("{at}/{k}"), out);
            }
        }
    }
    if let Some(items) = value.as_array() {
        for (i, v) in items.iter().enumerate() {
            required_present(v, &schema["items"], defs, &format!("{at}/{i}"), out);
        }
    }
}

/// M2l.16 review: `machine.list`'s output for a plain XYZ machine (no laser, no rotary axis, no
/// shadowed file) and for a laser machine holds every field its output schema requires: the
/// fields left out when false or empty are not required.
#[test]
fn machine_list_output_meets_its_schema() {
    let r = Registry::new();
    let laser = Machine::from_json(include_str!(
        "../../../machines/generic-grbl-dc-laser-400x400.json"
    ))
    .unwrap();
    let plain = Machine::from_json(MACHINE).unwrap();
    let mut ctx = Ctx::new(
        Box::new(MemHost::default()),
        BTreeMap::from([(laser.id.clone(), laser), (plain.id.clone(), plain)]),
    );
    let v = r.invoke(&mut ctx, "machine.list", json!({})).unwrap();
    let d = r
        .invoke(
            &mut ctx,
            "command.describe",
            json!({ "id": "machine.list" }),
        )
        .unwrap();
    let schema = &d["value"]["output_schema"];
    let mut missing = Vec::new();
    required_present(&v, schema, &schema["$defs"], "", &mut missing);
    assert!(missing.is_empty(), "{missing:?}");
}

/// M2l.13: the one question whether a setup can be judged against a part derived from its
/// drawings, which the app asks before it offers to (Calculate refuses the same setups): its
/// operations' parts are drawings, it is not on a rotary axis, no enabled chamfer, thread,
/// engraving or isolation operation; and a job it cannot read is never derivable.
#[test]
fn a_part_is_derived_only_where_the_reference_can() {
    let job: Value = serde_json::from_slice(include_bytes!(
        "../../../corpus/15-plate-two-tools/job.json"
    ))
    .unwrap();
    assert_eq!(drawing_judgement_refusal(&job, 0), None);
    let with = |edit: &dyn Fn(&mut Value)| {
        let mut j = job.clone();
        edit(&mut j);
        drawing_judgement_refusal(&j, 0).unwrap_or_default()
    };
    for (kind, word) in [
        (json!({ "chamfer": { "width": 1 } }), "chamfer"),
        (json!({ "thread": { "major_d": 6, "pitch": 1 } }), "thread"),
        (json!({ "engrave": {} }), "engraving"),
        (
            json!({ "profile": { "isolation": { "passes": 1 } } }),
            "isolation",
        ),
    ] {
        let why = with(&|j| j["setups"][0]["operations"][3]["kind"] = kind.clone());
        assert!(why.contains(word), "{why}");
    }
    // A switched-off one does not count.
    assert_eq!(
        with(&|j| {
            j["setups"][0]["operations"][3]["kind"] = json!({ "chamfer": { "width": 1 } });
            j["setups"][0]["operations"][3]["enabled"] = json!(false);
        }),
        ""
    );
    // On a rotary axis.
    let why = with(&|j| j["setups"][0]["workholding"] = json!({ "rotary": { "joint": "A" } }));
    assert!(why.contains("rotary axis"), "{why}");
    // An operation on the model, not the drawing.
    let why = with(&|j| j["setups"][0]["operations"][1]["geometry"]["part"] = json!("finished"));
    assert!(why.contains("`finished` is no drawing"), "{why}");
    // What cannot be read is no: a setup, the parts, a setup not there.
    let why = with(&|j| j["setups"][0]["operations"] = json!("garbage"));
    assert!(why.contains("could not be read"), "{why}");
    let why = with(&|j| j["parts"] = json!(7));
    assert!(why.contains("could not be read"), "{why}");
    assert!(drawing_judgement_refusal(&job, 3).is_some());
}

/// M2l.12: a strategy's diagnostic with a place keeps it: the star pocket's (14) unreachable
/// tips are each located at a point of the workpiece frame on the pocket's floor, beside the
/// pointer to the operation, so a front end can go there.
#[test]
fn unreachable_material_is_located_at_its_point() {
    let files = [
        (
            "s/job.json",
            include_bytes!("../../../corpus/14-star-pocket/job.json").to_vec(),
        ),
        (
            "s/part.dxf",
            include_bytes!("../../../corpus/14-star-pocket/part.dxf").to_vec(),
        ),
    ];
    let r = Registry::new();
    let mut ctx = ctx_with(&files);
    r.invoke(&mut ctx, "job.open", json!({ "path": "s/job.json" }))
        .unwrap();
    let v = r
        .invoke(&mut ctx, "toolpath.generate", json!({ "session": true }))
        .unwrap();
    let unreachable: Vec<&Value> = v["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|d| d["code"] == "unreachable")
        .collect();
    assert_eq!(unreachable.len(), 5, "{v}");
    for d in unreachable {
        let loc = &d["location"];
        assert_eq!(loc["kind"], "job", "{d}");
        assert_eq!(loc["pointer"], "/setups/0/operations/0/geometry");
        let at = loc["at"].as_array().unwrap();
        assert_eq!(at.len(), 3);
        // On the floor, 2 mm below the stock top the origin is on.
        assert_eq!(at[2], json!(-2.0), "{d}");
    }
}
