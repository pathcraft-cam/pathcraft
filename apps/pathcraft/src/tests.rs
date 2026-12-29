use super::*;
use pathcraft_engine::Command;
use pathcraft_engine::CommandDocs;
use pathcraft_engine::Output;
use pathcraft_ui_egui::harness::Queryable;
use pathcraft_ui_egui::harness::harness;
use serde_json::json;

struct Boom;
impl Command for Boom {
    const ID: &'static str = "test.boom";
    type Params = serde_json::Map<String, Value>;
    type Output = ();
    fn docs() -> CommandDocs {
        CommandDocs {
            summary: "Panics.".into(),
            body: String::new(),
            read_only: false,
            examples: vec![],
        }
    }
    fn run(_: &mut Ctx, _: Self::Params) -> Result<Output<()>, CommandError> {
        panic!("boom")
    }
}

fn engine() -> GuardedEngine {
    let mut registry = Registry::new();
    registry.add::<Boom>();
    GuardedEngine {
        registry,
        ctx: Ctx::new(Box::new(host::DesktopHost), BTreeMap::new()),
    }
}

/// The desktop shell over the guarded engine: the layout is there, and a panic in a command
/// becomes `internal_panic` in the Commands tab, clears the session, and the app keeps going.
#[test]
fn a_panicking_command_is_caught_and_shown() {
    let mut h = harness(Shell::new(Box::new(engine())));
    h.get_by_label("3D view");
    h.get_by_label("Job tree");
    let e = h.state_mut().call("test.boom", json!({})).unwrap_err();
    assert_eq!(e.code, pathcraft_mcp::INTERNAL_PANIC);
    assert!(e.message.contains("boom"), "{}", e.message);
    assert!(e.diagnostics.iter().any(|d| d.code == "session_reset"));
    // The app keeps working after the panic.
    assert!(h.state_mut().call("command.list", json!({})).is_ok());
    h.get_by_label("Commands").click();
    h.run();
    h.get_by_label("pathcraft-cli call test.boom '{}'");
    h.get_by_label_contains("internal_panic: PathCraft hit an internal error in test.boom");
}

#[test]
fn only_a_panic_resets_the_session() {
    let mut e = engine();
    let err = e.invoke("test.boom", json!({})).unwrap_err();
    assert_eq!(err.code, pathcraft_mcp::INTERNAL_PANIC);
    assert!(err.diagnostics.iter().any(|d| d.code == "session_reset"));
    let err = e.invoke("no.such", json!({})).unwrap_err();
    assert_eq!(err.code, "unknown_command");
    assert!(err.diagnostics.iter().all(|d| d.code != "session_reset"));
}

#[test]
fn every_registry_command_is_reachable_from_the_shell() {
    let mut shell = Shell::new(Box::new(engine()));
    for entry in Registry::new().entries() {
        // Garbage params: an error or a result, never an escaped panic or an unknown id.
        if let Err(e) = shell.call(entry.id, json!({ "garbage": [1, 2] })) {
            assert_ne!(e.code, "unknown_command", "{}", entry.id);
            assert_ne!(e.code, pathcraft_mcp::INTERNAL_PANIC, "{}", entry.id);
        }
    }
}

