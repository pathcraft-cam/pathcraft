//! `cargo xtask site`: the docs site, static HTML generated from the repository (M5.33).
//!
//! - **Commands:** a page per command of `schemas/commands.json`: summary, body, parameters
//!   (types, defaults, ranges), output, the error codes its examples show, and the examples.
//! - **Formats:** a page per data file schema in `schemas/` (job, machine, tools), field by field.
//! - **Machines:** a page per file of the machine library `machines/`.
//! - **Dialects:** a page per dialect of `pathcraft_post::dialects::all()`: its facts read from
//!   the `Dialect` value, its notes from the `//!` docs of the module that defines it.
//! - **Docs:** the repository's Markdown docs (`docs/*.md` and the top-level ones).
//! - **Guide:** the user guide, `docs/guide/*.md` (M5.34); its `README.md` is the section's
//!   index. Its command lines run as a test (`apps/pathcraft-cli/tests/user_guide.rs`).
//!
//! A doc's link to a repository file that has a page of its own (a machine of the library, a
//! format's schema, `schemas/commands.json`) goes to that page.
//!
//! Pages link to each other relatively, so the site works from any directory or host. Output is
//! a function of the inputs alone: no time, no host, ordered maps only (architecture §10). The
//! stylesheet is written here; the site uses the reader's system fonts (golden rule 8).
//! `--check` builds the site in memory and runs [`check::check`] on it.

mod check;
mod markdown;
mod schema;

use pathcraft_post::dialects;
use pathcraft_post::dialects::ArcSegments;
use pathcraft_post::dialects::Comments;
use pathcraft_post::dialects::Decimals;
use pathcraft_post::dialects::Dialect;
use pathcraft_post::dialects::LaserOutput;
use pathcraft_post::dialects::RotaryOutput;
use pathcraft_post::dialects::Supports;
use pathcraft_post::dialects::ToolChange;
use pathcraft_post::dialects::Units;
use pathcraft_post::dialects::Wrap;
use serde_json::Value;
use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::path::Path;

/// Links to repository files that are not pages of the site.
pub const GITHUB_BLOB: &str = "https://github.com/pathcraft-cam/pathcraft/blob/main/";
pub const GITHUB_TREE: &str = "https://github.com/pathcraft-cam/pathcraft/tree/main/";

/// The repository's Markdown docs outside `docs/` that the site renders.
const TOP_DOCS: &[&str] = &[
    "README.md",
    "ROADMAP.md",
    "AGENTS.md",
    "CONTRIBUTING.md",
    "ATTRIBUTION.md",
];

/// Everything the site is built from, read by [`Inputs::read`].
pub struct Inputs {
    /// `schemas/commands.json`.
    pub commands: Value,
    /// The data file schemas: (file stem, schema), e.g. `pathcraft.job-1`.
    pub formats: Vec<(String, Value)>,
    pub machines: Vec<MachineFile>,
    pub dialects: Vec<DialectDoc>,
    /// Markdown docs: (repository path, text).
    pub docs: Vec<(String, String)>,
    /// The user guide's pages, `docs/guide/*.md`: (repository path, text).
    pub guide: Vec<(String, String)>,
    /// Every repository file, for the docs' links to files that are not pages.
    pub repo_files: BTreeSet<String>,
}

pub struct MachineFile {
    /// File stem: `machines/<stem>.json`.
    pub stem: String,
    pub text: String,
    pub value: Value,
}

pub struct DialectDoc {
    pub id: String,
    /// The defining module's `//!` docs (Markdown).
    pub notes: String,
    /// The defining module's repository path.
    pub source: String,
    /// (fact, value), from the `Dialect` value.
    pub facts: Vec<(String, String)>,
}

/// Where links into the repository go.
pub struct Links {
    /// Repository path of a rendered doc → its page.
    pub doc_pages: BTreeMap<String, String>,
    pub repo_files: BTreeSet<String>,
}

/// The generated site: path → content, and what went wrong while generating it.
pub struct Site {
    pub pages: BTreeMap<String, String>,
    pub problems: Vec<String>,
}

pub fn esc(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c => out.push(c),
        }
    }
    out
}

/// The link from page `from` to page `to` (both site paths).
pub fn relative(from: &str, to: &str) -> String {
    let from_dirs: Vec<&str> = from.split('/').collect();
    let to_parts: Vec<&str> = to.split('/').collect();
    let from_dirs = from_dirs
        .get(..from_dirs.len().saturating_sub(1))
        .unwrap_or(&[]);
    let to_dirs = to_parts
        .get(..to_parts.len().saturating_sub(1))
        .unwrap_or(&[]);
    let common = from_dirs
        .iter()
        .zip(to_dirs)
        .take_while(|(a, b)| a == b)
        .count();
    let rest = to_parts.get(common..).unwrap_or(&[]).join("/");
    format!(
        "{}{rest}",
        "../".repeat(from_dirs.len().saturating_sub(common))
    )
}

/// A name usable as a file name on every platform: ASCII letters, digits, `.`, `-` and `_`.
fn safe_name(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('.')
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
}

pub fn command_page(id: &str) -> String {
    format!("commands/{id}.html")
}
pub fn format_page(stem: &str) -> String {
    format!("formats/{stem}.html")
}
pub fn machine_page(stem: &str) -> String {
    format!("machines/{stem}.html")
}
pub fn dialect_page(id: &str) -> String {
    format!("dialects/{id}.html")
}
/// `docs/x.md` → `docs/x.html`; a top-level `X.md` → `project/x.html`; the guide's
/// `docs/guide/x.md` → `guide/x.html` and its `README.md` → `guide/index.html`.
pub fn doc_page(repo_path: &str) -> String {
    let stem = repo_path.strip_suffix(".md").unwrap_or(repo_path);
    if let Some(s) = stem
        .strip_prefix(GUIDE_DIR)
        .and_then(|s| s.strip_prefix('/'))
    {
        return match s {
            "README" => GUIDE_INDEX.to_owned(),
            s => format!("guide/{s}.html"),
        };
    }
    match stem.strip_prefix("docs/") {
        Some(s) => format!("docs/{s}.html"),
        None => format!("project/{}.html", stem.to_lowercase()),
    }
}

