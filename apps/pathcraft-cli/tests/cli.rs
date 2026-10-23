//! The real binary on real files: exit codes and JSON output.

use pathcraft_engine::commands::job::example_job_with;
use pathcraft_engine::sha256;
use pathcraft_geom::Vec3;
use pathcraft_mesh::Mesh;
use serde_json::Value;
use serde_json::json;
use std::path::Path;
use std::path::PathBuf;
use std::process::Command;

fn workspace() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn run(dir: &Path, args: &[&str]) -> (i32, Value) {
    let out = Command::new(env!("CARGO_BIN_EXE_pathcraft-cli"))
        .args(["--machines", workspace().join("machines").to_str().unwrap()])
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    let code = out.status.code().unwrap();
    let json = serde_json::from_slice(&out.stdout).unwrap_or(Value::Null);
    (code, json)
}

fn block(dir: &Path) {
    let (lo, hi) = (Vec3::ZERO, Vec3::new(100.0, 60.0, 20.0));
    let c = |i: usize| {
        Vec3::new(
            if i & 1 == 0 { lo.x } else { hi.x },
            if i & 2 == 0 { lo.y } else { hi.y },
            if i & 4 == 0 { lo.z } else { hi.z },
        )
    };
    let tris = vec![
        [0, 2, 3],
        [0, 3, 1],
        [4, 5, 7],
        [4, 7, 6],
        [0, 1, 5],
        [0, 5, 4],
        [2, 6, 7],
        [2, 7, 3],
        [0, 4, 6],
        [0, 6, 2],
        [1, 3, 7],
        [1, 7, 5],
    ];
    let stl = pathcraft_mesh::stl::write_binary(&Mesh::new((0..8).map(c).collect(), tris).unwrap());
    let job = example_job_with(|v| v["parts"][0]["source"]["sha256"] = json!(sha256::hex(&stl)));
    std::fs::write(dir.join("part.stl"), &stl).unwrap();
    std::fs::write(
        dir.join("job.json"),
        serde_json::to_vec_pretty(&job).unwrap(),
    )
    .unwrap();
}

fn tempdir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("pathcraft-cli-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

#[test]
fn validate_import_and_generate() {
    let d = tempdir("ok");
    block(&d);
    let (code, v) = run(&d, &["validate", "job.json"]);
    assert_eq!(code, 0, "{v}");
    assert_eq!(v["value"]["operations"], json!(1));
    let (code, v) = run(&d, &["import", "part.stl"]);
    assert_eq!(code, 0, "{v}");
    assert_eq!(v["value"]["bbox"]["size"], json!([100.0, 60.0, 20.0]));
    assert_eq!(v["diagnostics"][0]["code"], json!("bounding_box"));
    let (code, v) = run(&d, &["generate", "job.json"]);
    assert_eq!(code, 0, "{v}");
    assert_eq!(v["value"]["operations"][0]["chains"], json!(1));
    let (code, v) = run(&d, &["call", "command.list"]);
    assert_eq!(code, 0);
    assert!(v["value"].as_array().unwrap().len() >= 5);
    std::fs::remove_dir_all(&d).unwrap();
}

#[test]
fn failures_are_json_with_exit_code_1_and_usage_errors_exit_2() {
    let d = tempdir("bad");
    let (code, v) = run(&d, &["validate", "missing.json"]);
    assert_eq!(code, 1);
    assert_eq!(v["ok"], json!(false));
    assert_eq!(v["error"]["code"], json!("io"));
    let (code, _) = run(&d, &["frobnicate"]);
    assert_eq!(code, 2);
    std::fs::write(d.join("garbage.stl"), [0u8, 1, 2, 3]).unwrap();
    let (code, v) = run(&d, &["import", "garbage.stl"]);
    assert_eq!(
        (code, v["error"]["code"].clone()),
        (1, json!("import_failed"))
    );
    std::fs::remove_dir_all(&d).unwrap();
}
