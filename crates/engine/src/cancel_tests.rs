//! Cancellation (M2e.9, `geom::cancel`): a command whose token is set stops at its next
//! checkpoint with `cancelled`, changes nothing in the session and writes nothing; a token that
//! is never set changes no result. The oracle checks the same token in its verification, stock
//! snapshots and playback (docs/oracle.md §2 step 3): a cancel there is never a report, keeps no
//! judged run (`engine::reuse`), and the retry returns what an uncancelled run returns.
//! `checkpoint_gaps` (ignored; run it in a release build) times the gaps between checkpoints on
//! the corpus, which bound how long a cancel takes.

use super::*;
use crate::corpus_tests::ctx;
use crate::tests::MemHost;
use crate::tests::block_ctx;
use crate::verified::probe;
use serde_json::json;
use std::sync::Arc;
use std::sync::Mutex;

const BLOCK: &str = "corpus/block/job.json";

fn call(ctx: &mut Ctx, id: &str, params: &Value) -> Result<Value, CommandError> {
    Registry::new().invoke(ctx, id, params.clone())
}

/// A command's result with a token that records where each of its checkpoints is (the source
/// file, `/` separated), in order.
fn probed(ctx: &mut Ctx, id: &str, params: &Value) -> (Result<Value, CommandError>, Vec<String>) {
    let seen: Arc<Mutex<Vec<String>>> = Arc::default();
    let s = Arc::clone(&seen);
    ctx.cancel = Cancel::with_probe(Arc::new(move |at| {
        if let Ok(mut v) = s.lock() {
            v.push(at.file().replace('\\', "/"));
        }
    }));
    let r = call(ctx, id, params);
    ctx.cancel = Cancel::never();
    let seen = seen.lock().unwrap().clone();
    (r, seen)
}

fn in_oracle(file: &str) -> bool {
    file.contains("oracle/src/")
}

/// The checkpoints numbered `from..to` that are the oracle's.
fn oracle_checkpoints(seen: &[String], from: usize, to: usize) -> Vec<u64> {
    (from..to)
        .filter(|&i| seen.get(i).is_some_and(|f| in_oracle(f)))
        .map(|i| i as u64)
        .collect()
}

/// The first, the last and about `n` evenly spread between them.
fn spread(ks: &[u64], n: usize) -> Vec<u64> {
    let step = (ks.len() / n.max(1)).max(1);
    let mut picks: Vec<u64> = ks.iter().step_by(step).copied().collect();
    picks.extend(ks.last());
    picks.dedup();
    picks
}

/// Stops `id` at checkpoint `k` on a fresh block context: it returns `cancelled` at exactly
/// that checkpoint (none passed after it), the session is as before, nothing is written and
/// `reports` oracle runs ended in a report (0 when `k` is in the verification: a cancelled one is
/// none). Returns the context for the retry.
fn cancelled_at(id: &str, params: &Value, k: u64, reports: usize) -> (Ctx, MemHost) {
    let (mut c, host) = block_ctx(&[]);
    let files = host.0.borrow().len();
    let before = session_state(&c);
    let judged = probe::count();
    c.cancel = Cancel::after(k);
    let e = call(&mut c, id, params).unwrap_err();
    assert_eq!(e.code, code::CANCELLED, "{id} at checkpoint {k}");
    assert_eq!(
        c.cancel.checks(),
        k + 1,
        "{id}: it went on after checkpoint {k}"
    );
    assert_eq!(session_state(&c), before, "{id} at checkpoint {k}");
    assert_eq!(
        host.0.borrow().len(),
        files,
        "{id} at {k}: a file was written"
    );
    assert_eq!(
        probe::count(),
        judged + reports,
        "{id} at {k}: a cancelled verification is no report"
    );
    c.cancel = Cancel::new();
    (c, host)
}