#[test]
fn arguments() {
    let args = |v: &[&str]| parse(&v.iter().map(|s| Ok((*s).to_owned())).collect::<Vec<_>>());
    assert_eq!(args(&[]), Ok(Args::default()));
    assert_eq!(
        args(&["--machines", "m"]),
        Ok(Args {
            machines: Some("m".into()),
            ..Args::default()
        })
    );
    assert_eq!(
        args(&["--control", "0", "--machines", "m"]),
        Ok(Args {
            machines: Some("m".into()),
            control: Some(0),
            ..Args::default()
        })
    );
    assert!(args(&["--machines"]).is_err());
    assert!(args(&["--control"]).unwrap_err().contains("needs a value"));
    assert!(
        args(&["--control", "70000"])
            .unwrap_err()
            .contains("0 to 65535")
    );
    assert!(args(&["--control", "-1"]).is_err());
    assert!(
        args(&["--control", "1", "--control", "2"])
            .unwrap_err()
            .contains("twice")
    );
    assert!(args(&["-x"]).unwrap_err().contains("unknown argument -x"));
    // Files to open (M5.29: the installers' file type), after or between the flags.
    assert_eq!(
        args(&["a.pcjob.json", "--machines", "m", "/p/b.stl"]),
        Ok(Args {
            machines: Some("m".into()),
            files: vec![Ok("a.pcjob.json".into()), Ok("/p/b.stl".into())],
            ..Args::default()
        })
    );
    // An argument that is not valid text: a file the app says it cannot use, or a usage error
    // as a flag's value.
    let bad = || Err("\u{fffd}.json".to_owned());
    assert_eq!(parse(&[bad()]).unwrap().files, vec![bad()]);
    assert!(
        parse(&[Ok("--machines".into()), bad()])
            .unwrap_err()
            .contains("not valid text")
    );
}

/// Relative files from the command line are made absolute from the current directory; one
/// that is not valid text, or relative without a current directory, is said with why.
#[test]
fn files_to_open_are_absolute() {
    let cwd = std::env::temp_dir();
    let abs = cwd.join("x.stl").to_str().unwrap().to_owned();
    let given = [
        Ok(abs.clone()),
        Ok("job.pcjob.json".to_owned()),
        Err("\u{fffd}.stl".to_owned()),
    ];
    let out = files_to_open(&given, Some(&cwd));
    assert_eq!(out[0], Ok(abs));
    assert_eq!(
        out[1],
        Ok(cwd.join("job.pcjob.json").to_str().unwrap().to_owned())
    );
    assert!(out[2].as_ref().unwrap_err().contains("not valid text"));
    let out = files_to_open(&given[1..2], None);
    assert!(out[0].as_ref().unwrap_err().contains("absolute path"));
}

/// M2b.5: the recent files go to the configuration directory through the desktop host and
/// come back on the next start; a corrupt list there is a notice, not a crash. The dialog is
/// the harness's fake: rfd's real one cannot run headless.
#[test]
fn recent_files_persist_in_the_config_directory() {
    use pathcraft_ui_egui::harness::FakeDialog;
    let dir = std::env::temp_dir().join(format!("pathcraft-recent-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let job_dir = std::fs::canonicalize(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../corpus/07-pocket-rect"
    ))
    .unwrap();
    // `canonicalize` gives a verbatim `\\?\` path on Windows, which takes no `/`: join it.
    let job = job_dir.join("job.json").to_str().unwrap().to_owned();
    let job_dir = job_dir.to_str().unwrap().to_owned();
    let machines = pathcraft_ui_egui::harness::library();
    let config = dir.join("pathcraft");
    let app = |dialog: &FakeDialog| {
        let engine = GuardedEngine {
            registry: Registry::new(),
            ctx: Ctx::new(Box::new(host::DesktopHost), machines.clone()),
        };
        Shell::new(Box::new(engine))
            .with_dialog(Box::new(dialog.clone()))
            .with_settings(Box::new(settings::ConfigStore::new(config.clone())))
    };
    let dialog = FakeDialog::default();
    let mut h = harness(app(&dialog));
    dialog.pick(&job);
    h.get_by_label("Open a job…").click();
    h.run();
    assert!(h.state().job().is_some(), "{:?}", h.state().problem_lines());
    let stored = std::fs::read_to_string(config.join("recent.json")).unwrap();
    // Read the list as JSON: a Windows path's backslashes are escaped in the file's text.
    let list: Value = serde_json::from_str(&stored).unwrap();
    assert_eq!(list["files"][0]["path"], json!(job), "{stored}");
    drop(h);

    // The next start reads it and lists it on the start screen.
    let h = harness(app(&dialog));
    assert_eq!(h.state().recent().entries().len(), 1);
    h.get_by_label(&format!("Recent job: job.json in {job_dir}"));
    drop(h);

    // A corrupt list: a notice, an empty list.
    std::fs::write(config.join("recent.json"), b"\x00garbage").unwrap();
    let h = harness(app(&dialog));
    assert!(h.state().recent().entries().is_empty());
    assert!(
        h.state()
            .notices()
            .iter()
            .any(|n| n.contains("recent files list is not valid JSON")),
        "{:?}",
        h.state().notices()
    );
    drop(h);
    std::fs::remove_dir_all(&dir).unwrap();
}

