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
    std::fs::write(
        d.join("plate.svg"),
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="40mm" height="10mm" viewBox="0 0 40 10"><rect width="40" height="10"/></svg>"#,
    )
    .unwrap();
    let (code, v) = run(&d, &["import", "plate.svg"]);
    assert_eq!(code, 0, "{v}");
    assert_eq!(v["value"]["curves"], json!(1));
    assert_eq!(v["value"]["bbox"]["size"], json!([40.0, 10.0, 0.0]));
    let (code, v) = run(&d, &["generate", "job.json"]);
    assert_eq!(code, 0, "{v}");
    assert_eq!(v["value"]["operations"][0]["chains"], json!(1));
    let (code, v) = run(&d, &["call", "command.list"]);
    assert_eq!(code, 0);
    assert!(v["value"].as_array().unwrap().len() >= 5);
    std::fs::remove_dir_all(&d).unwrap();
}

/// A drawing in inches is read in inches without `--inch`: the CLI leaves the units to the file
/// when it is not told otherwise, as the app does.
#[test]
fn import_reads_a_file_in_the_units_it_states() {
    let d = tempdir("inch-dxf");
    let mut dxf = String::from(
        "0\nSECTION\n2\nHEADER\n9\n$INSUNITS\n70\n1\n0\nENDSEC\n0\nSECTION\n2\nENTITIES\n\
         0\nLWPOLYLINE\n8\n0\n90\n4\n70\n1\n",
    );
    for (x, y) in [(0, 0), (2, 0), (2, 1), (0, 1)] {
        dxf += &format!("10\n{x}\n20\n{y}\n");
    }
    dxf += "0\nENDSEC\n0\nEOF\n";
    std::fs::write(d.join("tag.dxf"), dxf).unwrap();
    let (code, v) = run(&d, &["import", "tag.dxf"]);
    assert_eq!(code, 0, "{v}");
    assert_eq!(v["value"]["units_in_file"], json!("inch"), "{v}");
    assert_eq!(v["value"]["bbox"]["size"], json!([50.8, 25.4, 0.0]), "{v}");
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

/// Runs `pathcraft-cli mcp` with `args`, sends `requests` one per line, closes stdin and returns
/// the responses by id.
fn mcp(args: &[&str], requests: &[Value]) -> (i32, Vec<Value>) {
    use std::io::Write;
    let mut child = Command::new(env!("CARGO_BIN_EXE_pathcraft-cli"))
        .args([
            "--machines",
            workspace().join("machines").to_str().unwrap(),
            "mcp",
        ])
        .args(args)
        .current_dir(std::env::temp_dir())
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    for r in requests {
        writeln!(stdin, "{r}").unwrap();
    }
    drop(stdin);
    let out = child.wait_with_output().unwrap();
    let lines = out
        .stdout
        .split(|b| *b == b'\n')
        .filter(|l| !l.is_empty())
        .map(|l| serde_json::from_slice(l).unwrap())
        .collect();
    (out.status.code().unwrap(), lines)
}

fn call_tool(id: i64, name: &str, args: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "method": "tools/call",
            "params": { "name": name, "arguments": args } })
}

fn tool_result(r: &Value) -> (bool, Value) {
    let res = &r["result"];
    (
        res["isError"].as_bool().unwrap(),
        serde_json::from_str(res["content"][0]["text"].as_str().unwrap()).unwrap(),
    )
}

#[test]
fn mcp_server_lists_tools_and_validates_a_job_in_its_root() {
    let base = tempdir("mcp");
    let d = base.join("ws");
    std::fs::create_dir_all(&d).unwrap();
    block(&d);
    block(&base); // a valid job outside the root, reached by `../job.json`
    let root = d.to_str().unwrap();
    let (code, r) = mcp(
        &["--root", root],
        &[
            json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
                "protocolVersion": "2025-06-18", "capabilities": {},
                "clientInfo": { "name": "test", "version": "0" } } }),
            json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }),
            json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" }),
            call_tool(3, "job_validate", json!({ "path": "job.json" })),
            call_tool(
                4,
                "job_validate",
                json!({ "path": d.join("job.json").to_str().unwrap() }),
            ),
            call_tool(5, "job_validate", json!({ "path": "../job.json" })),
        ],
    );
    assert_eq!(code, 0);
    assert_eq!(r.len(), 5, "{r:?}");
    assert_eq!(r[0]["id"], json!(1));
    assert_eq!(r[0]["result"]["protocolVersion"], json!("2025-06-18"));
    assert!(
        r[0]["result"]["instructions"]
            .as_str()
            .unwrap()
            .contains("workspace roots")
    );
    let tools = r[1]["result"]["tools"].as_array().unwrap();
    let names: Vec<&str> = tools.iter().map(|t| t["name"].as_str().unwrap()).collect();
    for n in [
        "command_list",
        "command_describe",
        "job_validate",
        "part_import",
        "toolpath_generate",
        "job_run",
        "gcode_verify",
    ] {
        assert!(names.contains(&n), "{n} missing from {names:?}");
    }
    for i in [2, 3] {
        let (err, v) = tool_result(&r[i]);
        assert!(!err, "{v}");
        assert_eq!(v["value"]["operations"], json!(1));
    }
    let (err, v) = tool_result(&r[4]);
    assert!(err);
    assert_eq!(v["code"], json!("io"));
    assert!(
        v["message"]
            .as_str()
            .unwrap()
            .contains("outside the workspace roots"),
        "{v}"
    );
    std::fs::remove_dir_all(&base).unwrap();
}

#[test]
fn mcp_without_a_root_refuses_files_and_survives_garbage() {
    let d = tempdir("mcp-noroot");
    block(&d);
    let (code, r) = mcp(
        &[],
        &[
            json!("just a string"),
            call_tool(
                1,
                "job_validate",
                json!({ "path": d.join("job.json").to_str().unwrap() }),
            ),
            json!({ "jsonrpc": "2.0", "id": 2, "method": "ping" }),
        ],
    );
    assert_eq!(code, 0);
    assert_eq!(r[0]["error"]["code"], json!(-32600));
    let (err, v) = tool_result(&r[1]);
    assert!(err);
    assert!(
        v["message"]
            .as_str()
            .unwrap()
            .contains("without a workspace root")
    );
    assert_eq!(r[2]["result"], json!({}));
    // A root that does not exist is a usage error.
    let (code, _) = mcp(&["--root", d.join("missing").to_str().unwrap()], &[]);
    assert_eq!(code, 2);
    std::fs::remove_dir_all(&d).unwrap();
}

/// Until `job.run` exists (M0.5), the M0 exit criterion "CLI and MCP give the same output" is
/// checked on `toolpath.generate`.
#[test]
fn mcp_and_cli_generate_the_same_value() {
    let d = tempdir("mcp-same");
    block(&d);
    let (code, cli) = run(&d, &["generate", "job.json"]);
    assert_eq!(code, 0, "{cli}");
    let (_, r) = mcp(
        &["--root", d.to_str().unwrap()],
        &[call_tool(
            1,
            "toolpath_generate",
            json!({ "path": "job.json" }),
        )],
    );
    let (err, v) = tool_result(&r[0]);
    assert!(!err, "{v}");
    assert_eq!(v["value"], cli["value"]);
    assert_eq!(v["diagnostics"], cli["diagnostics"]);
    std::fs::remove_dir_all(&d).unwrap();
}

#[test]
fn run_writes_a_verified_program_and_verify_reads_it() {
    let d = tempdir("run");
    block(&d);
    let (code, v) = run(&d, &["run", "job.json", "-o", "out.nc"]);
    assert_eq!(code, 0, "{v}");
    assert_eq!(v["value"]["report"]["pass"], json!(true));
    let text = std::fs::read_to_string(d.join("out.nc")).unwrap();
    assert!(text.starts_with("(PathCraft job: block)\n") && text.ends_with("M30\n"));
    let (code, v) = run(&d, &["verify", "out.nc", "--job", "job.json"]);
    assert_eq!((code, v["value"]["pass"].clone()), (0, json!(true)), "{v}");
    std::fs::write(d.join("bad.nc"), text.replacen("G21\n", "", 1)).unwrap();
    let (code, v) = run(&d, &["verify", "bad.nc", "--job", "job.json"]);
    assert_eq!((code, v["value"]["pass"].clone()), (1, json!(false)), "{v}");
    std::fs::remove_dir_all(&d).unwrap();
}

