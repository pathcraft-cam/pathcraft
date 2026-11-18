//! Markdown to HTML for the docs site: the repository's docs, the command bodies and the schema
//! descriptions, with `pulldown-cmark` (CommonMark plus GitHub's tables, strikethrough and task
//! lists).
//!
//! - Headings get GitHub's anchors (lowercase, punctuation dropped, spaces to hyphens, `-1`, `-2`
//!   for repeats), so the docs' `file.md#heading` links resolve on the site as on GitHub.
//! - A relative link names a repository path. A rendered doc becomes a link to its page; any other
//!   repository file or directory a link to it on GitHub; a path that is not in the repository is a
//!   problem. Links with a scheme stay as they are and are not fetched.
//! - Raw HTML is shown as text (the docs hold none on purpose) and HTML comments are dropped, so
//!   no page carries markup the generator did not write.

use super::Links;
use pulldown_cmark::CowStr;
use pulldown_cmark::Event;
use pulldown_cmark::Options;
use pulldown_cmark::Parser;
use pulldown_cmark::Tag;
use pulldown_cmark::TagEnd;
use std::collections::BTreeMap;

/// Where a piece of Markdown sits: its repository directory (relative links resolve against it)
/// and the page it is rendered into.
pub struct At<'a> {
    pub repo_dir: &'a str,
    pub page: &'a str,
}

/// Renders `md` as block HTML. `anchors` gives headings their GitHub ids (whole documents only).
pub fn block(
    md: &str,
    at: &At,
    links: &Links,
    anchors: bool,
    problems: &mut Vec<String>,
) -> String {
    let mut opts = Options::empty();
    opts.insert(Options::ENABLE_TABLES);
    opts.insert(Options::ENABLE_STRIKETHROUGH);
    opts.insert(Options::ENABLE_TASKLISTS);
    let mut events: Vec<Event> = Vec::new();
    for ev in Parser::new_ext(md, opts) {
        match ev {
            Event::Html(h) | Event::InlineHtml(h) => {
                if !h.trim_start().starts_with("<!--") {
                    events.push(Event::Text(h));
                }
            }
            Event::Start(Tag::Link {
                link_type,
                dest_url,
                title,
                id,
            }) => events.push(Event::Start(Tag::Link {
                link_type,
                dest_url: rewrite(&dest_url, at, links, problems).into(),
                title,
                id,
            })),
            Event::Start(Tag::Image {
                link_type,
                dest_url,
                title,
                id,
            }) => events.push(Event::Start(Tag::Image {
                link_type,
                dest_url: rewrite(&dest_url, at, links, problems).into(),
                title,
                id,
            })),
            other => events.push(other),
        }
    }
    if anchors {
        add_heading_ids(&mut events);
    }
    let mut out = String::new();
    pulldown_cmark::html::push_html(&mut out, events.into_iter());
    out
}

/// Renders a short description as inline HTML: a single paragraph loses its `<p>`.
pub fn inline(md: &str, at: &At, links: &Links, problems: &mut Vec<String>) -> String {
    let html = block(md, at, links, false, problems);
    let trimmed = html.trim_end();
    match trimmed
        .strip_prefix("<p>")
        .and_then(|s| s.strip_suffix("</p>"))
    {
        Some(inner) if !inner.contains("<p>") => inner.to_owned(),
        _ => html,
    }
}

/// GitHub's heading anchor: lowercase, letters, digits, `-` and `_` kept, spaces to hyphens.
pub fn slug(text: &str) -> String {
    let mut s = String::new();
    for c in text.trim().chars().flat_map(char::to_lowercase) {
        if c.is_alphanumeric() || c == '-' || c == '_' {
            s.push(c);
        } else if c == ' ' {
            s.push('-');
        }
    }
    s
}

fn add_heading_ids(events: &mut [Event]) {
    let mut seen: BTreeMap<String, usize> = BTreeMap::new();
    let mut i = 0;
    while i < events.len() {
        if matches!(events.get(i), Some(Event::Start(Tag::Heading { .. }))) {
            let mut text = String::new();
            let mut j = i + 1;
            while let Some(ev) = events.get(j) {
                match ev {
                    Event::End(TagEnd::Heading(_)) => break,
                    Event::Text(t) | Event::Code(t) => text.push_str(t),
                    _ => {}
                }
                j += 1;
            }
            let base = slug(&text);
            let n = seen.entry(base.clone()).or_insert(0);
            let id = if *n == 0 { base } else { format!("{base}-{n}") };
            *n += 1;
            if let Some(Event::Start(Tag::Heading { id: slot, .. })) = events.get_mut(i) {
                *slot = Some(CowStr::from(id));
            }
            i = j;
        }
        i += 1;
    }
}