fn run_job(ctx: &mut Ctx, case: &str) -> Result<Value, CommandError> {
    Registry::new().invoke(
        ctx,
        "job.run",
        json!({ "path": format!("corpus/{case}/job.json") }),
    )
}

/// What a command could leave in the session, as text to compare.
fn session_state(ctx: &Ctx) -> String {
    format!(
        "{:?} {:?} {:?} {:?}",
        ctx.session.programs.keys().collect::<Vec<_>>(),
        ctx.session.program_lines.keys().collect::<Vec<_>>(),
        ctx.session.simulations.keys().collect::<Vec<_>>(),
        ctx.session.parts.keys().collect::<Vec<_>>(),
    )
}

#[test]
fn a_set_token_stops_job_run_at_the_first_checkpoint() {
    let mut c = ctx();
    let token = Cancel::new();
    token.set();
    c.cancel = token.clone();
    let e = run_job(&mut c, "07-pocket-rect").unwrap_err();
    assert_eq!(e.code, code::CANCELLED);
    assert_eq!(token.checks(), 1);
    assert_eq!(session_state(&c), session_state(&ctx()));
}

#[test]
fn a_token_set_at_any_checkpoint_stops_job_run_and_changes_nothing() {
    // How many checkpoints the whole run passes, and which are the oracle's.
    let mut c = ctx();
    let params = json!({ "path": "corpus/15-plate-two-tools/job.json" });
    let (whole, seen) = probed(&mut c, "job.run", &params);
    let whole = whole.unwrap();
    let n = seen.len() as u64;
    assert!(n > 10, "{n} checkpoints");
    let oracle = oracle_checkpoints(&seen, 0, seen.len());
    let generator: Vec<u64> = (0..n).filter(|&k| !in_oracle(&seen[k as usize])).collect();
    let mut stopped = 0;
    // Every checkpoint of the first few, a spread of the generator's and of the oracle's
    // (thousands), the last one included.
    let picks: Vec<u64> = (0..8.min(n))
        .chain(generator.iter().skip(8).step_by(7).copied())
        .chain(spread(&oracle, 12))
        .chain([n - 1])
        .collect();
    for k in picks {
        let mut c = ctx();
        c.session.parts.insert(
            "kept".into(),
            PartGeom::Drawing {
                curves: Vec::new(),
                z: 0.0,
            },
        );
        let before = session_state(&c);
        c.cancel = Cancel::after(k);
        let e = run_job(&mut c, "15-plate-two-tools").unwrap_err();
        assert_eq!(e.code, code::CANCELLED, "at checkpoint {k}");
        assert_eq!(session_state(&c), before, "at checkpoint {k}");
        stopped += 1;
    }
    assert!(stopped > 3);
    // One past the last checkpoint: the run is whole and the same.
    let mut c = ctx();
    c.cancel = Cancel::after(n);
    assert_eq!(run_job(&mut c, "15-plate-two-tools").unwrap(), whole);
}

#[test]
fn an_unset_token_changes_no_result() {
    for case in ["06-profile-plate", "07-pocket-rect", "17-hemisphere-r25"] {
        let mut plain = ctx();
        let a = run_job(&mut plain, case);
        let mut checked = ctx();
        checked.cancel = Cancel::new();
        let b = run_job(&mut checked, case);
        assert!(checked.cancel.checks() > 2, "{case}");
        assert_eq!(
            serde_json::to_string(&a).unwrap(),
            serde_json::to_string(&b).unwrap(),
            "{case}"
        );
        assert_eq!(session_state(&plain), session_state(&checked));
    }
}

