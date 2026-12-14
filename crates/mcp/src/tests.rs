use super::*;
use crate::host::RootedHost;
use pathcraft_engine::Command;
use pathcraft_engine::CommandDocs;
use pathcraft_engine::Host;
use std::path::PathBuf;

fn server_with(registry: Registry, roots: &[PathBuf]) -> Server {
    let host = RootedHost::new(roots).unwrap();
    Server::new(
        registry,
        Ctx::new(Box::new(host), BTreeMap::new()),
        "test".into(),
    )
    .unwrap()
}

fn server() -> Server {
    server_with(Registry::new(), &[])
}

fn req(s: &mut Server, id: i64, method: &str, params: Value) -> Value {
    s.handle(json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }))
        .unwrap()
}

fn call(s: &mut Server, name: &str, args: Value) -> (bool, Value) {
    let r = req(
        s,
        1,
        "tools/call",
        json!({ "name": name, "arguments": args }),
    );
    let res = &r["result"];
    let text = res["content"][0]["text"].as_str().unwrap();
    assert_eq!(res["content"][0]["type"], json!("text"));
    (
        res["isError"].as_bool().unwrap(),
        serde_json::from_str(text).unwrap(),
    )
}

fn tempdir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("pathcraft-mcp-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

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
    fn run(_: &mut Ctx, _: Self::Params) -> Result<pathcraft_engine::Output<()>, CommandError> {
        panic!("boom")
    }
}

#[test]
fn tool_names_round_trip_for_every_registry_id() {
    let s = server();
    let r = Registry::new();
    assert_eq!(tool_name("job.validate"), "job_validate");
    for e in r.entries() {
        let name = tool_name(e.id);
        assert!(!name.contains('.'));
        assert_eq!(s.id_of(&name), Some(e.id));
    }
    assert_eq!(s.id_of("job.validate"), None);
}

#[test]
fn colliding_tool_names_are_refused() {
    struct A;
    impl Command for A {
        const ID: &'static str = "job_validate";
        type Params = serde_json::Map<String, Value>;
        type Output = ();
        fn docs() -> CommandDocs {
            Boom::docs()
        }
        fn run(_: &mut Ctx, _: Self::Params) -> Result<pathcraft_engine::Output<()>, CommandError> {
            Err(CommandError::new("x", "x"))
        }
    }
    let mut r = Registry::new();
    r.add::<A>();
    let host = RootedHost::new::<PathBuf>(&[]).unwrap();
    assert!(Server::new(r, Ctx::new(Box::new(host), BTreeMap::new()), String::new()).is_err());
}

