//! Benchmark of simulation playback on the resumable stock (M2e.2): a job's program played at
//! 10×, 20× and 100× machine time in frames of 1/60 s, each frame running what the app runs:
//! `sim.advance` from the stock shown to the clock's step through the registry, the result
//! decoded and checked (`StockChange::from_value`), written into the stock, and the rows of the
//! stock mesh around the changed cells rewritten (`update_field_mesh`). The GPU's share
//! (`queue.write_buffer` of those rows) is a copy of the bytes it prints.
//!
//! ```sh
//! cargo run --release -p pathcraft-ui-egui --example playback_bench -- [corpus/<case>/job.json]
//! ```
//!
//! Default: `corpus/17-hemisphere-r25`, the owner's review case. For each speed it prints the
//! frames, the mean, 99th percentile and worst frame time when the stock keeps up with the
//! clock (no budget), then the speed the app plays at with its budget
//! ([`playback::STOCK_BUDGET`], the clock waiting for the stock); then the keyframes' memory and
//! seeks back.
// Timing a benchmark is what wall-clock time is for here; nothing it measures reaches output.
#![allow(clippy::disallowed_methods)]

use pathcraft_engine::Ctx;
use pathcraft_engine::Host;
use pathcraft_engine::Registry;
use pathcraft_ui_egui::view3d::playback;
use pathcraft_ui_egui::view3d::playback::CellBox;
use pathcraft_ui_egui::view3d::playback::Player;
use pathcraft_ui_egui::view3d::playback::SimData;
use pathcraft_ui_egui::view3d::playback::StockChange;
use pathcraft_ui_egui::view3d::playback::StockField;
use serde_json::Value;
use serde_json::json;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::Instant;

/// Files read relative to the repository.
struct RepoHost(PathBuf);

impl Host for RepoHost {
    fn read(&self, path: &str) -> Result<Vec<u8>, String> {
        std::fs::read(self.0.join(path)).map_err(|e| e.to_string())
    }
    fn write(&mut self, _: &str, _: &[u8]) -> Result<(), String> {
        Err("the benchmark writes nothing".into())
    }
}

fn invoke(r: &Registry, ctx: &mut Ctx, id: &str, params: Value) -> Value {
    match r.invoke(ctx, id, params) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("{id}: {}: {}", e.code, e.message);
            std::process::exit(1);
        }
    }
}

/// The time a closure takes, ms, and its result.
fn timed<T>(f: impl FnOnce() -> T) -> (f64, T) {
    let t = Instant::now();
    let out = f();
    (t.elapsed().as_secs_f64() * 1000.0, out)
}

struct Run<'a> {
    r: &'a Registry,
    ctx: &'a mut Ctx,
    job: &'a str,
    stock: StockField,
    mesh: playback::FieldMesh,
    /// Bytes of vertex and index rows rewritten.
    rows: usize,
}

impl Run<'_> {
    /// `sim.advance` from the stock shown to `to`, at most `max` steps; returns the steps run.
    fn advance(&mut self, to: usize, max: Option<usize>) -> (usize, Option<CellBox>) {
        let mut p = json!({ "path": self.job, "max_cells": playback::VIEW_MAX_CELLS, "from": self.stock.at, "to": to });
        if let Some(m) = max {
            p["max_steps"] = json!(m);
        }
        let v = invoke(self.r, self.ctx, "sim.advance", p);
        let c = match StockChange::from_value(&v["value"], &self.stock) {
            Ok(c) => c,
            Err(e) => {
                eprintln!("sim.advance: {e}");
                std::process::exit(1);
            }
        };
        let ran = c.at.abs_diff(self.stock.at);
        (ran, self.stock.apply(&c))
    }

    fn flush(&mut self, r: Option<CellBox>) {
        if let Some(r) = r {
            match playback::update_field_mesh(&mut self.mesh, &self.stock, r) {
                Ok(rows) => {
                    let v = self.mesh.vertex_rows(&rows).map_or(0, |b| b.1.len());
                    let i = self.mesh.square_rows(&rows).map_or(0, |b| b.1.len());
                    self.rows += v + i;
                }
                Err(e) => {
                    eprintln!("the mesh: {e}");
                    std::process::exit(1);
                }
            }
        }
    }
}

fn union(a: Option<CellBox>, b: Option<CellBox>) -> Option<CellBox> {
    match (a, b) {
        (Some(a), Some(b)) => Some(a.union(b)),
        (a, None) => a,
        (None, b) => b,
    }
}

fn percentile(sorted: &[f64], p: f64) -> f64 {
    let i = ((sorted.len() as f64 - 1.0) * p).round() as usize;
    sorted.get(i).copied().unwrap_or(0.0)
}