/// The schema id of a format file stem: `pathcraft.job-1` → `pathcraft.job/1`.
fn format_id(stem: &str) -> String {
    match stem.rsplit_once('-') {
        Some((a, b)) => format!("{a}/{b}"),
        None => stem.to_owned(),
    }
}

/// The user guide's directory and the page of its `README.md`.
const GUIDE_DIR: &str = "docs/guide";
const GUIDE_INDEX: &str = "guide/index.html";

const SECTIONS: &[(&str, &str)] = &[
    (GUIDE_INDEX, "Guide"),
    ("commands/index.html", "Commands"),
    ("formats/index.html", "Formats"),
    ("machines/index.html", "Machines"),
    ("dialects/index.html", "Dialects"),
    ("docs/index.html", "Docs"),
];

const STYLE: &str = "\
:root { --fg: #1d1f21; --bg: #ffffff; --muted: #5c6166; --line: #d8dbe0; --code: #f3f4f6;
  --link: #1a5fb4; --accent: #2a7a3b; }
@media (prefers-color-scheme: dark) {
  :root { --fg: #e4e6e8; --bg: #16181b; --muted: #9aa0a6; --line: #34383d; --code: #23262a;
    --link: #8ab4f8; --accent: #7fd18b; }
}
* { box-sizing: border-box; }
body { margin: 0; color: var(--fg); background: var(--bg);
  font: 16px/1.55 system-ui, -apple-system, \"Segoe UI\", sans-serif; }
header { border-bottom: 1px solid var(--line); padding: 0.6rem 1rem; }
header nav { max-width: 60rem; margin: 0 auto; display: flex; flex-wrap: wrap; gap: 0.3rem 1.1rem; }
header .home { font-weight: 700; }
main { max-width: 60rem; margin: 0 auto; padding: 1rem 1rem 3rem; }
footer { max-width: 60rem; margin: 0 auto; padding: 1rem; color: var(--muted);
  border-top: 1px solid var(--line); font-size: 0.875rem; }
a { color: var(--link); }
h1, h2, h3, h4 { line-height: 1.25; scroll-margin-top: 1rem; }
h2 { border-bottom: 1px solid var(--line); padding-bottom: 0.2rem; margin-top: 2rem; }
code, pre { font-family: ui-monospace, SFMono-Regular, Menlo, Consolas, monospace; font-size: 0.875em; }
code { background: var(--code); padding: 0.05em 0.3em; border-radius: 3px; }
pre { background: var(--code); padding: 0.75rem; overflow-x: auto; border-radius: 4px; }
pre code { padding: 0; background: none; }
table { border-collapse: collapse; margin: 0.75rem 0; display: block; overflow-x: auto; }
th, td { border: 1px solid var(--line); padding: 0.3rem 0.55rem; text-align: left; vertical-align: top; }
th { background: var(--code); }
tr:target, div:target, h2:target, h3:target { outline: 2px solid var(--accent); }
.summary { font-size: 1.1rem; }
.meta, .cons, .sub-title { color: var(--muted); }
.req { color: var(--accent); font-size: 0.8rem; font-weight: 600; }
.sub { margin: 0.75rem 0 0.75rem 1rem; padding-left: 0.75rem; border-left: 3px solid var(--line); }
ol.variants > li { margin-bottom: 0.5rem; }
";

/// A whole page around `body`: navigation with links relative to `path`.
fn page(path: &str, title: &str, body: &str) -> String {
    let rel = |to: &str| esc(&relative(path, to));
    let mut nav = format!(
        "<a class=\"home\" href=\"{}\">PathCraft</a>",
        rel("index.html")
    );
    for (to, name) in SECTIONS {
        let _ = write!(nav, " <a href=\"{}\">{name}</a>", rel(to));
    }
    format!(
        "<!doctype html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n\
         <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n\
         <title>{} · PathCraft</title>\n<link rel=\"stylesheet\" href=\"{}\">\n</head>\n<body>\n\
         <header><nav>{nav}</nav></header>\n<main>\n{body}</main>\n\
         <footer>Generated from the PathCraft repository by <code>cargo xtask site</code>.</footer>\n\
         </body>\n</html>\n",
        esc(title),
        rel("style.css"),
    )
}

/// Collects the pages and the problems met while generating them.
struct Builder<'a> {
    inp: &'a Inputs,
    links: Links,
    pages: BTreeMap<String, String>,
    problems: Vec<String>,
}

/// Renders schema descriptions as inline Markdown on one page.
struct PageMd<'a> {
    page: &'a str,
    links: &'a Links,
    problems: &'a mut Vec<String>,
}

impl schema::Describe for PageMd<'_> {
    fn describe(&mut self, md: &str) -> String {
        let at = markdown::At {
            repo_dir: "",
            page: self.page,
        };
        markdown::inline(md, &at, self.links, self.problems)
    }
    fn problem(&mut self, what: String) {
        self.problems.push(format!("{}: {what}", self.page));
    }
}

