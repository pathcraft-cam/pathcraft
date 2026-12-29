//! SVG 1.1 fonts.
//!
//! Source: W3C, Scalable Vector Graphics (SVG) 1.1 (Second Edition), 2011, §20 "Fonts": the
//! `font` element and its `horiz-adv-x` (§20.3), `font-face` with `units-per-em` (default 1000)
//! and `cap-height` (§20.8.3), `glyph` and `missing-glyph` with `unicode`, `horiz-adv-x` and the
//! path data `d` (§20.5), drawn in the font's coordinate system, whose y axis points up and whose
//! baseline is y = 0 (§20.2). The path data is read as the SVG import reads it (§8.3).
//!
//! The file is an SVG document holding exactly one `font` element (in the SVG namespace, at any
//! depth). A glyph whose `unicode` is more than one character (a ligature) is not used, and a
//! second glyph for the same character neither: both are counted in the font's warnings. A
//! space without a glyph advances by the font's `horiz-adv-x`. The cap height is `cap-height`
//! when the font states it, else the top of the glyph of `H`.
//!
//! Only `d` draws a glyph: a glyph drawn by child elements (which §20.5 allows) is an error,
//! never read as empty. What the layout does not apply is counted in the font's warnings, never
//! dropped unsaid: kerning pairs (`hkern`, `vkern`), a glyph origin (`horiz-origin-x`,
//! `horiz-origin-y`) and every `font-face` after the first.

use std::collections::BTreeMap;

use super::Font;
use super::FontError;
use super::Glyph;
use super::MAX_GLYPHS;
use super::check_size;
use super::y_range;
use crate::drawing::Warning;
use crate::svg::SvgError;
use crate::svg::parse_path;
use crate::svg::too_deep;

const SVG_NS: &str = "http://www.w3.org/2000/svg";

/// The deepest element nesting read, and the most XML nodes.
const MAX_DEPTH: usize = 64;
const MAX_NODES: u32 = 2_000_000;
/// The most bytes of one glyph's path data.
pub const MAX_PATH_BYTES: usize = 1 << 20;
/// The largest `units-per-em`, advance or cap height (font units).
const MAX_UNITS: f64 = 1e6;

/// Whether `text` has a document type declaration with an external identifier alone
/// (`<!DOCTYPE svg PUBLIC "-//W3C//DTD SVG 1.1//EN" "…">`, as the bundled Hershey fonts
/// start, D153). Such a declaration declares no entities, and the parser never fetches the
/// external DTD, so it is read; one with an internal subset (`[…]`, where entities are
/// declared) stays refused. The parser's DTD switch holds for the whole document, so the text
/// must hold exactly one `<!DOCTYPE` and no `<!ENTITY` anywhere: a decoy declaration in a
/// comment before a real one with a subset would otherwise open the door to entity expansion
/// (review of #234). A font with either in a comment is refused, the safe side.
pub(crate) fn external_doctype_only(text: &str) -> bool {
    if text.matches("<!DOCTYPE").count() != 1 || text.contains("<!ENTITY") {
        return false;
    }
    let Some(start) = text.find("<!DOCTYPE") else {
        return false;
    };
    let mut quote = None;
    for c in text.get(start..).unwrap_or_default().chars() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some(_), _) => {}
            (None, '"' | '\'') => quote = Some(c),
            (None, '[') => return false,
            (None, '>') => return true,
            _ => {}
        }
    }
    false
}

