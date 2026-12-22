//! M2i.7's exit criterion (D119): one job file gives one program. A job plans from its own
//! copies of its tools, so `job.run` on a saved job file writes the same program before and
//! after the library its tool came from changes; only `tools.sync` brings the change into the
//! job, and then the program changes. Run through the binary, with the user's libraries in
//! `tool-libraries/` of the configuration directory.

use serde_json::Value;
use serde_json::json;
use std::collections::BTreeMap;
use std::path::Path;
use std::path::PathBuf;
use std::process::Command;

const CORPUS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../corpus/07-pocket-rect");

fn tempdir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("pathcraft-libs-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// The CLI in `dir` with `config` as its configuration directory: exit code, JSON output and
/// stderr.
fn cli(dir: &Path, config: &Path, args: &[&str]) -> (i32, Value, String) {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_pathcraft-cli"));
    for (k, _) in std::env::vars_os() {
        if k.to_string_lossy().starts_with("PATHCRAFT_") {
            cmd.env_remove(k);
        }
    }
    cmd.env("PATHCRAFT_CONFIG_DIR", config);
    let out = cmd.args(args).current_dir(dir).output().unwrap();
    (
        out.status.code().unwrap(),
        serde_json::from_slice(&out.stdout).unwrap_or(Value::Null),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

/// The G-code files of `dir` by name.
fn programs(dir: &Path) -> BTreeMap<String, Vec<u8>> {
    std::fs::read_dir(dir)
        .unwrap()
        .filter_map(Result::ok)
        .filter(|e| e.path().extension().is_some_and(|x| x == "nc"))
        .map(|e| {
            (
                e.file_name().to_string_lossy().into_owned(),
                std::fs::read(e.path()).unwrap(),
            )
        })
        .collect()
}

/// Runs the job and returns the programs it wrote, removing them again.
fn run(dir: &Path, config: &Path) -> BTreeMap<String, Vec<u8>> {
    let (code, out, err) = cli(dir, config, &["run", "job.json", "-o", "out.nc"]);
    assert_eq!(code, 0, "{out} {err}");
    let written = programs(dir);
    assert!(!written.is_empty(), "{out}");
    for name in written.keys() {
        std::fs::remove_file(dir.join(name)).unwrap();
    }
    written
}

#[test]
fn job_run_gives_the_same_program_before_and_after_the_library_changes() {
    let dir = tempdir("work");
    let config = tempdir("config");
    let libraries = config.join("tool-libraries");
    std::fs::create_dir_all(&libraries).unwrap();
    std::fs::copy(Path::new(CORPUS).join("part.dxf"), dir.join("part.dxf")).unwrap();

    // The corpus job with its tool from the library "Shop", which holds it as the job does.
    let mut job: Value =
        serde_json::from_slice(&std::fs::read(Path::new(CORPUS).join("job.json")).unwrap())
            .unwrap();
    job["tools"][0]["library"] = json!("Shop");
    job["libraries"] = json!(["Shop"]);
    let job_text = serde_json::to_vec_pretty(&job).unwrap();
    std::fs::write(dir.join("job.json"), &job_text).unwrap();
    let library = |d: f64| {
        let mut tool = job["tools"][0].clone();
        tool.as_object_mut().unwrap().remove("library");
        tool["tool"]["cutter"]["d"] = json!(d);
        tool["tool"]["shank_d"] = json!(d);
        json!({ "schema": "pathcraft.tools/1", "name": "Shop", "tools": [tool] }).to_string()
    };
    let d = job["tools"][0]["tool"]["cutter"]["d"].as_f64().unwrap();
    std::fs::write(libraries.join("shop.json"), library(d)).unwrap();

    let (code, list, err) = cli(&dir, &config, &["call", "tools.list"]);
    assert_eq!(code, 0, "{err}");
    assert_eq!(list["value"][0]["name"], "Shop");
    let before = run(&dir, &config);

    // The library's tool gets thinner. The job file is the same, and so is its program.
    std::fs::write(libraries.join("shop.json"), library(d - 1.0)).unwrap();
    let after = run(&dir, &config);
    assert_eq!(after, before);
    assert_eq!(std::fs::read(dir.join("job.json")).unwrap(), job_text);

    // Only tools.sync brings the change into the job; it says what changed, and the program
    // follows.
    let params = json!({ "path": "job.json", "output": "job.json" }).to_string();
    let (code, out, err) = cli(&dir, &config, &["call", "tools.sync", &params]);
    assert_eq!(code, 0, "{out} {err}");
    assert_eq!(out["value"]["changes"][0]["tool"], "flat6");
    let said: Vec<&str> = out["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|d| d["message"].as_str())
        .collect();
    assert!(
        said.iter()
            .any(|m| m.starts_with("tool `flat6` from library `Shop`: cutter.d ")),
        "{said:?}"
    );
    let synced: Value =
        serde_json::from_slice(&std::fs::read(dir.join("job.json")).unwrap()).unwrap();
    assert_eq!(synced["tools"][0]["tool"]["cutter"]["d"], json!(d - 1.0));
    let changed = run(&dir, &config);
    assert_ne!(changed, before);

    std::fs::remove_dir_all(&dir).unwrap();
    std::fs::remove_dir_all(&config).unwrap();
}