impl Builder<'_> {
    fn add(&mut self, path: String, title: &str, body: &str) {
        let html = page(&path, title, body);
        if self.pages.insert(path.clone(), html).is_some() {
            self.problems.push(format!("two pages at `{path}`"));
        }
    }

    fn md_block(&mut self, md: &str, repo_dir: &str, page: &str, anchors: bool) -> String {
        let at = markdown::At { repo_dir, page };
        markdown::block(md, &at, &self.links, anchors, &mut self.problems)
    }

    fn md_inline(&mut self, md: &str, page: &str) -> String {
        let at = markdown::At { repo_dir: "", page };
        markdown::inline(md, &at, &self.links, &mut self.problems)
    }

    fn schema(&mut self, s: &Value, page: &str, prefix: &str, level: u8) -> String {
        let mut d = PageMd {
            page,
            links: &self.links,
            problems: &mut self.problems,
        };
        schema::Renderer { prefix, d: &mut d }.document(s, level)
    }

    fn commands(&mut self) -> usize {
        let Some(commands) = self.inp.commands.as_array() else {
            self.problems
                .push("schemas/commands.json: not an array of commands".to_owned());
            return 0;
        };
        let mut rows = String::new();
        let mut n = 0;
        for c in commands {
            let Some(id) = c.get("id").and_then(Value::as_str) else {
                self.problems
                    .push("schemas/commands.json: a command without an `id`".to_owned());
                continue;
            };
            if !safe_name(id) {
                self.problems
                    .push(format!("command `{id}`: the id is not a safe file name"));
                continue;
            }
            let path = command_page(id);
            let docs = c.get("docs").unwrap_or(&Value::Null);
            let summary = docs.get("summary").and_then(Value::as_str).unwrap_or("");
            let read_only = docs.get("read_only").and_then(Value::as_bool);
            let summary_html = self.md_inline(summary, "commands/index.html");
            let _ = writeln!(
                rows,
                "<tr><td><a href=\"{}.html\"><code>{}</code></a></td><td>{summary_html}</td><td>{}</td></tr>",
                esc(id),
                esc(id),
                if read_only == Some(true) { "yes" } else { "no" }
            );
            let body = self.command(id, c, &path);
            self.add(path, id, &body);
            n += 1;
        }
        let body = format!(
            "<h1>Commands</h1>\n<p>The commands of the registry. The desktop app, the CLI \
             (<code>pathcraft-cli call &lt;id&gt;</code>) and the MCP server all run them; \
             <code>command.list</code> and <code>command.describe</code> give the same \
             reference at run time.</p>\n<table>\n<thead><tr><th>Command</th><th>Summary</th>\
             <th>Read-only</th></tr></thead>\n<tbody>\n{rows}</tbody>\n</table>\n"
        );
        self.add("commands/index.html".to_owned(), "Commands", &body);
        n
    }

    fn command(&mut self, id: &str, c: &Value, path: &str) -> String {
        let docs = c.get("docs").unwrap_or(&Value::Null);
        let mut out = format!("<h1><code>{}</code></h1>\n", esc(id));
        match docs.get("summary").and_then(Value::as_str) {
            Some(s) if !s.trim().is_empty() => {
                let s = self.md_inline(s, path);
                let _ = writeln!(out, "<p class=\"summary\">{s}</p>");
            }
            _ => self.problems.push(format!("command `{id}`: no summary")),
        }
        let _ = writeln!(
            out,
            "<p class=\"meta\">{}</p>",
            match docs.get("read_only").and_then(Value::as_bool) {
                Some(true) => "Read-only: writes no files and changes nothing outside the session.",
                Some(false) => "Writes files or changes something outside the session.",
                None => "",
            }
        );
        if let Some(body) = docs.get("body").and_then(Value::as_str) {
            out.push_str(&self.md_block(body, "", path, false));
        }
        out.push_str("<h2 id=\"parameters\">Parameters</h2>\n");
        match c.get("params_schema") {
            Some(s) => out.push_str(&self.schema(s, path, "params-", 3)),
            None => self
                .problems
                .push(format!("command `{id}`: no `params_schema`")),
        }
        out.push_str("<h2 id=\"output\">Output</h2>\n");
        match c.get("output_schema") {
            Some(s) => out.push_str(&self.schema(s, path, "output-", 3)),
            None => self
                .problems
                .push(format!("command `{id}`: no `output_schema`")),
        }
        let examples = docs
            .get("examples")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let mut errors: BTreeMap<String, Vec<usize>> = BTreeMap::new();
        for (i, e) in examples.iter().enumerate() {
            if let Some(code) = e.pointer("/expect/error").and_then(Value::as_str) {
                errors.entry(code.to_owned()).or_default().push(i + 1);
            }
        }
        out.push_str("<h2 id=\"errors\">Errors</h2>\n");
        if errors.is_empty() {
            out.push_str("<p>No example shows an error.</p>\n");
        } else {
            out.push_str(
                "<p>The error codes the examples show (any command can also fail with \
                 <code>invalid_params</code>).</p>\n<table>\n<thead><tr><th>Code</th>\
                 <th>Example</th></tr></thead>\n<tbody>\n",
            );
            for (code, at) in &errors {
                let refs: Vec<String> = at
                    .iter()
                    .map(|n| format!("<a href=\"#example-{n}\">{n}</a>"))
                    .collect();
                let _ = writeln!(
                    out,
                    "<tr><td><code>{}</code></td><td>{}</td></tr>",
                    esc(code),
                    refs.join(", ")
                );
            }
            out.push_str("</tbody>\n</table>\n");
        }
        out.push_str("<h2 id=\"examples\">Examples</h2>\n");
        if examples.is_empty() {
            self.problems.push(format!("command `{id}`: no example"));
        }
        for (i, e) in examples.iter().enumerate() {
            let n = i + 1;
            let title = e.get("title").and_then(Value::as_str).unwrap_or("Example");
            let _ = writeln!(out, "<h3 id=\"example-{n}\">{n}. {}</h3>", esc(title));
            if let Some(before) = e.get("before").and_then(Value::as_array) {
                out.push_str("<p>First, in the same session:</p>\n<ol>\n");
                for call in before {
                    let cmd = call.get("command").and_then(Value::as_str).unwrap_or("?");
                    let params = pretty(call.get("params").unwrap_or(&Value::Null));
                    let _ = writeln!(
                        out,
                        "<li><a href=\"{}.html\"><code>{}</code></a>\n<pre><code>{}</code></pre></li>",
                        esc(cmd),
                        esc(cmd),
                        esc(&params)
                    );
                }
                out.push_str("</ol>\n");
            }
            let params = pretty(e.get("params").unwrap_or(&Value::Null));
            let _ = writeln!(
                out,
                "<p>Parameters:</p>\n<pre><code>{}</code></pre>",
                esc(&params)
            );
            match (e.pointer("/expect/ok"), e.pointer("/expect/error")) {
                (Some(Value::Null), _) => out.push_str("<p>Succeeds.</p>\n"),
                (Some(v), _) => {
                    let _ = writeln!(
                        out,
                        "<p>Succeeds with:</p>\n<pre><code>{}</code></pre>",
                        esc(&pretty(v))
                    );
                }
                (None, Some(code)) => {
                    let _ = writeln!(
                        out,
                        "<p>Fails with <code>{}</code>.</p>",
                        esc(code.as_str().unwrap_or("?"))
                    );
                }
                (None, None) => self
                    .problems
                    .push(format!("command `{id}`: example {n} expects nothing")),
            }
        }
        out
    }

    fn formats(&mut self) -> usize {
        let mut rows = String::new();
        let inp = self.inp;
        for (stem, s) in &inp.formats {
            if !safe_name(stem) {
                self.problems
                    .push(format!("schemas/{stem}.json: not a safe file name"));
                continue;
            }
            let path = format_page(stem);
            let id = format_id(stem);
            let title = s.get("title").and_then(Value::as_str).unwrap_or(stem);
            let desc = s.get("description").and_then(Value::as_str).unwrap_or("");
            let desc_html = self.md_inline(desc, "formats/index.html");
            let _ = writeln!(
                rows,
                "<tr><td><a href=\"{}.html\"><code>{}</code></a></td><td>{}</td><td>{desc_html}</td></tr>",
                esc(stem),
                esc(&id),
                esc(title)
            );
            let schema = self.schema(s, &path, "", 3);
            let body = format!(
                "<h1>{} (<code>{}</code>)</h1>\n<p class=\"meta\">The JSON Schema \
                 <a href=\"{GITHUB_BLOB}schemas/{}.json\"><code>schemas/{}.json</code></a>, \
                 generated from the types that read the files.</p>\n\
                 <h2 id=\"fields\">Fields</h2>\n{schema}",
                esc(title),
                esc(&id),
                esc(stem),
                esc(stem)
            );
            self.add(path, &id, &body);
        }
        let body = format!(
            "<h1>Formats</h1>\n<p>The data files PathCraft reads and writes. A file names its \
             format in its <code>schema</code> field.</p>\n<table>\n<thead><tr><th>Format</th>\
             <th>Type</th><th>Description</th></tr></thead>\n<tbody>\n{rows}</tbody>\n</table>\n"
        );
        self.add("formats/index.html".to_owned(), "Formats", &body);
        inp.formats.len()
    }

    /// The machine format's page, when there is one, for links from machine fields.
    fn machine_format(&self) -> Option<String> {
        self.inp
            .formats
            .iter()
            .find(|(stem, _)| stem.starts_with("pathcraft.machine-"))
            .map(|(stem, _)| format_page(stem))
    }

    fn machines(&mut self) -> usize {
        let inp = self.inp;
        let format = self.machine_format();
        let dialect_ids: BTreeSet<&str> = inp.dialects.iter().map(|d| d.id.as_str()).collect();
        let mut rows = String::new();
        for m in &inp.machines {
            if !safe_name(&m.stem) {
                self.problems
                    .push(format!("machines/{}.json: not a safe file name", m.stem));
                continue;
            }
            let path = machine_page(&m.stem);
            let v = &m.value;
            let id = v.get("id").and_then(Value::as_str).unwrap_or(&m.stem);
            if id != m.stem {
                self.problems.push(format!(
                    "machines/{}.json: its id `{id}` differs from the file name",
                    m.stem
                ));
            }
            let name = v.get("name").and_then(Value::as_str).unwrap_or(id);
            let dialect = v
                .pointer("/controller/dialect")
                .and_then(Value::as_str)
                .unwrap_or("");
            let dialect_link = |from: &str| {
                if dialect_ids.contains(dialect) {
                    format!(
                        "<a href=\"{}\"><code>{}</code></a>",
                        esc(&relative(from, &dialect_page(dialect))),
                        esc(dialect)
                    )
                } else {
                    format!("<code>{}</code>", esc(dialect))
                }
            };
            if !dialect_ids.contains(dialect) {
                self.problems.push(format!(
                    "machines/{}.json: the dialect `{dialect}` is not one of this build",
                    m.stem
                ));
            }
            let _ = writeln!(
                rows,
                "<tr><td><a href=\"{}.html\"><code>{}</code></a></td><td>{}</td><td>{}</td><td>{}</td></tr>",
                esc(&m.stem),
                esc(id),
                esc(name),
                esc(&travel(v)),
                dialect_link("machines/index.html")
            );
            let field = |f: &str| match &format {
                Some(fp) => format!(
                    "<a href=\"{}#{}\"><code>{}</code></a>",
                    esc(&relative(&path, fp)),
                    esc(f),
                    esc(f)
                ),
                None => format!("<code>{}</code>", esc(f)),
            };
            let mut body = format!("<h1>{}</h1>\n", esc(name));
            let _ = writeln!(
                body,
                "<p class=\"meta\">Id <code>{}</code>, file \
                 <a href=\"{GITHUB_BLOB}machines/{}.json\"><code>machines/{}.json</code></a>; \
                 controller dialect {}.</p>",
                esc(id),
                esc(&m.stem),
                esc(&m.stem),
                dialect_link(&path)
            );
            if let Some(notes) = v.get("notes").and_then(Value::as_str) {
                let _ = writeln!(body, "<p>{}</p>", esc(notes));
            }
            if let Some(axes) = v.get("axes").and_then(Value::as_array) {
                let _ = writeln!(
                    body,
                    "<h2 id=\"axes\">Axes</h2>\n<p class=\"meta\">The field {}.</p>",
                    field("axes")
                );
                body.push_str(&object_table(axes));
            }
            body.push_str("<h2 id=\"settings\">Settings</h2>\n<table>\n<thead><tr><th>Field</th><th>Value</th></tr></thead>\n<tbody>\n");
            if let Some(obj) = v.as_object() {
                for (k, val) in obj {
                    if matches!(k.as_str(), "$schema" | "axes" | "notes" | "name" | "id") {
                        continue;
                    }
                    let _ = writeln!(
                        body,
                        "<tr><td>{}</td><td>{}</td></tr>",
                        field(k),
                        value_cell(val)
                    );
                }
            }
            body.push_str("</tbody>\n</table>\n");
            let _ = writeln!(
                body,
                "<h2 id=\"file\">The file</h2>\n<pre><code>{}</code></pre>",
                esc(&m.text)
            );
            self.add(path, name, &body);
        }
        let body = format!(
            "<h1>Machines</h1>\n<p>The machine library: generic machine definitions built into \
             PathCraft (<code>machine.list</code>). Their limits are typical values; check them \
             against your machine.</p>\n<table>\n<thead><tr><th>Id</th><th>Name</th>\
             <th>Travel (mm)</th><th>Dialect</th></tr></thead>\n<tbody>\n{rows}</tbody>\n</table>\n"
        );
        self.add("machines/index.html".to_owned(), "Machines", &body);
        inp.machines.len()
    }

    fn dialects(&mut self) -> usize {
        let inp = self.inp;
        let mut rows = String::new();
        for d in &inp.dialects {
            if !safe_name(&d.id) {
                self.problems
                    .push(format!("dialect `{}`: not a safe file name", d.id));
                continue;
            }
            let path = dialect_page(&d.id);
            let _ = writeln!(
                rows,
                "<tr><td><a href=\"{}.html\"><code>{}</code></a></td><td>{}</td></tr>",
                esc(&d.id),
                esc(&d.id),
                esc(first_sentence(&d.notes))
            );
            let mut body = format!("<h1><code>{}</code></h1>\n", esc(&d.id));
            if d.notes.trim().is_empty() {
                self.problems
                    .push(format!("dialect `{}`: no notes in {}", d.id, d.source));
            }
            body.push_str(&self.md_block(&d.notes, "crates/post/src/dialects", &path, false));
            let _ = writeln!(
                body,
                "<p class=\"meta\">From <a href=\"{GITHUB_BLOB}{}\"><code>{}</code></a>.</p>",
                esc(&d.source),
                esc(&d.source)
            );
            body.push_str("<h2 id=\"facts\">Facts</h2>\n<table>\n<tbody>\n");
            for (k, v) in &d.facts {
                let _ = writeln!(body, "<tr><th>{}</th><td>{}</td></tr>", esc(k), esc(v));
            }
            body.push_str("</tbody>\n</table>\n<h2 id=\"machines\">Machines</h2>\n");
            let users: Vec<&MachineFile> = inp
                .machines
                .iter()
                .filter(|m| {
                    m.value
                        .pointer("/controller/dialect")
                        .and_then(Value::as_str)
                        == Some(d.id.as_str())
                })
                .collect();
            if users.is_empty() {
                body.push_str("<p>No machine of the library uses this dialect.</p>\n");
            } else {
                body.push_str("<ul>\n");
                for m in users {
                    let name = m
                        .value
                        .get("name")
                        .and_then(Value::as_str)
                        .unwrap_or(&m.stem);
                    let _ = writeln!(
                        body,
                        "<li><a href=\"../machines/{}.html\">{}</a></li>",
                        esc(&m.stem),
                        esc(name)
                    );
                }
                body.push_str("</ul>\n");
            }
            self.add(path, &d.id, &body);
        }
        let body = format!(
            "<h1>Dialects</h1>\n<p>The controllers PathCraft writes G-code for. A machine names \
             its dialect in <code>controller.dialect</code>.</p>\n<table>\n<thead><tr>\
             <th>Dialect</th><th>Controller</th></tr></thead>\n<tbody>\n{rows}</tbody>\n</table>\n"
        );
        self.add("dialects/index.html".to_owned(), "Dialects", &body);
        inp.dialects.len()
    }

    fn docs(&mut self) -> usize {
        let inp = self.inp;
        let mut rows = String::new();
        for (repo_path, md) in &inp.docs {
            let path = doc_page(repo_path);
            let title = md
                .lines()
                .find_map(|l| l.strip_prefix("# "))
                .unwrap_or(repo_path)
                .trim()
                .to_owned();
            let dir = repo_path.rsplit_once('/').map_or("", |(d, _)| d);
            let html = self.md_block(md, dir, &path, true);
            let body = format!(
                "{html}<p class=\"meta\">From <a href=\"{GITHUB_BLOB}{}\"><code>{}</code></a>.</p>\n",
                esc(repo_path),
                esc(repo_path)
            );
            let _ = writeln!(
                rows,
                "<tr><td><a href=\"{}\">{}</a></td><td><code>{}</code></td></tr>",
                esc(&relative("docs/index.html", &path)),
                esc(&title),
                esc(repo_path)
            );
            self.add(path, &title, &body);
        }
        let body = format!(
            "<h1>Docs</h1>\n<p>The repository's documents: the design, the plan, the rules for \
             contributors and the attributions.</p>\n<table>\n<thead><tr><th>Document</th>\
             <th>File</th></tr></thead>\n<tbody>\n{rows}</tbody>\n</table>\n"
        );
        self.add("docs/index.html".to_owned(), "Docs", &body);
        inp.docs.len()
    }

    /// The user guide: a page per file; the section's index is its `README.md`.
    fn guide(&mut self) -> usize {
        let inp = self.inp;
        for (repo_path, md) in &inp.guide {
            let path = doc_page(repo_path);
            if path != GUIDE_INDEX && !safe_name(path.trim_start_matches("guide/")) {
                self.problems
                    .push(format!("{repo_path}: not a safe file name"));
                continue;
            }
            let title = md
                .lines()
                .find_map(|l| l.strip_prefix("# "))
                .unwrap_or(repo_path)
                .trim()
                .to_owned();
            let html = self.md_block(md, GUIDE_DIR, &path, true);
            let body = format!(
                "{html}<p class=\"meta\">From <a href=\"{GITHUB_BLOB}{}\"><code>{}</code></a>.</p>\n",
                esc(repo_path),
                esc(repo_path)
            );
            self.add(path, &title, &body);
        }
        if !self.pages.contains_key(GUIDE_INDEX) {
            self.problems
                .push(format!("{GUIDE_DIR}/README.md: the guide has no index"));
        }
        inp.guide.len()
    }
}

