//! The agent tutorial (`docs/agent-tutorial.md`, M5.35) replayed against the real stdio server.
//!
//! The tutorial's ```` ```json mcp-request ```` blocks are sent in order, one per line, to the
//! built `pathcraft-cli mcp`, started in an empty temporary workspace root with no `PATHCRAFT_*`
//! variable (so the built-in machine library and examples, as a fresh installation has them).
//! The answer to each request must match the ```` ```json mcp-response ```` block that follows
//! it, read with the rules the tutorial gives its readers (an object shows some fields, `"…"` is
//! any value, `…` in a string or among an array's elements stands for any run). A `tools/call`
//! result's `content[0].text` is compared parsed. The Markdown is the test's only source of
//! requests and expected answers, so the page and the server cannot drift apart.

use serde_json::Value;
use std::io::Write;
use std::path::Path;
use std::path::PathBuf;
use std::process::Command;
use std::process::Stdio;

/// What stands for "anything here" in an expected response.
const ANY: &str = "…";

const REQUEST: &str = "```json mcp-request";
const RESPONSE: &str = "```json mcp-response";

fn tutorial_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/agent-tutorial.md")
}

/// A fenced block of the tutorial: request or response, its JSON, and the line it starts on.
#[derive(Debug)]
struct Block {
    request: bool,
    json: Value,
    line: usize,
}

/// The tutorial's request and response blocks, in order; any other code block is prose.
fn blocks(md: &str) -> Vec<Block> {
    let mut out = Vec::new();
    let mut open: Option<(bool, usize, String)> = None;
    for (i, line) in md.lines().enumerate() {
        let n = i + 1;
        match &mut open {
            None => {
                let t = line.trim_end();
                if t == REQUEST || t == RESPONSE {
                    open = Some((t == REQUEST, n, String::new()));
                }
            }
            Some((request, start, text)) => {
                if line.trim_end() == "```" {
                    let json = serde_json::from_str(text).unwrap_or_else(|e| {
                        panic!("docs/agent-tutorial.md:{start}: the block is not JSON: {e}")
                    });
                    out.push(Block {
                        request: *request,
                        json,
                        line: *start,
                    });
                    open = None;
                } else {
                    text.push_str(line);
                    text.push('\n');
                }
            }
        }
    }
    assert!(
        open.is_none(),
        "docs/agent-tutorial.md: a block is not closed"
    );
    out
}

/// Whether `s` matches the string pattern `p`, whose `…` stand for any run of characters.
fn glob_str(p: &str, s: &str) -> bool {
    let parts: Vec<&str> = p.split(ANY).collect();
    let (Some(first), Some(last)) = (parts.first(), parts.last()) else {
        return p == s;
    };
    if parts.len() == 1 {
        return p == s;
    }
    if s.len() < first.len() + last.len() || !s.starts_with(first) || !s.ends_with(last) {
        return false;
    }
    let mut rest = &s[first.len()..s.len() - last.len()];
    for mid in &parts[1..parts.len() - 1] {
        match rest.find(mid) {
            Some(at) => rest = &rest[at + mid.len()..],
            None => return false,
        }
    }
    true
}

fn is_any(v: &Value) -> bool {
    v.as_str() == Some(ANY)
}

/// Why `actual` does not match `pattern` (at JSON pointer `at`); `None` when it matches.
fn mismatch(pattern: &Value, actual: &Value, at: &str) -> Option<String> {
    let show = |v: &Value| {
        let s = v.to_string();
        if s.chars().count() > 300 {
            format!("{}…", s.chars().take(300).collect::<String>())
        } else {
            s
        }
    };
    let differ = || {
        Some(format!(
            "at `{at}`: expected {}, got {}",
            show(pattern),
            show(actual)
        ))
    };
    match (pattern, actual) {
        (p, _) if is_any(p) => None,
        (Value::String(p), Value::String(a)) => (!glob_str(p, a)).then(differ).flatten(),
        (Value::Number(p), Value::Number(a)) => (p.as_f64() != a.as_f64()).then(differ).flatten(),
        (Value::Object(p), Value::Object(a)) => p.iter().find_map(|(k, v)| match a.get(k) {
            None => Some(format!("at `{at}`: no field `{k}` in {}", show(actual))),
            Some(x) => mismatch(v, x, &format!("{at}/{k}")),
        }),
        (Value::Array(p), Value::Array(a)) if !p.iter().any(is_any) => {
            if p.len() != a.len() {
                return Some(format!(
                    "at `{at}`: expected {} elements, got {}: {}",
                    p.len(),
                    a.len(),
                    show(actual)
                ));
            }
            p.iter()
                .zip(a)
                .enumerate()
                .find_map(|(i, (p, a))| mismatch(p, a, &format!("{at}/{i}")))
        }
        (Value::Array(p), Value::Array(a)) => (!glob_array(p, a)).then(differ).flatten(),
        (p, a) => (p != a).then(differ).flatten(),
    }
}