/// The strategies check the token inside their loops: a 3D operation of the hemisphere passes
/// many checkpoints, and one set inside it stops the run there.
#[test]
fn the_strategies_check_inside_their_loops() {
    let seen: Arc<Mutex<Vec<String>>> = Arc::default();
    let s = Arc::clone(&seen);
    let mut c = ctx();
    c.cancel = Cancel::with_probe(Arc::new(move |at| {
        if let Ok(mut v) = s.lock() {
            v.push(at.file().replace('\\', "/"));
        }
    }));
    run_job(&mut c, "17-hemisphere-r25").unwrap();
    let files = seen.lock().unwrap().clone();
    let in_strategy = files
        .iter()
        .filter(|f| f.contains("crates/strategy/"))
        .count();
    assert!(
        in_strategy > 10,
        "{in_strategy} checkpoints in the strategy"
    );
    let first = files
        .iter()
        .position(|f| f.contains("crates/strategy/"))
        .unwrap() as u64;
    let mut c = ctx();
    c.cancel = Cancel::after(first + 3);
    let e = run_job(&mut c, "17-hemisphere-r25").unwrap_err();
    assert_eq!(e.code, code::CANCELLED);
    assert_eq!(c.cancel.checks(), first + 4);
}

/// Z-level's material subtraction (its arrangement and the labelling of its faces) and the
/// waterline's contours check the token inside them: on one thread, `toolpath.generate` of the
/// hemisphere's Z-level job and of the waterline of its D53 job (coarse) passes checkpoints there, a cancel
/// at the first, a middle and the last of them stops it at exactly that checkpoint, and the retry
/// returns what the uncancelled run returned.
#[test]
fn the_material_subtraction_and_the_contours_check_the_token() {
    let mut steep = crate::corpus_3d_tests::d53_job();
    steep["setups"][0]["operations"]
        .as_array_mut()
        .unwrap()
        .remove(0);
    // Coarse levels keep the test short.
    steep["setups"][0]["operations"][0]["heights"]["step_down"] = json!(3.0);
    let zlevel = crate::corpus_3d_tests::job_value("17-hemisphere-r25");
    let cases: [(Value, &[&str]); 2] = [
        (zlevel, &["zlevel/material.rs", "geom/src/arrange.rs"]),
        (steep, &["waterline/net.rs"]),
    ];
    for (job, files) in cases {
        let params = json!({ "job": job });
        pathcraft_strategy::par::with_threads(1, || {
            let (plain, seen) = probed(&mut ctx(), "toolpath.generate", &params);
            let plain = plain.unwrap();
            let inside: Vec<u64> = (0..seen.len())
                .filter(|&k| files.iter().any(|f| seen[k].ends_with(f)))
                .map(|k| k as u64)
                .collect();
            assert!(inside.len() > 10, "{files:?}: {}", inside.len());
            let mut c = ctx();
            for k in [
                inside[0],
                inside[inside.len() / 2],
                inside[inside.len() - 1],
            ] {
                c.cancel = Cancel::after(k);
                let e = call(&mut c, "toolpath.generate", &params).unwrap_err();
                assert_eq!(e.code, code::CANCELLED, "{files:?} at checkpoint {k}");
                assert_eq!(c.cancel.checks(), k + 1, "{files:?} at checkpoint {k}");
            }
            c.cancel = Cancel::new();
            let retry = call(&mut c, "toolpath.generate", &params).unwrap();
            assert_eq!(
                serde_json::to_string(&retry).unwrap(),
                serde_json::to_string(&plain).unwrap(),
                "{files:?}"
            );
        })
        .unwrap();
    }
}

/// Set from another thread while the run is in its strategy stage.
#[test]
fn a_token_set_from_another_thread_stops_the_run() {
    let token = Cancel::new();
    let mut c = ctx();
    c.cancel = token.clone();
    let setter = std::thread::spawn({
        let token = token.clone();
        move || {
            // Wait for the run to be under way, then cancel it.
            while token.checks() < 5 {
                std::thread::yield_now();
            }
            token.set();
        }
    });
    let e = run_job(&mut c, "17-hemisphere-r25").unwrap_err();
    setter.join().unwrap();
    assert_eq!(e.code, code::CANCELLED);
    assert!(c.session.simulations.is_empty() && c.session.programs.is_empty());
}

