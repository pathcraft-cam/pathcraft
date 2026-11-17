//! Start anywhere (M5.28): the binary run from an empty directory with no `PATHCRAFT_*`
//! variable finds the built-in machine library and examples; the user's configuration directory
//! and the explicit library come first, in that order (architecture §9, "Where the data comes
//! from").

use serde_json::Value;
use serde_json::json;
use std::path::Path;
use std::path::PathBuf;
use std::process::Command;

const GRBL: &str = "generic-grbl-300x300";

fn tempdir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("pathcraft-anywhere-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// The CLI in `dir`, with no `PATHCRAFT_*` variable but those in `vars`: exit code, JSON output
/// and stderr.
fn cli(dir: &Path, vars: &[(&str, &Path)], args: &[&str]) -> (i32, Value, String) {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_pathcraft-cli"));
    for (k, _) in std::env::vars_os() {
        if k.to_string_lossy().starts_with("PATHCRAFT_") {
            cmd.env_remove(k);
        }
    }
    for (k, v) in vars {
        cmd.env(k, v);
    }
    let out = cmd.args(args).current_dir(dir).output().unwrap();
    (
        out.status.code().unwrap(),
        serde_json::from_slice(&out.stdout).unwrap_or(Value::Null),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

/// The GRBL machine of the repository, renamed.
fn renamed(name: &str) -> String {
    let text = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("../../machines/{GRBL}.json")),
    )
    .unwrap();
    let mut v: Value = serde_json::from_str(&text).unwrap();
    v["name"] = json!(name);
    v.to_string()
}

fn machine<'a>(list: &'a Value, id: &str) -> &'a Value {
    list["value"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["id"] == id)
        .unwrap_or_else(|| panic!("{id} not in {list}"))
}

/// The exit criterion of "Release packaging" for the CLI: from an empty directory, with no
/// variable and an empty configuration directory, the built-in machines are listed and the
/// corpus pocket job runs to a verified program.
#[test]
fn an_empty_directory_has_the_built_in_machines_and_examples() {
    let d = tempdir("empty");
    let cfg = tempdir("empty-config");
    let vars = [("PATHCRAFT_CONFIG_DIR", cfg.as_path())];
    let (code, list, err) = cli(&d, &vars, &["call", "machine.list"]);
    assert_eq!(code, 0, "{list} {err}");
    assert_eq!(err, "");
    let grbl = machine(&list, GRBL);
    assert_eq!(
        grbl["source"],
        json!(format!("builtin:machines/{GRBL}.json"))
    );
    assert!(grbl.get("shadows").is_none(), "{grbl}");
    let job = "builtin:examples/07-pocket-rect/job.json";
    let (code, v, err) = cli(&d, &vars, &["run", job, "-o", "pocket.nc"]);
    assert_eq!(code, 0, "{v} {err}");
    assert_eq!(v["value"]["report"]["pass"], json!(true), "{v}");
    assert!(d.join("pocket.nc").is_file());
    // A built-in file is never written.
    let (code, v, _) = cli(&d, &vars, &["run", job, "-o", "builtin:examples/x.nc"]);
    assert_eq!(code, 1, "{v}");
    assert!(
        v["error"]["message"]
            .as_str()
            .unwrap()
            .contains("read-only"),
        "{v}"
    );
    // --help names the built-in examples; --version the version.
    let out = Command::new(env!("CARGO_BIN_EXE_pathcraft-cli"))
        .arg("--help")
        .output()
        .unwrap();
    assert!(String::from_utf8_lossy(&out.stdout).contains("07-pocket-rect"));
    let out = Command::new(env!("CARGO_BIN_EXE_pathcraft-cli"))
        .arg("--version")
        .output()
        .unwrap();
    assert_eq!(
        String::from_utf8_lossy(&out.stdout).trim(),
        format!("pathcraft-cli {}", env!("CARGO_PKG_VERSION"))
    );
    for x in [d, cfg] {
        std::fs::remove_dir_all(x).unwrap();
    }
}