/// The travel of the linear axes, `X 300 × Y 300 × Z 60`.
fn travel(machine: &Value) -> String {
    let Some(axes) = machine.get("axes").and_then(Value::as_array) else {
        return String::new();
    };
    axes.iter()
        .filter(|a| a.get("kind").and_then(Value::as_str) == Some("linear"))
        .filter_map(|a| {
            let name = a.get("name")?.as_str()?;
            let len = a.get("max")?.as_f64()? - a.get("min")?.as_f64()?;
            Some(format!("{name} {len}"))
        })
        .collect::<Vec<_>>()
        .join(" × ")
}

/// A value: an object's members one per line, anything else as compact JSON.
fn value_cell(v: &Value) -> String {
    match v.as_object() {
        Some(o) if !o.is_empty() => o
            .iter()
            .map(|(k, v)| {
                format!(
                    "<code>{}</code>: <code>{}</code>",
                    esc(k),
                    esc(&v.to_string())
                )
            })
            .collect::<Vec<_>>()
            .join("<br>"),
        _ => format!("<code>{}</code>", esc(&v.to_string())),
    }
}

/// A table of objects: `name` and `kind` first, then a column per other key in the order keys
/// first appear.
fn object_table(items: &[Value]) -> String {
    let mut cols: Vec<&str> = Vec::new();
    for first in ["name", "kind"] {
        if items.iter().any(|it| it.get(first).is_some()) {
            cols.push(first);
        }
    }
    for it in items {
        if let Some(o) = it.as_object() {
            for k in o.keys() {
                if !cols.contains(&k.as_str()) {
                    cols.push(k);
                }
            }
        }
    }
    let mut out = String::from("<table>\n<thead><tr>");
    for c in &cols {
        let _ = write!(out, "<th><code>{}</code></th>", esc(c));
    }
    out.push_str("</tr></thead>\n<tbody>\n");
    for it in items {
        out.push_str("<tr>");
        for c in &cols {
            let cell = match it.get(*c) {
                Some(Value::String(s)) => esc(s),
                Some(v) => esc(&v.to_string()),
                None => String::new(),
            };
            let _ = write!(out, "<td>{cell}</td>");
        }
        out.push_str("</tr>\n");
    }
    out.push_str("</tbody>\n</table>\n");
    out
}