#[test]
fn every_long_command_stops_on_a_set_token() {
    let cases = [
        (
            "job.run",
            json!({ "path": "corpus/07-pocket-rect/job.json" }),
        ),
        (
            "toolpath.generate",
            json!({ "path": "corpus/07-pocket-rect/job.json" }),
        ),
        (
            "sim.render_png",
            json!({ "path": "corpus/07-pocket-rect/job.json", "size": 8 }),
        ),
        (
            "sim.stock",
            json!({ "path": "corpus/07-pocket-rect/job.json", "at": 0 }),
        ),
        (
            "view.scene",
            json!({ "path": "corpus/07-pocket-rect/job.json" }),
        ),
        (
            "part.import",
            json!({ "path": "corpus/17-hemisphere-r25/part.stl" }),
        ),
    ];
    for (id, params) in cases {
        let mut c = ctx();
        c.cancel = Cancel::after(0);
        let e = Registry::new().invoke(&mut c, id, params).unwrap_err();
        assert_eq!(e.code, code::CANCELLED, "{id}");
        assert_eq!(session_state(&c), session_state(&ctx()), "{id}");
    }
}

/// `job.run` cancelled at a spread of the oracle's checkpoints in its verification stops at that
/// checkpoint, writes no file, keeps no program and no judged run: the retry runs the pipeline
/// again and returns and writes what an uncancelled run does, byte for byte.
#[test]
fn a_cancel_in_the_verification_stops_job_run_and_keeps_nothing() {
    let params = json!({ "path": BLOCK, "output": "out.nc" });
    let (mut whole_ctx, whole_host) = block_ctx(&[]);
    let (whole, seen) = probed(&mut whole_ctx, "job.run", &params);
    let whole = serde_json::to_string(&whole.unwrap()).unwrap();
    let written = whole_host.0.borrow().get("out.nc").cloned().unwrap();
    let oracle = oracle_checkpoints(&seen, 0, seen.len());
    assert!(oracle.len() > 50, "{} oracle checkpoints", oracle.len());
    // The oracle's checkpoints come after every generator checkpoint.
    let first = *oracle.first().unwrap() as usize;
    assert!(
        seen[first..]
            .iter()
            .all(|f| !f.contains("crates/strategy/"))
    );
    for k in spread(&oracle, 12) {
        let (mut c, host) = cancelled_at("job.run", &params, k, 0);
        assert_eq!(c.session.runs.pipeline_runs(), 1);
        let judged = probe::count();
        let again = call(&mut c, "job.run", &params).unwrap();
        assert_eq!(c.session.runs.pipeline_runs(), 2, "at {k}: a run was kept");
        assert_eq!(
            probe::count(),
            judged + 1,
            "at {k}: the retry verified again"
        );
        assert_eq!(serde_json::to_string(&again).unwrap(), whole, "at {k}");
        assert_eq!(host.0.borrow().get("out.nc"), Some(&written), "at {k}");
    }
}

/// The same on a corpus job of two tools (one file each, verified as one sequence): a cancel in
/// either file's verification stops the run there, and one past the last checkpoint is whole.
#[test]
fn a_cancel_in_the_verification_of_a_split_job_stops_it() {
    let params = json!({ "path": "corpus/05-two-tools/job.json" });
    let mut c = ctx();
    let (whole, seen) = probed(&mut c, "job.run", &params);
    let whole = serde_json::to_string(&whole.unwrap()).unwrap();
    let oracle = oracle_checkpoints(&seen, 0, seen.len());
    assert!(oracle.len() > 50, "{} oracle checkpoints", oracle.len());
    for k in spread(&oracle, 8) {
        let mut c = ctx();
        c.cancel = Cancel::after(k);
        let e = call(&mut c, "job.run", &params).unwrap_err();
        assert_eq!(e.code, code::CANCELLED, "at {k}");
        assert_eq!(c.cancel.checks(), k + 1, "at {k}");
        assert_eq!(session_state(&c), session_state(&ctx()), "at {k}");
        c.cancel = Cancel::never();
        let again = call(&mut c, "job.run", &params).unwrap();
        assert_eq!(c.session.runs.pipeline_runs(), 2, "at {k}");
        assert_eq!(serde_json::to_string(&again).unwrap(), whole, "at {k}");
    }
    let mut c = ctx();
    c.cancel = Cancel::after(seen.len() as u64);
    let last = call(&mut c, "job.run", &params).unwrap();
    assert_eq!(serde_json::to_string(&last).unwrap(), whole);
}

