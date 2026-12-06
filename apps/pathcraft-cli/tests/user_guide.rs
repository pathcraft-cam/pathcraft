//! The user guide (`docs/guide/*.md`, M5.34) run against the real binary.
//!
//! Each page runs in its own empty directory, as a fresh installation would (no `PATHCRAFT_*`
//! variable, an empty configuration directory), block by block in the page's order:
//!
//! - ```` ```json file=<name> ```` is a file the reader is told to save: it is written there
//!   (`<name>` or `<dir>/<name>`).
//! - ```` ```sh ```` holds command lines: every line is `pathcraft-cli <args>`, optionally
//!   followed by `> <file>` (the output saved) or `| jq <.a.b> > <file>` (one value of the
//!   output saved; the test takes the value itself, so it needs no `jq`). Arguments are split at
//!   spaces; single quotes keep one together. Every line must exit with 0, or with `n` in a
//!   block opened as ```` ```sh exit=<n> ````.
//! - ```` ```json output ```` after a command block is the answer of its last line, abbreviated
//!   by the rules of `common` (the guide's index page gives them to the reader).
//! - ```` ```sh untested ```` holds what a test cannot run (building, the platform's own tools);
//!   a `pathcraft-cli` line in it is refused, so every command line of the CLI is run.
//! - Any other ```` ```json ```` block must be JSON.
//!
//! The guide writes a control of the desktop app in emphasis (`*Calculate all*`); every such
//! label must be in the app's sources, so a renamed button fails here.

mod common;

use common::mismatch;
use serde_json::Value;
use std::collections::BTreeSet;
use std::path::Path;
use std::path::PathBuf;
use std::process::Command;

fn workspace() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The guide's pages: (file name, text), in name order.
fn pages() -> Vec<(String, String)> {
    let dir = workspace().join("docs/guide");
    let mut names: Vec<String> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .filter(|n| n.ends_with(".md"))
        .collect();
    names.sort();
    names
        .into_iter()
        .map(|n| {
            let text = std::fs::read_to_string(dir.join(&n)).unwrap();
            (n, text)
        })
        .collect()
}

/// A fenced block: the fence's info string, its text and the line it starts on.
#[derive(Debug)]
struct Block {
    info: String,
    text: String,
    line: usize,
}

fn blocks(page: &str, md: &str) -> Vec<Block> {
    let mut out = Vec::new();
    let mut open: Option<Block> = None;
    for (i, line) in md.lines().enumerate() {
        let t = line.trim_end();
        match &mut open {
            None => {
                if let Some(info) = t.strip_prefix("```") {
                    open = Some(Block {
                        info: info.trim().to_owned(),
                        text: String::new(),
                        line: i + 1,
                    });
                }
            }
            Some(b) => {
                if t == "```" {
                    out.extend(open.take());
                } else {
                    b.text.push_str(line);
                    b.text.push('\n');
                }
            }
        }
    }
    assert!(open.is_none(), "docs/guide/{page}: a block is not closed");
    out
}

/// One command line of the guide.
#[derive(Debug, PartialEq)]
struct Line {
    args: Vec<String>,
    /// The `.a.b` of `| jq .a.b`.
    pick: Option<String>,
    /// The file of `> file`.
    save: Option<String>,
}

/// Splits at spaces; single quotes keep an argument together.
fn words(s: &str) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let (mut quoted, mut started) = (false, false);
    for c in s.chars() {
        match c {
            '\'' => {
                quoted = !quoted;
                started = true;
            }
            c if c.is_whitespace() && !quoted => {
                if started {
                    out.push(std::mem::take(&mut cur));
                    started = false;
                }
            }
            c => {
                cur.push(c);
                started = true;
            }
        }
    }
    if quoted {
        return Err("a quote is not closed".to_owned());
    }
    if started {
        out.push(cur);
    }
    Ok(out)
}

fn parse_line(s: &str) -> Result<Line, String> {
    let mut w = words(s)?;
    if w.first().map(String::as_str) != Some("pathcraft-cli") {
        return Err("not a `pathcraft-cli` command line".to_owned());
    }
    w.remove(0);
    let mut save = None;
    if let Some(i) = w.iter().position(|x| x == ">") {
        match w.get(i + 1..) {
            Some([file]) => save = Some(file.clone()),
            _ => return Err("`>` takes one file and ends the line".to_owned()),
        }
        w.truncate(i);
    }
    let mut pick = None;
    if let Some(i) = w.iter().position(|x| x == "|") {
        match w.get(i + 1..) {
            Some([jq, path]) if jq == "jq" && path.starts_with('.') && save.is_some() => {
                pick = Some(path.clone());
            }
            _ => return Err("only `| jq .a.b > file` may follow a command".to_owned()),
        }
        w.truncate(i);
    }
    Ok(Line {
        args: w,
        pick,
        save,
    })
}