fn main() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let job = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "corpus/17-hemisphere-r25/job.json".to_owned());
    let mut machines = BTreeMap::new();
    for entry in std::fs::read_dir(root.join("machines"))
        .into_iter()
        .flatten()
        .flatten()
    {
        let path = entry.path();
        if path.extension().is_some_and(|e| e == "json")
            && let Ok(text) = std::fs::read_to_string(&path)
            && let Ok(m) = pathcraft_job::Machine::from_json(&text)
        {
            machines.insert(m.id.clone(), m);
        }
    }
    let r = Registry::new();
    let mut ctx = Ctx::new(Box::new(RepoHost(root)), machines);
    let (ms, _) = timed(|| invoke(&r, &mut ctx, "job.run", json!({ "path": job })));
    println!("{job}: job.run {ms:.0} ms");
    let (ms, v) = timed(|| {
        invoke(
            &r,
            &mut ctx,
            "sim.stock",
            json!({ "path": job, "max_cells": playback::VIEW_MAX_CELLS, "at": 0 }),
        )
    });
    let data = SimData::from_value(&v["value"]).unwrap_or_default();
    let Ok(stock) = StockField::from_value(&v["value"]) else {
        eprintln!("sim.stock: no stock");
        std::process::exit(1);
    };
    println!(
        "sim.stock with the path: {ms:.0} ms; {} steps, {:.0} s of machine time, a {} × {} grid at stride {}",
        data.steps(),
        data.total,
        stock.nx,
        stock.ny,
        stock.stride
    );
    let Ok(mesh) = playback::field_mesh(&stock, [0.0; 3], None) else {
        std::process::exit(1);
    };
    let mut run = Run {
        r: &r,
        ctx: &mut ctx,
        job: &job,
        stock,
        mesh,
        rows: 0,
    };
    let dt = 1.0 / 60.0;
    for speed in [10.0, 20.0, 100.0] {
        // Kept up with: every frame brings the stock to the clock's step, however long it takes.
        let (ms, _) = timed(|| run.advance(0, None));
        let mut player = Player::timed(data.step_times.clone(), data.total, 0);
        player.set_speed(speed);
        player.play();
        run.rows = 0;
        let mut frames = Vec::new();
        let mut worst = (0.0, 0);
        while player.playing() {
            let (ms, ()) = timed(|| {
                player.advance(dt);
                let (_, r) = run.advance(player.position(), None);
                run.flush(r);
            });
            if ms > worst.0 {
                worst = (ms, player.position());
            }
            frames.push(ms);
        }
        let mut sorted = frames.clone();
        sorted.sort_by(f64::total_cmp);
        let mean = frames.iter().sum::<f64>() / frames.len().max(1) as f64;
        println!(
            "{speed}× kept up: {} frames, mean {mean:.2} ms, p99 {:.2} ms, worst {:.2} ms (at step {}), {} frames above 16 ms; rows rewritten {:.1} KB a frame; back to step 0 {ms:.1} ms",
            frames.len(),
            percentile(&sorted, 0.99),
            worst.0,
            worst.1,
            frames.iter().filter(|&&f| f > 16.0).count(),
            run.rows as f64 / frames.len().max(1) as f64 / 1024.0,
        );
        // The app: calls of a tuned chunk within the budget, the clock waiting for the stock.
        run.advance(0, None);
        let mut player = Player::timed(data.step_times.clone(), data.total, 0);
        player.set_speed(speed);
        player.play();
        let mut chunk = playback::FIRST_CHUNK;
        let (mut n, mut held, mut worst) = (0usize, 0usize, 0.0f64);
        let start = Instant::now();
        while player.playing() || player.position() < player.steps() {
            let frame = Instant::now();
            player.advance(dt);
            let mut changed = None;
            for _ in 0..playback::MAX_CALLS {
                let k = player.position();
                if run.stock.at >= k {
                    break;
                }
                let t0 = Instant::now();
                let (ran, r) = run.advance(k, Some(chunk));
                changed = union(changed, r);
                let s = t0.elapsed().as_secs_f64();
                if s > playback::STOCK_BUDGET / 2.0 {
                    chunk = (chunk / 2).max(1);
                } else if ran >= chunk && s < playback::STOCK_BUDGET / 8.0 {
                    chunk = (chunk * 2).min(playback::MAX_CHUNK);
                }
                if frame.elapsed().as_secs_f64() >= playback::STOCK_BUDGET {
                    break;
                }
            }
            run.flush(changed);
            if player.hold(run.stock.at) {
                held += 1;
                if !player.playing() {
                    player.play();
                }
            }
            worst = worst.max(frame.elapsed().as_secs_f64() * 1000.0);
            n += 1;
            if n > 10_000_000 {
                break;
            }
        }
        // Played in frames of `dt`: the machine time over the frames' time.
        let played = data.total / (n as f64 * dt);
        println!(
            "{speed}× with the {:.0} ms budget: {n} frames ({held} waited for the stock), plays at {played:.1}×, worst frame {worst:.2} ms; {:.1} s of work",
            playback::STOCK_BUDGET * 1000.0,
            start.elapsed().as_secs_f64()
        );
    }
    // Back: the whole grid from a keyframe.
    let steps = data.steps();
    run.advance(steps, None);
    for k in [steps * 3 / 4, steps / 2, steps / 4, 10] {
        let (ms, _) = timed(|| run.advance(k, None));
        println!("seek back to step {k}: {ms:.1} ms");
        run.advance(steps, None);
    }
    for sim in run.ctx.session.simulations.values() {
        if let Some(p) = sim.play.as_deref() {
            println!(
                "keyframes: {} of at most {} at steps {:?}, {:.1} MB",
                p.keyframe_steps().len(),
                p.cap(),
                p.keyframe_steps(),
                p.keyframe_bytes() as f64 / 1e6
            );
        }
    }
}