/// `gcode.verify` and `sim.render_png` verify too: cancelled in the verification they return
/// `cancelled`, and the retry returns what an uncancelled call does.
#[test]
fn a_cancel_in_the_verification_stops_gcode_verify_and_render() {
    let (mut c, host) = block_ctx(&[]);
    call(
        &mut c,
        "job.run",
        &json!({ "path": BLOCK, "output": "out.nc" }),
    )
    .unwrap();
    let program = host.0.borrow().get("out.nc").cloned().unwrap();
    let verify = json!({ "path": BLOCK, "gcode": ["out.nc"] });
    let render = json!({ "path": BLOCK, "size": 32 });
    for (id, params) in [("gcode.verify", &verify), ("sim.render_png", &render)] {
        let (mut fresh, h) = block_ctx(&[]);
        h.0.borrow_mut().insert("out.nc".into(), program.clone());
        let (whole, seen) = probed(&mut fresh, id, params);
        let whole = serde_json::to_string(&whole.unwrap()).unwrap();
        let oracle = oracle_checkpoints(&seen, 0, seen.len());
        assert!(
            oracle.len() > 50,
            "{id}: {} oracle checkpoints",
            oracle.len()
        );
        for k in spread(&oracle, 6) {
            let (mut c, h) = block_ctx(&[]);
            h.0.borrow_mut().insert("out.nc".into(), program.clone());
            let before = session_state(&c);
            c.cancel = Cancel::after(k);
            let e = call(&mut c, id, params).unwrap_err();
            assert_eq!(e.code, code::CANCELLED, "{id} at {k}");
            assert_eq!(c.cancel.checks(), k + 1, "{id} at {k}");
            assert_eq!(session_state(&c), before, "{id} at {k}");
            c.cancel = Cancel::new();
            let again = call(&mut c, id, params).unwrap();
            assert_eq!(serde_json::to_string(&again).unwrap(), whole, "{id} at {k}");
        }
    }
}

/// `sim.stock` on a session without a program runs the pipeline, then the oracle's stock
/// snapshots. A cancel in the verification keeps no run; one in the snapshots keeps the run the
/// oracle finished (`engine::reuse`) but not the simulation, so the session is as before. Either
/// way the retry returns what an uncancelled call does.
#[test]
fn a_cancel_in_the_stock_snapshots_stops_sim_stock_and_keeps_no_simulation() {
    let params = json!({ "path": BLOCK, "at": 1, "at_many": [2, 3], "max_cells": 100_000 });
    let (mut fresh, _) = block_ctx(&[]);
    let (whole, seen) = probed(&mut fresh, "sim.stock", &params);
    let whole = serde_json::to_string(&whole.unwrap()).unwrap();
    // The pipeline's last checkpoint (after the verification) parts the two.
    let parted = seen
        .iter()
        .rposition(|f| f.ends_with("crates/engine/src/pipeline.rs"))
        .unwrap();
    let verification = oracle_checkpoints(&seen, 0, parted);
    let snapshots = oracle_checkpoints(&seen, parted, seen.len());
    assert!(
        verification.len() > 50 && snapshots.len() > 10,
        "{} {}",
        verification.len(),
        snapshots.len()
    );
    for (stage, ks, done) in [
        ("verification", &verification, 0),
        ("snapshots", &snapshots, 1),
    ] {
        for k in spread(ks, 6) {
            let (mut c, _) = cancelled_at("sim.stock", &params, k, done);
            assert!(c.session.simulations.is_empty(), "{stage} at {k}");
            let again = call(&mut c, "sim.stock", &params).unwrap();
            // A finished verification is kept and reused; a cancelled one runs again.
            assert_eq!(
                c.session.runs.pipeline_runs(),
                2 - done as u64,
                "{stage} at {k}"
            );
            assert_eq!(
                serde_json::to_string(&again).unwrap(),
                whole,
                "{stage} at {k}"
            );
        }
    }
}