/// A job with a 20 × 10 mm tag drawn in `tag.dxf`, profiled from outside with the 6 mm end
/// mill on a 100 × 60 mm stock, in `dir`.
fn tag_job(dir: &Path) {
    let mut dxf = String::from(
        "0\nSECTION\n2\nHEADER\n9\n$INSUNITS\n70\n4\n0\nENDSEC\n0\nSECTION\n2\nENTITIES\n\
         0\nLWPOLYLINE\n8\n0\n90\n4\n70\n1\n",
    );
    for (x, y) in [(0, 0), (20, 0), (20, 10), (0, 10)] {
        dxf += &format!("10\n{x}\n20\n{y}\n");
    }
    dxf += "0\nENDSEC\n0\nEOF\n";
    let job = example_job_with(|v| {
        v["parts"] = json!([{
            "id": "tag",
            "source": { "path": "tag.dxf", "sha256": sha256::hex(dxf.as_bytes()), "format": "dxf" },
            "transform": [[1, 0, 0, 0], [0, 1, 0, 0], [0, 0, 1, 21]]
        }]);
        v["setups"][0]["stock"]["shape"]["box"] = json!({ "min": [0, 0, 0], "max": [100, 60, 21] });
        v["setups"][0]["operations"][0]["kind"] = json!({ "profile": {} });
        v["setups"][0]["operations"][0]["heights"] = json!({ "bottom": -3.0 });
    });
    std::fs::write(dir.join("tag.dxf"), dxf).unwrap();
    std::fs::write(
        dir.join("job.json"),
        serde_json::to_vec_pretty(&job).unwrap(),
    )
    .unwrap();
}

/// `nest` writes the job with the placements `call job.nest` gives, the same bytes for the same
/// seed; the written job runs and verifies; a nest that fails writes nothing.
#[test]
fn nest_writes_the_nested_job() {
    let d = tempdir("nest");
    tag_job(&d);
    let before = std::fs::read(d.join("job.json")).unwrap();
    let args = [
        "--copies", "tag=5", "--gap", "1", "--seed", "7", "--budget", "8",
    ];
    let nest = |out: &str| {
        run(
            &d,
            &[&["nest", "job.json", "-o", out][..], &args[..]].concat(),
        )
    };
    let (code, v) = nest("nested.json");
    assert_eq!(code, 0, "{v}");
    assert_eq!(v["ok"], json!(true));
    let value = &v["value"];
    assert_eq!(value["separation"], json!(7.0));
    assert_eq!(value["gap"], json!(1.0));
    assert_eq!(value["seed"], json!(7));
    assert_eq!(value["budget"], json!(8));
    assert_eq!(value["instances"].as_array().unwrap().len(), 5);
    assert!(value["min_gap"].as_f64().unwrap() >= 7.0, "{v}");
    assert!(value.get("job").is_none());
    assert_eq!(value["written"]["path"], json!("nested.json"));
    let bytes = std::fs::read(d.join("nested.json")).unwrap();
    assert_eq!(value["written"]["sha256"], json!(sha256::hex(&bytes)));
    assert_eq!(std::fs::read(d.join("job.json")).unwrap(), before);

    // The file holds what `call job.nest` returns for the same parameters.
    let stored: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(stored["setups"][0]["nesting"]["gap"], json!(1.0));
    assert_eq!(
        stored["setups"][0]["nesting"]["instances"],
        value["instances"]
    );
    let params = json!({
        "path": "job.json", "parts": [{ "part": "tag", "copies": 5 }],
        "gap": 1, "seed": 7, "budget": 8
    });
    let (code, called) = run(&d, &["call", "job.nest", &params.to_string()]);
    assert_eq!(code, 0, "{called}");
    assert_eq!(called["value"]["job"], stored);

    // The same seed gives the same bytes; the job file itself may be the output.
    let (code, _) = nest("again.json");
    assert_eq!(code, 0);
    assert_eq!(std::fs::read(d.join("again.json")).unwrap(), bytes);
    std::fs::copy(d.join("job.json"), d.join("own.json")).unwrap();
    let (code, v) = run(
        &d,
        &[&["nest", "own.json", "-o", "own.json"][..], &args[..]].concat(),
    );
    assert_eq!(code, 0, "{v}");
    assert_eq!(std::fs::read(d.join("own.json")).unwrap(), bytes);
    // Nested again without options it keeps its instances and its gap.
    let (code, v) = run(&d, &["nest", "own.json", "-o", "own.json", "--seed", "7"]);
    assert_eq!(code, 0, "{v}");
    assert_eq!(v["value"]["instances"].as_array().unwrap().len(), 5);
    assert_eq!(v["value"]["separation"], json!(7.0));

    // The nested job is a job like any other: it runs and verifies.
    let (code, v) = run(&d, &["run", "nested.json", "-o", "out.nc"]);
    assert_eq!(code, 0, "{v}");
    assert_eq!(v["value"]["report"]["pass"], json!(true));
    assert!(d.join("out.nc").exists());

    // Too many copies: exit code 1, the instances named, nothing written.
    let (code, v) = run(
        &d,
        &["nest", "job.json", "-o", "full.json", "--copies", "tag=80"],
    );
    assert_eq!((code, v["ok"].clone()), (1, json!(false)), "{v}");
    assert_eq!(v["error"]["code"], json!("does_not_fit"));
    assert!(!d.join("full.json").exists());
    let (code, v) = run(
        &d,
        &["nest", "job.json", "-o", "full.json", "--copies", "lid=2"],
    );
    assert_eq!(
        (code, v["error"]["code"].clone()),
        (1, json!("unknown_reference"))
    );
    // Bad usage: no output, a count that is none.
    for bad in [
        &["nest", "job.json"][..],
        &["nest", "job.json", "-o", "x.json", "--copies", "tag"],
        &["nest", "job.json", "-o", "x.json", "--gap", "nan"],
    ] {
        let (code, _) = run(&d, bad);
        assert_eq!(code, 2, "{bad:?}");
    }
    assert!(!d.join("full.json").exists() && !d.join("x.json").exists());
    std::fs::remove_dir_all(&d).unwrap();
}