#[test]
fn initialize_negotiates_the_version() {
    let mut s = server();
    let r = req(
        &mut s,
        1,
        "initialize",
        json!({ "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "t", "version": "0" } }),
    );
    assert_eq!(r["id"], json!(1));
    assert_eq!(r["result"]["protocolVersion"], json!("2025-06-18"));
    assert_eq!(
        r["result"]["capabilities"]["tools"]["listChanged"],
        json!(false)
    );
    assert_eq!(r["result"]["serverInfo"]["name"], json!("pathcraft"));
    let r = req(
        &mut s,
        2,
        "initialize",
        json!({ "protocolVersion": "1999-01-01" }),
    );
    assert_eq!(r["result"]["protocolVersion"], json!(PROTOCOL_VERSIONS[0]));
    assert_eq!(req(&mut s, 3, "ping", Value::Null)["result"], json!({}));
}

#[test]
fn tools_list_has_every_command_with_schema_and_hints() {
    let mut s = server();
    let r = req(&mut s, 1, "tools/list", json!({}));
    let tools = r["result"]["tools"].as_array().unwrap();
    let reg = Registry::new();
    assert_eq!(tools.len(), reg.entries().count());
    for (t, e) in tools.iter().zip(reg.entries()) {
        assert_eq!(t["name"], json!(tool_name(e.id)));
        assert_eq!(t["inputSchema"], e.params_schema);
        assert_eq!(t["inputSchema"]["type"], json!("object"), "{}", e.id);
        let d = t["description"].as_str().unwrap();
        assert!(d.starts_with(&e.docs.summary) && d.contains(&e.docs.body));
        // An agent reads the description: complete docs (M5.35), and where the examples are.
        assert_eq!(
            pathcraft_engine::commands::meta::doc_problems(e),
            Vec::<String>::new()
        );
        assert!(
            d.ends_with(&format!(
                "`command_describe` with `{{\"id\": \"{}\"}}`.",
                e.id
            )),
            "{d}"
        );
        let a = &t["annotations"];
        assert_eq!(a["readOnlyHint"], json!(e.docs.read_only));
        assert_eq!(a["openWorldHint"], json!(false));
        assert_eq!(
            a["destructiveHint"].as_bool().unwrap_or(false),
            !e.docs.read_only
        );
    }
    assert!(
        tools
            .iter()
            .any(|t| t["name"] == json!("toolpath_generate"))
    );
    let r = req(&mut s, 2, "tools/list", json!({ "cursor": "x" }));
    assert_eq!(r["error"]["code"], json!(rpc::INVALID_PARAMS));
}

#[test]
fn tools_call_success_and_command_error() {
    let mut s = server();
    let (err, v) = call(&mut s, "command_describe", json!({ "id": "job.validate" }));
    assert!(!err);
    assert_eq!(v["value"]["id"], json!("job.validate"));
    assert!(v["diagnostics"].is_array());
    let (err, v) = call(&mut s, "command_describe", json!({ "id": "no.such" }));
    assert!(err);
    assert_eq!(v["code"], json!("unknown_command"));
    let (err, v) = call(&mut s, "command_list", json!({ "bogus": 1 }));
    assert!(err);
    assert_eq!(v["code"], json!("invalid_params"));
    // No arguments at all is empty params.
    let r = req(&mut s, 5, "tools/call", json!({ "name": "command_list" }));
    assert_eq!(r["result"]["isError"], json!(false));
}

#[test]
fn file_commands_without_a_root_are_refused() {
    let mut s = server();
    let (err, v) = call(&mut s, "job_validate", json!({ "path": "job.json" }));
    assert!(err);
    assert_eq!(v["code"], json!("io"));
    assert!(
        v["message"]
            .as_str()
            .unwrap()
            .contains("without a workspace root"),
        "{v}"
    );
}

#[test]
fn unknown_tool_and_bad_call_params_are_protocol_errors() {
    let mut s = server();
    let r = req(&mut s, 7, "tools/call", json!({ "name": "no_such" }));
    assert_eq!(
        (r["id"].clone(), r["error"]["code"].clone()),
        (json!(7), json!(rpc::INVALID_PARAMS))
    );
    for p in [json!({}), json!({ "name": 3 }), json!([1]), json!("x")] {
        let r = req(&mut s, 8, "tools/call", p);
        assert_eq!(r["error"]["code"], json!(rpc::INVALID_PARAMS));
    }
}

#[test]
fn a_panicking_command_is_an_internal_panic_tool_error() {
    let mut r = Registry::new();
    r.add::<Boom>();
    let mut s = server_with(r, &[]);
    // An open job with an unsaved edit survives the reset (architecture §9).
    let machine: Value =
        serde_json::from_str(include_str!("../../../machines/generic-grbl-300x300.json")).unwrap();
    let mut job = pathcraft_engine::commands::job::example_job();
    job["machine"] = json!({ "inline": machine });
    assert!(!call(&mut s, "job_open", json!({ "job": job })).0);
    let edit = json!({ "id": "op-1", "changes": { "feeds": { "cut": 900 } } });
    assert!(!call(&mut s, "op_update", edit).0);
    let (err, v) = call(&mut s, "test_boom", json!({}));
    assert!(err);
    assert_eq!(v["code"], json!(INTERNAL_PANIC));
    assert!(v["message"].as_str().unwrap().contains("boom"));
    assert_eq!(v["diagnostics"][0]["code"], json!("session_reset"));
    let (err, v) = call(&mut s, "job_get", json!({}));
    assert!(!err, "{v}");
    assert_eq!(v["value"]["undo"].as_array().unwrap().len(), 1);
    // The server keeps serving.
    assert!(!call(&mut s, "command_list", json!({})).0);
}

#[test]
fn malformed_messages_get_json_rpc_errors() {
    let mut s = server();
    let code = |r: Option<Value>| r.unwrap()["error"]["code"].as_i64().unwrap();
    assert_eq!(code(s.handle_line(b"{not json")), rpc::PARSE_ERROR);
    assert_eq!(code(s.handle_line(&[0xff, 0xfe])), rpc::PARSE_ERROR);
    assert_eq!(code(s.handle_line(b"[]")), rpc::INVALID_REQUEST);
    assert_eq!(code(s.handle_line(b"42")), rpc::INVALID_REQUEST);
    assert_eq!(
        code(s.handle_line(br#"{"jsonrpc":"2.0","id":null,"method":"ping"}"#)),
        rpc::INVALID_REQUEST
    );
    assert_eq!(
        code(s.handle_line(br#"{"jsonrpc":"2.0","id":{},"method":"ping"}"#)),
        rpc::INVALID_REQUEST
    );
    assert_eq!(
        code(s.handle_line(br#"{"jsonrpc":"1.0","id":1,"method":"ping"}"#)),
        rpc::INVALID_REQUEST
    );
    assert_eq!(
        code(s.handle_line(br#"{"jsonrpc":"2.0","id":1,"method":5}"#)),
        rpc::INVALID_REQUEST
    );
    assert_eq!(
        code(s.handle_line(br#"{"jsonrpc":"2.0","id":"a","method":"resources/list"}"#)),
        rpc::METHOD_NOT_FOUND
    );
    assert_eq!(
        code(s.handle_line(br#"{"jsonrpc":"2.0","id":1,"method":"ping","params":[1]}"#)),
        rpc::INVALID_PARAMS
    );
    // Notifications and responses are never answered, even when unknown or malformed.
    assert!(
        s.handle_line(br#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#)
            .is_none()
    );
    assert!(
        s.handle_line(br#"{"jsonrpc":"2.0","method":"tools/call","params":{"name":"test_boom"}}"#)
            .is_none()
    );
    assert!(
        s.handle_line(br#"{"jsonrpc":"2.0","id":3,"result":{}}"#)
            .is_none()
    );
    // Deep nesting hits serde_json's recursion limit, not the stack.
    let deep = "[".repeat(100_000);
    assert_eq!(code(s.handle_line(deep.as_bytes())), rpc::PARSE_ERROR);
}

#[test]
fn serve_handles_lines_overlong_input_and_eof() {
    let mut s = server();
    let long = format!("{}\n", "x".repeat(200));
    let input = format!(
        "{}\n\r\n\n{long}{}\r\n{}",
        r#"{"jsonrpc":"2.0","id":1,"method":"ping"}"#,
        r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
        r#"{"jsonrpc":"2.0","id":2,"method":"ping"}"#, // no final newline
    );
    let mut out = Vec::new();
    serve_with_limit(&mut s, &mut input.as_bytes(), &mut out, 100).unwrap();
    let lines: Vec<Value> = out
        .split(|b| *b == b'\n')
        .filter(|l| !l.is_empty())
        .map(|l| serde_json::from_slice(l).unwrap())
        .collect();
    assert_eq!(lines.len(), 3, "{lines:?}");
    assert_eq!(lines[0]["id"], json!(1));
    assert_eq!(lines[1]["error"]["code"], json!(rpc::INVALID_REQUEST));
    assert_eq!(lines[2]["id"], json!(2));
    // Empty input is a clean EOF.
    serve(&mut s, &b""[..], &mut Vec::new()).unwrap();
    // An overlong line without a newline before EOF is still reported.
    let mut out = Vec::new();
    serve_with_limit(&mut s, &mut "y".repeat(500).as_bytes(), &mut out, 100).unwrap();
    assert!(String::from_utf8(out).unwrap().contains("longer than 100"));
}

#[test]
fn rooted_host_reads_inside_and_refuses_escapes() {
    let base = tempdir("roots");
    let root = base.join("root");
    std::fs::create_dir_all(root.join("sub")).unwrap();
    std::fs::write(root.join("sub/in.txt"), b"in").unwrap();
    std::fs::write(base.join("secret.txt"), b"secret").unwrap();
    let mut h = RootedHost::new(&[&root]).unwrap();
    assert_eq!(h.read("sub/in.txt").unwrap(), b"in");
    assert_eq!(
        h.read(root.join("sub/../sub/in.txt").to_str().unwrap())
            .unwrap(),
        b"in"
    );
    for bad in [
        "../secret.txt",
        "sub/../../secret.txt",
        base.join("secret.txt").to_str().unwrap(),
    ] {
        let e = h.read(bad).unwrap_err();
        assert!(e.contains("outside the workspace roots"), "{bad}: {e}");
    }
    assert!(h.read("").is_err());
    assert!(h.read("missing.txt").is_err());
    // Writes: inside a root, atomically; `..` escapes are refused.
    h.write("sub/out.nc", b"G21\n").unwrap();
    assert_eq!(std::fs::read(root.join("sub/out.nc")).unwrap(), b"G21\n");
    assert!(
        h.write("../escape.nc", b"x")
            .unwrap_err()
            .contains("outside")
    );
    assert!(!base.join("escape.nc").exists());
    assert!(h.write("nodir/x.nc", b"x").is_err());
    assert!(h.write("sub/..", b"x").is_err());
    assert_eq!(std::fs::read_dir(root.join("sub")).unwrap().count(), 2);
    // A second root is reachable by absolute path.
    let other = base.join("other");
    std::fs::create_dir_all(&other).unwrap();
    std::fs::write(other.join("o.txt"), b"o").unwrap();
    let h2 = RootedHost::new(&[&root, &other]).unwrap();
    assert_eq!(
        h2.read(other.join("o.txt").to_str().unwrap()).unwrap(),
        b"o"
    );
    assert!(RootedHost::new(&[base.join("missing")]).is_err());
    assert!(RootedHost::new(&[root.join("sub/in.txt")]).is_err());
    std::fs::remove_dir_all(&base).unwrap();
}

#[cfg(unix)]
#[test]
fn rooted_host_refuses_symlinks_that_leave_the_root() {
    let base = tempdir("links");
    let root = base.join("root");
    let outside = base.join("outside");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::write(outside.join("secret.txt"), b"secret").unwrap();
    std::os::unix::fs::symlink(outside.join("secret.txt"), root.join("link.txt")).unwrap();
    std::os::unix::fs::symlink(&outside, root.join("dir")).unwrap();
    let mut h = RootedHost::new(&[&root]).unwrap();
    assert!(h.read("link.txt").unwrap_err().contains("outside"));
    assert!(h.read("dir/secret.txt").unwrap_err().contains("outside"));
    assert!(h.write("dir/new.nc", b"x").unwrap_err().contains("outside"));
    assert!(!outside.join("new.nc").exists());
    // Writing over a link replaces the link, never the file it points to.
    h.write("link.txt", b"mine").unwrap();
    assert_eq!(
        std::fs::read(outside.join("secret.txt")).unwrap(),
        b"secret"
    );
    // A symlinked root is canonicalised and still works.
    std::os::unix::fs::symlink(&root, base.join("alias")).unwrap();
    let h = RootedHost::new(&[base.join("alias")]).unwrap();
    assert_eq!(h.read("link.txt").unwrap(), b"mine");
    std::fs::remove_dir_all(&base).unwrap();
}

#[test]
fn no_root_refuses_every_read_and_write() {
    let d = tempdir("noroot");
    std::fs::write(d.join("f.txt"), b"f").unwrap();
    let mut h = RootedHost::new::<PathBuf>(&[]).unwrap();
    let p = d.join("f.txt");
    assert!(
        h.read(p.to_str().unwrap())
            .unwrap_err()
            .contains("without a workspace root")
    );
    assert!(h.read("f.txt").is_err());
    assert!(h.write(d.join("g.txt").to_str().unwrap(), b"g").is_err());
    assert!(!d.join("g.txt").exists());
    std::fs::remove_dir_all(&d).unwrap();
}

#[test]
fn a_caught_panic_writes_a_local_crash_report() {
    let dir = tempdir("crash");
    crash::install(dir.clone());
    let mut r = Registry::new();
    r.add::<Boom>();
    let mut ctx = Ctx::new(
        Box::new(RootedHost::new::<PathBuf>(&[]).unwrap()),
        BTreeMap::new(),
    );
    let e = invoke_guarded(
        &r,
        &mut ctx,
        "test.boom",
        json!({ "path": "/home/me/part.stl" }),
    )
    .unwrap_err();
    assert_eq!(e.code, INTERNAL_PANIC);
    assert!(
        e.message.contains("crash report was written"),
        "{}",
        e.message
    );
    // Other tests of this process may panic into the same directory; find this one's report.
    // Reports are written atomically (a temporary file, then a rename), so a listing can name
    // another test's temporary file that is gone a moment later: skip what cannot be read.
    let reports = || -> Vec<String> {
        std::fs::read_dir(&dir)
            .unwrap()
            .filter_map(|f| std::fs::read_to_string(f.ok()?.path()).ok())
            .collect()
    };
    let text = reports()
        .into_iter()
        .find(|t| t.contains("command: test.boom"))
        .unwrap();
    assert!(text.starts_with("PathCraft crash report\n"));
    assert!(text.contains("error: boom"));
    assert!(text.contains("location: tests.rs:"), "{text}");
    assert!(text.contains("backtrace:"));
    // Params (and with them part paths or data) never reach the report.
    assert!(!text.contains("part.stl"));
    // A command that succeeds writes no report.
    assert!(invoke_guarded(&r, &mut ctx, "command.list", json!({})).is_ok());
    assert!(
        reports()
            .iter()
            .all(|t| !t.contains("command: command.list"))
    );
    // Best effort: another test of this process may be writing its report here right now
    // (the panic hook is process-wide), which makes removal fail with "directory not empty".
    let _ = std::fs::remove_dir_all(&dir);
}

struct Picture;
impl Command for Picture {
    const ID: &'static str = "test.picture";
    type Params = serde_json::Map<String, Value>;
    type Output = Value;
    fn docs() -> CommandDocs {
        CommandDocs {
            summary: "Returns a PNG.".into(),
            body: String::new(),
            read_only: true,
            examples: vec![],
        }
    }
    fn run(_: &mut Ctx, _: Self::Params) -> Result<pathcraft_engine::Output<Value>, CommandError> {
        Ok(pathcraft_engine::Output::new(
            json!({ "width": 1, "png_base64": "iVBORw0KGgo=" }),
        ))
    }
}

#[test]
fn png_results_are_image_content() {
    let mut r = Registry::new();
    r.add::<Picture>();
    let mut s = server_with(r, &[]);
    let res = req(&mut s, 3, "tools/call", json!({ "name": "test_picture" }));
    let content = res["result"]["content"].as_array().unwrap();
    assert_eq!(content.len(), 2);
    let text: Value = serde_json::from_str(content[0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(text["value"], json!({ "width": 1 }));
    assert_eq!(
        content[1],
        json!({ "type": "image", "data": "iVBORw0KGgo=", "mimeType": "image/png" })
    );
}

/// The reset after a panic clears the session's caches too (judged runs, imported parts and
/// strategy plans), so nothing a half-run command left is reused (architecture §9 "Reuse").
#[test]
fn the_reset_after_a_panic_clears_the_caches() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let m = pathcraft_job::Machine::from_json(include_str!(
        "../../../machines/generic-grbl-300x300.json"
    ))
    .unwrap();
    let mut ctx = Ctx::new(
        Box::new(RootedHost::new(&[root]).unwrap()),
        BTreeMap::from([(m.id.clone(), m)]),
    );
    Registry::new()
        .invoke(
            &mut ctx,
            "job.run",
            json!({ "path": "corpus/05-two-tools/job.json" }),
        )
        .unwrap();
    assert_eq!(ctx.session.plan_cache.len(), 2);
    assert!(!ctx.session.runs.is_empty() && !ctx.session.part_cache.is_empty());
    let mut e = CommandError::new(INTERNAL_PANIC, "boom");
    reset_after_panic(&mut ctx, &mut e);
    assert!(ctx.session.plan_cache.is_empty());
    assert!(ctx.session.runs.is_empty() && ctx.session.part_cache.is_empty());
}

/// A file inside a root that is not there is absent; one outside every root is never called
/// absent, whether it exists or not (engraved text reports it with the read's reason, and an
/// agent learns nothing of files outside its roots).
#[test]
fn only_a_missing_file_inside_a_root_is_absent() {
    let base = std::env::temp_dir().join(format!("pathcraft-mcp-absent-{}", std::process::id()));
    let root = base.join("root");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join("there.svg"), b"x").unwrap();
    std::fs::write(base.join("outside.svg"), b"x").unwrap();
    let host = RootedHost::new(std::slice::from_ref(&root)).unwrap();
    let p = |name: &str| root.join(name).to_string_lossy().into_owned();
    assert!(host.absent(&p("missing.svg")));
    assert!(!host.absent(&p("there.svg")));
    let outside = base.join("outside.svg").to_string_lossy().into_owned();
    let gone = base.join("gone.svg").to_string_lossy().into_owned();
    assert!(!host.absent(&outside) && !host.absent(&gone));
    assert!(
        host.read(&outside)
            .unwrap_err()
            .contains("outside the workspace roots")
    );
    std::fs::remove_dir_all(&base).unwrap();
}