/// The notes' first line, without its trailing period: `GRBL 1.1`.
fn first_sentence(notes: &str) -> &str {
    let line = notes.lines().find(|l| !l.trim().is_empty()).unwrap_or("");
    line.trim().trim_end_matches('.')
}

fn pretty(v: &Value) -> String {
    serde_json::to_string_pretty(v).unwrap_or_else(|_| v.to_string())
}

/// Builds every page. The same inputs give the same bytes.
pub fn build(inp: &Inputs) -> Site {
    let mut doc_pages: BTreeMap<String, String> = inp
        .docs
        .iter()
        .chain(&inp.guide)
        .map(|(p, _)| (p.clone(), doc_page(p)))
        .collect();
    // Repository files with a page of their own.
    doc_pages.insert(
        "schemas/commands.json".to_owned(),
        "commands/index.html".to_owned(),
    );
    for (stem, _) in &inp.formats {
        doc_pages.insert(format!("schemas/{stem}.json"), format_page(stem));
    }
    for m in &inp.machines {
        doc_pages.insert(format!("machines/{}.json", m.stem), machine_page(&m.stem));
    }
    let mut b = Builder {
        inp,
        links: Links {
            doc_pages,
            repo_files: inp.repo_files.clone(),
        },
        pages: BTreeMap::new(),
        problems: Vec::new(),
    };
    let n_commands = b.commands();
    let n_formats = b.formats();
    let n_machines = b.machines();
    let n_dialects = b.dialects();
    let n_docs = b.docs();
    let n_guide = b.guide();
    let counts = [
        (
            GUIDE_INDEX,
            "Guide",
            n_guide,
            "installing, from a part to a verified program, the workflows, choosing a machine",
        ),
        (
            "commands/index.html",
            "Commands",
            n_commands,
            "every command of the registry, with its parameters, output, errors and examples",
        ),
        (
            "formats/index.html",
            "Formats",
            n_formats,
            "the job, machine and tool library files, field by field",
        ),
        (
            "machines/index.html",
            "Machines",
            n_machines,
            "the machine library",
        ),
        (
            "dialects/index.html",
            "Dialects",
            n_dialects,
            "the controllers PathCraft writes G-code for",
        ),
        (
            "docs/index.html",
            "Docs",
            n_docs,
            "architecture, G-code, oracle, roadmap and the other repository documents",
        ),
    ];
    let mut body = String::from(
        "<h1>PathCraft documentation</h1>\n<p>PathCraft is an open-source, pure-Rust CAM program \
         for CNC mills and routers that turns parts into verified G-code. It runs as a desktop \
         app, a CLI and an MCP server that share one command registry.</p>\n<ul>\n",
    );
    for (to, name, n, what) in counts {
        let _ = writeln!(body, "<li><a href=\"{to}\">{name}</a> ({n}): {what}</li>");
    }
    body.push_str("</ul>\n");
    b.add("index.html".to_owned(), "Documentation", &body);
    b.pages.insert("style.css".to_owned(), STYLE.to_owned());
    Site {
        pages: b.pages,
        problems: b.problems,
    }
}

