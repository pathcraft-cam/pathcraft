use super::*;
use serde_json::json;

/// A small site: one command, one format, one machine, one dialect, one doc, a guide of two pages.
fn inputs() -> Inputs {
    let commands = json!([{
        "id": "job.thing",
        "docs": {
            "summary": "Do the `thing`.",
            "body": "Reads the job. See [the doc](docs/a.md#part-two).",
            "read_only": true,
            "examples": [
                { "title": "Works", "params": { "n": 2 }, "expect": { "ok": { "done": true } } },
                { "title": "Too many", "before": [{ "command": "job.thing", "params": {} }],
                  "params": { "n": 99 }, "expect": { "error": "too_large" } }
            ]
        },
        "params_schema": {
            "type": "object",
            "properties": {
                "n": { "description": "How many.", "type": "integer", "format": "uint32",
                       "minimum": 1, "maximum": 10, "default": 1 },
                "units": { "$ref": "#/$defs/Units" }
            },
            "$defs": { "Units": { "type": "string", "enum": ["mm", "inch"] } }
        },
        "output_schema": {
            "type": "object",
            "properties": { "done": { "type": "boolean" } },
            "required": ["done"]
        }
    }]);
    let machine = json!({
        "id": "m1", "name": "Machine one", "notes": "A <test> machine.",
        "axes": [{ "kind": "linear", "name": "X", "min": 0, "max": 300 }],
        "controller": { "dialect": "d-1" }
    });
    Inputs {
        commands,
        formats: vec![(
            "pathcraft.machine-1".to_owned(),
            json!({ "title": "Machine", "description": "A machine.", "type": "object",
                    "properties": { "axes": { "type": "array" }, "controller": { "type": "object" },
                                    "id": { "type": "string" }, "name": { "type": "string" },
                                    "notes": { "type": "string" } } }),
        )],
        machines: vec![MachineFile {
            stem: "m1".to_owned(),
            text: machine.to_string(),
            value: machine,
        }],
        dialects: vec![DialectDoc {
            id: "d-1".to_owned(),
            notes: "Dialect one.\n\nSource: a manual.\n".to_owned(),
            source: "crates/post/src/dialects/d.rs".to_owned(),
            facts: vec![("Arcs".to_owned(), "yes".to_owned())],
        }],
        docs: vec![(
            "docs/a.md".to_owned(),
            "# A\n\n## Part two\n\n[license](../LICENSE-MIT), [self](#a)\n".to_owned(),
        )],
        guide: vec![
            (
                "docs/guide/README.md".to_owned(),
                "# User guide\n\n[first](first.md), [design](../a.md#part-two), \
                 [the machine](../../machines/m1.json), \
                 [its format](../../schemas/pathcraft.machine-1.json#controller), \
                 [commands](../../schemas/commands.json)\n"
                    .to_owned(),
            ),
            (
                "docs/guide/first.md".to_owned(),
                "# First\n\n```sh exit=1\npathcraft-cli list\n```\n\n[up](README.md)\n".to_owned(),
            ),
        ],
        repo_files: ["LICENSE-MIT", "docs/a.md", "crates/post/src/dialects/d.rs"]
            .iter()
            .map(|s| (*s).to_owned())
            .collect(),
    }
}

#[test]
fn a_small_site_builds_and_passes_its_check() {
    let inp = inputs();
    let site = build(&inp);
    assert_eq!(problems(&site, &inp), Vec::<String>::new());
    assert_eq!(
        site.pages.keys().map(String::as_str).collect::<Vec<_>>(),
        [
            "commands/index.html",
            "commands/job.thing.html",
            "dialects/d-1.html",
            "dialects/index.html",
            "docs/a.html",
            "docs/index.html",
            "formats/index.html",
            "formats/pathcraft.machine-1.html",
            "guide/first.html",
            "guide/index.html",
            "index.html",
            "machines/index.html",
            "machines/m1.html",
            "style.css",
        ]
    );
}

#[test]
fn a_command_page_shows_parameters_errors_and_examples() {
    let site = build(&inputs());
    let page = &site.pages["commands/job.thing.html"];
    for want in [
        "<title>job.thing · PathCraft</title>",
        r#"<link rel="stylesheet" href="../style.css">"#,
        r#"<p class="summary">Do the <code>thing</code>.</p>"#,
        "Read-only: writes no files",
        // The body's link to a rendered doc goes to its page.
        r#"<a href="../docs/a.html#part-two">the doc</a>"#,
        r#"<tr id="params-n"><td><code>n</code></td><td>integer (uint32)</td><td><code>1</code></td><td>How many. <span class="cons">(≥ 1; ≤ 10)</span></td></tr>"#,
        r##"<a href="#params-Units"><code>Units</code></a>"##,
        r#"<h3 id="params-Units"><code>Units</code></h3>"#,
        r#"<tr id="output-done"><td><code>done</code> <span class="req">required</span>"#,
        r##"<tr><td><code>too_large</code></td><td><a href="#example-2">2</a></td></tr>"##,
        r#"<h3 id="example-1">1. Works</h3>"#,
        "<p>Fails with <code>too_large</code>.</p>",
        r#"<a href="job.thing.html"><code>job.thing</code></a>"#,
    ] {
        assert!(page.contains(want), "missing {want}\n{page}");
    }
}

