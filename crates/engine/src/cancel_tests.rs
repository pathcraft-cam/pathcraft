//! Cancellation (M2e.9, `geom::cancel`): a command whose token is set stops at its next
//! checkpoint with `cancelled`, changes nothing in the session and writes nothing; a token that
//! is never set changes no result. `checkpoint_gaps` (ignored; run it in a release build) times
//! the gaps between checkpoints on the corpus, which bound how long a cancel takes.

use super::*;
use crate::corpus_tests::ctx;
use serde_json::json;
use std::sync::Arc;
use std::sync::Mutex;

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
    // How many checkpoints the whole run passes.
    let mut c = ctx();
    c.cancel = Cancel::new();
    let whole = run_job(&mut c, "15-plate-two-tools").unwrap();
    let n = c.cancel.checks();
    assert!(n > 10, "{n} checkpoints");
    let mut stopped = 0;
    // Every checkpoint of the first few and then a spread of them, the last one included.
    let picks: Vec<u64> = (0..8.min(n))
        .chain((8..n).step_by(7))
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
/// verification. Run with
/// `cargo test --release -p pathcraft-engine cancel_latency -- --ignored --nocapture`.
#[test]
#[ignore]
#[allow(clippy::disallowed_methods)]
fn cancel_latency() {
    let mut worst = std::time::Duration::ZERO;
    for after_ms in [500u64, 2000, 5000, 9000, 14000, 20000, 26000, 33000] {
        let token = Cancel::new();
        let theirs = token.clone();
        let run = std::thread::spawn(move || {
            let mut c = ctx();
            c.cancel = theirs;
            let r = run_job(&mut c, "17-hemisphere-r25");
            (r, std::time::Instant::now())
        });
        std::thread::sleep(std::time::Duration::from_millis(after_ms));
        let in_oracle = token.unchecked_now().is_some();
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
        if !in_oracle {
            worst = worst.max(latency);
        }
    }
    println!("longest outside the verification: {worst:?}");
}