/// The window's close button (eframe's close request, M2b.14): with unsaved edits the close is
/// cancelled and the prompt asks; Don't save closes the window, and the close request that
/// follows is not cancelled again.
#[test]
fn closing_with_unsaved_edits_asks_first() {
    use pathcraft_ui_egui::egui::ViewportCommand;
    use pathcraft_ui_egui::egui::ViewportEvent;
    use pathcraft_ui_egui::egui::ViewportId;
    let engine = GuardedEngine {
        registry: Registry::new(),
        ctx: Ctx::new(
            Box::new(host::DesktopHost),
            pathcraft_ui_egui::harness::library(),
        ),
    };
    let mut h = harness(Shell::new(Box::new(engine)));
    h.get_by_label("New job").click();
    h.run();
    assert!(h.state().job().is_some());
    let close = |h: &mut pathcraft_ui_egui::harness::Harness<'_, Shell>| {
        if let Some(v) = h.input_mut().viewports.get_mut(&ViewportId::ROOT) {
            v.events.push(ViewportEvent::Close);
        }
        h.step();
        h.output()
            .viewport_output
            .get(&ViewportId::ROOT)
            .map(|v| v.commands.clone())
            .unwrap_or_default()
    };
    assert!(close(&mut h).contains(&ViewportCommand::CancelClose));
    h.run();
    assert_eq!(
        h.state().unsaved_prompt(),
        Some(&pathcraft_ui_egui::basics::Replace::Close)
    );
    h.get_by_label(pathcraft_ui_egui::basics::DONT_SAVE).click();
    h.step();
    let sent = h
        .output()
        .viewport_output
        .get(&ViewportId::ROOT)
        .map(|v| v.commands.clone())
        .unwrap_or_default();
    assert!(sent.contains(&ViewportCommand::Close), "{sent:?}");
    h.run();
    assert!(!close(&mut h).contains(&ViewportCommand::CancelClose));
}

