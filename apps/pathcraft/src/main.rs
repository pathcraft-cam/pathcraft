//! PathCraft desktop app: an eframe window on wgpu over the `pathcraft-ui-egui` shell
//! (architecture §9.1).
//!
//! The app supplies what the shell must not own: the desktop `Host` (files by absolute path,
//! atomic writes), the machine library, the fonts, the window icon (drawn in code), and the
//! last-resort panic guard around every command (§13): an escaped panic becomes `internal_panic` with a local crash report, the
//! session is cleared, and nothing is written.
#![forbid(unsafe_code)]
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::unreachable,
    clippy::todo,
    clippy::unimplemented
)]
// The engine's CommandError carries every diagnostic; errors are the cold path.
#![allow(clippy::result_large_err)]

mod fonts;
mod host;
mod icon;

use pathcraft_engine::CommandError;
use pathcraft_engine::Ctx;
use pathcraft_engine::Registry;
use pathcraft_job::Machine;
use pathcraft_ui_egui::Dispatch;
use pathcraft_ui_egui::Shell;
use serde_json::Value;
use std::collections::BTreeMap;
use std::process::ExitCode;

const USAGE: &str = "\
usage: pathcraft [--machines <dir>]

Opens the PathCraft desktop app. The machine library is read from --machines, else
$PATHCRAFT_MACHINES, else ./machines. Fonts from $PATHCRAFT_FONTS_DIR (a directory of
.ttf/.otf files) come before the bundled UI fonts. An internal error is reported as internal_panic and
writes a crash report (no part data, paths reduced to file names) to $PATHCRAFT_CRASH_DIR, else
pathcraft-crash in the temporary directory.";

/// The registry behind the last-resort guard: every UI action runs here.
pub struct GuardedEngine {
    pub registry: Registry,
    pub ctx: Ctx,
}

impl Dispatch for GuardedEngine {
    fn invoke(&mut self, id: &str, params: Value) -> Result<Value, CommandError> {
        pathcraft_mcp::invoke_guarded(&self.registry, &mut self.ctx, id, params).map_err(|mut e| {
            pathcraft_mcp::reset_after_panic(&mut self.ctx, &mut e);
            e
        })
    }
}

/// `--machines <dir>`; anything else is a usage error.
fn parse(args: &[String]) -> Result<Option<String>, String> {
    match args {
        [] => Ok(None),
        [flag, dir] if flag == "--machines" => Ok(Some(dir.clone())),
        [flag] if flag == "--machines" => Err("--machines needs a value".to_owned()),
        [other, ..] => Err(format!("unknown argument {other}")),
    }
}

fn load_library(given: Option<String>) -> (BTreeMap<String, Machine>, Vec<String>) {
    pathcraft_mcp::host::machine_dir(given)
        .as_deref()
        .map(pathcraft_mcp::host::load_machines)
        .unwrap_or_default()
}

/// The eframe side: hands each frame to the shell.
struct App {
    shell: Shell,
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut eframe::egui::Ui, _frame: &mut eframe::Frame) {
        self.shell.ui(ui);
    }
}

fn main() -> ExitCode {
    // The last-resort guard's crash reports (§13).
    pathcraft_mcp::crash::install(pathcraft_mcp::crash::default_dir());
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "-h" || a == "--help") {
        println!("{USAGE}");
        return ExitCode::SUCCESS;
    }
    let machines_dir = match parse(&args) {
        Ok(d) => d,
        Err(e) => {
            eprintln!("pathcraft: {e}\n\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    let (machines, mut notices) = load_library(machines_dir);
    let (prop, mono, font_problems) = fonts::find();
    notices.extend(font_problems);
    let (font_defs, font_problems) = pathcraft_ui_egui::fonts::definitions(prop, mono);
    notices.extend(font_problems);
    for n in &notices {
        eprintln!("pathcraft: warning: {n}");
    }
    let engine = GuardedEngine {
        registry: Registry::new(),
        ctx: Ctx::new(Box::new(host::DesktopHost), machines),
    };
    let mut shell = Some(Shell::new(Box::new(engine)).with_notices(notices));
    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_title("PathCraft")
            .with_app_id("pathcraft")
            .with_icon(icon::icon())
            .with_inner_size([1280.0, 800.0])
            .with_min_inner_size([800.0, 500.0]),
        renderer: eframe::Renderer::Wgpu,
        ..Default::default()
    };
    // The windowing libraries panic when a system library is missing (libxkbcommon-x11, for
    // one); that is reported as an error, not a crash. Commands have their own guard, so no
    // command is running when a panic reaches this point.
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        eframe::run_native(
            "PathCraft",
            options,
            Box::new(move |cc| {
                pathcraft_ui_egui::apply_style(&cc.egui_ctx);
                cc.egui_ctx.set_fonts(font_defs);
                let mut shell = shell.take().ok_or("the app was created twice")?;
                // The 3D view draws through egui_wgpu (M2.4).
                match cc
                    .wgpu_render_state
                    .as_ref()
                    .map(pathcraft_ui_egui::view3d::gpu::install)
                {
                    Some(Ok(())) => shell = shell.with_gpu_view(),
                    Some(Err(e)) => shell = shell.with_notices(vec![e]),
                    None => {
                        shell = shell
                            .with_notices(vec!["no wgpu renderer: the 3D view cannot draw".into()])
                    }
                }
                Ok(Box::new(App { shell }))
            }),
        )
    }));
    match result {
        Ok(Ok(())) => ExitCode::SUCCESS,
        Ok(Err(e)) => {
            eprintln!("pathcraft: cannot open the window: {e}");
            ExitCode::FAILURE
        }
        Err(payload) => {
            eprintln!(
                "pathcraft: the window system failed: {}",
                pathcraft_mcp::crash::sanitize(&pathcraft_mcp::crash::payload_text(
                    payload.as_ref()
                ))
            );
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests;