/// `sim.advance` cancelled while the oracle's player runs the moves returns `cancelled` and
/// leaves its playback where a later call returns what it returns without the cancelled one; a
/// simulation it made for the call is not kept.
#[test]
fn a_cancel_in_playback_stops_sim_advance() {
    let (mut c, _) = block_ctx(&[]);
    call(&mut c, "job.run", &json!({ "path": BLOCK })).unwrap();
    let first = call(&mut c, "sim.advance", &json!({ "path": BLOCK, "to": 0 })).unwrap();
    let steps = first["value"]["steps"].as_u64().unwrap();
    assert!(steps > 4, "{steps} steps");
    let mid = steps / 2;
    let to_end = json!({ "path": BLOCK, "from": 0, "to": steps, "max_cells": 100_000 });
    let from_mid = json!({ "path": BLOCK, "from": mid, "to": steps, "max_cells": 100_000 });
    let at_mid = json!({ "path": BLOCK, "to": mid, "max_cells": 100_000 });
    // What a session that never cancelled returns, after a `job.run` or not (then with a note
    // that it simulated).
    let want = |params: &Value, run_first: bool| {
        let (mut c, _) = block_ctx(&[]);
        if run_first {
            call(&mut c, "job.run", &json!({ "path": BLOCK })).unwrap();
        }
        serde_json::to_string(&call(&mut c, "sim.advance", params).unwrap()).unwrap()
    };
    let want_end = want(&to_end, true);
    let (want_mid, want_at_mid) = (want(&from_mid, true), want(&at_mid, true));
    let (_, seen) = probed(&mut c, "sim.advance", &to_end);
    let player = oracle_checkpoints(&seen, 0, seen.len());
    assert!(player.len() > 10, "{} player checkpoints", player.len());
    for k in spread(&player, 6) {
        let (mut c, _) = block_ctx(&[]);
        call(&mut c, "job.run", &json!({ "path": BLOCK })).unwrap();
        // Part of the way first, so the player is not at the start.
        call(&mut c, "sim.advance", &at_mid).unwrap();
        c.cancel = Cancel::after(k);
        let e = call(&mut c, "sim.advance", &to_end).unwrap_err();
        assert_eq!(e.code, code::CANCELLED, "at {k}");
        assert_eq!(c.session.simulations.len(), 1, "at {k}");
        c.cancel = Cancel::new();
        let a = call(&mut c, "sim.advance", &from_mid).unwrap();
        assert_eq!(serde_json::to_string(&a).unwrap(), want_mid, "at {k}");
        let b = call(&mut c, "sim.advance", &at_mid).unwrap();
        assert_eq!(serde_json::to_string(&b).unwrap(), want_at_mid, "at {k}");
        let d = call(&mut c, "sim.advance", &to_end).unwrap();
        assert_eq!(serde_json::to_string(&d).unwrap(), want_end, "at {k}");
    }
    // Without a program in the session: the simulation made for the call goes with the cancel.
    let (mut fresh, _) = block_ctx(&[]);
    let (_, seen) = probed(&mut fresh, "sim.advance", &to_end);
    let parted = seen
        .iter()
        .rposition(|f| f.ends_with("crates/engine/src/pipeline.rs"))
        .unwrap();
    let player = oracle_checkpoints(&seen, parted, seen.len());
    let k = player[player.len() / 2];
    let (mut c, _) = cancelled_at("sim.advance", &to_end, k, 1);
    assert!(c.session.simulations.is_empty());
    let again = call(&mut c, "sim.advance", &to_end).unwrap();
    assert_eq!(serde_json::to_string(&again).unwrap(), want(&to_end, false));
}

