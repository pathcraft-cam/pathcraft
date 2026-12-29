//! Tests of `sim.stock` and the playback timeline (M2.6).

use crate::Registry;
use crate::base64;
use crate::sim;
use crate::tests::block_ctx;
use crate::tests::block_files;
use crate::tests::ctx_with;
use pathcraft_oracle::heightmap::Heightmap;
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
    // A reduced grid is the lowest clamped height of each block (partial blocks at the edges).
    let mut p = full(None);
    p["stride"] = json!(3);
    let reduced = &call(&mut ctx, p).unwrap()["value"]["stock"];
    let (nx, ny) = (hm.grid.nx.div_ceil(3), hm.grid.ny.div_ceil(3));
    assert_eq!(
        (reduced["nx"].clone(), reduced["ny"].clone()),
        (json!(nx), json!(ny))
    );
    let mut want = vec![f32::INFINITY; nx * ny];
    for j in 0..hm.grid.ny {
        for i in 0..hm.grid.nx {
            let c = &mut want[j / 3 * nx + i / 3];
            *c = c.min(heights[j * hm.grid.nx + i]);
        }
    }
    let got = f32s(&reduced["heights_f32"]);
    assert!(
        got.iter()
            .zip(&want)
            .all(|(a, b)| a.to_bits() == b.to_bits()),
        "min pooling"
    );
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
    s.files = vec![file("T1", a), file("T1b", b), file("T1c", c)].into();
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
    let hm = sim::stocks_after(&s, &t.steps, &[3], &crate::Cancel::never()).unwrap()[0]
        .clone()
        .unwrap();
    let at = |x: f64, y: f64| {
        let (i, j) = hm.grid.cell_of(x, y).unwrap();
        hm.cell(i, j).unwrap().0
    };
    assert_eq!(at(15.0, 15.0), -1.0);
    assert_eq!(at(80.0, 50.0), 0.0);
}

/// The oracle cuts a program with the line rule the timeline's steps are numbered by (the
/// reader's: `\n`, `\r` or `\r\n`), so a step's line is where its snapshot cuts.
#[test]
fn the_oracle_cuts_lines_as_the_reader_numbers_them() {
    let t = b"a\nb\r\nc\rd";
    let first_lines = pathcraft_oracle::first_lines;
    assert_eq!(first_lines(t, 0), b"");
    assert_eq!(first_lines(t, 1), b"a\n");
    assert_eq!(first_lines(t, 2), b"a\nb\r\n");
    assert_eq!(first_lines(t, 3), b"a\nb\r\nc\r");
    assert_eq!(first_lines(t, 4), t);
    assert_eq!(first_lines(t, 99), t);
    let steps = [
        sim::Step {
            file: 0,
            line: 7,
            end: 1,
        },
        sim::Step {
            file: 1,
            line: 5,
            end: 2,
        },
    ];
    let at = |file, line| pathcraft_oracle::SnapshotAt { file, line };
    assert_eq!(sim::snapshot_at(&steps, 0), at(0, 0));
    assert_eq!(sim::snapshot_at(&steps, 1), at(0, 7));
    assert_eq!(sim::snapshot_at(&steps, 2), at(1, 5));
}

/// Heights, grid and blame tags, bit for bit.
fn same_stock(a: &Heightmap, b: &Heightmap) -> bool {
    let bits = |h: &Heightmap| h.heights().iter().map(|x| x.to_bits()).collect::<Vec<_>>();
    let blame = |h: &Heightmap| {
        (0..h.grid.ny)
            .flat_map(|j| (0..h.grid.nx).map(move |i| (i, j)))
            .map(|(i, j)| h.cell(i, j).map(|c| c.1))
            .collect::<Vec<_>>()
    };
    a.grid == b.grid
        && a.bottom() == b.bottom()
        && a.coarsened == b.coarsened
        && bits(a) == bits(b)
        && blame(a) == blame(b)
}

