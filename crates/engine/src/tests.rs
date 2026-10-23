use super::*;
use pathcraft_geom::Vec3;
use pathcraft_ir::Item;
use pathcraft_ir::SpindleDir;
use serde_json::json;
use std::cell::RefCell;
use std::rc::Rc;

const MACHINE: &str = include_str!("../../../machines/generic-grbl-300x300.json");

/// An in-memory host; files are shared so a test can look at what was written.
#[derive(Clone, Default)]
struct MemHost(Rc<RefCell<BTreeMap<String, Vec<u8>>>>);

impl Host for MemHost {
    fn read(&self, path: &str) -> Result<Vec<u8>, String> {
        self.0
            .borrow()
            .get(path)
            .cloned()
            .ok_or_else(|| "no such file".to_owned())
    }
    fn write(&mut self, path: &str, bytes: &[u8]) -> Result<(), String> {
        self.0.borrow_mut().insert(path.to_owned(), bytes.to_vec());
        Ok(())
    }
}

fn ctx_with(files: &[(&str, Vec<u8>)]) -> Ctx {
    let host = MemHost::default();
    for (p, b) in files {
        host.0.borrow_mut().insert((*p).to_owned(), b.clone());
    }
    let m = Machine::from_json(MACHINE).unwrap();
    Ctx::new(Box::new(host), BTreeMap::from([(m.id.clone(), m)]))
}

/// A box part (closed, 12 triangles) as binary STL.
fn box_stl(min: Vec3, max: Vec3) -> Vec<u8> {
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
fn block_files() -> (Vec<(&'static str, Vec<u8>)>, Value) {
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
            "job.validate",
            "part.import",
            "toolpath.generate"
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
    assert_eq!(e.diagnostics[0].code, "unsupported_axis_mode");
    assert_eq!(
        e.diagnostics[0].location,
        Some(Location::File {
            path: "bad.json".into(),
            pointer: Some("/setups/0/workholding/rotary".into()),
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
    assert_eq!(v["diagnostics"][0]["code"], json!("bounding_box"));
    assert!(ctx.session.parts.contains_key("p.stl"));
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