/// Whether array `a` matches pattern `p`, whose `"…"` elements stand for any run of elements.
fn glob_array(p: &[Value], a: &[Value]) -> bool {
    // ok[i][j]: p[i..] matches a[j..].
    let mut ok = vec![vec![false; a.len() + 1]; p.len() + 1];
    ok[p.len()][a.len()] = true;
    for i in (0..p.len()).rev() {
        for j in (0..=a.len()).rev() {
            ok[i][j] = if is_any(&p[i]) {
                ok[i + 1][j] || (j < a.len() && ok[i][j + 1])
            } else {
                j < a.len() && ok[i + 1][j + 1] && mismatch(&p[i], &a[j], "").is_none()
            };
        }
    }
    ok[0][0]
}

/// A response with a `tools/call` result's `content[0].text` parsed, as the tutorial shows it.
fn parsed(mut r: Value) -> Value {
    if let Some(text) = r.pointer_mut("/result/content/0/text")
        && let Some(v) = text.as_str().and_then(|s| serde_json::from_str(s).ok())
    {
        *text = v;
    }
    r
}

fn tempdir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("pathcraft-tutorial-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// Runs `pathcraft-cli mcp --root <root>` as a fresh installation would (no `PATHCRAFT_*`
/// variable, an empty configuration directory), sends `requests` one per line, closes stdin and
/// returns the exit code and the answers in order.
fn serve(root: &Path, config: &Path, requests: &[&Value]) -> (i32, Vec<Value>) {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_pathcraft-cli"));
    for (k, _) in std::env::vars_os() {
        if k.to_string_lossy().starts_with("PATHCRAFT_") {
            cmd.env_remove(k);
        }
    }
    let mut child = cmd
        .env("PATHCRAFT_CONFIG_DIR", config)
        .args(["mcp", "--root", root.to_str().unwrap()])
        .current_dir(root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    for r in requests {
        writeln!(stdin, "{r}").unwrap();
    }
    drop(stdin);
    let out = child.wait_with_output().unwrap();
    let answers = out
        .stdout
        .split(|b| *b == b'\n')
        .filter(|l| !l.is_empty())
        .map(|l| serde_json::from_slice(l).unwrap())
        .collect();
    (out.status.code().unwrap(), answers)
}

#[test]
fn agent_tutorial_replays_against_the_stdio_server() {
    let md = std::fs::read_to_string(tutorial_path()).unwrap();
    let blocks = blocks(&md);

    // Pair each request with the response after it; a notification has none.
    let mut steps: Vec<(&Block, Option<&Block>)> = Vec::new();
    for b in &blocks {
        if b.request {
            steps.push((b, None));
            continue;
        }
        let Some((req, resp)) = steps.last_mut() else {
            panic!(
                "docs/agent-tutorial.md:{}: a response before any request",
                b.line
            );
        };
        assert!(
            resp.is_none(),
            "docs/agent-tutorial.md:{}: two responses for one request",
            b.line
        );
        assert_eq!(
            b.json["id"], req.json["id"],
            "docs/agent-tutorial.md:{}: the response's id is not its request's",
            b.line
        );
        *resp = Some(b);
    }
    for (req, resp) in &steps {
        let has_id = req.json.get("id").is_some();
        assert_eq!(
            has_id,
            resp.is_some(),
            "docs/agent-tutorial.md:{}: a request with an id needs a response block, a \
             notification none",
            req.line
        );
    }
    // The tutorial's path: initialize, list, then the tools from a part to verified G-code.
    let called: Vec<&str> = steps
        .iter()
        .filter_map(|(r, _)| r.json.pointer("/params/name").and_then(Value::as_str))
        .collect();
    assert_eq!(steps[0].0.json["method"], "initialize");
    for tool in [
        "machine_list",
        "job_open",
        "job_validate",
        "job_run",
        "gcode_verify",
    ] {
        assert!(called.contains(&tool), "the tutorial never calls {tool}");
    }

    let base = tempdir("replay");
    let (root, config) = (base.join("work"), base.join("config"));
    std::fs::create_dir_all(&root).unwrap();
    std::fs::create_dir_all(&config).unwrap();
    let requests: Vec<&Value> = steps.iter().map(|(r, _)| &r.json).collect();
    let (code, answers) = serve(&root, &config, &requests);
    assert_eq!(code, 0);
    let expected: Vec<&Block> = steps.iter().filter_map(|(_, r)| *r).collect();
    assert_eq!(
        answers.len(),
        expected.len(),
        "one answer per request with an id: {answers:#?}"
    );
    for (want, got) in expected.iter().zip(answers) {
        let got = parsed(got);
        if let Some(why) = mismatch(&want.json, &got, "") {
            panic!(
                "docs/agent-tutorial.md:{}: the answer to request {} differs {why}",
                want.line, want.json["id"]
            );
        }
    }

    // Every program the tutorial exports is in the workspace root, and nothing else is.
    let outputs: Vec<&str> = steps
        .iter()
        .filter_map(|(r, _)| r.json.pointer("/params/arguments/output"))
        .filter_map(Value::as_str)
        .collect();
    assert!(!outputs.is_empty(), "the tutorial exports no program");
    let mut written: Vec<String> = std::fs::read_dir(&root)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    written.sort();
    let mut want: Vec<String> = outputs.iter().map(|s| (*s).to_owned()).collect();
    want.sort();
    assert_eq!(written, want);
    for o in outputs {
        let text = std::fs::read_to_string(root.join(o)).unwrap();
        assert!(text.starts_with("(PathCraft job: "), "{o}: {text}");
        assert!(text.contains("\nG21\n"), "{o}: the preamble sets mm");
    }
    std::fs::remove_dir_all(&base).unwrap();
}

#[test]
fn the_tutorial_matching_rules() {
    use serde_json::json;
    let m = |p: Value, a: Value| mismatch(&p, &a, "").is_none();
    // Strings.
    assert!(glob_str("abc", "abc") && !glob_str("abc", "abd"));
    assert!(glob_str("a…", "abc") && glob_str("…c", "abc") && glob_str("a…c", "ac"));
    assert!(glob_str(
        "found … problem(s); none …",
        "found 8 problem(s); none written"
    ));
    assert!(!glob_str("a…c", "c") && !glob_str("a…b…c", "acb"));
    assert!(m(json!("…"), json!({ "x": [1] })));
    // Objects show some fields; a field shown must be there and match.
    assert!(m(json!({ "a": 1 }), json!({ "a": 1, "b": 2 })));
    assert!(!m(json!({ "c": 1 }), json!({ "a": 1 })));
    assert!(!m(json!({ "a": 2 }), json!({ "a": 1 })));
    // Numbers compare by value.
    assert!(m(json!(6), json!(6.0)) && !m(json!(6), json!(6.5)));
    // Arrays: exact without "…", in order with it.
    assert!(m(json!([1, 2]), json!([1, 2])) && !m(json!([1]), json!([1, 2])));
    assert!(m(json!([]), json!([])) && !m(json!([]), json!([1])));
    assert!(m(json!([1, "…"]), json!([1, 2, 3])) && !m(json!([2, "…"]), json!([1, 2])));
    assert!(m(json!(["…", 2, "…", 4, "…"]), json!([1, 2, 3, 4, 5])));
    assert!(!m(json!(["…", 4, "…", 2, "…"]), json!([1, 2, 3, 4, 5])));
    assert!(m(
        json!(["…", { "n": 3 }]),
        json!([{ "n": 1 }, { "n": 3, "x": 0 }])
    ));
    // Types differ.
    assert!(!m(json!("1"), json!(1)) && !m(json!(null), json!(false)));
    // A tool result's text is compared parsed.
    let r = parsed(json!({ "result": { "content": [{ "type": "text", "text": "{\"v\":1}" }] } }));
    assert_eq!(r["result"]["content"][0]["text"], json!({ "v": 1 }));
}