/// A file name of the guide: in the working directory, or one directory below it.
fn local(name: &str) -> bool {
    let parts: Vec<&str> = name.split('/').collect();
    parts.len() <= 2 && parts.iter().all(|p| plain(p))
}

fn plain(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('.')
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
}

fn tempdir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("pathcraft-guide-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// Runs the binary in `dir` as a fresh installation: exit code and output.
fn cli(dir: &Path, config: &Path, args: &[String]) -> (i32, Vec<u8>) {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_pathcraft-cli"));
    for (k, _) in std::env::vars_os() {
        if k.to_string_lossy().starts_with("PATHCRAFT_") {
            cmd.env_remove(k);
        }
    }
    let out = cmd
        .env("PATHCRAFT_CONFIG_DIR", config)
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    (out.status.code().unwrap(), out.stdout)
}

/// Runs one page; returns the first argument of every command it ran.
fn run_page(page: &str, md: &str) -> Vec<String> {
    let at = |b: &Block| format!("docs/guide/{page}:{}", b.line);
    let base = tempdir(page.trim_end_matches(".md"));
    let (work, config) = (base.join("work"), base.join("config"));
    std::fs::create_dir_all(&work).unwrap();
    std::fs::create_dir_all(&config).unwrap();
    let mut ran = Vec::new();
    // The answer of the last command block, until an output block has read it.
    let mut last: Option<Value> = None;
    for b in blocks(page, md) {
        let mut info = b.info.split_whitespace();
        let (lang, tag) = (info.next().unwrap_or(""), info.next());
        assert!(info.next().is_none(), "{}: `{}`", at(&b), b.info);
        match (lang, tag) {
            ("sh", Some("untested")) => {
                assert!(
                    !b.text
                        .lines()
                        .any(|l| l.trim_start().starts_with("pathcraft-cli")),
                    "{}: a `pathcraft-cli` line belongs in a block that runs",
                    at(&b)
                );
            }
            ("sh", tag) => {
                let want = match tag {
                    None => 0,
                    Some(t) => t
                        .strip_prefix("exit=")
                        .and_then(|n| n.parse::<i32>().ok())
                        .unwrap_or_else(|| panic!("{}: `{t}` is not `exit=<n>`", at(&b))),
                };
                let lines: Vec<&str> = b.text.lines().filter(|l| !l.trim().is_empty()).collect();
                assert!(!lines.is_empty(), "{}: no command", at(&b));
                for l in lines {
                    let line = parse_line(l).unwrap_or_else(|e| panic!("{}: `{l}`: {e}", at(&b)));
                    let (code, out) = cli(&work, &config, &line.args);
                    let text = String::from_utf8_lossy(&out).into_owned();
                    assert_eq!(code, want, "{}: `{l}` printed {text}", at(&b));
                    let json: Option<Value> = serde_json::from_slice(&out).ok();
                    if let Some(file) = &line.save {
                        assert!(plain(file), "{}: `{file}` is not a plain file name", at(&b));
                        let bytes = match &line.pick {
                            None => out.clone(),
                            Some(path) => {
                                let pointer = path.replace('.', "/");
                                let v = json
                                    .as_ref()
                                    .and_then(|j| j.pointer(&pointer))
                                    .unwrap_or_else(|| panic!("{}: no `{path}` in {text}", at(&b)));
                                serde_json::to_vec_pretty(v).unwrap()
                            }
                        };
                        std::fs::write(work.join(file), bytes).unwrap();
                    }
                    ran.extend(line.args.first().cloned());
                    last = json;
                }
            }
            ("json", Some("output")) => {
                let want: Value = serde_json::from_str(&b.text)
                    .unwrap_or_else(|e| panic!("{}: the block is not JSON: {e}", at(&b)));
                let got = last
                    .take()
                    .unwrap_or_else(|| panic!("{}: no command's JSON answer before it", at(&b)));
                if let Some(why) = mismatch(&want, &got, "") {
                    panic!("{}: the answer differs {why}", at(&b));
                }
            }
            ("json", Some(tag)) => {
                let file = tag
                    .strip_prefix("file=")
                    .unwrap_or_else(|| panic!("{}: `{tag}` is not `file=<name>`", at(&b)));
                assert!(local(file), "{}: `{file}` is not a plain file name", at(&b));
                if let Err(e) = serde_json::from_str::<Value>(&b.text) {
                    panic!("{}: the block is not JSON: {e}", at(&b));
                }
                let path = work.join(file);
                std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                std::fs::write(path, &b.text).unwrap();
            }
            ("json", None) => {
                if let Err(e) = serde_json::from_str::<Value>(&b.text) {
                    panic!("{}: the block is not JSON: {e}", at(&b));
                }
            }
            (_, None) => {}
            _ => panic!("{}: unknown block `{}`", at(&b), b.info),
        }
    }
    std::fs::remove_dir_all(&base).unwrap();
    ran
}

/// The pages the roadmap's M5.34 names whose operations exist.
const PAGES: &[&str] = &[
    "2d.md",
    "3d.md",
    "README.md",
    "first-program.md",
    "install.md",
    "laser.md",
    "machines.md",
    "nesting.md",
];

#[test]
fn the_guide_has_its_pages() {
    let names: Vec<String> = pages().into_iter().map(|(n, _)| n).collect();
    assert_eq!(names, PAGES);
}

#[test]
fn every_command_line_of_the_guide_runs() {
    let mut ran = BTreeSet::new();
    let handles: Vec<_> = pages()
        .into_iter()
        .map(|(page, md)| std::thread::spawn(move || run_page(&page, &md)))
        .collect();
    for h in handles {
        ran.extend(h.join().unwrap());
    }
    // The guide shows every subcommand of the usage text (`mcp` is the agent tutorial's).
    for sub in [
        "--version",
        "list",
        "describe",
        "validate",
        "import",
        "generate",
        "run",
        "verify",
        "render",
        "call",
    ] {
        assert!(
            ran.contains(sub),
            "the guide never runs `pathcraft-cli {sub}`"
        );
    }
}

/// The emphasised spans (`*label*`) of a page outside code, with their lines.
fn labels(page: &str, md: &str) -> Vec<(usize, String)> {
    let mut out = Vec::new();
    let mut fenced = false;
    for (i, line) in md.lines().enumerate() {
        if line.trim_start().starts_with("```") {
            fenced = !fenced;
            continue;
        }
        if fenced {
            continue;
        }
        // Code spans and strong emphasis are not labels.
        let mut text = String::new();
        for (k, part) in line.split('`').enumerate() {
            if k % 2 == 0 {
                text.push_str(part);
            }
            text.push(' ');
        }
        let text = text.replace("**", " ");
        let parts: Vec<&str> = text.split('*').collect();
        assert!(
            parts.len() % 2 == 1,
            "docs/guide/{page}:{}: an emphasised label must start and end on one line",
            i + 1
        );
        for label in parts.iter().skip(1).step_by(2) {
            out.push((i + 1, (*label).to_owned()));
        }
    }
    out
}

fn sources(dir: &Path, into: &mut String) {
    for e in std::fs::read_dir(dir).unwrap() {
        let p = e.unwrap().path();
        if p.is_dir() {
            sources(&p, into);
        } else if p.extension().is_some_and(|x| x == "rs") {
            into.push_str(&std::fs::read_to_string(&p).unwrap());
        }
    }
}

#[test]
fn every_app_label_of_the_guide_is_in_the_app() {
    let mut src = String::new();
    sources(&workspace().join("crates/ui-egui/src"), &mut src);
    sources(&workspace().join("apps/pathcraft/src"), &mut src);
    let mut n = 0;
    for (page, md) in pages() {
        for (line, label) in labels(&page, &md) {
            assert!(
                src.contains(&format!("\"{label}\"")),
                "docs/guide/{page}:{line}: the app has no label \"{label}\""
            );
            n += 1;
        }
    }
    assert!(n >= 30, "the guide names only {n} controls of the app");
}

#[test]
fn the_guide_reading_rules() {
    let line = |s: &str| parse_line(s).unwrap();
    assert_eq!(
        line("pathcraft-cli run job.json -o out.nc").args,
        ["run", "job.json", "-o", "out.nc"]
    );
    assert_eq!(
        line(r#"pathcraft-cli call job.nest '{"path": "job.json", "seed": 7}'"#).args,
        ["call", "job.nest", r#"{"path": "job.json", "seed": 7}"#]
    );
    let l = line("pathcraft-cli call job.nest @nest.json | jq .value.job > nested.json");
    assert_eq!(l.args, ["call", "job.nest", "@nest.json"]);
    assert_eq!(l.pick.as_deref(), Some(".value.job"));
    assert_eq!(l.save.as_deref(), Some("nested.json"));
    let l = line("pathcraft-cli list > commands.json");
    assert_eq!((l.pick, l.save.as_deref()), (None, Some("commands.json")));
    for bad in [
        "cargo build",
        "pathcraft-cli call x 'open",
        "pathcraft-cli list | jq .value",
        "pathcraft-cli list | grep x > f",
        "pathcraft-cli list > a b",
    ] {
        assert!(parse_line(bad).is_err(), "{bad}");
    }
    assert!(local("job.json") && local("machines/my.json"));
    assert!(!local("../job.json") && !local("a/b/c") && !local(".hidden") && !local("/abs"));
    assert_eq!(
        labels(
            "x.md",
            "Press *Calculate all*, not `*this*` or **that**.\n```\n*code*\n```\n"
        ),
        [(1, "Calculate all".to_owned())]
    );
}