/// `--copies <part>=0` places none of a part: one the setup machines stays where it lies
/// (`fixed`) and the others are packed around it; with no copy of anything there is nothing to
/// nest and nothing is written.
#[test]
fn nest_with_no_copy_of_a_part_leaves_it_where_it_lies() {
    let d = tempdir("nest-zero");
    tag_job(&d);
    // A second part, a 20 × 10 mm lid drawn at (60, 30), profiled like the tag.
    let mut dxf = String::from(
        "0\nSECTION\n2\nHEADER\n9\n$INSUNITS\n70\n4\n0\nENDSEC\n0\nSECTION\n2\nENTITIES\n\
         0\nLWPOLYLINE\n8\n0\n90\n4\n70\n1\n",
    );
    for (x, y) in [(60, 30), (80, 30), (80, 40), (60, 40)] {
        dxf += &format!("10\n{x}\n20\n{y}\n");
    }
    dxf += "0\nENDSEC\n0\nEOF\n";
    let mut job: Value =
        serde_json::from_slice(&std::fs::read(d.join("job.json")).unwrap()).unwrap();
    let mut lid = job["parts"][0].clone();
    lid["id"] = json!("lid");
    lid["source"]["path"] = json!("lid.dxf");
    lid["source"]["sha256"] = json!(sha256::hex(dxf.as_bytes()));
    job["parts"].as_array_mut().unwrap().push(lid);
    let mut op = job["setups"][0]["operations"][0].clone();
    op["id"] = json!("op-lid");
    op["geometry"] = json!({ "part": "lid" });
    job["setups"][0]["operations"][0]["geometry"] = json!({ "part": "tag" });
    job["setups"][0]["operations"]
        .as_array_mut()
        .unwrap()
        .push(op);
    std::fs::write(d.join("lid.dxf"), dxf).unwrap();
    std::fs::write(d.join("job.json"), serde_json::to_vec_pretty(&job).unwrap()).unwrap();

    let (code, v) = run(
        &d,
        &[
            "nest",
            "job.json",
            "-o",
            "nested.json",
            "--copies",
            "tag=3",
            "--copies",
            "lid=0",
            "--seed",
            "7",
        ],
    );
    assert_eq!(code, 0, "{v}");
    assert_eq!(v["value"]["fixed"], json!(["lid"]));
    let inst = v["value"]["instances"].as_array().unwrap();
    assert_eq!(inst.len(), 3);
    assert!(inst.iter().all(|i| i["part"] == json!("tag")), "{v}");
    let stored: Value =
        serde_json::from_slice(&std::fs::read(d.join("nested.json")).unwrap()).unwrap();
    assert_eq!(
        stored["setups"][0]["nesting"]["instances"],
        v["value"]["instances"]
    );
    // The lid is machined where it lies, the tags around it: the job runs and verifies.
    let (code, v) = run(&d, &["run", "nested.json", "-o", "out.nc"]);
    assert_eq!(code, 0, "{v}");
    assert_eq!(v["value"]["report"]["pass"], json!(true));

    // No copy of any part: the command refuses, and writes nothing.
    let (code, v) = run(
        &d,
        &[
            "nest",
            "job.json",
            "-o",
            "none.json",
            "--copies",
            "tag=0",
            "--copies",
            "lid=0",
        ],
    );
    assert_eq!(
        (code, v["error"]["code"].clone()),
        (1, json!("invalid_params")),
        "{v}"
    );
    assert!(!d.join("none.json").exists());
    std::fs::remove_dir_all(&d).unwrap();
}

/// M0 exit criterion: `pathcraft-cli run` and the same call through MCP `job_run` produce
/// byte-identical output, and both include a passing verify report.
#[test]
fn cli_run_and_mcp_job_run_write_identical_bytes() {
    let d = tempdir("run-mcp");
    block(&d);
    let (code, cli) = run(&d, &["run", "job.json", "-o", "cli.nc"]);
    assert_eq!(code, 0, "{cli}");
    let (code, r) = mcp(
        &["--root", d.to_str().unwrap()],
        &[call_tool(
            1,
            "job_run",
            json!({ "path": "job.json", "output": "mcp.nc" }),
        )],
    );
    assert_eq!(code, 0);
    let (err, v) = tool_result(&r[0]);
    assert!(!err, "{v}");
    assert_eq!(v["value"]["report"]["pass"], json!(true));
    assert_eq!(cli["value"]["report"]["pass"], json!(true));
    let a = std::fs::read(d.join("cli.nc")).unwrap();
    let b = std::fs::read(d.join("mcp.nc")).unwrap();
    assert_eq!(a, b);
    assert_eq!(
        v["value"]["files"][0]["sha256"],
        cli["value"]["files"][0]["sha256"]
    );
    assert_eq!(v["value"]["report"], cli["value"]["report"]);
    std::fs::remove_dir_all(&d).unwrap();
}

/// The M0 exit criterion on the committed corpus file itself:
/// `pathcraft-cli run corpus/01-block/job.json -o out.nc` and MCP `job_run` write the same
/// bytes, both with a passing report, and they equal the golden.
#[test]
fn corpus_01_block_cli_and_mcp_write_the_golden_bytes() {
    let d = tempdir("corpus-01");
    let ws = workspace().canonicalize().unwrap();
    let job = ws.join("corpus/01-block/job.json");
    let (code, cli) = run(
        &ws,
        &[
            "run",
            job.to_str().unwrap(),
            "-o",
            d.join("cli.nc").to_str().unwrap(),
        ],
    );
    assert_eq!(code, 0, "{cli}");
    let (code, r) = mcp(
        &[
            "--root",
            ws.to_str().unwrap(),
            "--root",
            d.to_str().unwrap(),
        ],
        &[call_tool(
            1,
            "job_run",
            json!({ "path": job.to_str().unwrap(), "output": d.join("mcp.nc").to_str().unwrap() }),
        )],
    );
    assert_eq!(code, 0);
    let (err, v) = tool_result(&r[0]);
    assert!(!err, "{v}");
    assert_eq!(v["value"]["report"]["pass"], json!(true));
    assert_eq!(cli["value"]["report"]["pass"], json!(true));
    let a = std::fs::read(d.join("cli.nc")).unwrap();
    assert_eq!(a, std::fs::read(d.join("mcp.nc")).unwrap());
    assert_eq!(
        a,
        std::fs::read(ws.join("tests/golden/01-block/expected.nc")).unwrap()
    );
    std::fs::remove_dir_all(&d).unwrap();
}

#[test]
fn render_writes_a_png_of_the_setup_or_of_gcode_files() {
    let d = tempdir("render");
    block(&d);
    let (code, v) = run(&d, &["render", "job.json", "-o", "stock.png"]);
    assert_eq!(code, 0, "{v}");
    assert_eq!(v["value"]["pass"], json!(true));
    let png = std::fs::read(d.join("stock.png")).unwrap();
    assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"));
    assert_eq!(v["value"]["sha256"], json!(sha256::hex(&png)));
    assert_eq!(v["value"]["width"], json!(1024));
    // No G-code is written by a render.
    assert!(
        !std::fs::read_dir(&d)
            .unwrap()
            .any(|f| { f.unwrap().path().extension().is_some_and(|e| e == "nc") })
    );
    // The posted program read back renders to the same bytes; a broken one fails with exit 1
    // and is still drawn.
    let (code, _) = run(&d, &["run", "job.json", "-o", "out.nc"]);
    assert_eq!(code, 0);
    let (code, v2) = run(
        &d,
        &["render", "job.json", "-o", "file.png", "--gcode", "out.nc"],
    );
    assert_eq!(code, 0, "{v2}");
    assert_eq!(std::fs::read(d.join("file.png")).unwrap(), png);
    let text = std::fs::read_to_string(d.join("out.nc")).unwrap();
    std::fs::write(d.join("bad.nc"), text.replacen("G21\n", "", 1)).unwrap();
    let (code, v3) = run(
        &d,
        &[
            "render", "job.json", "-o", "bad.png", "--gcode", "bad.nc", "--size", "64",
        ],
    );
    assert_eq!(
        (code, v3["value"]["pass"].clone()),
        (1, json!(false)),
        "{v3}"
    );
    assert_eq!(v3["value"]["width"], json!(64));
    assert!(d.join("bad.png").exists());
    let (code, _) = run(&d, &["render", "job.json"]);
    assert_eq!(code, 2, "-o is required");
    std::fs::remove_dir_all(&d).unwrap();
}

#[test]
fn mcp_sim_render_png_returns_image_content() {
    let d = tempdir("render-mcp");
    block(&d);
    let (code, r) = mcp(
        &["--root", d.to_str().unwrap()],
        &[call_tool(
            1,
            "sim_render_png",
            json!({ "path": "job.json", "size": 32 }),
        )],
    );
    assert_eq!(code, 0);
    let (err, v) = tool_result(&r[0]);
    assert!(!err, "{v}");
    assert!(v["value"].get("png_base64").is_none());
    let image = &r[0]["result"]["content"][1];
    assert_eq!(image["type"], json!("image"));
    assert_eq!(image["mimeType"], json!("image/png"));
    // base64 of the PNG signature.
    assert!(image["data"].as_str().unwrap().starts_with("iVBORw0KGgo"));
    std::fs::remove_dir_all(&d).unwrap();
}