#[test]
fn user_machines_shadow_the_built_ins_and_the_explicit_library_wins() {
    let d = tempdir("shadow");
    let cfg = tempdir("shadow-config");
    std::fs::create_dir_all(cfg.join("machines")).unwrap();
    std::fs::write(cfg.join("machines/mine.json"), renamed("My router")).unwrap();
    let vars = [("PATHCRAFT_CONFIG_DIR", cfg.as_path())];
    let (code, list, _) = cli(&d, &vars, &["call", "machine.list"]);
    assert_eq!(code, 0, "{list}");
    let grbl = machine(&list, GRBL);
    assert_eq!(grbl["name"], "My router");
    assert_eq!(
        grbl["source"],
        json!(cfg.join("machines/mine.json").to_str().unwrap())
    );
    assert_eq!(
        grbl["shadows"],
        json!([format!("builtin:machines/{GRBL}.json")])
    );
    // The other built-ins are still there.
    machine(&list, "generic-linuxcnc-400x300");

    // $PATHCRAFT_MACHINES comes before the configuration directory, --machines before both.
    let env_dir = tempdir("shadow-env");
    std::fs::write(env_dir.join("env.json"), renamed("From the variable")).unwrap();
    let flag_dir = tempdir("shadow-flag");
    std::fs::write(flag_dir.join("flag.json"), renamed("From the flag")).unwrap();
    let vars = [
        ("PATHCRAFT_CONFIG_DIR", cfg.as_path()),
        ("PATHCRAFT_MACHINES", env_dir.as_path()),
    ];
    let (_, list, _) = cli(&d, &vars, &["call", "machine.list"]);
    assert_eq!(machine(&list, GRBL)["name"], "From the variable");
    let flag = flag_dir.to_str().unwrap();
    let (_, list, _) = cli(&d, &vars, &["--machines", flag, "call", "machine.list"]);
    let grbl = machine(&list, GRBL);
    assert_eq!(grbl["name"], "From the flag");
    assert_eq!(grbl["shadows"].as_array().unwrap().len(), 2, "{grbl}");
    // The MCP server loads the same library.
    let mut child = Command::new(env!("CARGO_BIN_EXE_pathcraft-cli"))
        .args(["--machines", flag, "mcp"])
        .env("PATHCRAFT_CONFIG_DIR", &cfg)
        .current_dir(&d)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    {
        use std::io::Write;
        let mut stdin = child.stdin.take().unwrap();
        writeln!(
            stdin,
            "{}",
            json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call",
            "params": { "name": "machine_list", "arguments": {} } })
        )
        .unwrap();
    }
    let out = child.wait_with_output().unwrap();
    let reply: Value = serde_json::from_slice(&out.stdout).unwrap();
    let list: Value =
        serde_json::from_str(reply["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(
        list["value"]
            .as_array()
            .unwrap()
            .iter()
            .find(|m| m["id"] == GRBL)
            .unwrap()["name"],
        "From the flag"
    );
    for x in [d, cfg, env_dir, flag_dir] {
        std::fs::remove_dir_all(x).unwrap();
    }
}

/// Golden rule 3: a malformed machine file of the user's is a warning naming the file, never a
/// panic, and the built-ins still load.
#[test]
fn a_malformed_user_machine_is_named_and_the_built_ins_still_load() {
    let d = tempdir("bad");
    let cfg = tempdir("bad-config");
    std::fs::create_dir_all(cfg.join("machines")).unwrap();
    std::fs::write(cfg.join("machines/broken.json"), "{ \"id\": [").unwrap();
    std::fs::write(cfg.join("machines/garbage.json"), [0xff, 0x00, 0xfe]).unwrap();
    let vars = [("PATHCRAFT_CONFIG_DIR", cfg.as_path())];
    let (code, list, err) = cli(&d, &vars, &["call", "machine.list"]);
    assert_eq!(code, 0, "{list} {err}");
    assert!(
        err.contains("broken.json") && err.contains("garbage.json"),
        "{err}"
    );
    assert!(!err.contains("panic"), "{err}");
    assert_eq!(
        machine(&list, GRBL)["source"],
        json!(format!("builtin:machines/{GRBL}.json"))
    );
    // A relative configuration directory is refused (the built-ins stay).
    let (code, list, _) = cli(
        &d,
        &[("PATHCRAFT_CONFIG_DIR", Path::new("rel"))],
        &["call", "machine.list"],
    );
    assert_eq!(code, 0);
    machine(&list, GRBL);
    for x in [d, cfg] {
        std::fs::remove_dir_all(x).unwrap();
    }
}