/// The tool library (M2b.25) is `tools.json` in the configuration directory: the demo tools
/// before anything is stored, a tool saved from a job written there, and read again at the
/// next start.
#[test]
fn the_tool_library_persists_in_the_config_directory() {
    use pathcraft_ui_egui::harness::FakeDialog;
    use pathcraft_ui_egui::tool_library::Origin;
    let dir = std::env::temp_dir().join(format!("pathcraft-tools-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let job = std::fs::canonicalize(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../corpus/07-pocket-rect/job.json"
    ))
    .unwrap();
    let machines = pathcraft_ui_egui::harness::library();
    let config = dir.join("pathcraft");
    let app = |dialog: &FakeDialog| {
        let engine = GuardedEngine {
            registry: Registry::new(),
            ctx: Ctx::new(Box::new(host::DesktopHost), machines.clone()),
        };
        Shell::new(Box::new(engine))
            .with_dialog(Box::new(dialog.clone()))
            .with_settings(Box::new(settings::ConfigStore::new(config.clone())))
    };
    let dialog = FakeDialog::default();
    let mut h =
        pathcraft_ui_egui::harness::harness_sized(app(&dialog), pathcraft_ui_egui::harness::TALL);
    assert_eq!(h.state().tool_library().origin, Origin::Demo);
    dialog.pick(job.to_str().unwrap());
    h.get_by_label("Open a job…").click();
    h.run();
    let mut s = pathcraft_ui_egui::harness::Script::new(&mut h);
    s.click("Tool flat6");
    s.click("Save to library");
    let log: Vec<&str> = h.state().log().iter().map(|r| r.id.as_str()).collect();
    // The first change stores the demo tools as the library "My tools" in the folder.
    let stored = std::fs::read_to_string(config.join("tool-libraries").join("my-tools.json"))
        .unwrap_or_else(|e| panic!("{e}: {log:?} {:?}", h.state().problem_lines()));
    assert!(stored.contains("\"name\": \"My tools\""), "{stored}");
    assert!(!config.join("tools.json").exists());
    assert!(
        stored.contains("\"schema\": \"pathcraft.tools/1\""),
        "{stored}"
    );
    assert!(stored.contains("\"id\": \"flat6\""), "{stored}");
    drop(h);

    let h = harness(app(&dialog));
    assert_eq!(h.state().tool_library().origin, Origin::Stored);
    assert!(h.state().tool_library().tool("flat6").is_some());
    assert_eq!(h.state().libraries().len(), 1);
    assert_eq!(h.state().libraries()[0].name, "My tools");
    drop(h);
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A command that takes a while (the worker's tests).
struct Slow;
impl Command for Slow {
    const ID: &'static str = "test.slow";
    type Params = serde_json::Map<String, Value>;
    type Output = ();
    fn docs() -> CommandDocs {
        CommandDocs {
            summary: "Waits 1.5 s.".into(),
            body: String::new(),
            read_only: true,
            examples: vec![],
        }
    }
    fn run(_: &mut Ctx, _: Self::Params) -> Result<Output<()>, CommandError> {
        std::thread::sleep(std::time::Duration::from_millis(1500));
        Ok(Output::new(()))
    }
}

/// The guarded engine over the repository's machine library, with the test commands.
fn library_engine() -> GuardedEngine {
    let mut registry = Registry::new();
    registry.add::<Boom>();
    registry.add::<Slow>();
    GuardedEngine {
        registry,
        ctx: Ctx::new(
            Box::new(host::DesktopHost),
            pathcraft_ui_egui::harness::library(),
        ),
    }
}

/// A corpus job by its absolute path.
fn corpus(case: &str) -> String {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../corpus")
        .join(case)
        .join("job.json")
        .to_string_lossy()
        .into_owned()
}

/// Runs `id` on the worker as the shell runs a long command: started, then polled until done.
fn run_long(w: &mut worker::Worker, id: &str, params: Value) -> Result<Value, CommandError> {
    match w.start(id, params) {
        pathcraft_ui_egui::Started::Done(r) => r,
        pathcraft_ui_egui::Started::Running => loop {
            if let Some(r) = w.poll() {
                return r;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        },
    }
}

/// The same commands on the engine's thread and on the UI thread give byte-identical results:
/// the program, the report, the simulation and the scene (architecture §10).
#[test]
fn the_worker_gives_the_results_of_the_synchronous_path() {
    let job = corpus("01-block");
    let (mut w, thread) = worker::spawn(library_engine, std::time::Duration::ZERO).unwrap();
    let mut sync = library_engine();
    let steps: [(&str, Value); 6] = [
        ("job.open", json!({ "path": job })),
        ("job.run", json!({ "session": true })),
        ("sim.render_png", json!({ "session": true, "size": 1 })),
        (
            "sim.stock",
            json!({ "session": true, "at": 0, "max_cells": 20000 }),
        ),
        (
            "sim.advance",
            json!({ "session": true, "from": 0, "to": 5, "max_cells": 20000 }),
        ),
        ("view.scene", json!({ "session": true })),
    ];
    for (id, params) in steps {
        let expected = sync.invoke(id, params.clone());
        let got = if pathcraft_ui_egui::busy::is_long(id) {
            run_long(&mut w, id, params)
        } else {
            w.invoke(id, params)
        };
        assert!(expected.is_ok(), "{id}: {expected:?}");
        let text = |r: &Result<Value, CommandError>| serde_json::to_string(r).unwrap();
        assert_eq!(text(&got), text(&expected), "{id}");
    }
    drop(w);
    thread.finish(std::time::Duration::from_secs(5)).unwrap();
}

/// An engine that takes its time over every command, as a loaded machine does.
struct Slow200(GuardedEngine);

impl worker::Engine for Slow200 {
    fn run(
        &mut self,
        id: &str,
        params: Value,
        cancel: pathcraft_engine::Cancel,
        progress: pathcraft_engine::Progress,
    ) -> Result<Value, CommandError> {
        std::thread::sleep(std::time::Duration::from_millis(200));
        self.0.run(id, params, cancel, progress)
    }
}

/// A script's click waits for the engine's thread: a job opened on a slow engine is open
/// when the click returns, not a failed test because the frames ran out first.
#[test]
fn a_script_waits_for_a_slow_engine_thread() {
    use pathcraft_ui_egui::harness::Script;
    let (w, thread) =
        worker::spawn(|| Slow200(library_engine()), std::time::Duration::ZERO).unwrap();
    let mut h = harness(Shell::new(Box::new(w)));
    Script::new(&mut h).pick_file("Open…", &corpus("01-block"));
    assert!(!h.state().busy());
    assert!(
        h.state()
            .log()
            .iter()
            .any(|r| r.id == "job.open" && r.error.is_none())
    );
    drop(h);
    thread.finish(std::time::Duration::from_secs(5)).unwrap();
}

/// The shell over the engine's thread: Calculate all runs while frames go on, and the result is
/// the synchronous shell's (the same G-code, verdict and Commands tab).
#[test]
fn the_shell_calculates_on_the_engine_thread() {
    use pathcraft_ui_egui::harness::Script;
    let job = corpus("01-block");
    let mut outcome = Vec::new();
    for threaded in [true, false] {
        let mut thread = None;
        let engine: Box<dyn Dispatch> = if threaded {
            let (w, t) = worker::spawn(library_engine, std::time::Duration::ZERO).unwrap();
            thread = Some(t);
            Box::new(w)
        } else {
            Box::new(library_engine())
        };
        let mut h = harness(Shell::new(engine));
        Script::new(&mut h).pick_file("Open…", &job);
        assert!(h.state().log().iter().any(|r| r.id == "job.open"));
        h.get_by_label("Calculate all").click();
        h.step();
        if threaded {
            assert!(h.state().busy(), "{:?}", h.state().log().last());
        }
        for _ in 0..2000 {
            if !h.state().busy() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
            h.step();
        }
        assert!(!h.state().busy());
        h.run();
        let s = h.state();
        let gcode: Vec<(u64, String)> = s
            .program_files("top")
            .into_iter()
            .map(|(t, g)| (t, g.to_owned()))
            .collect();
        assert!(!gcode.is_empty());
        let log: Vec<String> = s.log().iter().map(|r| r.cli_line()).collect();
        outcome.push((gcode, s.verdict("top").map(|v| v.words()), log));
        drop(h);
        if let Some(t) = thread {
            t.finish(std::time::Duration::from_secs(5)).unwrap();
        }
    }
    assert_eq!(outcome[0], outcome[1]);
}

/// A panic on the engine's thread is caught there as on the UI thread: `internal_panic`, the
/// session reset, and the thread goes on.
#[test]
fn a_panic_on_the_engine_thread_is_caught() {
    let (mut w, thread) = worker::spawn(engine, std::time::Duration::ZERO).unwrap();
    let e = run_long(&mut w, "test.boom", json!({})).unwrap_err();
    assert_eq!(e.code, pathcraft_mcp::INTERNAL_PANIC);
    assert!(e.diagnostics.iter().any(|d| d.code == "session_reset"));
    assert!(w.invoke("command.list", json!({})).is_ok());
    drop(w);
    thread.finish(std::time::Duration::from_secs(5)).unwrap();
}

/// While a started command runs, the worker answers another at once (`command_running`), never
/// by waiting; the window closing then gives up on a command still running instead of hanging,
/// and joins a thread that is idle.
#[test]
// The test times that nothing waits; no time reaches a result.
#[allow(clippy::disallowed_methods)]
fn the_engine_thread_never_holds_the_window() {
    let (mut w, thread) = worker::spawn(library_engine, std::time::Duration::ZERO).unwrap();
    assert!(matches!(
        w.start("test.slow", json!({})),
        pathcraft_ui_egui::Started::Running
    ));
    let t = std::time::Instant::now();
    let e = w.invoke("command.list", json!({})).unwrap_err();
    assert_eq!(e.code, "command_running");
    assert!(matches!(
        w.start("job.run", json!({})),
        pathcraft_ui_egui::Started::Done(Err(_))
    ));
    assert!(w.poll().is_none());
    drop(w);
    let e = thread
        .finish(std::time::Duration::from_millis(10))
        .unwrap_err();
    assert!(e.contains("still running"), "{e}");
    assert!(t.elapsed() < std::time::Duration::from_secs(1));

    let (w, thread) = worker::spawn(library_engine, worker::GRACE).unwrap();
    drop(w);
    thread.finish(std::time::Duration::from_secs(5)).unwrap();
}

/// Cancel on the engine's thread (M2e.9): a `job.run` of `17-hemisphere-r25` cancelled while
/// it calculates returns `cancelled` promptly, the session keeps no program, and the thread
/// runs the next command normally. A cancel with nothing running, or after the result is in,
/// does nothing.
#[test]
// The test times how long a cancel takes; no time reaches a result.
#[allow(clippy::disallowed_methods)]
fn cancel_stops_a_long_calculation_on_the_engine_thread() {
    let (mut w, thread) = worker::spawn(library_engine, std::time::Duration::ZERO).unwrap();
    assert!(w.can_cancel());
    assert!(!w.cancel(), "nothing runs");
    w.invoke("job.open", json!({ "path": corpus("17-hemisphere-r25") }))
        .unwrap();
    assert!(matches!(
        w.start("job.run", json!({ "session": true })),
        pathcraft_ui_egui::Started::Running
    ));
    // Well into the calculation (its finishing passes, then their verification), which takes
    // about 40 s.
    std::thread::sleep(std::time::Duration::from_millis(1500));
    assert!(w.poll().is_none());
    let t = std::time::Instant::now();
    assert!(w.cancel());
    let result = loop {
        if let Some(r) = w.poll() {
            break r;
        }
        std::thread::sleep(std::time::Duration::from_millis(1));
    };
    let latency = t.elapsed();
    println!("cancel latency: {latency:?}");
    assert_eq!(result.unwrap_err().code, pathcraft_engine::code::CANCELLED);
    assert!(latency < std::time::Duration::from_secs(2), "{latency:?}");
    // Nothing of the calculation is in the session: the scene has no toolpath.
    let scene = run_long(&mut w, "view.scene", json!({ "session": true })).unwrap();
    assert!(scene["value"]["toolpath"].is_null(), "{}", scene["value"]);
    // The thread runs the next command normally, with a fresh token.
    w.invoke(
        "job.open",
        json!({ "path": corpus("01-block"), "discard": true }),
    )
    .unwrap();
    let ran = run_long(&mut w, "job.run", json!({ "session": true })).unwrap();
    assert!(ran["value"]["files"].is_array());
    assert!(!w.cancel(), "a cancel after the result is in does nothing");
    drop(w);
    thread.finish(std::time::Duration::from_secs(5)).unwrap();
}

/// The shell over the engine's thread: Calculate all on the hemisphere, then the overlay's
/// Cancel; the shell is idle again within a second or two, with no program, and says so.
#[test]
fn the_overlay_cancels_on_the_engine_thread() {
    let (w, thread) = worker::spawn(library_engine, worker::GRACE).unwrap();
    let dialog = pathcraft_ui_egui::harness::FakeDialog::default();
    dialog.pick(&corpus("17-hemisphere-r25"));
    let mut h = harness(Shell::new(Box::new(w)).with_dialog(Box::new(dialog)));
    let idle = |h: &mut pathcraft_ui_egui::harness::Harness<'_, Shell>| {
        for _ in 0..5000 {
            if !h.state().busy() {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
            h.step();
        }
        panic!("still busy");
    };
    h.get_by_label("Open…").click();
    h.step();
    assert!(h.state().log().iter().any(|r| r.id == "job.open"));
    // The 3D view loads the part (view.scene) on the engine's thread too.
    h.step();
    idle(&mut h);
    h.step();
    h.get_by_label("Calculate all").click();
    h.step();
    h.step();
    assert!(h.state().busy());
    h.get_by_label("Calculating toolpaths…");
    h.get_by_label(pathcraft_ui_egui::busy::CANCEL).click();
    h.step();
    idle(&mut h);
    assert!(h.state().program_files("top").is_empty());
    let last = h.state().log().iter().rfind(|r| r.id == "job.run").unwrap();
    assert_eq!(
        last.error.as_ref().map(|e| e.0.as_str()),
        Some(pathcraft_engine::code::CANCELLED)
    );
    drop(h);
    thread.finish(std::time::Duration::from_secs(5)).unwrap();
}

/// Start anywhere (M5.28): with no `--machines`, no `PATHCRAFT_*` variable and an empty
/// configuration directory, the app has the built-in machine library and examples, and the
/// start screen's pocket example opens from the binary and runs to a verified program; *Save*
/// of a built-in example is refused (the file is the binary's), never written.
#[test]
fn the_examples_come_grouped_by_kind_and_name_the_fonts_they_miss() {
    let (examples, note) = settings::examples(None, None);
    assert_eq!(note, None);
    // Each group once, in a block.
    let mut groups: Vec<&str> = examples.iter().map(|e| e.group.as_str()).collect();
    groups.dedup();
    assert_eq!(
        groups,
        [
            "Faces, profiles, pockets and holes",
            "3D surfaces",
            "Engraving and V-carving",
            "Laser",
            "Rotary axis",
        ]
    );
    let group_of = |name: &str| {
        examples
            .iter()
            .find(|e| e.name == name)
            .map(|e| e.group.clone())
            .unwrap()
    };
    assert_eq!(group_of("07-pocket-rect"), groups[0]);
    assert_eq!(group_of("17-hemisphere-r25"), groups[1]);
    assert_eq!(group_of("33-engrave-barrel"), groups[2]);
    assert_eq!(group_of("37-laser-dome"), groups[3]);
    assert_eq!(group_of("49-hex-bar"), groups[4]);
    assert_eq!(group_of("52-mounted-plate"), groups[0]);
    // Only 36 needs a font; with the font where PATHCRAFT_FONTS_DIR points, none.
    let missing: Vec<(&str, &[String])> = examples
        .iter()
        .filter(|e| !e.missing_fonts.is_empty())
        .map(|e| (e.name.as_str(), e.missing_fonts.as_slice()))
        .collect();
    assert_eq!(
        missing,
        [(
            "36-engrave-text",
            &["pathcraft-corpus-lines".to_owned()][..]
        )]
    );
    // Only the file's presence is checked here; the engine reads it when it computes.
    let fonts = std::env::temp_dir().join(format!("pathcraft-fonts-{}", std::process::id()));
    std::fs::create_dir_all(&fonts).unwrap();
    let (examples, _) = settings::examples(None, Some(&fonts));
    assert_eq!(
        examples
            .iter()
            .filter(|e| !e.missing_fonts.is_empty())
            .count(),
        1
    );
    for ext in ["svg", "jhf"] {
        let file = fonts.join(format!("pathcraft-corpus-lines.{ext}"));
        std::fs::write(&file, "font").unwrap();
        let (examples, _) = settings::examples(None, Some(&fonts));
        assert!(examples.iter().all(|e| e.missing_fonts.is_empty()), "{ext}");
        std::fs::remove_file(&file).unwrap();
    }
    std::fs::remove_dir_all(&fonts).unwrap();
}

#[test]
fn the_built_in_examples_open_from_any_directory() {
    let config = std::env::temp_dir().join(format!("pathcraft-anywhere-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&config);
    std::fs::create_dir_all(&config).unwrap();
    let cfg = config.to_str().unwrap().to_owned();
    let env = move |k: &str| (k == "PATHCRAFT_CONFIG_DIR").then(|| cfg.clone());
    let (machines, sources, notices) = library(None, &env);
    assert!(notices.is_empty(), "{notices:?}");
    assert!(machines.contains_key("generic-grbl-300x300"));
    let (examples, note) = settings::examples(None, None);
    assert_eq!(note, None);
    let pocket = examples
        .iter()
        .find(|e| e.name == "07-pocket-rect")
        .unwrap()
        .clone();
    assert_eq!(pocket.job, "builtin:examples/07-pocket-rect/job.json");
    let store = settings::ConfigStore::new(config.clone());
    assert!(pathcraft_ui_egui::files::Settings::exists(
        &store,
        &pocket.job
    ));
    assert!(!pathcraft_ui_egui::files::Settings::exists(
        &store,
        "builtin:examples/07-pocket-rect/nope.json"
    ));

    let mut engine = GuardedEngine {
        registry: Registry::new(),
        ctx: engine_ctx(machines, sources),
    };
    let opened = engine
        .invoke("job.open", json!({ "path": pocket.job }))
        .unwrap();
    assert_eq!(
        opened["value"]["job"]["meta"]["name"],
        json!("07-pocket-rect")
    );
    let out = config.join("pocket.nc");
    let run = engine
        .invoke(
            "job.run",
            json!({ "path": pocket.job, "output": out.to_str().unwrap() }),
        )
        .unwrap();
    assert_eq!(run["value"]["report"]["pass"], json!(true), "{run}");
    let err = engine.invoke("job.save", json!({})).unwrap_err();
    assert!(err.message.contains("read-only"), "{err:?}");
    std::fs::remove_dir_all(&config).unwrap();
}

/// M2l.11: playback's `sim.advance` runs beside the frames: started with no time to wait on a
/// slow engine it runs on, a command invoked meanwhile waits for it and gets its own answer,
/// and the advance's answer is kept for `poll_background`, the synchronous path's result.
#[test]
fn a_background_advance_runs_beside_the_frames() {
    let job = corpus("01-block");
    let (mut w, thread) =
        worker::spawn(|| Slow200(library_engine()), std::time::Duration::ZERO).unwrap();
    let mut sync = library_engine();
    for (id, params) in [
        ("job.open", json!({ "path": job })),
        ("job.run", json!({ "session": true })),
        (
            "sim.stock",
            json!({ "session": true, "at": 0, "max_cells": 20000 }),
        ),
    ] {
        sync.invoke(id, params.clone()).unwrap();
        run_long(&mut w, id, params).unwrap();
    }
    let advance = json!({ "session": true, "from": 0, "to": 5, "max_cells": 20000 });
    let expected = sync.invoke("sim.advance", advance.clone());
    assert!(w.poll_background(false).is_none(), "nothing runs");
    assert!(matches!(
        w.start_background("sim.advance", advance.clone(), 0.0),
        pathcraft_ui_egui::Started::Running
    ));
    // A second one is refused while the first runs.
    assert!(matches!(
        w.start_background("sim.advance", advance, 0.0),
        pathcraft_ui_egui::Started::Done(Err(_))
    ));
    // A command invoked meanwhile gets its own answer.
    let scene = w.invoke("view.scene", json!({ "session": true }));
    assert_eq!(
        serde_json::to_string(&scene).unwrap(),
        serde_json::to_string(&sync.invoke("view.scene", json!({ "session": true }))).unwrap()
    );
    let got = w.poll_background(false).expect("kept for the poll");
    let text = |r: &Result<Value, CommandError>| serde_json::to_string(r).unwrap();
    assert_eq!(text(&got), text(&expected));
    assert!(w.poll_background(true).is_none());
    drop(w);
    thread.finish(std::time::Duration::from_secs(5)).unwrap();
}
