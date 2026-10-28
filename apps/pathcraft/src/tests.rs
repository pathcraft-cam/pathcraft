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
