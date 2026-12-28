//! Frame times while Calculate runs (M2e.8): the shell, headless, opens a corpus job and clicks
//! *Calculate all*, once with the engine on the UI thread (the synchronous path) and once on the
//! app's engine thread (`src/worker.rs`), and draws frames until the result is in. It prints the
//! frames drawn while the calculation ran, the longest and the mean frame, and the time from the
//! click to the result. The frames are the shell's own work (layout, the result applied); the
//! headless harness renders nothing.
//!
//! ```sh
//! cargo run --release -p pathcraft --example calc_frames -- [corpus/<case>/job.json]
//! ```
//!
//! Default: `corpus/17-hemisphere-r25`, the owner's review case.
// Timing a benchmark is what wall-clock time is for here; nothing it measures reaches output.
#![allow(clippy::disallowed_methods)]
// The engine's CommandError carries every diagnostic; errors are the cold path (as in the app).
#![allow(clippy::result_large_err)]

#[path = "../src/worker.rs"]
#[allow(dead_code)]
mod worker;

use pathcraft_engine::CommandError;
use pathcraft_engine::Ctx;
use pathcraft_engine::Host;
use pathcraft_engine::Registry;
use pathcraft_ui_egui::Dispatch;
use pathcraft_ui_egui::Shell;
use pathcraft_ui_egui::harness::Queryable;
use pathcraft_ui_egui::harness::Script;
use serde_json::Value;
use std::path::PathBuf;
use std::time::Duration;
use std::time::Instant;

/// Files by absolute path, read only.
struct Files;

impl Host for Files {
    fn read(&self, path: &str) -> Result<Vec<u8>, String> {
        std::fs::read(path).map_err(|e| e.to_string())
    }
    fn write(&mut self, _: &str, _: &[u8]) -> Result<(), String> {
        Err("the benchmark writes nothing".into())
    }
}

struct Engine {
    registry: Registry,
    ctx: Ctx,
}

impl Dispatch for Engine {
    fn invoke(&mut self, id: &str, params: Value) -> Result<Value, CommandError> {
        self.registry.invoke(&mut self.ctx, id, params)
    }
}

impl worker::Engine for Engine {
    fn run(
        &mut self,
        id: &str,
        params: Value,
        cancel: pathcraft_engine::Cancel,
        progress: pathcraft_engine::Progress,
    ) -> Result<Value, CommandError> {
        self.ctx.cancel = cancel;
        self.ctx.progress = progress;
        self.registry.invoke(&mut self.ctx, id, params)
    }
}

fn engine() -> Engine {
    Engine {
        registry: Registry::new(),
        ctx: Ctx::new(Box::new(Files), pathcraft_ui_egui::harness::library()),
    }
}

fn main() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let job = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "corpus/17-hemisphere-r25/job.json".to_owned());
    let path = match root.join(&job).canonicalize() {
        Ok(p) => p.to_string_lossy().into_owned(),
        Err(e) => {
            eprintln!("{job}: {e}");
            std::process::exit(1);
        }
    };
    println!("{job}: Calculate all");
    for threaded in [false, true] {
        let mut thread = None;
        let dispatch: Box<dyn Dispatch> = if threaded {
            match worker::spawn(engine, worker::GRACE) {
                Ok((w, t)) => {
                    thread = Some(t);
                    Box::new(w)
                }
                Err(e) => {
                    eprintln!("no thread: {e}");
                    std::process::exit(1);
                }
            }
        } else {
            Box::new(engine())
        };
        let mut h = pathcraft_ui_egui::harness::harness(Shell::new(dispatch));
        Script::new(&mut h).pick_file("Open…", &path);
        let start = Instant::now();
        let t = Instant::now();
        h.get_by_label("Calculate all").click();
        h.step();
        let mut frames = vec![t.elapsed()];
        while h.state().busy() {
            // A frame every 1/60 s at most, as a display would ask for them.
            let t = Instant::now();
            h.step();
            let took = t.elapsed();
            frames.push(took);
            if let Some(rest) = Duration::from_secs_f64(1.0 / 60.0).checked_sub(took) {
                std::thread::sleep(rest);
            }
        }
        let total = start.elapsed();
        let longest = frames.iter().max().copied().unwrap_or_default();
        let mean = frames.iter().sum::<Duration>() / u32::try_from(frames.len()).unwrap_or(1);
        // After the click's frame (which waits up to `worker::GRACE`): the frames drawn while it
        // runs and the one that applies the result.
        let after = frames.iter().skip(1).max().copied().unwrap_or_default();
        let verdict = h.state().verdict("top").map(|v| v.words());
        println!(
            "  {}: {} frames until the result, longest {:.1} ms, {:.1} ms after the click's frame, \
             mean {:.2} ms; click to result {:.1} s; {}",
            if threaded {
                "engine thread"
            } else {
                "UI thread    "
            },
            frames.len(),
            longest.as_secs_f64() * 1000.0,
            after.as_secs_f64() * 1000.0,
            mean.as_secs_f64() * 1000.0,
            total.as_secs_f64(),
            verdict.unwrap_or_else(|| "no verdict".to_owned())
        );
        drop(h);
        if let Some(t) = thread
            && let Err(e) = t.finish(Duration::from_secs(5))
        {
            eprintln!("{e}");
        }
    }
}