#[cfg(feature = "step")]
#[test]
fn a_step_import_stops_inside_the_tessellation() {
    let bytes = pathcraft_import::step::sphere_file(20.0).into_bytes();
    let mut c = crate::tests::ctx_with(&[("s.step", bytes)]);
    c.cancel = Cancel::new();
    let whole = Registry::new()
        .invoke(&mut c, "part.import", json!({ "path": "s.step" }))
        .unwrap();
    let n = c.cancel.checks();
    assert!(n > 4, "{n} checkpoints");
    let mut c2 = crate::tests::ctx_with(&[(
        "s.step",
        pathcraft_import::step::sphere_file(20.0).into_bytes(),
    )]);
    c2.cancel = Cancel::after(n - 3);
    let e = Registry::new()
        .invoke(&mut c2, "part.import", json!({ "path": "s.step" }))
        .unwrap_err();
    assert_eq!(e.code, code::CANCELLED);
    assert!(c2.session.parts.is_empty());
    assert!(whole["value"]["triangles"].as_u64().unwrap() > 0);
}

/// The longest gaps between checkpoints on the corpus, and between which checkpoints they are:
/// how long a cancel waits at most. Run with
/// `cargo test --release -p pathcraft-engine checkpoint_gaps -- --ignored --nocapture`;
/// `PATHCRAFT_GAPS_STEP` names STEP files to import as well.
#[test]
#[ignore]
#[allow(clippy::disallowed_methods)]
fn checkpoint_gaps() {
    type Seen = Vec<(std::time::Instant, String)>;
    let measure = |id: &str, params: Value, files: &[(&str, Vec<u8>)]| {
        let seen: Arc<Mutex<Seen>> = Arc::default();
        let s = Arc::clone(&seen);
        let mut c = if files.is_empty() {
            ctx()
        } else {
            crate::tests::ctx_with(files)
        };
        c.cancel = Cancel::with_probe(Arc::new(move |at| {
            let now = std::time::Instant::now();
            if let Ok(mut v) = s.lock() {
                v.push((now, format!("{}:{}", at.file(), at.line())));
            }
        }));
        let start = std::time::Instant::now();
        let r = Registry::new().invoke(&mut c, id, params.clone());
        let end = std::time::Instant::now();
        let mut seen = seen.lock().unwrap().clone();
        seen.insert(0, (start, "start".into()));
        seen.push((end, "end".into()));
        let mut gaps: Vec<(f64, String)> = seen
            .windows(2)
            .map(|w| {
                (
                    (w[1].0 - w[0].0).as_secs_f64() * 1e3,
                    format!("{} -> {}", w[0].1, w[1].1),
                )
            })
            .collect();
        gaps.sort_by(|a, b| b.0.total_cmp(&a.0));
        println!(
            "{id} {}: {:.0} ms, {} checkpoints, ok {}",
            params,
            (end - start).as_secs_f64() * 1e3,
            seen.len() - 2,
            r.is_ok()
        );
        for (ms, at) in gaps.iter().take(4) {
            println!("    {ms:9.1} ms  {at}");
        }
    };
    let cases = std::env::var("PATHCRAFT_GAPS_CASES").unwrap_or_default();
    let mut names: Vec<String> =
        std::fs::read_dir(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus"))
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| e.path().join("job.json").exists())
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| cases.is_empty() || cases.split(',').any(|c| n.starts_with(c)))
            .collect();
    names.sort();
    for n in names {
        measure(
            "job.run",
            json!({ "path": format!("corpus/{n}/job.json") }),
            &[],
        );
    }
    // The 3D strategies the corpus jobs do not use: D53's raster and waterline finishing, and
    // rest roughing and finishing after the corpus rough.
    if std::env::var_os("PATHCRAFT_GAPS_3D").is_some() {
        measure(
            "toolpath.generate",
            json!({ "job": crate::corpus_3d_tests::d53_job() }),
            &[],
        );
        let mut job = crate::corpus_3d_tests::job_value("17-hemisphere-r25");
        let mut small = job["tools"][0].clone();
        small["id"] = json!("flat3");
        small["tool"]["number"] = json!(2);
        small["tool"]["cutter"] = json!({ "kind": "flat", "d": 3 });
        let mut ball = job["tools"][0].clone();
        ball["id"] = json!("ball3");
        ball["tool"]["number"] = json!(3);
        ball["tool"]["cutter"] = json!({ "kind": "ball", "d": 3 });
        job["tools"].as_array_mut().unwrap().extend([small, ball]);
        let feeds = json!({ "rpm": 18000, "cut": 1200, "plunge": 300 });
        let ops = job["setups"][0]["operations"].as_array_mut().unwrap();
        ops.push(json!({
            "id": "rest", "tool": "flat3", "kind": { "zlevel": { "rest": true } },
            "feeds": feeds,
            "heights": { "step_down": 2, "allowance_xy": 0.3, "allowance_z": 0.3 }
        }));
        ops.push(json!({
            "id": "fine", "tool": "ball3",
            "kind": { "dropcutter": { "stepover": 1.0, "rest": true } },
            "feeds": feeds
        }));
        measure("toolpath.generate", json!({ "job": job }), &[]);
    }
    if let Ok(list) = std::env::var("PATHCRAFT_GAPS_STEP") {
        for path in list.split(',').filter(|p| !p.is_empty()) {
            let bytes = std::fs::read(path).unwrap();
            measure(
                "part.import",
                json!({ "path": "p.step" }),
                &[("p.step", bytes)],
            );
        }
    }
}