#[test]
fn machine_and_dialect_pages_link_each_other_and_the_format() {
    let site = build(&inputs());
    let m = &site.pages["machines/m1.html"];
    assert!(
        m.contains(r#"<a href="../dialects/d-1.html"><code>d-1</code></a>"#),
        "{m}"
    );
    assert!(
        m.contains(r##"<a href="../formats/pathcraft.machine-1.html#controller">"##),
        "{m}"
    );
    assert!(m.contains("A &lt;test&gt; machine."), "{m}");
    let d = &site.pages["dialects/d-1.html"];
    assert!(
        d.contains(r#"<a href="../machines/m1.html">Machine one</a>"#),
        "{d}"
    );
    assert!(d.contains("<tr><th>Arcs</th><td>yes</td></tr>"), "{d}");
    let idx = &site.pages["machines/index.html"];
    assert!(idx.contains("<td>X 300</td>"), "{idx}");
}

#[test]
fn a_broken_link_a_missing_anchor_and_a_missing_page_are_reported() {
    let mut inp = inputs();
    // A doc link to a file that is not in the repository, and to a heading the doc lacks.
    inp.docs[0]
        .1
        .push_str("[gone](../gone.md) [nope](a.md#nope)\n");
    let site = build(&inp);
    let errs = problems(&site, &inp);
    assert_eq!(errs.len(), 2, "{errs:?}");
    assert!(
        errs[0].contains("`gone.md`, which is not in the repository"),
        "{errs:?}"
    );
    assert!(errs[1].contains("the anchor `nope`"), "{errs:?}");

    // A machine without its page.
    let mut site = build(&inputs());
    site.pages.remove("machines/m1.html");
    let errs = problems(&site, &inputs());
    assert!(
        errs.iter()
            .any(|e| e.starts_with("machine `machines/m1.json` has no page")),
        "{errs:?}"
    );
}

#[test]
fn a_machine_field_outside_its_format_is_a_broken_anchor() {
    let mut inp = inputs();
    if let Some(o) = inp.machines[0].value.as_object_mut() {
        o.insert("extra".to_owned(), json!(1));
    }
    let errs = problems(&build(&inp), &inp);
    assert_eq!(errs.len(), 1, "{errs:?}");
    assert!(errs[0].contains("#extra"), "{errs:?}");
}

#[test]
fn a_command_without_summary_or_examples_is_a_problem() {
    let mut inp = inputs();
    inp.commands = json!([{ "id": "x.y", "docs": { "body": "B", "read_only": false, "examples": [] },
                            "params_schema": true, "output_schema": true }]);
    let errs = problems(&build(&inp), &inp);
    assert!(
        errs.iter().any(|e| e == "command `x.y`: no summary"),
        "{errs:?}"
    );
    assert!(
        errs.iter().any(|e| e == "command `x.y`: no example"),
        "{errs:?}"
    );
}

#[test]
fn the_guide_links_to_pages_and_keeps_its_command_blocks() {
    let inp = inputs();
    let site = build(&inp);
    let index = &site.pages["guide/index.html"];
    for href in [
        "first.html",
        "../docs/a.html#part-two",
        "../machines/m1.html",
        "../formats/pathcraft.machine-1.html#controller",
        "../commands/index.html",
    ] {
        assert!(
            index.contains(&format!("href=\"{href}\"")),
            "{href}: {index}"
        );
    }
    let first = &site.pages["guide/first.html"];
    assert!(
        first.contains("<pre><code class=\"language-sh\">pathcraft-cli list"),
        "{first}"
    );
    assert!(first.contains("href=\"index.html\""), "{first}");
    assert!(site.pages["index.html"].contains("href=\"guide/index.html\">Guide</a> (2)"));
    // A guide without its README has no index page.
    let mut inp = inputs();
    inp.guide.remove(0);
    let errs = problems(&build(&inp), &inp);
    assert!(
        errs.iter().any(|e| e.contains("the guide has no index")),
        "{errs:?}"
    );
}

#[test]
fn the_same_inputs_give_the_same_bytes() {
    let a = build(&inputs()).pages;
    let b = build(&inputs()).pages;
    assert_eq!(a, b);
}

#[test]
fn dialect_facts_come_from_the_dialect_value() {
    let facts = dialect_facts(&dialects::grbl_1_1());
    let get = |k: &str| facts.iter().find(|(f, _)| f == k).map(|(_, v)| v.as_str());
    assert_eq!(get("Longest line"), Some("70 characters"));
    assert_eq!(get("Tool change"), Some("one program file per tool"));
    assert_eq!(get("M6 (tool change)"), Some("no"));
    assert!(get("Laser").is_some_and(|l| l.contains("$32=1") && l.contains("M4")));
    let linuxcnc = dialect_facts(&dialects::linuxcnc());
    assert!(
        linuxcnc
            .iter()
            .any(|(f, v)| f == "Laser" && v.starts_with("none"))
    );
    assert_eq!(
        get("Arc accuracy setting"),
        Some("none the machine definition has to state")
    );
    let fluidnc = dialect_facts(&dialects::fluidnc());
    assert!(fluidnc.iter().any(|(f, v)| f == "Arc accuracy setting"
        && v.contains("arc_tolerance_mm")
        && v.contains("0.001 to 1 mm")));
    assert_eq!(
        module_docs("//! A.\n//!\n//! B\n\nuse x;\n//! not docs"),
        "A.\n\nB\n"
    );
}

/// The repository's own site builds, passes `--check`, and is byte-identical when built again.
#[test]
fn the_repository_site_passes_its_check() {
    let root = crate::workspace_root().unwrap();
    let files = crate::repo_files(&root).unwrap().into_iter().collect();
    let inp = Inputs::read(&root, files).unwrap();
    let site = build(&inp);
    assert_eq!(problems(&site, &inp), Vec::<String>::new());
    let commands = inp.commands.as_array().unwrap().len();
    assert!(commands >= 30, "{commands} commands");
    assert!(inp.machines.len() >= 10);
    assert_eq!(inp.dialects.len(), dialects::all().len());
    assert!(inp.guide.len() >= 7, "{} guide pages", inp.guide.len());
    assert_eq!(site.pages, build(&inp).pages);
}
