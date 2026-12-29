//! PathCraft desktop app: an eframe window on wgpu over the `pathcraft-ui-egui` shell
//! (architecture §9.1).
//!
//! The app supplies what the shell must not own: the desktop `Host` (files by absolute path,
//! atomic writes), the machine library, the native file dialogs and the settings store with the
//! recent files (M2b.5), the fonts, the window icon (drawn in code), the clock that bounds a
//! frame's playback work (M2e.2, [`FrameClock`]), the
//! last-resort panic guard around every command (§13): an escaped panic becomes `internal_panic` with a local crash report, the
//! session is cleared, and nothing is written; and the engine's own thread, which runs every
//! command in order so that a long one does not hold the window (M2e.8, [`worker`]).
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

mod autosave;
mod control;
mod dialog;
mod folder;
mod fonts;
mod host;
mod icon;
mod sender;
mod settings;
mod worker;

/// The shell's work clock (`pathcraft_ui_egui::WorkClock`): seconds since the app started, to
/// stop a frame's playback work at its budget. It decides only how much a frame does, never what
/// a command returns or writes (architecture §10).
struct FrameClock(std::time::Instant);

impl FrameClock {
    // A frame's work budget is what wall-clock time is for here; nothing it times reaches a
    // result or a file.
    #[allow(clippy::disallowed_methods)]
    fn start() -> FrameClock {
        FrameClock(std::time::Instant::now())
    }
}

impl pathcraft_ui_egui::WorkClock for FrameClock {
    fn seconds(&self) -> f64 {
        self.0.elapsed().as_secs_f64()
    }
}

use pathcraft_engine::CommandError;
use pathcraft_engine::Ctx;
use pathcraft_engine::Registry;
use pathcraft_job::Machine;
use pathcraft_ui_egui::Dispatch;
use pathcraft_ui_egui::Shell;
use pathcraft_ui_egui::control::Controlled;
use pathcraft_ui_egui::control::Inbox;
use serde_json::Value;
use std::collections::BTreeMap;
use std::io::Write;
use std::process::ExitCode;

const USAGE: &str = "\
usage: pathcraft [--machines <dir>] [--control <port>] [<file>...]
       pathcraft --version

Opens the PathCraft desktop app, from any directory. A machine id is looked up in --machines
<dir>, else $PATHCRAFT_MACHINES; then in machines/ of the configuration directory; then in the
built-in library. Fonts from $PATHCRAFT_FONTS_DIR (a directory of
.ttf/.otf files) come before the bundled UI fonts. An internal error is reported as internal_panic and
writes a crash report (no part data, paths reduced to file names) to $PATHCRAFT_CRASH_DIR, else
pathcraft-crash in the temporary directory.

