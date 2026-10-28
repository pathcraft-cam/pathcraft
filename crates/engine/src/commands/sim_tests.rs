//! Tests of `sim.stock` and the playback timeline (M2.6).

use crate::Registry;
use crate::base64;
use crate::sim;
use crate::tests::block_ctx;
use crate::tests::block_files;
use crate::tests::ctx_with;
use serde_json::Value;
use serde_json::json;

const JOB: &str = "corpus/block/job.json";

fn f32s(v: &Value) -> Vec<f32> {
    base64::decode(v.as_str().unwrap())
        .unwrap()
        .chunks(4)
        .map(|c| f32::from_le_bytes(c.try_into().unwrap()))
        .collect()
}

fn u32s(v: &Value) -> Vec<u32> {
    base64::decode(v.as_str().unwrap())
        .unwrap()
        .chunks(4)
        .map(|c| u32::from_le_bytes(c.try_into().unwrap()))
        .collect()
}

fn call(ctx: &mut crate::Ctx, params: Value) -> Result<Value, crate::CommandError> {
    Registry::new().invoke(ctx, "sim.stock", params)
}

fn has_code(v: &Value, code: &str) -> bool {
    v["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .any(|d| d["code"] == code)
}

/// The whole oracle grid (the block job's stock is 2.8 M cells).
fn full(at: Option<usize>) -> Value {
    let mut p = json!({ "path": JOB, "stride": 1, "max_cells": 4_000_000, "include_path": false });
    if let Some(k) = at {
        p["at"] = json!(k);
    }
    p
}

#[test]
fn the_last_step_is_the_oracle_final_stock_of_job_run() {
    let (mut ctx, _) = block_ctx(&[]);
    Registry::new()
        .invoke(&mut ctx, "job.run", json!({ "path": JOB }))
        .unwrap();
    // job.run kept the judged program: no second pipeline run.
    let v = call(&mut ctx, full(None)).unwrap();
    assert!(!has_code(&v, "simulated"), "{}", v["diagnostics"]);
    let value = &v["value"];
    assert_eq!(value["pass"], json!(true));
    assert_eq!(value["at"], value["steps"]);
    // The oracle's final heightmap of the same program, cell for cell.
    let loaded = crate::load::load_job(
        &ctx,
        &crate::load::JobSource {
            path: Some(JOB.into()),
            job: None,
            session: false,
        },
    )
    .unwrap();
    let c = crate::pipeline::check_setup(&ctx, &loaded, None).unwrap();
    let (_, stock) = c.judged.into_report_and_stock();
    let hm = stock.unwrap();
    let grid = &value["stock"];
    assert_eq!(grid["stride"], json!(1));
    assert_eq!(grid["nx"], json!(hm.grid.nx));
    assert_eq!(grid["ny"], json!(hm.grid.ny));
    assert_eq!(grid["origin"], json!([hm.grid.cx(0), hm.grid.cy(0)]));
    let heights = f32s(&grid["heights_f32"]);
    assert_eq!(heights.len(), hm.heights().len());
    let (bottom, top) = (
        grid["bottom"].as_f64().unwrap(),
        grid["top"].as_f64().unwrap(),
    );
    for (h, o) in heights.iter().zip(hm.heights()) {
        let want = if o.is_finite() {
            f64::from(*o).clamp(bottom, top) as f32
        } else {
            bottom as f32
        };
        assert_eq!(*h, want);
    }
    // The facing took the top 1 mm off: the middle is at z = -1 in the WCS.
    let mid = heights[hm.grid.ny / 2 * hm.grid.nx + hm.grid.nx / 2];
    assert!((mid - -1.0).abs() < 1e-6, "{mid}");
}

#[test]
fn playback_steps_through_the_oracle_stock_and_runs_the_pipeline_when_needed() {
    let (mut ctx, _) = block_ctx(&[]);
    // Without job.run first: the pipeline runs once and the result is kept.
    let v = call(&mut ctx, json!({ "path": JOB })).unwrap();
    assert!(has_code(&v, "simulated"), "{}", v["diagnostics"]);
    let value = &v["value"];
    let steps = value["steps"].as_u64().unwrap() as usize;
    assert!(steps > 20, "{steps}");
    // The default grid fits a million cells: the 2.8 M-cell grid comes at stride 2.
    assert_eq!(value["stock"]["stride"], json!(2));
    let n = value["stock"]["nx"].as_u64().unwrap() * value["stock"]["ny"].as_u64().unwrap();
    assert!(n <= 1 << 20);
    // The path: one more point than segments, steps ending in order, lines rising.
    let path = &value["path"];
    let segments = path["segments"].as_u64().unwrap() as usize;
    let points = f32s(&path["points_f32"]);
    assert_eq!(points.len(), (segments + 1) * 6);
    assert!(points.iter().all(|x| x.is_finite()));
    assert_eq!(
        &points[..6],
        &[0.0, 0.0, 5.0, 0.0, 0.0, 1.0],
        "the program start"
    );
    let ends = u32s(&path["step_ends_u32"]);
    let lines = u32s(&path["step_lines_u32"]);
    let files = u32s(&path["step_files_u32"]);
    assert_eq!(
        (ends.len(), lines.len(), files.len()),
        (steps, steps, steps)
    );
    assert!(ends.windows(2).all(|w| w[0] < w[1]));
    assert_eq!(*ends.last().unwrap() as usize, segments);
    assert!(lines.windows(2).all(|w| w[0] < w[1]));
    assert!(files.iter().all(|&f| f == 0));
    // `G0 Z5` is the first move, on line 8 (after the comments and the preamble).
    assert_eq!(lines[0], 8);
    assert_eq!(path["tool_changes"], json!([{ "step": 0, "tool": 1 }]));
    assert_eq!(value["tools"][0]["diameter"], json!(6.0));
    let classes = base64::decode(path["classes_u8"].as_str().unwrap()).unwrap();
    assert_eq!(classes.len(), segments);
    assert!(
        classes
            .iter()
            .all(|&c| c == sim::seg::RAPID || c == sim::seg::FEED)
    );

    // The stock only goes down as the program runs, and step 0 is the uncut stock.
    let mut at = |k: usize| {
        let v = call(&mut ctx, full(Some(k))).unwrap();
        assert_eq!(v["value"]["at"], json!(k));
        assert!(v["value"].get("path").is_none());
        (
            v["value"].clone(),
            f32s(&v["value"]["stock"]["heights_f32"]),
        )
    };
    let (v0, h0) = at(0);
    assert!(v0.get("line").is_none());
    let top = v0["stock"]["top"].as_f64().unwrap() as f32;
    let material = v0["stock"]["material_cells"].as_u64().unwrap() as usize;
    assert_eq!(h0.iter().filter(|&&h| h == top).count(), material);
    let (v1, h1) = at(steps / 2);
    assert_eq!(v1["line"], json!(lines[steps / 2 - 1]));
    assert_eq!(v1["file"], json!(0));
    let (_, h2) = at(steps);
    let mut lower = 0;
    for ((a, b), c) in h0.iter().zip(&h1).zip(&h2) {
        assert!(a >= b && b >= c, "{a} {b} {c}");
        lower += usize::from(b > c);
    }
    assert!(
        lower > 1000,
        "half way, part of the face is still uncut: {lower}"
    );
    assert!(h1.iter().zip(&h0).filter(|(b, a)| b < a).count() > 1000);
    // After the first step (a rapid above the stock) nothing is removed yet.
    let (_, early) = at(1);
    assert_eq!(early, h0);
}

#[test]
fn the_same_request_gives_the_same_bytes() {
    let (mut ctx, _) = block_ctx(&[]);
    let p = json!({ "path": JOB, "at": 12 });
    let a = serde_json::to_string(&call(&mut ctx, p.clone()).unwrap()["value"]).unwrap();
    let (mut other, _) = block_ctx(&[]);
    let b = serde_json::to_string(&call(&mut other, p.clone()).unwrap()["value"]).unwrap();
    let c = serde_json::to_string(&call(&mut ctx, p).unwrap()["value"]).unwrap();
    assert_eq!(a, b);
    assert_eq!(a, c);
}

#[test]
fn bad_params_are_errors_at_their_place() {
    let (mut ctx, _) = block_ctx(&[]);
    for (params, pointer) in [
        (json!({ "path": JOB, "stride": 0 }), "/stride"),
        (json!({ "path": JOB, "stride": 257 }), "/stride"),
        (json!({ "path": JOB, "max_cells": 0 }), "/max_cells"),
        (
            json!({ "path": JOB, "max_cells": 64_000_001 }),
            "/max_cells",
        ),
        (json!({ "path": JOB, "tolerance": 0 }), "/tolerance"),
        (json!({ "path": JOB, "tolerance": 11 }), "/tolerance"),
        (json!({ "path": JOB, "max_segments": 0 }), "/max_segments"),
        (json!({ "path": JOB, "at": 1_000_000 }), "/at"),
        // The grid is 2.8 M cells: at stride 1 it is more than the default cap.
        (json!({ "path": JOB, "stride": 1 }), "/stride"),
        (json!({ "path": JOB, "max_cells": 1 }), "/max_cells"),
        // Too few segments for the path: an error, never a shorter path.
        (json!({ "path": JOB, "max_segments": 3 }), "/max_segments"),
        (json!({ "path": JOB, "setup": "nope" }), "/setup"),
    ] {
        let e = call(&mut ctx, params.clone()).unwrap_err();
        let at = serde_json::to_value(&e.location).unwrap();
        assert_eq!(at["pointer"], json!(pointer), "{params}: {e:?}");
    }
    let e = call(&mut ctx, json!({ "path": JOB, "stride": 1 })).unwrap_err();
    assert!(e.message.contains("stride 2 fits"), "{}", e.message);
    let e = call(&mut ctx, json!({ "path": JOB, "bogus": 1 })).unwrap_err();
    assert_eq!(e.code, "invalid_params");
    let e = call(&mut ctx, json!({ "session": true })).unwrap_err();
    assert_eq!(e.code, "no_open_job");
}

#[test]
fn a_failing_program_can_be_played_back() {
    // The clamp of the fixture test sits in the facing's path: the run fails.
    let (mut files, mut job) = block_files();
    job["setups"][0]["fixtures"] = json!([{
        "name": "clamp",
        "shape": { "box": { "min": [40, -10, 0], "max": [50, 0.5, 25] } }
    }]);
    files.retain(|f| f.0 != JOB);
    files.push((JOB, serde_json::to_vec(&job).unwrap()));
    let mut ctx = ctx_with(&files);
    let e = Registry::new()
        .invoke(&mut ctx, "job.run", json!({ "path": JOB }))
        .unwrap_err();
    assert_eq!(e.code, "verification_failed");
    let v = call(&mut ctx, json!({ "path": JOB, "include_path": false })).unwrap();
    assert_eq!(v["value"]["pass"], json!(false));
    assert!(!has_code(&v, "simulated"));
}

/// Arcs, files and a file the reader rejects, read as the oracle reads them.
#[test]
fn the_timeline_reads_arcs_and_files() {
    let (mut ctx, _) = block_ctx(&[]);
    call(&mut ctx, json!({ "path": JOB, "include_path": false })).unwrap();
    let mut s = ctx.session.simulations.values().next().cloned().unwrap();
    let pre = "G21\nG17 G90 G91.1 G94\nG54\nM3 S18000\n";
    let a = format!("{pre}G0 X10 Y10\r\nG1 Z-1 F300\rG2 X20 Y10 I5 J0 F600\nG0 Z5\nM30\n");
    let b = format!("{pre}G0 X50 Y30\nG1 Z-3 F200\nG0 Z5\nM30\n");
    // No profile accepts canned cycles (gcode.md): the reader rejects the file.
    let c = format!("{pre}G0 X50 Y30\nG81 X50 Y30 Z-3 R1 F200\nM30\n");
    let file = |name: &str, text: String| pathcraft_oracle::ProgramFile {
        name: name.into(),
        text: text.into_bytes(),
        tool: Some(1),
    };
    s.files = vec![file("T1", a), file("T1b", b), file("T1c", c)];
    let t = sim::timeline(&s, 0.01, 1_000_000).unwrap();
    let lines: Vec<(usize, usize)> = t.steps.iter().map(|s| (s.file, s.line)).collect();
    // `\r\n` and `\r` end lines as for the reader.
    assert_eq!(
        lines,
        [(0, 5), (0, 6), (0, 7), (0, 8), (1, 5), (1, 6), (1, 7)]
    );
    // The half circle from (10, 10) to (20, 10) about (15, 10), as chords within 0.01 mm.
    let arc = &t.classes[t.steps[1].end..t.steps[2].end];
    assert!(arc.len() > 10 && arc.iter().all(|&c| c == sim::seg::FEED | sim::ARC_FLAG));
    for p in &t.points[t.steps[1].end..=t.steps[2].end] {
        let (dx, dy) = (p.p.x - 15.0, p.p.y - 10.0);
        let r = (dx * dx + dy * dy).sqrt();
        assert!((r - 5.0).abs() < 1e-9, "{r}");
        assert_eq!(p.axis.get().z, 1.0);
    }
    // The second file starts at the program start: a jump, then its own moves.
    assert_eq!(t.classes[t.steps[3].end], sim::seg::JUMP);
    assert_eq!(t.steps[4].end - t.steps[3].end, 2);
    assert_eq!(t.tools, [(0, 1), (4, 1), (7, 1)]);
    // The rejected file is said, at its line; it has no steps.
    assert_eq!(t.diagnostics.len(), 1, "{:?}", t.diagnostics);
    assert_eq!(t.diagnostics[0].code, "parse_error");
    assert!(matches!(
        t.diagnostics[0].location,
        Some(crate::Location::File { line: Some(6), .. })
    ));
    // The stock after the first file's arc is the oracle's on that prefix: lower along the
    // arc, untouched far from it.
    let hm = sim::stock_after(&s, &t.steps, 3).unwrap();
    let at = |x: f64, y: f64| {
        let (i, j) = hm.grid.cell_of(x, y).unwrap();
        hm.cell(i, j).unwrap().0
    };
    assert_eq!(at(15.0, 15.0), -1.0);
    assert_eq!(at(80.0, 50.0), 0.0);
}

#[test]
fn first_lines_ends_lines_as_the_reader_does() {
    let t = b"a\nb\r\nc\rd";
    assert_eq!(sim::first_lines(t, 0), b"");
    assert_eq!(sim::first_lines(t, 1), b"a\n");
    assert_eq!(sim::first_lines(t, 2), b"a\nb\r\n");
    assert_eq!(sim::first_lines(t, 3), b"a\nb\r\nc\r");
    assert_eq!(sim::first_lines(t, 4), t);
    assert_eq!(sim::first_lines(t, 99), t);
}

#[test]
fn strides_fit_the_cap_or_say_which_would() {
    assert_eq!(sim::pick_stride(1000, 1000, None, 1 << 20).unwrap(), 1);
    assert_eq!(sim::pick_stride(2000, 1000, None, 1 << 20).unwrap(), 2);
    assert_eq!(sim::pick_stride(3, 3, Some(2), 4).unwrap(), 2);
    let e = sim::pick_stride(3, 3, Some(1), 4).unwrap_err();
    assert!(e.message.contains("stride 2 fits"), "{}", e.message);
    assert!(sim::pick_stride(100_000, 100_000, None, 1).is_err());
}
