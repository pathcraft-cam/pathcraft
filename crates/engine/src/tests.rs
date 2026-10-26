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
            "gcode.verify",
            "job.run",
            "job.validate",
            "part.import",
            "sim.render_png",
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

/// Until M1.6, a job whose part is a 2D drawing fails at the part's format with
/// `unsupported`, never by reading the drawing as STL.
#[test]
fn job_run_refuses_2d_parts_until_they_are_read() {
    let dxf = b"0\nEOF\n".to_vec();
    let hash = sha256::hex(&dxf);
    let job = commands::job::example_job_with(|v| {
        v["parts"][0]["source"] = json!({ "path": "plate.dxf", "sha256": hash, "format": "dxf" });
    });
    let mut ctx = ctx_with(&[
        ("j/plate.dxf", dxf),
        ("j/job.json", serde_json::to_vec_pretty(&job).unwrap()),
    ]);
    let e = Registry::new()
        .invoke(&mut ctx, "job.run", json!({ "path": "j/job.json" }))
        .unwrap_err();
    assert_eq!(e.code, code::UNSUPPORTED, "{e}");
    assert!(e.to_string().contains("M1.6"), "{e}");
    let at = serde_json::to_string(&e.location).unwrap();
    assert!(at.contains("/parts/0/source/format"), "{at}");
}

/// A context with the block job, its part and whatever extra files a test adds.
fn block_ctx(extra: &[(&str, Vec<u8>)]) -> (Ctx, MemHost) {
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
    assert!(a.ends_with("G0 Z5\nM30\n"));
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
        },
    )
    .unwrap();
    let mut d = Vec::new();
    let parts = pipeline::load_parts(&ctx, &loaded, &mut d).unwrap();
    let c = pipeline::setup_context(&loaded, 0, &parts).unwrap();
    let m = ctx.machines.get("generic-grbl-300x300").unwrap().clone();
    let start = pathcraft_geom::Pose::new(Vec3::new(0.0, 0.0, 5.0), pathcraft_geom::UnitVec3::Z);
    let input = pipeline::verify_input(&loaded, &m, 0, &c, &parts, start).unwrap();
    let report = pathcraft_oracle::verify(bad.as_bytes(), &input);
    assert!(!report.pass);
    let e = commands::run::write_if_verified(
        &mut ctx,
        &report,
        &["T1".into()],
        &[(1, bad)],
        Some("out.nc"),
    )
    .unwrap_err();
    assert_eq!(e.code, "verification_failed");
    assert!(!e.diagnostics.is_empty());
    assert!(host.0.borrow().get("out.nc").is_none());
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