/// The pages the inputs call for: (page, what needs it).
pub fn required(inp: &Inputs) -> Vec<(String, String)> {
    let mut r: Vec<(String, String)> = vec![("index.html".to_owned(), "the site".to_owned())];
    for (p, name) in SECTIONS {
        r.push(((*p).to_owned(), format!("the {name} section")));
    }
    for c in inp.commands.as_array().into_iter().flatten() {
        let id = c.get("id").and_then(Value::as_str).unwrap_or("?");
        r.push((command_page(id), format!("command `{id}`")));
    }
    for (stem, _) in &inp.formats {
        r.push((format_page(stem), format!("format `schemas/{stem}.json`")));
    }
    for m in &inp.machines {
        r.push((
            machine_page(&m.stem),
            format!("machine `machines/{}.json`", m.stem),
        ));
    }
    for d in &inp.dialects {
        r.push((dialect_page(&d.id), format!("dialect `{}`", d.id)));
    }
    for (p, _) in inp.docs.iter().chain(&inp.guide) {
        r.push((doc_page(p), format!("doc `{p}`")));
    }
    r
}

/// Every problem of the built site: generation problems, then [`check::check`]'s.
pub fn problems(site: &Site, inp: &Inputs) -> Vec<String> {
    let mut errs = site.problems.clone();
    errs.extend(check::check(&site.pages, &required(inp)));
    errs
}