/// How long `job.run` of `17-hemisphere-r25` takes to stop when its token is set from another
/// thread at moments through its strategy stage (about 28 s in a release build) and in its
/// verification, which checks the token too. Run with
/// `cargo test --release -p pathcraft-engine cancel_latency -- --ignored --nocapture`.
#[test]
#[ignore]
#[allow(clippy::disallowed_methods)]
fn cancel_latency() {
    let mut worst = std::time::Duration::ZERO;
    for after_ms in [
        500u64, 2000, 5000, 9000, 14000, 20000, 26000, 33000, 36000, 39000,
    ] {
        // Where the last checkpoint was: the oracle's files while it verifies.
        let last: Arc<Mutex<String>> = Arc::default();
        let l = Arc::clone(&last);
        let token = Cancel::with_probe(Arc::new(move |at| {
            if let Ok(mut s) = l.lock() {
                at.file().clone_into(&mut s);
            }
        }));
        let theirs = token.clone();
        let run = std::thread::spawn(move || {
            let mut c = ctx();
            c.cancel = theirs;
            let r = run_job(&mut c, "17-hemisphere-r25");
            (r, std::time::Instant::now())
        });
        std::thread::sleep(std::time::Duration::from_millis(after_ms));
        let in_oracle = last.lock().is_ok_and(|s| in_oracle(&s.replace('\\', "/")));
        let set = std::time::Instant::now();
        token.set();
        let (r, done) = run.join().unwrap();
        let latency = done.saturating_duration_since(set);
        println!(
            "set after {after_ms} ms{}: {} after {latency:?}",
            if in_oracle {
                " (in the verification)"
            } else {
                ""
            },
            match &r {
                Ok(_) => "finished".to_owned(),
                Err(e) => e.code.clone(),
            }
        );
        if r.is_err() {
            worst = worst.max(latency);
        }
    }
    println!("longest: {worst:?}");
}