/// M4.1: `verify --job` reports the radial engagement per operation when the file is the
/// program the job writes (its lines map to the operations), and for the whole program, with
/// the info `lines_not_attributed`, when it is not; neither fails.
#[test]
fn verify_reports_the_engagement_per_operation_when_the_lines_map() {
    let d = tempdir("engagement");
    block(&d);
    let (code, v) = run(&d, &["run", "job.json", "-o", "out.nc"]);
    assert_eq!(code, 0, "{v}");
    let ran = v["value"]["report"]["engagement"].clone();
    assert_eq!(ran["operations"][0]["name"], json!("op-1"), "{ran}");
    let notes = |v: &Value| {
        v["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|d| d["code"] == json!("lines_not_attributed"))
            .count()
    };
    let (code, v) = run(&d, &["verify", "out.nc", "--job", "job.json"]);
    assert_eq!(code, 0, "{v}");
    assert_eq!(v["value"]["report"]["engagement"], ran);
    assert_eq!(v["value"]["ops"][0]["op"], json!("op-1"));
    assert_eq!(notes(&v), 0, "{v}");
    let text = std::fs::read_to_string(d.join("out.nc")).unwrap();
    std::fs::write(
        d.join("edited.nc"),
        text.replacen("(PathCraft job: block)", "(edited)", 1),
    )
    .unwrap();
    let (code, v) = run(&d, &["verify", "edited.nc", "--job", "job.json"]);
    assert_eq!(code, 0, "{v}");
    let e = &v["value"]["report"]["engagement"];
    assert_eq!(e["operations"], json!([]));
    assert_eq!(
        e["outside_operations"]["max"], ran["operations"][0]["max"],
        "{e}"
    );
    assert!(v["value"].get("ops").is_none());
    assert_eq!(notes(&v), 1, "{v}");
    std::fs::remove_dir_all(&d).unwrap();
}

/// M5.7: a job that V-carves a 20 × 8 mm rectangle with a 90° V-bit, verified against a model
/// of the carved shape: the block with the hipped roof of the rectangle sunk into its top (four
/// planes falling at 45° from the four sides to a ridge 4 mm deep).
fn vcarve_job(dir: &Path) {
    let mut dxf = String::from(
        "0\nSECTION\n2\nHEADER\n9\n$INSUNITS\n70\n4\n0\nENDSEC\n0\nSECTION\n2\nENTITIES\n",
    );
    dxf += "0\nLWPOLYLINE\n8\n0\n90\n4\n70\n1\n";
    for (x, y) in [(0, 0), (20, 0), (20, 8), (0, 8)] {
        dxf += &format!("10\n{x}\n20\n{y}\n");
    }
    dxf += "0\nENDSEC\n0\nEOF\n";
    let hi = Vec3::new(100.0, 60.0, 21.0);
    let mut v: Vec<Vec3> = (0..8)
        .map(|i| {
            Vec3::new(
                if i & 1 == 0 { 0.0 } else { hi.x },
                if i & 2 == 0 { 0.0 } else { hi.y },
                if i & 4 == 0 { 0.0 } else { hi.z },
            )
        })
        .collect();
    // The rim from (30, 15) to (50, 23), then the ridge's two ends, 4 mm deep.
    let rim = [(30.0, 15.0), (50.0, 15.0), (50.0, 23.0), (30.0, 23.0)];
    v.extend(rim.iter().map(|&(x, y)| Vec3::new(x, y, hi.z)));
    v.extend([Vec3::new(34.0, 19.0, 17.0), Vec3::new(46.0, 19.0, 17.0)]);
    let mut t: Vec<[u32; 3]> = vec![
        [0, 2, 3],
        [0, 3, 1],
        [0, 1, 5],
        [0, 5, 4],
        [2, 6, 7],
        [2, 7, 3],
        [0, 4, 6],
        [0, 6, 2],
        [1, 3, 7],
        [1, 7, 5],
        [8, 9, 13],
        [8, 13, 12],
        [9, 10, 13],
        [10, 11, 12],
        [10, 12, 13],
        [11, 8, 12],
    ];
    let outer = [4u32, 5, 7, 6];
    for k in 0..4u32 {
        let (pa, pb) = (8 + k, 8 + (k + 1) % 4);
        let (a, b) = (outer[k as usize], outer[((k + 1) % 4) as usize]);
        t.extend([[a, b, pb], [a, pb, pa]]);
    }
    let stl = pathcraft_mesh::stl::write_binary(&Mesh::new(v, t).unwrap());
    let job = example_job_with(|j| {
        j["tools"].as_array_mut().unwrap().push(json!({
            "id": "v90",
            "tool": {
                "number": 2, "name": "90 degree V-bit",
                "cutter": { "kind": "vbit", "d": 12.7, "angle": 90, "tip_d": 0 },
                "flute_length": 12, "shank_d": 6.35, "stickout": 30, "gauge_length": 70,
                "flutes": 2, "center_cutting": true
            }
        }));
        j["parts"] = json!([
            { "id": "sign", "source": { "path": "sign.dxf", "sha256": sha256::hex(dxf.as_bytes()), "format": "dxf" },
              "transform": [[1,0,0,30],[0,1,0,15],[0,0,1,21]] },
            { "id": "carved", "source": { "path": "carved.stl", "sha256": sha256::hex(&stl), "format": "stl" } }
        ]);
        j["setups"][0]["verify_part"] = json!("carved");
        j["setups"][0]["operations"] = json!([{
            "id": "carve", "tool": "v90", "geometry": { "part": "sign" },
            "kind": { "vcarve": {} },
            "feeds": { "rpm": 18000, "cut": 600, "plunge": 300 }
        }]);
    });
    std::fs::write(dir.join("sign.dxf"), dxf).unwrap();
    std::fs::write(dir.join("carved.stl"), &stl).unwrap();
    std::fs::write(
        dir.join("job.json"),
        serde_json::to_vec_pretty(&job).unwrap(),
    )
    .unwrap();
}

/// M5.7: the CLI and MCP accept the `vcarve` kind like any other: the job validates, and `run`
/// and `job_run` write the same verified program, carved to the analytic depth; a depth limit
/// comes with its diagnostics, and a tool that is no V-bit is the validator's error at the
/// operation's tool through both.
#[test]
fn cli_and_mcp_run_vcarve_alike() {
    let d = tempdir("vcarve");
    vcarve_job(&d);
    let (code, v) = run(&d, &["validate", "job.json"]);
    assert_eq!(code, 0, "{v}");
    let (code, cli) = run(&d, &["run", "job.json", "-o", "cli.nc"]);
    assert_eq!(code, 0, "{cli}");
    let report = &cli["value"]["report"];
    assert_eq!(report["pass"], json!(true), "{cli}");
    assert_eq!(report["metrics"]["max_gouge_mm"], json!(0.0), "{cli}");
    assert_eq!(report["metrics"]["coverage_pct"], json!(100.0), "{cli}");
    // The ridge: half the width deep, less the wall margin of 0.002 mm.
    let text = std::fs::read_to_string(d.join("cli.nc")).unwrap();
    assert!(text.contains("Z-3.998"), "{text}");

    let job: Value = serde_json::from_slice(&std::fs::read(d.join("job.json")).unwrap()).unwrap();
    let mut limited = job.clone();
    limited["setups"][0]["operations"][0]["heights"] = json!({ "bottom": -2.5 });
    let mut bad = job.clone();
    bad["setups"][0]["operations"][0]["tool"] = json!("flat6");
    let (code, r) = mcp(
        &["--root", d.to_str().unwrap()],
        &[
            call_tool(
                1,
                "job_run",
                json!({ "path": "job.json", "output": "mcp.nc" }),
            ),
            call_tool(2, "job_validate", json!({ "job": bad.clone() })),
        ],
    );
    assert_eq!(code, 0);
    let (err, v) = tool_result(&r[0]);
    assert!(!err, "{v}");
    assert_eq!(v["value"]["report"], cli["value"]["report"]);
    assert_eq!(
        std::fs::read(d.join("cli.nc")).unwrap(),
        std::fs::read(d.join("mcp.nc")).unwrap()
    );
    let pointer = "/setups/0/operations/0/tool";
    let (err, v) = tool_result(&r[1]);
    assert!(err, "{v}");
    assert_eq!(v["code"], json!("invalid_job"), "{v}");
    assert_eq!(v["diagnostics"][0]["code"], json!("unsupported"), "{v}");
    assert_eq!(
        v["diagnostics"][0]["location"]["pointer"],
        json!(format!("/job{pointer}")),
        "{v}"
    );
    std::fs::write(d.join("bad.json"), bad.to_string()).unwrap();
    let (code, v) = run(&d, &["validate", "bad.json"]);
    assert_eq!(code, 1, "{v}");
    assert_eq!(
        v["error"]["diagnostics"][0]["location"]["pointer"],
        json!(pointer),
        "{v}"
    );
    // The depth limit's diagnostics reach the CLI's output.
    std::fs::write(d.join("limited.json"), limited.to_string()).unwrap();
    let (code, v) = run(&d, &["run", "limited.json", "-o", "limited.nc"]);
    assert_eq!(code, 0, "{v}");
    let codes: Vec<&str> = v["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|d| d["code"].as_str())
        .collect();
    assert!(
        codes.contains(&"depth_limited") && codes.contains(&"unreachable"),
        "{codes:?}"
    );
    // Flat-bottom mode (M5.8) through both: without the floor's height it is refused at
    // `heights.bottom`; with it and no pocket before, the run says the floor still stands.
    let mut flat = job.clone();
    flat["setups"][0]["operations"][0]["kind"] = json!({ "vcarve": { "flat_bottom": true } });
    std::fs::write(d.join("flat.json"), flat.to_string()).unwrap();
    let (code, v) = run(&d, &["validate", "flat.json"]);
    assert_eq!(code, 1, "{v}");
    assert_eq!(
        v["error"]["diagnostics"][0]["location"]["pointer"],
        json!("/setups/0/operations/0/heights/bottom"),
        "{v}"
    );
    flat["setups"][0]["operations"][0]["heights"] = json!({ "bottom": -2.5 });
    let (code, r) = mcp(
        &["--root", d.to_str().unwrap()],
        &[call_tool(1, "toolpath_generate", json!({ "job": flat }))],
    );
    assert_eq!(code, 0);
    let (err, v) = tool_result(&r[0]);
    assert!(!err, "{v}");
    assert!(
        v["diagnostics"].as_array().unwrap().iter().any(|d| {
            d["code"] == json!("unreachable")
                && d["message"].as_str().unwrap().contains("flat floor")
        }),
        "{v}"
    );
    // The start depth (M5.38) through both: a negative one is the validator's error at the
    // field; one at the bit's cutting depth (its 6.35 mm cone) the planner's, with nothing
    // left to carve; one above it plans.
    let start = |s: f64| {
        let mut j = job.clone();
        j["setups"][0]["operations"][0]["kind"] = json!({ "vcarve": { "start_depth": s } });
        j
    };
    let field = "/setups/0/operations/0/kind/vcarve/start_depth";
    std::fs::write(d.join("negative.json"), start(-1.0).to_string()).unwrap();
    let (code, v) = run(&d, &["validate", "negative.json"]);
    assert_eq!(code, 1, "{v}");
    assert_eq!(
        v["error"]["diagnostics"][0]["location"]["pointer"],
        json!(field),
        "{v}"
    );
    let (code, r) = mcp(
        &["--root", d.to_str().unwrap()],
        &[
            call_tool(1, "toolpath_generate", json!({ "job": start(6.35) })),
            call_tool(2, "toolpath_generate", json!({ "job": start(1.0) })),
        ],
    );
    assert_eq!(code, 0);
    let (err, v) = tool_result(&r[0]);
    assert!(err, "{v}");
    assert!(v.to_string().contains(field), "{v}");
    assert!(v.to_string().contains("nothing is left to carve"), "{v}");
    let (err, v) = tool_result(&r[1]);
    assert!(!err, "{v}");
    std::fs::remove_dir_all(&d).unwrap();
}

/// M4.11: a job with adaptive clearing of a drawing, verified against a model of the finished
/// shape: the 40 × 30 mm square on the block, pocketed 3 mm deep.
fn adaptive_job(dir: &Path) {
    let mut dxf = String::from(
        "0\nSECTION\n2\nHEADER\n9\n$INSUNITS\n70\n4\n0\nENDSEC\n0\nSECTION\n2\nENTITIES\n",
    );
    dxf += "0\nLWPOLYLINE\n8\n0\n90\n4\n70\n1\n";
    for (x, y) in [(0, 0), (40, 0), (40, 30), (0, 30)] {
        dxf += &format!("10\n{x}\n20\n{y}\n");
    }
    dxf += "0\nENDSEC\n0\nEOF\n";
    // The block with the pocket from (30, 15) to (70, 45), 3 mm deep: the outer box, its top
    // as a ring around the rim, the pocket's walls and floor.
    let (hi, floor) = (Vec3::new(100.0, 60.0, 21.0), 18.0);
    let mut v: Vec<Vec3> = (0..8)
        .map(|i| {
            Vec3::new(
                if i & 1 == 0 { 0.0 } else { hi.x },
                if i & 2 == 0 { 0.0 } else { hi.y },
                if i & 4 == 0 { 0.0 } else { hi.z },
            )
        })
        .collect();
    let rect = [(30.0, 15.0), (70.0, 15.0), (70.0, 45.0), (30.0, 45.0)];
    v.extend(rect.iter().map(|&(x, y)| Vec3::new(x, y, hi.z)));
    v.extend(rect.iter().map(|&(x, y)| Vec3::new(x, y, floor)));
    let mut t: Vec<[u32; 3]> = vec![
        [0, 2, 3],
        [0, 3, 1],
        [0, 1, 5],
        [0, 5, 4],
        [2, 6, 7],
        [2, 7, 3],
        [0, 4, 6],
        [0, 6, 2],
        [1, 3, 7],
        [1, 7, 5],
        [12, 13, 14],
        [12, 14, 15],
    ];
    let outer = [4u32, 5, 7, 6];
    for k in 0..4u32 {
        let (pa, pb) = (8 + k, 8 + (k + 1) % 4);
        let (a, b) = (outer[k as usize], outer[((k + 1) % 4) as usize]);
        t.extend([
            [a, b, pb],
            [a, pb, pa],
            [pa, pb, pb + 4],
            [pa, pb + 4, pa + 4],
        ]);
    }
    let stl = pathcraft_mesh::stl::write_binary(&Mesh::new(v, t).unwrap());
    let job = example_job_with(|j| {
        j["parts"] = json!([
            { "id": "plate", "source": { "path": "plate.dxf", "sha256": sha256::hex(dxf.as_bytes()), "format": "dxf" },
              "transform": [[1,0,0,30],[0,1,0,15],[0,0,1,21]] },
            { "id": "finished", "source": { "path": "finished.stl", "sha256": sha256::hex(&stl), "format": "stl" } }
        ]);
        j["setups"][0]["verify_part"] = json!("finished");
        j["setups"][0]["operations"] = json!([{
            "id": "clear", "tool": "flat6", "geometry": { "part": "plate" },
            "kind": { "adaptive": { "target_engagement_deg": 80 } },
            "heights": { "bottom": -3 }, "feeds": { "rpm": 18000, "cut": 1200, "plunge": 300 }
        }]);
    });
    std::fs::write(dir.join("plate.dxf"), dxf).unwrap();
    std::fs::write(dir.join("finished.stl"), &stl).unwrap();
    std::fs::write(
        dir.join("job.json"),
        serde_json::to_vec_pretty(&job).unwrap(),
    )
    .unwrap();
}

/// M4.11: the CLI and MCP accept the `adaptive` kind like any other: the job validates, and
/// `run` and `job_run` write the same verified program; an invalid parameter is the
/// validator's error at its field through both.
#[test]
fn cli_and_mcp_run_adaptive_clearing_alike() {
    let d = tempdir("adaptive");
    adaptive_job(&d);
    let (code, v) = run(&d, &["validate", "job.json"]);
    assert_eq!(code, 0, "{v}");
    let (code, cli) = run(&d, &["run", "job.json", "-o", "cli.nc"]);
    assert_eq!(code, 0, "{cli}");
    assert_eq!(cli["value"]["report"]["pass"], json!(true), "{cli}");
    assert!(
        cli["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .any(|d| d["code"] == json!("engagement_limited")),
        "{cli}"
    );
    let mut bad: Value =
        serde_json::from_slice(&std::fs::read(d.join("job.json")).unwrap()).unwrap();
    bad["setups"][0]["operations"][0]["kind"] =
        json!({ "adaptive": { "target_engagement_deg": 200 } });
    let (code, r) = mcp(
        &["--root", d.to_str().unwrap()],
        &[
            call_tool(
                1,
                "job_run",
                json!({ "path": "job.json", "output": "mcp.nc" }),
            ),
            call_tool(2, "job_validate", json!({ "job": bad.clone() })),
        ],
    );
    assert_eq!(code, 0);
    let (err, v) = tool_result(&r[0]);
    assert!(!err, "{v}");
    assert_eq!(v["value"]["report"], cli["value"]["report"]);
    assert_eq!(
        std::fs::read(d.join("cli.nc")).unwrap(),
        std::fs::read(d.join("mcp.nc")).unwrap()
    );
    let pointer = "/setups/0/operations/0/kind/adaptive/target_engagement_deg";
    let (err, v) = tool_result(&r[1]);
    assert!(err, "{v}");
    assert_eq!(v["code"], json!("invalid_job"), "{v}");
    assert_eq!(
        v["diagnostics"][0]["location"]["pointer"],
        json!(format!("/job{pointer}")),
        "{v}"
    );
    std::fs::write(d.join("bad.json"), bad.to_string()).unwrap();
    let (code, v) = run(&d, &["validate", "bad.json"]);
    assert_eq!(code, 1, "{v}");
    assert_eq!(
        v["error"]["diagnostics"][0]["location"]["pointer"],
        json!(pointer),
        "{v}"
    );
    std::fs::remove_dir_all(&d).unwrap();
}

/// M5.5: the CLI and MCP accept the `chamfer` kind like any other: the corpus job of the
/// chamfered block validates, `run` and `job_run` write the same verified program, and a bevel
/// the tool's flank cannot cut is the strategy's error at its field through both.
#[test]
fn cli_and_mcp_run_a_chamfer_alike() {
    let d = tempdir("chamfer");
    let corpus = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/28-chamfered-block");
    for f in ["job.json", "part.dxf", "part.stl"] {
        std::fs::copy(corpus.join(f), d.join(f)).unwrap();
    }
    let (code, v) = run(&d, &["validate", "job.json"]);
    assert_eq!(code, 0, "{v}");
    let (code, cli) = run(&d, &["run", "job.json", "-o", "cli.nc"]);
    assert_eq!(code, 0, "{cli}");
    assert_eq!(cli["value"]["report"]["pass"], json!(true), "{cli}");
    assert_eq!(
        cli["value"]["report"]["metrics"]["max_gouge_mm"],
        json!(0.0),
        "{cli}"
    );
    let mut wide: Value =
        serde_json::from_slice(&std::fs::read(d.join("job.json")).unwrap()).unwrap();
    wide["setups"][0]["operations"][0]["kind"]["chamfer"]["width"] = json!(4.8);
    std::fs::write(
        d.join("wide.json"),
        serde_json::to_vec_pretty(&wide).unwrap(),
    )
    .unwrap();
    let pointer = "/setups/0/operations/0/kind/chamfer/width";
    let (code, v) = run(&d, &["run", "wide.json", "-o", "wide.nc"]);
    assert_ne!(code, 0, "{v}");
    assert_eq!(v["error"]["code"], json!("invalid_value"), "{v}");
    assert_eq!(v["error"]["location"]["pointer"], json!(pointer), "{v}");
    assert!(!d.join("wide.nc").exists());
    let (code, r) = mcp(
        &["--root", d.to_str().unwrap()],
        &[
            call_tool(
                1,
                "job_run",
                json!({ "path": "job.json", "output": "mcp.nc" }),
            ),
            call_tool(2, "job_run", json!({ "path": "wide.json" })),
        ],
    );
    assert_eq!(code, 0);
    let (err, v) = tool_result(&r[0]);
    assert!(!err, "{v}");
    assert_eq!(v["value"]["report"], cli["value"]["report"]);
    assert_eq!(
        std::fs::read(d.join("cli.nc")).unwrap(),
        std::fs::read(d.join("mcp.nc")).unwrap()
    );
    let (err, v) = tool_result(&r[1]);
    assert!(err, "{v}");
    assert_eq!(v["code"], json!("invalid_value"), "{v}");
    assert_eq!(v["location"]["pointer"], json!(pointer), "{v}");
    std::fs::remove_dir_all(&d).unwrap();
}

/// M5.13: the CLI and MCP run the laser corpus job alike: it validates, `run` and `job_run`
/// write the same program, verified by the oracle's laser checks; `verify --job` judges the
/// written file with them too, and a file whose beam burns through a rapid is refused.
#[test]
fn cli_and_mcp_run_a_laser_job_alike() {
    let d = tempdir("laser");
    let corpus = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/35-laser-tag");
    for f in ["job.json", "part.dxf"] {
        std::fs::copy(corpus.join(f), d.join(f)).unwrap();
    }
    let (code, v) = run(&d, &["validate", "job.json"]);
    assert_eq!(code, 0, "{v}");
    let (code, cli) = run(&d, &["run", "job.json", "-o", "cli.nc"]);
    assert_eq!(code, 0, "{cli}");
    let report = &cli["value"]["report"];
    assert_eq!(report["pass"], json!(true), "{cli}");
    assert_eq!(
        report["metrics"]["laser_coverage_pct"],
        json!(100.0),
        "{cli}"
    );
    let text = std::fs::read_to_string(d.join("cli.nc")).unwrap();
    assert!(
        text.contains("$32=1") && text.contains("\nM4 S0\n"),
        "{text}"
    );
    let (code, v) = run(&d, &["verify", "cli.nc", "--job", "job.json"]);
    assert_eq!((code, v["value"]["pass"].clone()), (0, json!(true)), "{v}");
    // The beam left on through the first rapid after burning.
    std::fs::write(
        d.join("bad.nc"),
        text.replacen("\nS0\nG0 Z5\n", "\nG0 Z5\n", 1),
    )
    .unwrap();
    let (code, v) = run(&d, &["verify", "bad.nc", "--job", "job.json"]);
    assert_eq!((code, v["value"]["pass"].clone()), (1, json!(false)), "{v}");
    assert!(v.to_string().contains("beam_on_rapid"), "{v}");
    let (code, r) = mcp(
        &["--root", d.to_str().unwrap()],
        &[call_tool(
            1,
            "job_run",
            json!({ "path": "job.json", "output": "mcp.nc" }),
        )],
    );
    assert_eq!(code, 0);
    let (err, v) = tool_result(&r[0]);
    assert!(!err, "{v}");
    assert_eq!(v["value"]["report"], cli["value"]["report"]);
    assert_eq!(
        std::fs::read(d.join("cli.nc")).unwrap(),
        std::fs::read(d.join("mcp.nc")).unwrap()
    );
    std::fs::remove_dir_all(&d).unwrap();
}

/// A 60 × 40 × 15 plate with two 5 mm holes threaded M6 × 1 down to 10 mm with a thread mill
/// (`major_d` as given), in `dir`.
fn thread_job(dir: &Path, name: &str, major_d: f64) {
    let mut dxf = String::from(
        "0\nSECTION\n2\nHEADER\n9\n$INSUNITS\n70\n4\n0\nENDSEC\n0\nSECTION\n2\nENTITIES\n\
         0\nLWPOLYLINE\n8\n0\n90\n4\n70\n1\n",
    );
    for (x, y) in [(0, 0), (60, 0), (60, 40), (0, 40)] {
        dxf += &format!("10\n{x}\n20\n{y}\n");
    }
    for x in [20, 40] {
        dxf += &format!("0\nCIRCLE\n8\n0\n10\n{x}\n20\n20\n40\n2.5\n");
    }
    dxf += "0\nENDSEC\n0\nEOF\n";
    let job = example_job_with(|v| {
        v["tools"][0] = pathcraft_engine::commands::job::thread_tool_example();
        v["parts"] = json!([{
            "id": "plate",
            "source": { "path": "plate.dxf", "sha256": sha256::hex(dxf.as_bytes()), "format": "dxf" },
            "transform": [[1, 0, 0, 0], [0, 1, 0, 0], [0, 0, 1, 15]]
        }]);
        v["setups"][0]["stock"]["shape"]["box"] = json!({ "min": [0, 0, 0], "max": [60, 40, 15] });
        let op = &mut v["setups"][0]["operations"][0];
        op["tool"] = json!("thread-m6");
        op["kind"] = json!({ "thread": { "major_d": major_d, "pitch": 1 } });
        op["heights"] = json!({ "bottom": -10.0 });
    });
    std::fs::write(dir.join("plate.dxf"), dxf).unwrap();
    std::fs::write(dir.join(name), serde_json::to_vec_pretty(&job).unwrap()).unwrap();
}

/// M5.44: the CLI and MCP accept the `thread` kind like any other: the job validates and
/// `generate` / `toolpath_generate` plan the same toolpath; a hole too small for the thread is
/// the strategy's error at the selection through both.
#[test]
fn cli_and_mcp_generate_a_thread_alike() {
    let d = tempdir("thread");
    thread_job(&d, "job.json", 6.0);
    thread_job(&d, "small.json", 6.5);
    let (code, v) = run(&d, &["validate", "job.json"]);
    assert_eq!(code, 0, "{v}");
    let (code, cli) = run(&d, &["generate", "job.json"]);
    assert_eq!(code, 0, "{cli}");
    assert_eq!(cli["value"]["operations"][0]["chains"], json!(2), "{cli}");
    let pointer = "/setups/0/operations/0/geometry/select";
    let (code, v) = run(&d, &["generate", "small.json"]);
    assert_ne!(code, 0, "{v}");
    assert_eq!(v["error"]["code"], json!("invalid_value"), "{v}");
    assert_eq!(v["error"]["location"]["pointer"], json!(pointer), "{v}");
    let (code, r) = mcp(
        &["--root", d.to_str().unwrap()],
        &[
            call_tool(1, "toolpath_generate", json!({ "path": "job.json" })),
            call_tool(2, "toolpath_generate", json!({ "path": "small.json" })),
        ],
    );
    assert_eq!(code, 0);
    let (err, v) = tool_result(&r[0]);
    assert!(!err, "{v}");
    assert_eq!(v["value"], cli["value"]);
    let (err, v) = tool_result(&r[1]);
    assert!(err, "{v}");
    assert_eq!(v["code"], json!("invalid_value"), "{v}");
    assert_eq!(v["location"]["pointer"], json!(pointer), "{v}");
    std::fs::remove_dir_all(&d).unwrap();
}

/// M5.39: an inlay (D79) through the CLI and MCP alike. The pocket board and the plug board are
/// one job, and the plug is linked to the pocket. Both setups plan, and the plug's plan reports
/// how it fits. Problems are errors at the plug's fields in both: a plug on the pocket's own
/// part (the validator's), and a glue gap as deep as the pocket (the planner's, which needs
/// the stock).
#[test]
fn cli_and_mcp_plan_an_inlay_alike() {
    let d = tempdir("inlay");
    let mut dxf = String::from(
        "0\nSECTION\n2\nHEADER\n9\n$INSUNITS\n70\n4\n0\nENDSEC\n0\nSECTION\n2\nENTITIES\n",
    );
    dxf += "0\nLWPOLYLINE\n8\n0\n90\n4\n70\n1\n";
    for (x, y) in [(0, 0), (16, 0), (16, 6), (0, 6)] {
        dxf += &format!("10\n{x}\n20\n{y}\n");
    }
    dxf += "0\nENDSEC\n0\nEOF\n";
    std::fs::write(d.join("design.dxf"), &dxf).unwrap();
    let source =
        json!({ "path": "design.dxf", "sha256": sha256::hex(dxf.as_bytes()), "format": "dxf" });
    let feeds = json!({ "rpm": 18000, "cut": 600, "plunge": 300 });
    let board = |id: &str, ops: Value| {
        json!({
            "id": id,
            "stock": { "shape": { "box": { "min": [0, 0, 0], "max": [40, 30, 12] } },
                       "material": { "wood": { "kind": "maple" } } },
            "wcs": { "register": "G54", "origin": { "stock_corner": { "x": "min", "y": "min", "z": "top" } } },
            "operations": ops
        })
    };
    let job = example_job_with(|j| {
        j["tools"] = json!([
            { "id": "flat3", "tool": {
                "number": 1, "name": "3 mm flat", "cutter": { "kind": "flat", "d": 3 },
                "flute_length": 12, "shank_d": 3, "stickout": 20, "gauge_length": 50,
                "flutes": 2, "center_cutting": true } },
            { "id": "v60", "tool": {
                "number": 2, "name": "60 degree V-bit",
                "cutter": { "kind": "vbit", "d": 12, "angle": 60, "tip_d": 0 },
                "flute_length": 12, "shank_d": 6, "stickout": 25, "gauge_length": 55,
                "flutes": 2, "center_cutting": true } }
        ]);
        j["parts"] = json!([
            { "id": "design", "source": source,
              "transform": [[1, 0, 0, 12], [0, 1, 0, 12], [0, 0, 1, 12]] },
            { "id": "design-mirrored", "source": source,
              "transform": [[-1, 0, 0, 28], [0, 1, 0, 12], [0, 0, 1, 12]] }
        ]);
        j["setups"] = json!([
            board(
                "pocket-board",
                json!([
                    { "id": "pocket-clear", "tool": "flat3", "kind": { "pocket": { "clears": "pocket" } },
                      "feeds": feeds },
                    { "id": "pocket", "tool": "v60", "kind": { "vcarve": { "flat_bottom": true } },
                      "geometry": { "part": "design" }, "feeds": feeds, "heights": { "bottom": -2 } }
                ])
            ),
            board(
                "plug-board",
                json!([
                    { "id": "plug-clear", "tool": "flat3", "kind": { "pocket": { "clears": "plug" } },
                      "feeds": feeds },
                    { "id": "plug", "tool": "v60", "geometry": { "part": "design-mirrored" },
                      "kind": { "vcarve": { "inlay": { "of": "pocket", "glue_gap": 0.5, "depth": 2.5, "margin": 6 } } },
                      "feeds": feeds }
                ])
            )
        ]);
    });
    std::fs::write(d.join("job.json"), job.to_string()).unwrap();
    let (code, v) = run(&d, &["validate", "job.json"]);
    assert_eq!(code, 0, "{v}");
    let (code, cli) = run(&d, &["generate", "job.json", "--setup", "plug-board"]);
    assert_eq!(code, 0, "{cli}");
    let fit = |v: &Value| {
        v["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .find(|d| d["code"] == json!("inlay_fit"))
            .cloned()
    };
    let info = fit(&cli).unwrap_or_else(|| panic!("no inlay_fit in {cli}"));
    assert_eq!(info["severity"], json!("info"), "{info}");
    assert!(
        info["message"]
            .as_str()
            .unwrap()
            .contains("start depth S = 1.5 mm"),
        "{info}"
    );
    let (code, r) = mcp(
        &["--root", d.to_str().unwrap()],
        &[
            call_tool(
                1,
                "toolpath_generate",
                json!({ "path": "job.json", "setup": "plug-board" }),
            ),
            call_tool(
                2,
                "toolpath_generate",
                json!({ "path": "job.json", "setup": "pocket-board" }),
            ),
        ],
    );
    assert_eq!(code, 0);
    let (err, v) = tool_result(&r[0]);
    assert!(!err, "{v}");
    assert_eq!(fit(&v), Some(info), "{v}");
    let (err, v) = tool_result(&r[1]);
    assert!(!err, "{v}");
    assert_eq!(fit(&v), None, "{v}");

    // The plug on the pocket's own part: the validator's error at the link.
    let mut same = job.clone();
    same["setups"][1]["operations"][1]["geometry"]["part"] = json!("design");
    std::fs::write(d.join("same.json"), same.to_string()).unwrap();
    let (code, v) = run(&d, &["validate", "same.json"]);
    assert_eq!(code, 1, "{v}");
    assert_eq!(
        v["error"]["diagnostics"][0]["location"]["pointer"],
        json!("/setups/1/operations/1/kind/vcarve/inlay/of"),
        "{v}"
    );
    // A glue gap as deep as the pocket: the planner's error at the field, through both.
    let mut deep = job.clone();
    deep["setups"][1]["operations"][1]["kind"]["vcarve"]["inlay"]["glue_gap"] = json!(2);
    std::fs::write(d.join("deep.json"), deep.to_string()).unwrap();
    let field = "/setups/1/operations/1/kind/vcarve/inlay/glue_gap";
    let (code, v) = run(&d, &["generate", "deep.json", "--setup", "plug-board"]);
    assert_eq!(code, 1, "{v}");
    assert_eq!(v["error"]["code"], json!("invalid_value"), "{v}");
    assert_eq!(v["error"]["location"]["pointer"], json!(field), "{v}");
    let (code, r) = mcp(
        &["--root", d.to_str().unwrap()],
        &[call_tool(
            1,
            "toolpath_generate",
            json!({ "path": "deep.json", "setup": "plug-board" }),
        )],
    );
    assert_eq!(code, 0);
    let (err, v) = tool_result(&r[0]);
    assert!(err, "{v}");
    assert!(v.to_string().contains(field), "{v}");
    std::fs::remove_dir_all(&d).unwrap();
}

/// M2n.9: `new` writes a new job for a machine, as `call job.new … -o` does with every
/// parameter; `call --job -o` then edits it. Nothing is written for a machine that is not in
/// the library, and `new` needs its output.
#[test]
fn new_writes_a_new_job() {
    let d = tempdir("new");
    let (code, v) = run(
        &d,
        &[
            "new",
            "generic-grbl-300x300",
            "-o",
            "job.json",
            "--name",
            "bracket",
        ],
    );
    assert_eq!(code, 0, "{v}");
    assert_eq!(v["saved"]["path"], json!("job.json"), "{v}");
    let job: Value = serde_json::from_slice(&std::fs::read(d.join("job.json")).unwrap()).unwrap();
    assert_eq!(job["schema"], json!("pathcraft.job/1"));
    assert_eq!(job["meta"]["name"], json!("bracket"));
    assert_eq!(job["machine"]["ref"]["id"], json!("generic-grbl-300x300"));
    // The general form, with a parameter the friendly one has no option for.
    let (code, v) = run(
        &d,
        &[
            "call",
            "job.new",
            r#"{ "machine": "generic-grbl-300x300", "name": "lid" }"#,
            "-o",
            "lid.json",
        ],
    );
    assert_eq!(code, 0, "{v}");
    let lid: Value = serde_json::from_slice(&std::fs::read(d.join("lid.json")).unwrap()).unwrap();
    assert_eq!(lid["meta"]["name"], json!("lid"));
    // The new job is a job file: a session edit opens it and saves it.
    let patch = r#"{ "patch": [{ "op": "replace", "path": "/meta/name", "value": "bracket 2" }] }"#;
    let (code, v) = run(
        &d,
        &[
            "call", "job.edit", patch, "--job", "job.json", "-o", "job.json",
        ],
    );
    assert_eq!(code, 0, "{v}");
    let job: Value = serde_json::from_slice(&std::fs::read(d.join("job.json")).unwrap()).unwrap();
    assert_eq!(job["meta"]["name"], json!("bracket 2"));
    // An unknown machine: an error, and no file.
    let (code, v) = run(&d, &["new", "no-such-machine", "-o", "none.json"]);
    assert_eq!(code, 1, "{v}");
    assert_eq!(v["ok"], json!(false));
    assert!(!d.join("none.json").exists());
    // Usage errors: no output; a job to open for a command that makes one.
    for args in [
        &["new", "generic-grbl-300x300"][..],
        &["new", "-o", "x.json"][..],
        &["call", "job.new", "{}", "--job", "job.json", "-o", "x.json"][..],
        &["validate", "job.json", "--name", "x"][..],
    ] {
        let (code, _) = run(&d, args);
        assert_eq!(code, 2, "{args:?}");
    }
    assert!(!d.join("x.json").exists());
    std::fs::remove_dir_all(&d).unwrap();
}

/// M2n.9: `nest --rotations` gives a part the turns `job.nest`'s `parts[].rotations` takes:
/// they are stored as the part's `nest_rotations`, and every copy is placed at one of them.
#[test]
fn nest_takes_a_parts_rotations() {
    let d = tempdir("nest-rotations");
    tag_job(&d);
    let (code, v) = run(
        &d,
        &[
            "nest",
            "job.json",
            "-o",
            "nested.json",
            "--copies",
            "tag=4",
            "--rotations",
            "tag=0,180",
            "--seed",
            "7",
        ],
    );
    assert_eq!(code, 0, "{v}");
    let job: Value =
        serde_json::from_slice(&std::fs::read(d.join("nested.json")).unwrap()).unwrap();
    assert_eq!(job["parts"][0]["nest_rotations"], json!([0.0, 180.0]));
    let placed = job["setups"][0]["nesting"]["instances"].as_array().unwrap();
    assert_eq!(placed.len(), 4);
    for i in placed {
        let turn = i["placement"]["rotation_deg"].as_f64().unwrap_or(0.0);
        assert!(turn == 0.0 || turn == 180.0, "{i}");
    }
    // The same as `call job.nest` with `rotations`.
    let params = r#"{ "path": "job.json", "seed": 7,
        "parts": [{ "part": "tag", "copies": 4, "rotations": [0, 180] }] }"#;
    let (code, called) = run(&d, &["call", "job.nest", params]);
    assert_eq!(code, 0, "{called}");
    assert_eq!(called["value"]["instances"], v["value"]["instances"]);
    // Usage errors: turns without copies, no number, twice, on another command.
    for args in [
        &[
            "nest",
            "job.json",
            "-o",
            "n.json",
            "--rotations",
            "tag=0,180",
        ][..],
        &[
            "nest",
            "job.json",
            "-o",
            "n.json",
            "--copies",
            "tag=2",
            "--rotations",
            "tag=up",
        ][..],
        &[
            "nest",
            "job.json",
            "-o",
            "n.json",
            "--copies",
            "tag=2",
            "--rotations",
            "tag=",
        ][..],
        &[
            "nest",
            "job.json",
            "-o",
            "n.json",
            "--copies",
            "tag=2",
            "--rotations",
            "tag=0,nan",
        ][..],
        &[
            "nest",
            "job.json",
            "-o",
            "n.json",
            "--copies",
            "tag=2",
            "--rotations",
            "tag=0",
            "--rotations",
            "tag=90",
        ][..],
        &["run", "job.json", "--rotations", "tag=0"][..],
    ] {
        let (code, _) = run(&d, args);
        assert_eq!(code, 2, "{args:?}");
    }
    assert!(!d.join("n.json").exists());
    std::fs::remove_dir_all(&d).unwrap();
}
