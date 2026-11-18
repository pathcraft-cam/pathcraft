//! The site's checks (`cargo xtask site --check`): every internal link and anchor resolves, every
//! page the inputs call for exists, no page is empty and no page repeats an id. External links
//! (with a scheme) are not fetched: the gate runs without network.

use super::markdown::is_external;
use super::markdown::normalize;
use std::collections::BTreeMap;
use std::collections::BTreeSet;

/// Problems of `pages` (site path → content); `required` holds (page, what needs it).
pub fn check(pages: &BTreeMap<String, String>, required: &[(String, String)]) -> Vec<String> {
    let mut errs = Vec::new();
    for (page, what) in required {
        if !pages.contains_key(page) {
            errs.push(format!("{what} has no page `{page}`"));
        }
    }
    let mut lower: BTreeMap<String, &str> = BTreeMap::new();
    for page in pages.keys() {
        // Pages differing only in case collide on Windows and macOS file systems.
        if let Some(other) = lower.insert(page.to_lowercase(), page) {
            errs.push(format!("`{page}` and `{other}` differ only in case"));
        }
    }
    let mut ids: BTreeMap<&str, BTreeSet<String>> = BTreeMap::new();
    for (page, html) in pages.iter().filter(|(p, _)| p.ends_with(".html")) {
        let mut set = BTreeSet::new();
        for id in attributes(html, "id") {
            if !set.insert(id.clone()) {
                errs.push(format!("{page}: the id `{id}` is used twice"));
            }
        }
        ids.insert(page, set);
        if is_empty(html) {
            errs.push(format!("{page}: the page is empty"));
        }
    }
    for (page, html) in pages.iter().filter(|(p, _)| p.ends_with(".html")) {
        let mut targets = attributes(html, "href");
        targets.extend(attributes(html, "src"));
        for href in targets {
            if let Err(e) = resolve(page, &href, pages, &ids) {
                errs.push(format!("{page}: the link `{href}` {e}"));
            }
        }
    }
    errs
}

fn resolve(
    page: &str,
    href: &str,
    pages: &BTreeMap<String, String>,
    ids: &BTreeMap<&str, BTreeSet<String>>,
) -> Result<(), String> {
    if is_external(href) {
        return Ok(());
    }
    let (path, frag) = match href.split_once('#') {
        Some((p, f)) => (p, Some(f)),
        None => (href, None),
    };
    let target = if path.is_empty() {
        page.to_owned()
    } else {
        let dir = page.rsplit_once('/').map_or("", |(d, _)| d);
        let joined = if dir.is_empty() {
            path.to_owned()
        } else {
            format!("{dir}/{path}")
        };
        let mut t = normalize(&joined).ok_or("leaves the site")?;
        if path.ends_with('/') || t.is_empty() {
            if !t.is_empty() {
                t.push('/');
            }
            t.push_str("index.html");
        }
        t
    };
    if !pages.contains_key(&target) {
        return Err(format!("points to `{target}`, which is not a page"));
    }
    match frag {
        None => Ok(()),
        Some("") => Err("has an empty anchor".to_owned()),
        Some(f) => {
            let f = percent_decode(f);
            if ids.get(target.as_str()).is_some_and(|s| s.contains(&f)) {
                Ok(())
            } else {
                Err(format!("names the anchor `{f}`, which `{target}` lacks"))
            }
        }
    }
}

/// The values of `name="…"` attributes, unescaped. The generator and the Markdown renderer
/// escape `"` in text, so the pattern occurs only inside tags.
pub fn attributes(html: &str, name: &str) -> Vec<String> {
    let pat = format!(" {name}=\"");
    let mut out = Vec::new();
    let mut rest = html;
    while let Some(i) = rest.find(&pat) {
        let after = rest.get(i + pat.len()..).unwrap_or("");
        let Some(end) = after.find('"') else { break };
        out.push(unescape(after.get(..end).unwrap_or("")));
        rest = after.get(end..).unwrap_or("");
    }
    out
}

fn unescape(s: &str) -> String {
    s.replace("&quot;", "\"")
        .replace("&#x27;", "'")
        .replace("&#39;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while let Some(&b) = bytes.get(i) {
        let hex = bytes
            .get(i + 1..i + 3)
            .and_then(|h| std::str::from_utf8(h).ok())
            .and_then(|h| u8::from_str_radix(h, 16).ok());
        match (b, hex) {
            (b'%', Some(v)) => {
                out.push(v);
                i += 3;
            }
            _ => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// A page whose `<main>` holds no text.
fn is_empty(html: &str) -> bool {
    let Some(start) = html.find("<main>") else {
        return true;
    };
    let body = html.get(start + 6..).unwrap_or("");
    let body = body
        .find("</main>")
        .map_or(body, |e| body.get(..e).unwrap_or(""));
    let mut in_tag = false;
    for c in body.chars() {
        match c {
            '<' => in_tag = true,
            '>' => in_tag = false,
            c if !in_tag && !c.is_whitespace() => return false,
            _ => {}
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn site(pages: &[(&str, &str)]) -> BTreeMap<String, String> {
        pages
            .iter()
            .map(|(p, h)| ((*p).to_owned(), format!("<main>{h}</main>")))
            .collect()
    }

    #[test]
    fn good_links_pass() {
        let pages = site(&[
            (
                "index.html",
                r##"<a href="a/b.html#x">b</a> <a href="a/">a</a> <a href="https://e.org/#q">e</a>"##,
            ),
            (
                "a/index.html",
                r##"<a href="../index.html">up</a> <a href="#t">t</a><h1 id="t">T</h1>"##,
            ),
            (
                "a/b.html",
                r##"<p id="x">x</p><a href="b.html#x">self</a> <a href="#%78">enc</a>"##,
            ),
        ]);
        assert_eq!(check(&pages, &[]), Vec::<String>::new());
    }

    #[test]
    fn broken_links_and_anchors_are_found() {
        let pages = site(&[(
            "index.html",
            r##"<a href="a.html">a</a> <a href="index.html#nope">n</a> <a href="../up.html">u</a> <a href="#">e</a>"##,
        )]);
        let errs = check(&pages, &[]);
        assert_eq!(errs.len(), 4, "{errs:?}");
        assert!(
            errs[0].contains("`a.html`, which is not a page"),
            "{errs:?}"
        );
        assert!(errs[1].contains("the anchor `nope`"), "{errs:?}");
        assert!(errs[2].contains("leaves the site"), "{errs:?}");
        assert!(errs[3].contains("empty anchor"), "{errs:?}");
    }

    #[test]
    fn missing_empty_and_repeated_are_found() {
        let mut pages = site(&[("index.html", r#"<p id="a">x</p><p id="a">y</p>"#)]);
        pages.insert(
            "e.html".to_owned(),
            "<main>\n <div> </div></main>".to_owned(),
        );
        pages.insert("E.HTML".to_owned(), "x".to_owned());
        let errs = check(
            &pages,
            &[("commands/x.html".to_owned(), "command `x`".to_owned())],
        );
        assert_eq!(errs.len(), 4, "{errs:?}");
        assert!(
            errs[0].starts_with("command `x` has no page `commands/x.html`"),
            "{errs:?}"
        );
        assert!(errs[1].contains("differ only in case"), "{errs:?}");
        assert!(errs[2].contains("e.html: the page is empty"), "{errs:?}");
        assert!(errs[3].contains("the id `a` is used twice"), "{errs:?}");
    }
}