The configuration directory, with your own machines (machines/*.json), the tool library and the
settings, is $PATHCRAFT_CONFIG_DIR, else pathcraft under $XDG_CONFIG_HOME or ~/.config,
~/Library/Application Support or %APPDATA%. The start screen's examples are the built-in ones,
else the jobs of $PATHCRAFT_EXAMPLES when it is set. Send to machine writes the program to pathcraft
under $XDG_CACHE_HOME or ~/.cache, ~/Library/Caches or %LOCALAPPDATA%.

--control <port> opens the control channel for agents on 127.0.0.1:<port> only (0: any free
port; docs/control-protocol.md) and prints {\"control\": {\"address\", \"token\"}} as one line on
stdout. The token is $PATHCRAFT_CONTROL_TOKEN when set, else a new random one.

Files given are opened as if dropped onto the window: a job file (.json) opens, parts (STL, 3MF, STEP,
DXF, SVG) are imported into it.";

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

/// The engine's thread runs every command through the guard, with the command's cancellation
/// token (M2e.9) and progress report (M2l.3) in the context while it runs.
impl worker::Engine for GuardedEngine {
    fn run(
        &mut self,
        id: &str,
        params: Value,
        cancel: pathcraft_engine::Cancel,
        progress: pathcraft_engine::Progress,
    ) -> Result<Value, CommandError> {
        self.ctx.cancel = cancel;
        self.ctx.progress = progress;
        let answer = self.invoke(id, params);
        self.ctx.cancel = pathcraft_engine::Cancel::never();
        self.ctx.progress = pathcraft_engine::Progress::none();
        answer
    }
}

/// The command line.
#[derive(Debug, Default, PartialEq)]
struct Args {
    machines: Option<String>,
    /// `--control <port>`: the control channel's port (0: the system picks one).
    control: Option<u16>,
    /// Files to open as if dropped onto the window: a job file opens, parts are imported (the
    /// installers' file type starts the app with a job file). `Err` holds an argument that is
    /// not valid text, shown lossily.
    files: Vec<Result<String, String>>,
}

/// `--machines <dir>` and `--control <port>`, each at most once, then the files to open; an
/// unknown flag is a usage error. An argument that is not valid text (`Err`, shown lossily) is
/// a file the app says it cannot use, or a usage error as a flag's value.
fn parse(args: &[Result<String, String>]) -> Result<Args, String> {
    let mut out = Args::default();
    let mut rest = args;
    let flag = |a: &Result<String, String>, name: &str| a.as_deref() == Ok(name);
    loop {
        match rest {
            [] => return Ok(out),
            [f, Ok(value), tail @ ..] if flag(f, "--machines") && out.machines.is_none() => {
                out.machines = Some(value.clone());
                rest = tail;
            }
            [f, Ok(value), tail @ ..] if flag(f, "--control") && out.control.is_none() => {
                let port = value.parse::<u16>().map_err(|_| {
                    format!("--control needs a port number from 0 to 65535, not {value:?}")
                })?;
                out.control = Some(port);
                rest = tail;
            }
            [Ok(f)] if f == "--machines" || f == "--control" => {
                return Err(format!("{f} needs a value"));
            }
            [Ok(f), Err(value), ..] if f == "--machines" || f == "--control" => {
                return Err(format!("{f}: {value} is not valid text"));
            }
            [Ok(f), ..] if f == "--machines" || f == "--control" => {
                return Err(format!("{f} given twice"));
            }
            [Ok(other), ..] if other.starts_with('-') => {
                return Err(format!("unknown argument {other}"));
            }
            [file, tail @ ..] => {
                out.files.push(file.clone());
                rest = tail;
            }
        }
    }
}

/// The files named on the command line as the shell opens them: absolute paths (a relative one
/// is taken from `cwd`), or why one cannot be used.
fn files_to_open(
    files: &[Result<String, String>],
    cwd: Option<&std::path::Path>,
) -> Vec<Result<String, String>> {
    files
        .iter()
        .map(|f| match f {
            Err(shown) => Err(format!(
                "{shown}: the path is not valid text; rename the file or its directory"
            )),
            Ok(p) if std::path::Path::new(p).is_absolute() => Ok(p.clone()),
            Ok(p) => match cwd.map(|d| d.join(p)) {
                Some(full) => full
                    .to_str()
                    .map(str::to_owned)
                    .ok_or_else(|| format!("{p}: the path is not valid text")),
                None => Err(format!(
                    "{p}: the current directory is unknown, so the relative path cannot be \
                     opened; give its absolute path"
                )),
            },
        })
        .collect()
}

/// The machine library in its lookup order (architecture §9, "Where the data comes from"):
/// the machines, where each came from, and the files that could not be loaded.
fn library(
    given: Option<String>,
    get: &dyn Fn(&str) -> Option<String>,
) -> (
    BTreeMap<String, Machine>,
    BTreeMap<String, pathcraft_engine::MachineSource>,
    Vec<String>,
) {
    let lib = pathcraft_mcp::library::load_library(given, get);
    (lib.machines, lib.sources, lib.problems)
}

/// The engine's context: the desktop host with the built-in files in front of it.
fn engine_ctx(
    machines: BTreeMap<String, Machine>,
    sources: BTreeMap<String, pathcraft_engine::MachineSource>,
) -> Ctx {
    let mut ctx = Ctx::new(
        Box::new(pathcraft_mcp::library::WithBuiltins(host::DesktopHost)),
        machines,
    );
    ctx.machine_sources = sources;
    // The directory of single-line fonts engraved text names (D78).
    ctx.fonts_dir =
        std::env::var_os("PATHCRAFT_FONTS_DIR").map(|d| d.to_string_lossy().into_owned());
    ctx
}

/// The eframe side: hands each frame to the shell, after the control channel's requests.
struct App {
    shell: Controlled,
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut eframe::egui::Ui, _frame: &mut eframe::Frame) {
        self.shell.ui(ui);
    }

    /// A clean exit: the autosave file goes (M2i.10).
    fn on_exit(&mut self) {
        self.shell.shell.exit();
    }
}

/// Starts the control channel on 127.0.0.1:`port` and prints its address and token as one JSON
/// line on stdout.
fn start_control(port: u16) -> Result<(control::Server, Inbox), String> {
    let token = match std::env::var("PATHCRAFT_CONTROL_TOKEN") {
        Ok(t) => {
            control::check_token(&t)?;
            t
        }
        Err(std::env::VarError::NotPresent) => control::new_token(),
        Err(std::env::VarError::NotUnicode(_)) => {
            return Err("PATHCRAFT_CONTROL_TOKEN is not valid text".to_owned());
        }
    };
    let (outbox, inbox) = pathcraft_ui_egui::control::channel();
    let server = control::start(port, token.clone(), outbox)
        .map_err(|e| format!("cannot open the control channel on 127.0.0.1:{port}: {e}"))?;
    let line = serde_json::json!({
        "control": { "address": server.addr().to_string(), "token": token }
    });
    let mut out = std::io::stdout().lock();
    writeln!(out, "{line}")
        .and_then(|()| out.flush())
        .map_err(|e| format!("cannot print the control channel's address: {e}"))?;
    Ok((server, inbox))
}

fn main() -> ExitCode {
    // The last-resort guard's crash reports (§13).
    pathcraft_mcp::crash::install(pathcraft_mcp::crash::default_dir());
    // Not `std::env::args`, which panics on an argument that is not valid text (a file name
    // from the file manager, say).
    let args: Vec<Result<String, String>> = std::env::args_os()
        .skip(1)
        .map(|a| {
            a.into_string()
                .map_err(|a| a.to_string_lossy().into_owned())
        })
        .collect();
    if matches!(args.as_slice(), [Ok(a)] if a == "-V" || a == "--version") {
        println!("pathcraft {}", env!("CARGO_PKG_VERSION"));
        return ExitCode::SUCCESS;
    }
    if args
        .iter()
        .any(|a| matches!(a.as_deref(), Ok("-h" | "--help")))
    {
        println!("{USAGE}");
        return ExitCode::SUCCESS;
    }
    let args = match parse(&args) {
        Ok(a) => a,
        Err(e) => {
            eprintln!("pathcraft: {e}\n\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    // Bound before the window opens, so a port in use fails at once.
    let (control, inbox) = match args.control.map(start_control).transpose() {
        Ok(c) => c.unzip(),
        Err(e) => {
            eprintln!("pathcraft: {e}");
            return ExitCode::from(2);
        }
    };
    let files = files_to_open(&args.files, std::env::current_dir().ok().as_deref());
    let (machines, sources, mut notices) =
        library(args.machines, &pathcraft_mcp::library::process_env);
    let (prop, mono, font_problems) = fonts::find();
    notices.extend(font_problems);
    let (font_defs, font_problems) = pathcraft_ui_egui::fonts::definitions(prop, mono);
    notices.extend(font_problems);
    for n in &notices {
        eprintln!("pathcraft: warning: {n}");
    }
    // The engine runs on its own thread (M2e.8); without one, on the UI thread as before.
    let fallback = (machines.clone(), sources.clone());
    let make = move || GuardedEngine {
        registry: Registry::new(),
        ctx: engine_ctx(machines, sources),
    };
    let (engine, engine_thread): (Box<dyn Dispatch>, _) = match worker::spawn(make, worker::GRACE) {
        Ok((w, t)) => (Box::new(w), Some(t)),
        Err(e) => {
            notices.push(format!(
                "no thread for the engine ({e}): long commands hold the window while they run"
            ));
            let engine = GuardedEngine {
                registry: Registry::new(),
                ctx: engine_ctx(fallback.0, fallback.1),
            };
            (Box::new(engine), None)
        }
    };
    // Native dialogs (M2b.5): rfd tells failures only to the `log` crate.
    dialog::install_capture();
    // The file manager behind the export toast's Show folder (M2b.23).
    let mut ui = Shell::new(engine)
        .with_dialog(Box::new(dialog::NativeDialog))
        .with_file_manager(Box::new(folder::NativeFolders))
        // Send to machine (M2k.1, D148): the cache folder and the user's G-code sender.
        .with_send_host(Box::new(sender::NativeSend::new(sender::cache_dir_from(
            &|k| std::env::var(k).ok(),
        ))))
        .with_work_clock(Box::new(FrameClock::start()));
    match settings::config_dir_from(&|k| std::env::var(k).ok()) {
        Ok(dir) => {
            // Autosave and recovery (M2i.10), in the same directory.
            match autosave::DirStore::open(&dir) {
                Ok(store) => ui = ui.with_autosave(Box::new(store)),
                Err(e) => notices.push(e),
            }
            ui = ui.with_settings(Box::new(settings::ConfigStore::new(dir)));
        }
        Err(e) => notices.push(format!(
            "recent files are not kept and nothing is autosaved: {e}"
        )),
    }
    let fonts_dir = std::env::var_os("PATHCRAFT_FONTS_DIR")
        .filter(|d| !d.is_empty())
        .map(std::path::PathBuf::from);
    let (examples, examples_note) = settings::examples(
        std::env::var("PATHCRAFT_EXAMPLES").ok(),
        fonts_dir.as_deref(),
    );
    let mut shell = Some(Controlled {
        shell: ui
            .with_examples(examples, examples_note)
            .with_notices(notices)
            .with_files_to_open(files),
        inbox,
    });
    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_title("PathCraft")
            .with_app_id("pathcraft")
            .with_icon(eframe::egui::IconData {
                rgba: icon::pixels(),
                width: icon::SIZE,
                height: icon::SIZE,
            })
            .with_inner_size([1280.0, 800.0])
            .with_min_inner_size([800.0, 600.0])
            // Job and part files dropped onto the window (M2b.5).
            .with_drag_and_drop(true),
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
                let Controlled { mut shell, inbox } =
                    shell.take().ok_or("the app was created twice")?;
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
                let shell = Controlled { shell, inbox };
                Ok(Box::new(App { shell }))
            }),
        )
    }));
    // The window is gone: close the control channel's connections and join its threads, then
    // the engine's (a command still running ends with the process).
    drop(control);
    if let Some(t) = engine_thread
        && let Err(e) = t.finish(std::time::Duration::from_secs(2))
    {
        eprintln!("pathcraft: {e}");
    }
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