/// A dialect's facts, read field by field from its value: a new field fails to compile here
/// until the site shows it.
pub fn dialect_facts(d: &Dialect) -> Vec<(String, String)> {
    let Dialect {
        id: _,
        units,
        decimals,
        arcs,
        linearize_tol,
        arc_segments,
        comments,
        max_line_len,
        tool_change,
        supports,
        laser,
        not_accepted,
        config_note,
        rotary,
    } = d;
    let Decimals {
        mm,
        inch,
        deg,
        feed_mm,
        feed_inch,
        feed_inverse,
        rpm,
        seconds,
    } = decimals;
    let Supports {
        g91_1,
        g49,
        g94,
        g40,
        g80,
        g61,
        m6,
        m7,
        m8,
        m4,
        m30,
    } = supports;
    let yes = |b: &bool| if *b { "yes" } else { "no" }.to_owned();
    vec![
        (
            "Program units".to_owned(),
            match units {
                Units::Mm => "mm (G21)",
                Units::Inch => "inch (G20)",
            }
            .to_owned(),
        ),
        (
            "Decimals".to_owned(),
            format!(
                "coordinates {mm} (mm) or {inch} (inch); angles {deg}; feed {feed_mm} (mm/min) \
                 or {feed_inch} (inch/min), {feed_inverse} in inverse time (1/min, G93); spindle \
                 speed {rpm}; dwell {seconds} (s)"
            ),
        ),
        (
            "Arcs".to_owned(),
            if *arcs {
                "G2/G3 in the G17 plane with incremental I/J"
            } else {
                "written as chords (G1)"
            }
            .to_owned(),
        ),
        (
            "Turning moves".to_owned(),
            format!(
                "a move that turns a rotary joint is written in parts whose path, words rounded, \
                 stays within {linearize_tol} mm of the toolpath"
            ),
        ),
        (
            "Arc accuracy setting".to_owned(),
            match arc_segments {
                None => "none the machine definition has to state".to_owned(),
                Some(ArcSegments {
                    setting,
                    min_mm,
                    max_mm,
                    default_mm,
                }) => format!(
                    "the machine definition states the controller's {setting} \
                     (controller.arc_tolerance_mm, {min_mm} to {max_mm} mm, {default_mm} by \
                     default); each file's header names it"
                ),
            },
        ),
        (
            "Comments".to_owned(),
            match comments {
                Comments::Paren => "( … )",
                Comments::Semicolon => "; …",
                Comments::None => "none",
            }
            .to_owned(),
        ),
        (
            "Longest line".to_owned(),
            format!("{max_line_len} characters"),
        ),
        (
            "Tool change".to_owned(),
            match tool_change {
                ToolChange::M6 => "T… M6 in one program",
                ToolChange::M6Probe => "T… M6 with probing (M6Probe)",
                ToolChange::PauseM0 => "an M0 pause in one program",
                ToolChange::SplitFiles => "one program file per tool",
            }
            .to_owned(),
        ),
        ("G91.1 (incremental arc centres)".to_owned(), yes(g91_1)),
        ("G94 (feed per minute)".to_owned(), yes(g94)),
        ("G40 (cancel cutter compensation)".to_owned(), yes(g40)),
        ("G80 (cancel canned cycle)".to_owned(), yes(g80)),
        ("G49 (cancel tool length offset)".to_owned(), yes(g49)),
        ("G61 (exact path)".to_owned(), yes(g61)),
        ("M6 (tool change)".to_owned(), yes(m6)),
        ("M7 (mist coolant)".to_owned(), yes(m7)),
        ("M8 (flood coolant)".to_owned(), yes(m8)),
        ("M4 (spindle counter-clockwise)".to_owned(), yes(m4)),
        (
            "Program end".to_owned(),
            if *m30 {
                "M30"
            } else {
                "none: the file ends after its postamble"
            }
            .to_owned(),
        ),
        (
            "Controller setting the program relies on".to_owned(),
            config_note.map_or_else(|| "none".to_owned(), str::to_owned),
        ),
        (
            "Accepted on hardware".to_owned(),
            match not_accepted {
                None => "yes, or due (gcode.md §9)".to_owned(),
                Some(why) => format!("no: {why}"),
            },
        ),
        (
            "Laser".to_owned(),
            match laser {
                None => "none: laser work is unsupported".to_owned(),
                Some(LaserOutput {
                    mode_setting,
                    full_power_setting,
                    s_decimals,
                }) => format!(
                    "a file of its own in laser mode ({mode_setting}): M4 dynamic power, S as \
                     power with {s_decimals} decimals ({full_power_setting} is full power), S0 \
                     before every rapid, M5 off"
                ),
            },
        ),
        (
            "Rotary axes".to_owned(),
            match rotary {
                None => "none: a rotary setup is unsupported".to_owned(),
                Some(RotaryOutput {
                    letters,
                    wrap,
                    inverse_time,
                    config_note,
                }) => format!(
                    "{} in degrees, {}; indexed: a G0 of the rotary word alone on the clearance \
                     surface; inverse-time feed (G93) {}; each file's header names {config_note}",
                    letters.join(", "),
                    match wrap {
                        Wrap::Continuous => "the unwrapped angle (A720 is two turns)",
                        Wrap::Shortest => "the shorter way",
                        Wrap::Signed => "the sign as the direction",
                    },
                    if *inverse_time {
                        "verified"
                    } else {
                        "not verified"
                    }
                ),
            },
        ),
    ]
}