/// Reads an SVG font.
pub fn read(bytes: &[u8]) -> Result<Font, FontError> {
    check_size(bytes)?;
    let text = std::str::from_utf8(bytes).map_err(|e| FontError::Syntax {
        line: bytes
            .get(..e.valid_up_to())
            .map_or(1, |b| b.iter().filter(|&&c| c == b'\n').count() + 1),
        message: "the file is not UTF-8".to_owned(),
    })?;
    if let Some(line) = too_deep(bytes, MAX_DEPTH) {
        return Err(FontError::Syntax {
            line,
            message: format!("elements nested deeper than {MAX_DEPTH}"),
        });
    }
    let opts = roxmltree::ParsingOptions {
        allow_dtd: external_doctype_only(text),
        nodes_limit: MAX_NODES,
        ..roxmltree::ParsingOptions::default()
    };
    let doc =
        roxmltree::Document::parse_with_options(text, opts).map_err(|e| FontError::Syntax {
            line: e.pos().row as usize,
            message: e.to_string(),
        })?;
    let line_of = |n: &roxmltree::Node| doc.text_pos_at(n.range().start).row as usize;
    let is = |n: &roxmltree::Node, name: &str| {
        n.is_element() && n.tag_name().name() == name && n.tag_name().namespace() == Some(SVG_NS)
    };
    let fonts: Vec<roxmltree::Node> = doc.descendants().filter(|n| is(n, "font")).collect();
    let font = match fonts.as_slice() {
        [f] => *f,
        [] => {
            return Err(FontError::NoFont {
                message: "the file holds no SVG <font>".to_owned(),
            });
        }
        more => {
            return Err(FontError::NoFont {
                message: format!(
                    "the file holds {} SVG <font> elements; a font file holds one",
                    more.len()
                ),
            });
        }
    };
    let number = |n: &roxmltree::Node, name: &str| -> Result<Option<f64>, FontError> {
        let Some(v) = n.attribute(name) else {
            return Ok(None);
        };
        let x: f64 = v.trim().parse().map_err(|_| FontError::Syntax {
            line: line_of(n),
            message: format!("{name}=\"{v}\" is not a number"),
        })?;
        if !(x.is_finite() && x.abs() <= MAX_UNITS) {
            return Err(FontError::Syntax {
                line: line_of(n),
                message: format!("{name}=\"{v}\" is beyond {MAX_UNITS}"),
            });
        }
        Ok(Some(x))
    };
    let default_advance = number(&font, "horiz-adv-x")?;
    if default_advance.is_some_and(|a| a < 0.0) {
        return Err(FontError::Syntax {
            line: line_of(&font),
            message: "the font's horiz-adv-x is below 0".to_owned(),
        });
    }
    let faces: Vec<roxmltree::Node> = font.children().filter(|n| is(n, "font-face")).collect();
    let face = faces.first();
    let units_per_em = match face {
        Some(f) => number(f, "units-per-em")?.unwrap_or(1000.0),
        None => 1000.0,
    };
    if units_per_em <= 0.0 {
        return Err(FontError::Syntax {
            line: face.map_or(line_of(&font), line_of),
            message: "units-per-em is not above 0".to_owned(),
        });
    }
    let stated_cap = match face {
        Some(f) => number(f, "cap-height")?,
        None => None,
    };

    let mut glyphs: BTreeMap<char, Glyph> = BTreeMap::new();
    let mut ligatures = 0usize;
    let mut doubled = 0usize;
    let mut seen = 0usize;
    for g in font.children().filter(|n| is(n, "glyph")) {
        seen += 1;
        if seen > MAX_GLYPHS {
            return Err(FontError::TooLarge {
                what: "glyphs",
                limit: MAX_GLYPHS,
            });
        }
        let line = line_of(&g);
        if let Some(child) = g.children().find(roxmltree::Node::is_element) {
            return Err(FontError::Syntax {
                line: line_of(&child),
                message: format!(
                    "a glyph drawn by a <{}> element is not read: draw it with the glyph's `d`",
                    child.tag_name().name()
                ),
            });
        }
        // A glyph without a character is reachable only by name, which text never uses.
        let Some(unicode) = g.attribute("unicode").filter(|u| !u.is_empty()) else {
            continue;
        };
        let mut cs = unicode.chars();
        let (Some(c), None) = (cs.next(), cs.next()) else {
            ligatures += 1;
            continue;
        };
        if glyphs.contains_key(&c) {
            doubled += 1;
            continue;
        }
        let advance = number(&g, "horiz-adv-x")?
            .or(default_advance)
            .ok_or_else(|| FontError::Syntax {
                line,
                message: "a glyph without horiz-adv-x in a font without one".to_owned(),
            })?;
        if advance < 0.0 {
            return Err(FontError::Syntax {
                line,
                message: "horiz-adv-x is below 0".to_owned(),
            });
        }
        let d = g.attribute("d").unwrap_or("");
        if d.len() > MAX_PATH_BYTES {
            return Err(FontError::TooLarge {
                what: "bytes of path data in a glyph",
                limit: MAX_PATH_BYTES,
            });
        }
        let paths = parse_path(d, line).map_err(|e| match e {
            SvgError::Syntax { line, message } => FontError::Syntax { line, message },
            other => FontError::Syntax {
                line,
                message: other.to_string(),
            },
        })?;
        glyphs.insert(
            c,
            Glyph {
                advance,
                paths,
                line,
            },
        );
    }
    if glyphs.is_empty() {
        return Err(FontError::NoFont {
            message: "the SVG <font> has no glyph for a character".to_owned(),
        });
    }
    let mut warnings = Vec::new();
    if faces.len() > 1 {
        warnings.push(Warning {
            line: faces.get(1).map(line_of),
            message: format!(
                "{} font-face elements: the first is used, the others not",
                faces.len()
            ),
        });
    }
    let kerns = font
        .children()
        .filter(|n| is(n, "hkern") || is(n, "vkern"))
        .count();
    if kerns > 0 {
        warnings.push(Warning {
            line: None,
            message: format!(
                "{kerns} kerning pairs (hkern, vkern) are not applied: letters stand at their \
                 glyphs' advances plus the spacing"
            ),
        });
    }
    for name in ["horiz-origin-x", "horiz-origin-y"] {
        if number(&font, name)?.is_some_and(|v| v != 0.0) {
            warnings.push(Warning {
                line: Some(line_of(&font)),
                message: format!("{name} is not applied: glyphs are drawn from their origin 0"),
            });
        }
    }
    if ligatures > 0 {
        warnings.push(Warning {
            line: None,
            message: format!("{ligatures} glyphs of several characters (ligatures) are not used"),
        });
    }
    if doubled > 0 {
        warnings.push(Warning {
            line: None,
            message: format!(
                "{doubled} glyphs for a character that already has one are not used (the first is)"
            ),
        });
    }
    let cap_height = match stated_cap {
        Some(c) => c,
        None => {
            let h = glyphs.get(&'H').ok_or(FontError::NoCapHeight)?;
            y_range(h).ok_or(FontError::NoCapHeight)?.1
        }
    };
    if cap_height <= 0.0 || cap_height.is_nan() {
        return Err(FontError::NoCapHeight);
    }
    Ok(Font {
        glyphs,
        space: default_advance.filter(|a| *a >= 0.0),
        cap_height,
        baseline: 0.0,
        warnings,
    })
}
