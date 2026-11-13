//! M2.8, the M2 exit criterion: a scripted UI test builds the M1 pocket job from scratch, and
//! its G-code is byte-identical to the CLI result.
//!
//! The UI side is the desktop shell in the headless harness, driven only by label (type, click,
//! choose, pick a file in the file dialog), on real files: the corpus drawing is imported from the repository and the program
//! is exported into a temporary directory. The CLI side is the real `pathcraft-cli` binary,
//! run on the corpus job file.

use pathcraft_engine::Host;
use pathcraft_mcp::host::load_machines;
use pathcraft_mcp::host::read_capped;
use pathcraft_mcp::host::write_atomic;
use pathcraft_ui_egui::Shell;
use pathcraft_ui_egui::harness::EngineDispatch;
use pathcraft_ui_egui::harness::Queryable;
use pathcraft_ui_egui::harness::Script;
use pathcraft_ui_egui::harness::TALL;
use pathcraft_ui_egui::harness::build_pocket_job;
use pathcraft_ui_egui::harness::harness_sized;
use serde_json::Value;
use std::path::Path;
use std::path::PathBuf;
use std::process::Command;

fn workspace() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap()
}

fn tempdir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("pathcraft-cli-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// The local file system, as the CLI's host reads and writes it (atomic writes).
struct Disk;

impl Host for Disk {
    fn read(&self, path: &str) -> Result<Vec<u8>, String> {
        read_capped(Path::new(path))
    }

    fn write(&mut self, path: &str, bytes: &[u8]) -> Result<(), String> {
        write_atomic(Path::new(path), bytes)
    }
}

/// `pathcraft-cli --machines <repo>/machines <args>`: exit code and JSON output.
fn cli(args: &[&str]) -> (i32, Value) {
    let out = Command::new(env!("CARGO_BIN_EXE_pathcraft-cli"))
        .args(["--machines", workspace().join("machines").to_str().unwrap()])
        .args(args)
        .output()
        .unwrap();
    let json = serde_json::from_slice(&out.stdout).unwrap_or(Value::Null);
    (out.status.code().unwrap(), json)
}

fn path(p: &Path) -> &str {
    p.to_str().unwrap()
}

/// The M2 exit criterion "a scripted UI test builds the M1 pocket job from scratch; its G-code
/// is byte-identical to the CLI result": the shell builds `corpus/07-pocket-rect` from a new
/// job through its editors (`harness::build_pocket_job`), calculates it and exports it through
/// the Export tab; `pathcraft-cli run` on the corpus job writes the same bytes, and so does
/// `pathcraft-cli run` on the job file the UI saved. Both equal the corpus golden.
#[test]
fn the_scripted_ui_builds_the_pocket_job_byte_identical_to_the_cli() {
    let root = workspace();
    let corpus = root.join("corpus/07-pocket-rect");
    let dir = tempdir("ui-script");
    let ui_nc = dir.join("ui.nc");
    let ui_job = dir.join("ui.pcjob.json");

    // The UI: the machine library as the CLI loads it, files on disk.
    let (machines, problems) = load_machines(path(&root.join("machines")));
    assert!(problems.is_empty(), "{problems:?}");
    let dispatch = EngineDispatch::over(Box::new(Disk), machines);
    let mut h = harness_sized(Shell::new(Box::new(dispatch)), TALL);
    let mut s = Script::new(&mut h);
    build_pocket_job(&mut s, path(&corpus.join("part.dxf"))).unwrap();
    s.click("Calculate all");
    s.click("Export");
    s.pick_file("Export G-code…", path(&ui_nc));
    // What it wrote is the export's toast (the Export tab shows no state, D62).
    s.h.get_by_label_contains("ui.nc: T1, ");
    s.click("Job");
    s.pick_file("Save as…", path(&ui_job));
    let errors: Vec<_> = h
        .state()
        .log()
        .iter()
        .filter(|r| r.error.is_some())
        .collect();
    assert!(errors.is_empty(), "{errors:?}");
    // Only commands the CLI has: each logged command is a `pathcraft-cli call` line.
    let registry = pathcraft_engine::Registry::new();
    assert!(
        h.state()
            .log()
            .iter()
            .all(|r| registry.get(&r.id).is_some())
    );
    let ui = std::fs::read(&ui_nc).unwrap();

    // The CLI on the corpus job.
    let cli_nc = dir.join("cli.nc");
    let (code, v) = cli(&["run", path(&corpus.join("job.json")), "-o", path(&cli_nc)]);
    assert_eq!(code, 0, "{v}");
    let from_cli = std::fs::read(&cli_nc).unwrap();
    assert!(!from_cli.is_empty());
    assert!(
        ui == from_cli,
        "the UI's program differs from the CLI's:\n--- ui\n{}\n--- cli\n{}",
        String::from_utf8_lossy(&ui),
        String::from_utf8_lossy(&from_cli)
    );

    // The job file the UI saved runs in the CLI to the same bytes.
    let saved_nc = dir.join("saved.nc");
    let (code, v) = cli(&["run", path(&ui_job), "-o", path(&saved_nc)]);
    assert_eq!(code, 0, "{v}");
    assert_eq!(std::fs::read(&saved_nc).unwrap(), from_cli);

    // And the corpus golden.
    let golden = std::fs::read(root.join("tests/golden/07-pocket-rect/expected.nc")).unwrap();
    assert_eq!(from_cli, golden);
    std::fs::remove_dir_all(&dir).unwrap();
}