/// The stocks of one pass are, for every step asked, the oracle's final stock of the program cut
/// off after that step's line (what `sim.stock` computed per request before the oracle had
/// snapshots), on corpus programs: two files (05), a pocket with helical entries and arcs (07),
/// and the LinuxCNC dialect (16).
#[test]
fn one_pass_stocks_equal_the_cut_off_programs() {
    for name in ["05-two-tools", "07-pocket-rect", "16-linuxcnc-plate"] {
        let mut ctx = crate::corpus_tests::ctx();
        let job = format!("corpus/{name}/job.json");
        call(&mut ctx, json!({ "path": job, "include_path": false })).unwrap();
        let s = ctx.session.simulations.values().next().cloned().unwrap();
        let t = sim::timeline(&s, 0.01, 1_000_000).unwrap();
        let n = t.steps.len();
        // The start, the first step, a third of the way, the last step of each file and the
        // first of the next, the step before the end, and the end.
        let mut ks = vec![0, 1, n / 3, n - 1, n];
        for w in t.steps.windows(2) {
            if w[0].file != w[1].file {
                let i = t.steps.iter().position(|x| x == &w[1]).unwrap();
                ks.extend([i, i + 1]);
            }
        }
        if name == "16-linuxcnc-plate" {
            ks = vec![0, n / 3, n - 1, n];
        }
        let stocks = sim::stocks_after(&s, &t.steps, &ks, &crate::Cancel::never()).unwrap();
        for (&k, got) in ks.iter().zip(&stocks) {
            let want = if k == n {
                s.final_stock.as_deref().cloned()
            } else {
                let at = sim::snapshot_at(&t.steps, k);
                let prefix = pathcraft_oracle::prefix_files(&s.files, at);
                pathcraft_oracle::verify_sequence_with_stock(&prefix, &s.input).1
            };
            let (got, want) = (got.as_ref().unwrap(), want.unwrap());
            assert!(same_stock(got, &want), "{name}: step {k} of {n}");
        }
    }
}

/// `at_many` returns, in one call, the bytes single calls return; the order asked is kept,
/// repeats and the last step included.
#[test]
fn a_batch_equals_single_requests() {
    let (mut ctx, _) = block_ctx(&[]);
    let v = call(&mut ctx, json!({ "path": JOB, "include_path": false })).unwrap();
    let steps = v["value"]["steps"].as_u64().unwrap() as usize;
    // The block's 2.8 M-cell grid: 22 snapshots fit the oracle's 64 M cells.
    assert_eq!(v["value"]["max_stocks"], json!(22));
    assert!(v["value"].get("stocks").is_none());
    let ks = [steps / 2, 3, steps, 0, 3, steps - 1];
    let batch = call(
        &mut ctx,
        json!({ "path": JOB, "include_path": false, "at": ks[0], "at_many": &ks[1..] }),
    )
    .unwrap();
    let single = |ctx: &mut crate::Ctx, k: usize| {
        call(ctx, json!({ "path": JOB, "include_path": false, "at": k })).unwrap()["value"].clone()
    };
    let first = single(&mut ctx, ks[0]);
    for key in ["at", "file", "line", "stock", "steps", "pass", "files"] {
        assert_eq!(batch["value"][key], first[key], "{key}");
    }
    let stocks = batch["value"]["stocks"].as_array().unwrap();
    assert_eq!(stocks.len(), ks.len() - 1);
    for (&k, got) in ks[1..].iter().zip(stocks) {
        let want = single(&mut ctx, k);
        assert_eq!(got["at"], json!(k));
        for key in ["file", "line", "stock"] {
            assert_eq!(got.get(key), want.get(key), "step {k}: {key}");
        }
    }
    // Same request, same bytes, in this session and in a fresh one.
    let p = json!({ "path": JOB, "include_path": false, "at": 5, "at_many": [9, 20, steps] });
    let a = serde_json::to_string(&call(&mut ctx, p.clone()).unwrap()["value"]).unwrap();
    let (mut other, _) = block_ctx(&[]);
    let b = serde_json::to_string(&call(&mut other, p).unwrap()["value"]).unwrap();
    assert_eq!(a, b);
}

