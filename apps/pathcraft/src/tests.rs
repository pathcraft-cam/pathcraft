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
    h.get_by_label("Calculate all");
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
    let args = |v: &[&str]| parse(&v.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>());
    assert_eq!(args(&[]), Ok(Args::default()));
    assert_eq!(
        args(&["--machines", "m"]),
        Ok(Args {
            machines: Some("m".into()),
            control: None
        })
    );
    assert_eq!(
        args(&["--control", "0", "--machines", "m"]),
        Ok(Args {
            machines: Some("m".into()),
            control: Some(0)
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
    assert!(args(&["x"]).unwrap_err().contains("unknown argument x"));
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
    let job_dir = job_dir.to_str().unwrap().to_owned();
    let job = format!("{job_dir}/job.json");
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
    assert!(stored.contains(&job), "{stored}");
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
    s.click("Edit tools");
    s.click("T1 flat6 · 6 mm flat");
    s.click("Save to library");
    let log: Vec<&str> = h.state().log().iter().map(|r| r.id.as_str()).collect();
    let stored = std::fs::read_to_string(config.join("tools.json"))
        .unwrap_or_else(|e| panic!("{e}: {log:?} {:?}", h.state().problem_lines()));
    assert!(
        stored.contains("\"schema\": \"pathcraft.tools/1\""),
        "{stored}"
    );
    assert!(stored.contains("\"id\": \"flat6\""), "{stored}");
    drop(h);

    let h = harness(app(&dialog));
    assert_eq!(h.state().tool_library().origin, Origin::Stored);
    assert!(h.state().tool_library().tool("flat6").is_some());
    drop(h);
    std::fs::remove_dir_all(&dir).unwrap();
}