/// The `//!` lines at the top of a Rust module, without the markers.
fn module_docs(source: &str) -> String {
    let mut out = String::new();
    for line in source.lines() {
        let Some(rest) = line.strip_prefix("//!") else {
            break;
        };
        out.push_str(rest.strip_prefix(' ').unwrap_or(rest));
        out.push('\n');
    }
    out
}

fn read_text(root: &Path, rel: &str) -> Result<String, String> {
    std::fs::read_to_string(root.join(rel)).map_err(|e| format!("cannot read {rel}: {e}"))
}

fn read_value(root: &Path, rel: &str) -> Result<(String, Value), String> {
    let text = read_text(root, rel)?;
    let v = serde_json::from_str(&text).map_err(|e| format!("{rel}: {e}"))?;
    Ok((text, v))
}

/// The sorted names of the files in `dir` with extension `ext`.
fn list(root: &Path, dir: &str, ext: &str) -> Result<Vec<String>, String> {
    let mut names: Vec<String> = std::fs::read_dir(root.join(dir))
        .map_err(|e| format!("cannot read {dir}/: {e}"))?
        .filter_map(Result::ok)
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| n.ends_with(ext))
        .collect();
    names.sort();
    Ok(names)
}

impl Inputs {
    /// Reads the inputs from the repository at `root`; `repo_files` are its files (`git
    /// ls-files`).
    pub fn read(root: &Path, repo_files: BTreeSet<String>) -> Result<Inputs, String> {
        let commands = read_value(root, "schemas/commands.json")?.1;
        let mut formats = Vec::new();
        for name in list(root, "schemas", ".json")? {
            if name == "commands.json" {
                continue;
            }
            let stem = name.trim_end_matches(".json").to_owned();
            formats.push((stem, read_value(root, &format!("schemas/{name}"))?.1));
        }
        let mut machines = Vec::new();
        for name in list(root, "machines", ".json")? {
            let (text, value) = read_value(root, &format!("machines/{name}"))?;
            machines.push(MachineFile {
                stem: name.trim_end_matches(".json").to_owned(),
                text,
                value,
            });
        }
        let dir = "crates/post/src/dialects";
        let mut sources = Vec::new();
        for name in list(root, dir, ".rs")? {
            if name != "mod.rs" {
                let path = format!("{dir}/{name}");
                let text = read_text(root, &path)?;
                sources.push((path, text));
            }
        }
        let mut dialect_docs = Vec::new();
        for d in dialects::all() {
            let needle = format!("id: \"{}\",", d.id);
            let mut defining = sources.iter().filter(|(_, t)| t.contains(&needle));
            let (Some((source, text)), None) = (defining.next(), defining.next()) else {
                return Err(format!(
                    "site: the dialect `{}` is not defined in exactly one module of {dir}/",
                    d.id
                ));
            };
            dialect_docs.push(DialectDoc {
                id: d.id.to_owned(),
                notes: module_docs(text),
                source: source.clone(),
                facts: dialect_facts(&d),
            });
        }
        let mut docs = Vec::new();
        for p in TOP_DOCS {
            docs.push(((*p).to_owned(), read_text(root, p)?));
        }
        for name in list(root, "docs", ".md")? {
            let p = format!("docs/{name}");
            let text = read_text(root, &p)?;
            docs.push((p, text));
        }
        let mut guide = Vec::new();
        for name in list(root, GUIDE_DIR, ".md")? {
            let p = format!("{GUIDE_DIR}/{name}");
            let text = read_text(root, &p)?;
            guide.push((p, text));
        }
        Ok(Inputs {
            commands,
            formats,
            machines,
            dialects: dialect_docs,
            docs,
            guide,
            repo_files,
        })
    }
}

/// Writes the site to `dir`, replacing what was there.
pub fn write(site: &Site, dir: &Path) -> Result<(), String> {
    if dir.exists() {
        std::fs::remove_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    for (path, content) in &site.pages {
        let file = dir.join(path);
        if let Some(parent) = file.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
        }
        std::fs::write(&file, content).map_err(|e| format!("{}: {e}", file.display()))?;
    }
    Ok(())
}

/// Page counts per section, for the summary line.
pub fn summary(site: &Site) -> String {
    let count = |dir: &str| {
        site.pages
            .keys()
            .filter(|p| p.starts_with(dir) && p.ends_with(".html") && !p.ends_with("/index.html"))
            .count()
    };
    format!(
        "{} files: {} guide pages, {} commands, {} formats, {} machines, {} dialects, {} docs",
        site.pages.len(),
        count("guide/") + usize::from(site.pages.contains_key(GUIDE_INDEX)),
        count("commands/"),
        count("formats/"),
        count("machines/"),
        count("dialects/"),
        count("docs/") + count("project/"),
    )
}

#[cfg(test)]
mod tests;