/// More stocks than the oracle's cap or the command's, or a step past the end, is an error at
/// its place, never a shorter list.
#[test]
fn batches_stay_within_the_caps() {
    let (mut ctx, _) = block_ctx(&[]);
    let max = |ctx: &mut crate::Ctx, stride: u32| {
        let p =
            json!({ "path": JOB, "include_path": false, "stride": stride, "max_cells": 4_000_000 });
        call(ctx, p).unwrap()["value"]["max_stocks"]
            .as_u64()
            .unwrap() as usize
    };
    // The cap is the oracle's cells (2.8 M), whatever the stride returned.
    assert_eq!(max(&mut ctx, 1), 22);
    assert_eq!(max(&mut ctx, 4), 22);
    let p =
        |n: usize| json!({ "path": JOB, "include_path": false, "at": 0, "at_many": vec![1; n] });
    call(&mut ctx, p(21)).unwrap();
    for (params, pointer) in [
        (p(22), "/at_many"),
        (p(255), "/at_many"),
        (p(256), "/at_many"),
        (
            json!({ "path": JOB, "include_path": false, "at_many": [1, 1_000_000] }),
            "/at_many/1",
        ),
    ] {
        let e = call(&mut ctx, params.clone()).unwrap_err();
        assert_eq!(e.code, "invalid_params");
        let at = serde_json::to_value(&e.location).unwrap();
        assert_eq!(at["pointer"], json!(pointer), "{e:?}");
    }
    let e = call(&mut ctx, p(22)).unwrap_err();
    assert!(e.message.contains("allows 22"), "{}", e.message);
    let e = call(&mut ctx, json!({ "path": JOB, "at_many": "all" })).unwrap_err();
    assert_eq!(e.code, "invalid_params");
    // The oracle's own cap, past the engine's check: an error, never fewer stocks.
    let s = ctx.session.simulations.values().next().cloned().unwrap();
    let t = sim::timeline(&s, 0.01, 1_000_000).unwrap();
    let e = sim::stocks_after(
        &s,
        &t.steps,
        &(0..30).collect::<Vec<_>>(),
        &crate::Cancel::never(),
    )
    .unwrap_err();
    assert_eq!(e.code, "invalid_params");
    assert!(e.message.contains("invalid_input"), "{}", e.message);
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

/// The sum of a timeline's segment and rest times, s.
fn seconds_of(path: &Value) -> f64 {
    let moves: f64 = f32s(&path["seconds_f32"])
        .iter()
        .map(|&s| f64::from(s))
        .sum();
    let rests: f64 = path["waits"]
        .as_array()
        .unwrap()
        .iter()
        .map(|w| w["seconds"].as_f64().unwrap())
        .sum();
    moves + rests
}

/// M2e.3: playback's times are the cycle-time estimate's, so the simulation runs as long as the
/// Verify tab says: every segment's and rest's time add up to `job.run`'s `cycle_time`.
#[test]
fn playback_times_add_up_to_the_cycle_time_estimate() {
    let (mut ctx, _) = block_ctx(&[]);
    let run = Registry::new()
        .invoke(&mut ctx, "job.run", json!({ "path": JOB }))
        .unwrap();
    let total = run["value"]["cycle_time"]["total_s"].as_f64().unwrap();
    assert!(total > 10.0, "{total}");
    let v = call(&mut ctx, json!({ "path": JOB, "at": 0 })).unwrap();
    assert!(!has_code(&v, "playback_by_feed"), "{}", v["diagnostics"]);
    let path = &v["value"]["path"];
    assert_eq!(path["timing"]["model"], json!("estimate"));
    assert!(path["timing"].get("reason").is_none());
    let seconds = f32s(&path["seconds_f32"]);
    assert_eq!(seconds.len() as u64, path["segments"].as_u64().unwrap());
    assert!(seconds.iter().all(|s| s.is_finite() && *s >= 0.0));
    // A jump to the next file's start is not a move: it takes no time.
    let classes = base64::decode(path["classes_u8"].as_str().unwrap()).unwrap();
    for (c, s) in classes.iter().zip(&seconds) {
        if *c == sim::seg::JUMP {
            assert_eq!(*s, 0.0);
        }
    }
    let sum = seconds_of(path);
    assert!((sum - total).abs() < 2e-3, "{sum} {total}");
    assert!((path["timing"]["total_s"].as_f64().unwrap() - total).abs() < 2e-3);
    // Stocks alone come without a path, so without times.
    let v = call(
        &mut ctx,
        json!({ "path": JOB, "at": 1, "include_path": false }),
    )
    .unwrap();
    assert!(v["value"].get("path").is_none());
}

/// A simulation of the block job with `text` as its one file.
fn block_sim_with(text: &str) -> sim::Simulation {
    let (mut ctx, _) = block_ctx(&[]);
    call(&mut ctx, json!({ "path": JOB, "include_path": false })).unwrap();
    let mut s = ctx.session.simulations.values().next().cloned().unwrap();
    s.files = vec![pathcraft_oracle::ProgramFile {
        name: "T1".into(),
        text: text.as_bytes().to_vec(),
        tool: Some(1),
    }]
    .into();
    s.line_moves = Default::default();
    s
}

const PRE: &str = "G21\nG17 G90 G91.1 G94\nG54\nM3 S18000\n";

/// M2e.3: each move's estimated time is spread over its segments by their length (the chords of
/// an arc, all of one length here, take equal shares); a dwell is a rest where the tool is,
/// before the first move too; the whole is the estimate's total.
#[test]
fn a_move_s_time_is_spread_over_its_chords_and_dwells_rest() {
    let text = format!(
        "{PRE}G4 P1.5\nG0 X10 Y10\nG1 Z-1 F300\nG2 X20 Y10 I5 J0 F600\nG4 P0.5\nG0 Z5\nM30\n"
    );
    let s = block_sim_with(&text);
    let t = sim::timed_timeline(&s, 0.01, 1_000_000).unwrap();
    assert_eq!(t.timing, Some(sim::Timing::Estimate));
    assert_eq!(t.seconds.len(), t.classes.len());
    // The estimate of the same events, event by event.
    let profile = pathcraft_gcode::Profile {
        strict: true,
        ..s.input.dialect.clone()
    };
    let events = pathcraft_gcode::read(
        text.as_bytes(),
        &profile,
        &sim::reader_machine(&s.input),
        &pathcraft_gcode::Limits::default(),
    )
    .unwrap()
    .events;
    let (estimate, times) =
        crate::cycle_time::estimate_events(&[("T1", &events[..])], &s.limits).unwrap();
    let of = |pred: fn(&pathcraft_gcode::EventKind) -> bool| {
        let i = events.iter().position(|e| pred(&e.kind)).unwrap();
        times[0][i]
    };
    let arc_time = of(|k| matches!(k, pathcraft_gcode::EventKind::Arc { .. }));
    let plunge_time = of(|k| matches!(k, pathcraft_gcode::EventKind::Linear { .. }));
    // Steps: the rapid, the plunge, the arc, the rapid up.
    assert_eq!(t.steps.len(), 4);
    let plunge = &t.seconds[t.steps[0].end..t.steps[1].end];
    assert_eq!(plunge, [plunge_time]);
    let arc = &t.seconds[t.steps[1].end..t.steps[2].end];
    assert!(arc.len() > 10, "{}", arc.len());
    let sum: f64 = arc.iter().sum();
    assert!((sum - arc_time).abs() < 1e-9, "{sum} {arc_time}");
    let share = arc_time / arc.len() as f64;
    assert!(arc.iter().all(|s| (s - share).abs() < 1e-9), "{arc:?}");
    // The dwells rest at the program start and where the arc ends.
    assert_eq!(t.waits, [(0, 1.5), (t.steps[2].end, 0.5)]);
    assert!((t.total_seconds() - estimate.total_s).abs() < 1e-3);
    let whole = crate::cycle_time::estimate_files(&s.files, &s.input, &s.limits, &[]).unwrap();
    assert!((t.total_seconds() - whole.total_s).abs() < 1e-3);
}

/// M2e.3: where there is no estimate (here G95, feed per revolution), a move takes its length
/// over its programmed feed (G95: per revolution at the spindle's speed; G93: 1/F minutes), a
/// rapid its length at the machine's rapid estimate, a dwell its seconds, and the result says so.
#[test]
fn without_an_estimate_playback_runs_by_length_over_feed() {
    let text = format!(
        "{PRE}G0 X10 Y10\nG95\nG1 X40 F0.1\nG94\nG4 P2\nG93\nG1 X50 F12\nG94\nG1 Y40 F600\nM30\n"
    );
    let mut s = block_sim_with(&text);
    std::sync::Arc::make_mut(&mut s.input).dialect.g95 = true;
    let t = sim::timed_timeline(&s, 0.01, 1_000_000).unwrap();
    let Some(sim::Timing::Feed {
        rapid_mm_min,
        reason,
    }) = &t.timing
    else {
        panic!("{:?}", t.timing);
    };
    assert_eq!(*rapid_mm_min, s.limits.rapid);
    assert!(
        reason.contains("G95") && reason.contains("T1 line 7"),
        "{reason}"
    );
    let start = t.points[0].p;
    let rapid = ((start.x - 10.0) * (start.x - 10.0) + (start.y - 10.0) * (start.y - 10.0)).sqrt()
        / (rapid_mm_min / 60.0);
    // 30 mm at 0.1 mm × 18 000 rev/min = 30 mm/s; 1/12 min; 30 mm at 10 mm/s.
    let want = [rapid, 1.0, 5.0, 3.0];
    assert_eq!(t.seconds.len(), 4);
    for (got, want) in t.seconds.iter().zip(want) {
        assert!((got - want).abs() < 1e-9, "{:?} {want:?}", t.seconds);
    }
    assert_eq!(t.waits, [(2, 2.0)]);
    // Without the machine's limits there is no estimate either.
    let mut s = block_sim_with(&format!("{PRE}G0 X10 Y10\nG1 X40 F600\nM30\n"));
    s.limits.axes[0] = None;
    let t = sim::timed_timeline(&s, 0.01, 1_000_000).unwrap();
    assert!(
        matches!(&t.timing, Some(sim::Timing::Feed { reason, .. }) if reason.contains("axis X"))
    );
    assert!((t.seconds[1] - 3.0).abs() < 1e-9, "{:?}", t.seconds);
    // The command says so: the model, the rapid speed, why, and a note.
    let (mut ctx, _) = block_ctx(&[]);
    call(&mut ctx, json!({ "path": JOB, "include_path": false })).unwrap();
    for sim in ctx.session.simulations.values_mut() {
        sim.limits.axes[2] = None;
    }
    let v = call(&mut ctx, json!({ "path": JOB, "at": 0 })).unwrap();
    assert!(has_code(&v, "playback_by_feed"), "{}", v["diagnostics"]);
    let timing = &v["value"]["path"]["timing"];
    assert_eq!(timing["model"], json!("feed"));
    assert_eq!(timing["rapid_mm_min"], json!(s.limits.rapid));
    assert!(
        timing["reason"].as_str().unwrap().contains("axis Z"),
        "{timing}"
    );
    assert!((seconds_of(&v["value"]["path"]) - timing["total_s"].as_f64().unwrap()).abs() < 2e-3);
}

/// M2l.9: `sim.stock`'s tools carry the cutter's half outline, as the tool's shape functions
/// give it: the block job's flat end mill is its flat end and its side up to the flute length.
#[test]
fn the_tools_carry_their_profile() {
    let (mut ctx, _) = block_ctx(&[]);
    let v = call(&mut ctx, json!({ "path": JOB, "include_path": false })).unwrap();
    let tool = &v["value"]["tools"][0];
    let flute = tool["flute_length"].as_f64().unwrap();
    assert_eq!(
        tool["profile"],
        json!([[0.0, 0.0], [3.0, 0.0], [3.0, flute]]),
        "{tool}"
    );
    // Every cutter kind has an outline from the axis at the tip to the top.
    for cutter in [
        pathcraft_tool::Cutter::Ball { d: 6.0 },
        pathcraft_tool::Cutter::Bull { d: 6.0, r: 1.0 },
        pathcraft_tool::Cutter::Vbit {
            d: 6.0,
            angle: 60.0,
            tip_d: 0.2,
        },
    ] {
        let o = pathcraft_tool::outline::outline(&cutter, 3.0, 15.0).unwrap();
        assert_eq!(o.points.first(), Some(&[0.0, 0.0]));
        assert_eq!(o.points.last(), Some(&[3.0, 15.0]));
        for p in &o.points {
            let r = cutter.radius_at(p[1]).unwrap();
            assert!(p[0] <= r + 1e-9, "{cutter:?}: {p:?} outside radius_at {r}");
        }
    }
}

/// M2l.8: the path carries each segment's move class from the post's line map: rapids are
/// rapids, feeds take the class of the operation's move that wrote their line, and the classes
/// are the preview's own (the same program draws the same kinds of move).
#[test]
fn the_path_carries_the_move_class_of_each_line() {
    use crate::preview::MoveClass;
    let (mut ctx, _) = block_ctx(&[]);
    Registry::new()
        .invoke(&mut ctx, "job.run", json!({ "path": JOB }))
        .unwrap();
    let v = call(&mut ctx, json!({ "path": JOB })).unwrap();
    let path = &v["value"]["path"];
    let segments = path["segments"].as_u64().unwrap() as usize;
    let classes = base64::decode(path["classes_u8"].as_str().unwrap()).unwrap();
    let moves = base64::decode(path["moves_u8"].as_str().unwrap()).unwrap();
    assert_eq!(moves.len(), segments);
    for (c, m) in classes.iter().zip(&moves) {
        let rapid = c & !sim::ARC_FLAG == sim::seg::RAPID;
        assert_eq!(rapid, *m == MoveClass::Rapid.id(), "{c} {m}");
    }
    let program = ctx.session.programs.values().next().unwrap();
    let preview = crate::preview::segments(
        program,
        pathcraft_geom::Pose::new(
            pathcraft_geom::Vec3::new(0.0, 0.0, 5.0),
            pathcraft_geom::UnitVec3::Z,
        ),
        0.01,
        1 << 24,
    )
    .map(|s| s.classes)
    .unwrap_or_default();
    let kinds = |bytes: &[u8]| -> std::collections::BTreeSet<u8> {
        bytes.iter().map(|b| b & !sim::ARC_FLAG).collect()
    };
    let path_kinds = kinds(&moves);
    assert!(
        path_kinds.is_subset(&kinds(&preview)),
        "{path_kinds:?} {:?}",
        kinds(&preview)
    );
    // More than rapids and cuts: the block's entries or plunges are told apart.
    assert!(path_kinds.len() > 2, "{path_kinds:?}");
    assert!(path_kinds.contains(&MoveClass::Cut.id()));
}

/// M2l.8: a line takes the class of the item that wrote it; lines no moving item wrote, and
/// entries past the file's end, are left out, never a panic.
#[test]
fn line_moves_follow_the_post_s_line_map() {
    use crate::preview::MoveClass;
    use pathcraft_ir::Block;
    use pathcraft_ir::FeedClass;
    use pathcraft_ir::Item;
    use pathcraft_ir::Move;
    use pathcraft_ir::MoveKind;
    use pathcraft_ir::Shape;
    use pathcraft_post::ItemLines;
    let items = vec![
        Item::Comment("x".into()),
        Item::Move(Move {
            kind: MoveKind::Feed {
                class: FeedClass::Plunge,
                f: 100.0,
            },
            shape: Shape::Line,
            to: pathcraft_geom::Pose::new(
                pathcraft_geom::Vec3::new(0.0, 0.0, 5.0),
                pathcraft_geom::UnitVec3::Z,
            ),
            hint: vec![],
        }),
    ];
    let program = pathcraft_ir::Program {
        setup: "s".into(),
        blocks: vec![Block {
            source: pathcraft_ir::OpRef {
                op_id: "op".into(),
                region: None,
            },
            axis_mode: pathcraft_ir::AxisMode::Fixed,
            items,
        }],
    };
    let file = pathcraft_oracle::ProgramFile {
        name: "T1".into(),
        text: b"G21\n(x)\nG1 Z-1 F100\nM30\n".to_vec(),
        tool: Some(1),
    };
    let at = |item, first, count| ItemLines {
        block: 0,
        item,
        file: 0,
        first,
        count,
    };
    let lines = [
        at(0, 2, 1),
        at(1, 3, 1),
        at(1, 4, 99),
        at(1, 0, 1),
        at(7, 1, 1),
    ];
    let bad_file = ItemLines {
        file: 5,
        ..at(1, 1, 1)
    };
    let mut all = lines.to_vec();
    all.push(bad_file);
    let m = sim::line_moves(&program, &all, &[file]);
    let plunge = MoveClass::Plunge.id();
    assert_eq!(m.len(), 1);
    assert_eq!(m[0][..4], [sim::NO_MOVE, sim::NO_MOVE, plunge, plunge]);
}

/// M2l.10: a laser setup plays back on its uncut stock: the oracle's laser checks keep no stock
/// model, so every step's stock is the stock box at its top, with the program's path; and
/// `sim.advance` serves the same stock, whole or with nothing changed.
#[test]
fn a_laser_setup_plays_on_its_uncut_stock() {
    let mut ctx = crate::corpus_tests::ctx();
    let job = "corpus/35-laser-tag/job.json";
    let v = call(&mut ctx, json!({ "path": job })).unwrap();
    let value = &v["value"];
    let steps = value["steps"].as_u64().unwrap() as usize;
    assert!(steps > 10, "{steps}");
    assert!(value["path"]["segments"].as_u64().unwrap() as usize >= steps);
    let top = value["stock"]["top"].as_f64().unwrap() as f32;
    let heights = f32s(&value["stock"]["heights_f32"]);
    let material = value["stock"]["material_cells"].as_u64().unwrap() as usize;
    assert!(material > 1000, "{material}");
    assert_eq!(heights.iter().filter(|&&h| h == top).count(), material);
    // Half way, the same stock.
    let half = call(
        &mut ctx,
        json!({ "path": job, "at": steps / 2, "include_path": false }),
    )
    .unwrap();
    assert_eq!(
        half["value"]["stock"]["heights_f32"],
        value["stock"]["heights_f32"]
    );

    let advance = |ctx: &mut crate::Ctx, params: Value| {
        Registry::new().invoke(ctx, "sim.advance", params).unwrap()["value"].clone()
    };
    let whole = advance(&mut ctx, json!({ "path": job, "to": steps }));
    assert_eq!(whole["full"], json!(true));
    assert_eq!(whole["at"], json!(steps));
    assert_eq!(whole["heights_f32"], value["stock"]["heights_f32"]);
    assert!(whole["line"].as_u64().is_some());
    let none = advance(&mut ctx, json!({ "path": job, "from": 0, "to": steps }));
    assert_eq!(none["full"], json!(false));
    assert_eq!(none["rect"]["nx"], json!(0));
    let e = Registry::new()
        .invoke(
            &mut ctx,
            "sim.advance",
            json!({ "path": job, "to": steps + 1 }),
        )
        .unwrap_err();
    assert_eq!(e.code, "invalid_params");
}

/// M2l.10 with M2l.8: a laser setup's path carries the preview's move classes, so playback
/// draws its burns as the preview does. Each segment is checked against the posted G-code read
/// independently: a feed on a line where the beam is armed (`M3`/`M4`, not `M5`) at a power
/// above 0 (the modal `S`) is a cut (the burn colour), any other feed a link, a rapid a rapid;
/// one misclassed segment fails.
#[test]
fn a_laser_setup_s_burns_are_drawn_as_cuts() {
    use crate::preview::MoveClass;
    let mut ctx = crate::corpus_tests::ctx();
    let job = "corpus/35-laser-tag/job.json";
    let v = call(&mut ctx, json!({ "path": job, "include_path": true })).unwrap();
    let path = &v["value"]["path"];
    let classes = base64::decode(path["classes_u8"].as_str().unwrap()).unwrap();
    let moves = base64::decode(path["moves_u8"].as_str().unwrap()).unwrap();
    let ends = u32s(&path["step_ends_u32"]);
    let files = u32s(&path["step_files_u32"]);
    let lines = u32s(&path["step_lines_u32"]);
    assert_eq!(moves.len(), classes.len());
    // The beam at each line of each posted file: armed and above 0, from the modal words.
    let sim = ctx.session.simulations.values().next().unwrap();
    let burning: Vec<Vec<bool>> = sim
        .files
        .iter()
        .map(|f| {
            let (mut armed, mut power) = (false, 0.0f64);
            String::from_utf8_lossy(&f.text)
                .lines()
                .map(|line| {
                    let code = line
                        .split('(')
                        .next()
                        .unwrap_or("")
                        .split(';')
                        .next()
                        .unwrap();
                    let words: Vec<&str> = code.split_whitespace().collect();
                    for w in &words {
                        match *w {
                            "M3" | "M03" | "M4" | "M04" => armed = true,
                            "M5" | "M05" => armed = false,
                            _ => {}
                        }
                        if let Some(v) = w.strip_prefix('S') {
                            power = v.parse().unwrap();
                        }
                    }
                    armed && power > 0.0
                })
                .collect()
        })
        .collect();
    let (mut cuts, mut links) = (0, 0);
    let mut step = 0;
    for (i, (c, m)) in classes.iter().zip(&moves).enumerate() {
        while ends[step] as usize <= i {
            step += 1;
        }
        let (file, line) = (files[step] as usize, lines[step] as usize);
        let want = match c & !sim::ARC_FLAG {
            sim::seg::RAPID => MoveClass::Rapid.id(),
            sim::seg::FEED if burning[file][line - 1] => {
                cuts += 1;
                MoveClass::Cut.id()
            }
            sim::seg::FEED => {
                links += 1;
                MoveClass::Link.id()
            }
            _ => sim::NO_MOVE,
        };
        assert_eq!(*m, want, "segment {i}, file {file} line {line}");
    }
    // Both kinds occur, so the check above tells them apart.
    assert!(
        cuts > 10 && links > 0,
        "{cuts} burns, {links} beam-off feeds"
    );
}

/// M2l.10: a laser setup that burns onto a 3D part plays on that part's surface, not on the
/// stock box's top: example 37's burns lie on the dome, and the stock under each one is no
/// higher than the burn.
#[test]
fn a_laser_setup_onto_a_part_plays_on_its_surface() {
    let mut ctx = crate::corpus_tests::ctx();
    let job = "corpus/37-laser-dome/job.json";
    let v = call(
        &mut ctx,
        json!({ "path": job, "stride": 1, "max_cells": 4_000_000 }),
    )
    .unwrap_or_else(|e| panic!("{e}"));
    let value = &v["value"];
    let stock = &value["stock"];
    let (nx, ny) = (
        stock["nx"].as_u64().unwrap() as usize,
        stock["ny"].as_u64().unwrap() as usize,
    );
    let cell = stock["cell_mm"].as_f64().unwrap();
    let origin = [
        stock["origin"][0].as_f64().unwrap(),
        stock["origin"][1].as_f64().unwrap(),
    ];
    let top = stock["top"].as_f64().unwrap() as f32;
    let heights = f32s(&stock["heights_f32"]);
    // The dome: not the box's flat top.
    let low = heights.iter().copied().fold(f32::INFINITY, f32::min);
    let high = heights.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    assert!(high <= top);
    assert!(high - low > 5.0, "{low} {high} (top {top})");
    let points = f32s(&value["path"]["points_f32"]);
    let classes = base64::decode(value["path"]["classes_u8"].as_str().unwrap()).unwrap();
    let mut worst = f64::NEG_INFINITY;
    for (i, c) in classes.iter().enumerate() {
        if c & !sim::ARC_FLAG != sim::seg::FEED {
            continue;
        }
        let p = &points[(i + 1) * 6..(i + 1) * 6 + 3];
        let at = |k: usize, o: f64| ((f64::from(p[k]) - o) / cell).round();
        let (ci, cj) = (at(0, origin[0]), at(1, origin[1]));
        if ci < 0.0 || cj < 0.0 || ci as usize >= nx || cj as usize >= ny {
            continue;
        }
        let h = f64::from(heights[cj as usize * nx + ci as usize]);
        worst = worst.max(h - f64::from(p[2]));
    }
    // A burn lies on the surface, or below it by the circle's lowered focus on its second pass
    // (the job's `focus_step`), within a cell.
    let job_text = std::fs::read_to_string(crate::corpus_tests::root().join(job)).unwrap();
    let job_value: Value = serde_json::from_str(&job_text).unwrap();
    let step = job_value["setups"][0]["operations"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|op| op["kind"]["laser_line"]["focus_step"].as_f64())
        .fold(0.0, f64::max);
    assert!(worst.is_finite());
    assert!(
        worst <= step + cell,
        "the stock stands {worst} mm above a burn (focus step {step}, cell {cell})"
    );
}