/// Whether `url` starts with a scheme (`https:`, `mailto:`) or is protocol-relative.
pub fn is_external(url: &str) -> bool {
    if url.starts_with("//") {
        return true;
    }
    let Some((scheme, _)) = url.split_once(':') else {
        return false;
    };
    let mut chars = scheme.chars();
    chars.next().is_some_and(|c| c.is_ascii_alphabetic())
        && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
}

/// `dir/../a/./b` → `a/b`; `None` when the path climbs above the repository root.
pub fn normalize(path: &str) -> Option<String> {
    let mut parts: Vec<&str> = Vec::new();
    for p in path.split('/') {
        match p {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            p => parts.push(p),
        }
    }
    Some(parts.join("/"))
}

fn rewrite(dest: &str, at: &At, links: &Links, problems: &mut Vec<String>) -> String {
    if dest.is_empty() || dest.starts_with('#') || is_external(dest) {
        return dest.to_owned();
    }
    let (path, frag) = match dest.split_once('#') {
        Some((p, f)) => (p, Some(f)),
        None => (dest, None),
    };
    let joined = if at.repo_dir.is_empty() {
        path.to_owned()
    } else {
        format!("{}/{path}", at.repo_dir)
    };
    let frag = frag.map_or(String::new(), |f| format!("#{f}"));
    let Some(repo_path) = normalize(&joined) else {
        problems.push(format!(
            "{}: the link `{dest}` leaves the repository",
            at.page
        ));
        return dest.to_owned();
    };
    if let Some(page) = links.doc_pages.get(&repo_path) {
        return format!("{}{frag}", super::relative(at.page, page));
    }
    if links.repo_files.contains(&repo_path) {
        return format!("{}{repo_path}{frag}", super::GITHUB_BLOB);
    }
    let dir = format!("{repo_path}/");
    if links
        .repo_files
        .range(dir.clone()..)
        .next()
        .is_some_and(|f| f.starts_with(&dir))
    {
        return format!("{}{repo_path}", super::GITHUB_TREE);
    }
    problems.push(format!(
        "{}: the link `{dest}` names `{repo_path}`, which is not in the repository",
        at.page
    ));
    // Reported here; an external link keeps the site check from reporting it again.
    format!("{}{repo_path}{frag}", super::GITHUB_BLOB)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    fn links() -> Links {
        Links {
            doc_pages: [("docs/a.md".to_owned(), "docs/a.html".to_owned())]
                .into_iter()
                .collect(),
            repo_files: ["LICENSE-MIT", "corpus/README.md", "docs/a.md"]
                .iter()
                .map(|s| (*s).to_owned())
                .collect::<BTreeSet<_>>(),
        }
    }

    #[test]
    fn slugs_follow_github() {
        assert_eq!(
            slug("5.1 Kinematic chains (`pathcraft-kin`, L0)"),
            "51-kinematic-chains-pathcraft-kin-l0"
        );
        assert_eq!(
            slug("M0 — Walking skeleton + oracle (≈ 78 h)"),
            "m0--walking-skeleton--oracle--78-h"
        );
    }

    #[test]
    fn headings_get_unique_ids() {
        let mut p = Vec::new();
        let at = At {
            repo_dir: "docs",
            page: "docs/a.html",
        };
        let html = block(
            "# Open\n\n## Open\n\n## A `b` c\n",
            &at,
            &links(),
            true,
            &mut p,
        );
        assert!(html.contains(r#"<h1 id="open">"#), "{html}");
        assert!(html.contains(r#"<h2 id="open-1">"#), "{html}");
        assert!(html.contains(r#"<h2 id="a-b-c">"#), "{html}");
        assert!(p.is_empty());
    }

    #[test]
    fn relative_links_become_pages_or_github_links() {
        let mut p = Vec::new();
        let at = At {
            repo_dir: "docs",
            page: "docs/b.html",
        };
        let md = "[a](a.md#x) [l](../LICENSE-MIT) [c](../corpus/) [w](https://e.org) [s](#y) [m](../missing.md)";
        let html = block(md, &at, &links(), false, &mut p);
        assert!(html.contains(r##"href="a.html#x""##), "{html}");
        assert!(html.contains(&format!(
            r#"href="{}LICENSE-MIT""#,
            super::super::GITHUB_BLOB
        )));
        assert!(html.contains(&format!(r#"href="{}corpus""#, super::super::GITHUB_TREE)));
        assert!(html.contains(r#"href="https://e.org""#));
        assert!(html.contains(r##"href="#y""##));
        assert_eq!(p.len(), 1, "{p:?}");
        assert!(p[0].contains("missing.md"), "{p:?}");
    }

    #[test]
    fn raw_html_is_text_and_inline_drops_the_paragraph() {
        let mut p = Vec::new();
        let at = At {
            repo_dir: "",
            page: "x.html",
        };
        let html = inline("A <b>bold</b> `Option<f64>`", &at, &links(), &mut p);
        assert_eq!(
            html,
            "A &lt;b&gt;bold&lt;/b&gt; <code>Option&lt;f64&gt;</code>"
        );
    }
}
