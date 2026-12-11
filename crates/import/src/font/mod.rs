//! Single-line fonts for engraved text (architecture §3 "Engraved text", D78): an SVG 1.1 font
//! ([`svg_font`]) or a Hershey font in its `.jhf` form ([`hershey`]) read from bytes, and a line
//! of text laid out with it into the curves of a [`Drawing`], which `engrave` follows as it
//! follows a drawing's.
//!
//! Source: the layout is the plain advance-width model of both formats (W3C, SVG 1.1 (Second
//! Edition), 2011, §20.8.3, `horiz-adv-x`; the Hershey glyph's left and right extents): each
//! glyph is drawn at the pen, which then moves by the glyph's advance. `size` is the cap height:
//! the font is scaled so its capital letters stand `size` mm tall.
//!
//! Fonts are a build input, never committed (golden rule 8), so nothing here holds font data.
//! Every count, length and coordinate read from a font is bounded; a character the font has no
//! glyph for, or whose glyph draws no stroke (only points or moves) though it is not white space,
//! is an error naming it, never left out (golden rule 2).

pub mod hershey;
pub mod svg_font;

use std::collections::BTreeMap;
use std::fmt;

use pathcraft_geom::Vec2;

use crate::drawing::ChainError;
use crate::drawing::Drawing;
use crate::drawing::Warning;
use crate::dxf::MAX_COORD;
use crate::svg::Affine;
use crate::svg::Reader;
use crate::svg::SubPath;
use crate::svg::SvgError;

/// The most bytes of a font file.
pub const MAX_FONT_BYTES: usize = 16 << 20;
/// The most glyphs of a font.
pub const MAX_GLYPHS: usize = 65_536;
/// The most characters of a line of text.
pub const MAX_TEXT_CHARS: usize = 4_096;
/// The most vertices of a laid-out line of text, after flattening.
pub const MAX_TEXT_VERTICES: usize = 2_000_000;
/// The largest cap height (mm) and the largest letter spacing (mm, either sign).
pub const MAX_SIZE: f64 = 1_000.0;

/// A glyph: its strokes in font units (y up, the baseline at the font's `baseline`) and how far
/// the pen moves after it.
#[derive(Debug, Clone)]
pub(crate) struct Glyph {
    pub(crate) advance: f64,
    pub(crate) paths: Vec<SubPath>,
    /// The 1-based line of the font file the glyph is defined at.
    pub(crate) line: usize,
}

/// A single-line font read from a file.
#[derive(Debug, Clone)]
pub struct Font {
    pub(crate) glyphs: BTreeMap<char, Glyph>,
    /// The advance of a space the font draws no glyph for (font units).
    pub(crate) space: Option<f64>,
    /// The height of the font's capital letters above its baseline (font units), above 0.
    pub(crate) cap_height: f64,
    /// The baseline's height (font units).
    pub(crate) baseline: f64,
    /// What the reader noticed (glyphs it could not map, …).
    pub warnings: Vec<Warning>,
}

impl Font {
    /// Whether the font draws `c` (a space it has no glyph for still advances the pen).
    pub fn has(&self, c: char) -> bool {
        self.glyphs.contains_key(&c) || (c == ' ' && self.space.is_some())
    }

    /// How many glyphs the font has.
    pub fn glyph_count(&self) -> usize {
        self.glyphs.len()
    }
}

/// Why a font could not be read or a line of text not laid out.
#[derive(Debug, Clone, PartialEq)]
pub enum FontError {
    TooLarge {
        what: &'static str,
        limit: usize,
    },
    /// Malformed font data at this 1-based line.
    Syntax {
        line: usize,
        message: String,
    },
    /// The file holds no font, or more than one.
    NoFont {
        message: String,
    },
    /// The font gives no cap height and has no `H` to measure one from.
    NoCapHeight,
    /// Characters of the text the font has no glyph for, each once, in text order.
    GlyphsMissing {
        chars: Vec<char>,
    },
    /// Characters of the text, not white space, whose glyph draws no stroke (points or moves
    /// only), each once, in text order.
    GlyphsEmpty {
        chars: Vec<char>,
    },
    /// A layout parameter out of its range.
    BadValue {
        what: &'static str,
        message: String,
    },
    /// A glyph's path, flattened, failed at this line of the font file.
    Path {
        line: usize,
        message: String,
    },
}

impl fmt::Display for FontError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            FontError::TooLarge { what, limit } => write!(f, "more than {limit} {what}"),
            FontError::Syntax { line, message } => write!(f, "line {line}: {message}"),
            FontError::NoFont { message } => write!(f, "{message}"),
            FontError::NoCapHeight => write!(
                f,
                "the font states no cap height and has no glyph for H to measure one from"
            ),
            FontError::GlyphsMissing { chars } => {
                let list: Vec<String> = chars.iter().map(|c| format!("{c:?}")).collect();
                write!(f, "the font has no glyph for {}", list.join(", "))
            }
            FontError::GlyphsEmpty { chars } => {
                let list: Vec<String> = chars.iter().map(|c| format!("{c:?}")).collect();
                write!(
                    f,
                    "the font's glyph for {} draws no stroke (only points or moves), so the \
                     character would not be engraved",
                    list.join(", ")
                )
            }
            FontError::BadValue { what, message } => write!(f, "{what}: {message}"),
            FontError::Path { line, message } => write!(f, "line {line}: {message}"),
        }
    }
}

impl std::error::Error for FontError {}

/// Where the text's alignment point is on its line.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Align {
    /// At the start of the first glyph.
    #[default]
    Left,
    /// Halfway along the line's advance.
    Center,
    /// At the end of the last glyph's advance.
    Right,
}

/// How a line of text is laid out: the cap height and the letter spacing in mm, the alignment,
/// and where the alignment point lies on the baseline, in the drawing's plane (mm).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Layout {
    pub size: f64,
    pub spacing: f64,
    pub align: Align,
    pub at: Vec2,
}

/// The fonts' bounds on a font file's size, checked by both readers.
pub(crate) fn check_size(bytes: &[u8]) -> Result<(), FontError> {
    if bytes.len() > MAX_FONT_BYTES {
        return Err(FontError::TooLarge {
            what: "bytes",
            limit: MAX_FONT_BYTES,
        });
    }
    Ok(())
}

/// The line of `content` in `font` as curves: each glyph scaled so that capitals stand
/// `layout.size` mm tall, on a baseline through `layout.at`, with `layout.spacing` mm between
/// letters. Errors name every character the font has no glyph for. Warnings are the flattening's.
pub fn layout(
    font: &Font,
    content: &str,
    layout: &Layout,
) -> Result<(Drawing, Vec<Warning>), FontError> {
    let bad = |what: &'static str, message: String| FontError::BadValue { what, message };
    let chars: Vec<char> = content
        .chars()
        .take(MAX_TEXT_CHARS.saturating_add(1))
        .collect();
    if chars.len() > MAX_TEXT_CHARS {
        return Err(FontError::TooLarge {
            what: "characters of text",
            limit: MAX_TEXT_CHARS,
        });
    }
    if chars.iter().all(|c| c.is_whitespace()) {
        return Err(bad("content", "no character to engrave".to_owned()));
    }
    if let Some(c) = chars.iter().find(|c| c.is_control()) {
        return Err(bad(
            "content",
            format!("the control character {c:?}: the text is one line"),
        ));
    }
    if !(layout.size.is_finite() && layout.size > 0.0 && layout.size <= MAX_SIZE) {
        return Err(bad(
            "size",
            format!("{} is not above 0 and at most {MAX_SIZE} mm", layout.size),
        ));
    }
    if !(layout.spacing.is_finite() && layout.spacing.abs() <= MAX_SIZE) {
        return Err(bad(
            "spacing",
            format!("{} is not within ±{MAX_SIZE} mm", layout.spacing),
        ));
    }
    if !(layout.at.x.abs() <= MAX_COORD && layout.at.y.abs() <= MAX_COORD) {
        return Err(bad(
            "at",
            format!("a coordinate beyond {MAX_COORD} mm (or not a number)"),
        ));
    }
    let mut missing: Vec<char> = Vec::new();
    for &c in &chars {
        if !font.has(c) && !missing.contains(&c) {
            missing.push(c);
        }
    }
    if !missing.is_empty() {
        return Err(FontError::GlyphsMissing { chars: missing });
    }
    let mut empty: Vec<char> = Vec::new();
    for &c in &chars {
        let draws = font
            .glyphs
            .get(&c)
            .is_none_or(|g| g.paths.iter().any(|sp| !sp.segs.is_empty()));
        if !draws && !c.is_whitespace() && !empty.contains(&c) {
            empty.push(c);
        }
    }
    if !empty.is_empty() {
        return Err(FontError::GlyphsEmpty { chars: empty });
    }
    let scale = layout.size / font.cap_height;
    // The pen in mm before each glyph, and the line's advance.
    let mut pens = Vec::with_capacity(chars.len());
    let mut pen = 0.0_f64;
    for (k, &c) in chars.iter().enumerate() {
        pens.push(pen);
        let advance = font
            .glyphs
            .get(&c)
            .map_or(font.space.unwrap_or(0.0), |g| g.advance);
        pen += advance * scale;
        if k + 1 < chars.len() {
            pen += layout.spacing;
        }
    }
    let shift = match layout.align {
        Align::Left => 0.0,
        Align::Center => pen / 2.0,
        Align::Right => pen,
    };
    let mut r = Reader::new(MAX_TEXT_VERTICES);
    for (&c, &x) in chars.iter().zip(&pens) {
        let Some(g) = font.glyphs.get(&c) else {
            continue;
        };
        let t = Affine {
            a: scale,
            b: 0.0,
            c: 0.0,
            d: scale,
            e: layout.at.x - shift + x,
            f: layout.at.y - font.baseline * scale,
        };
        r.subpaths(&t, &g.paths, g.line)
            .map_err(|e| path_error(e, g, scale, font.cap_height))?;
    }
    if r.c.curves == 0 {
        return Err(bad(
            "content",
            "the font draws nothing for this text".to_owned(),
        ));
    }
    let mut extra = Vec::new();
    if r.flattened > 0 {
        extra.push(Warning {
            line: None,
            message: format!(
                "{} glyph curves replaced by lines within {} mm",
                r.flattened,
                crate::svg::FLATTEN_TOL
            ),
        });
    }
    r.c.warnings.extend(extra);
    r.c.finish()
        .map_err(|ChainError { line, error }| FontError::Path {
            line,
            message: error.to_string(),
        })
}

/// A glyph path's failure. A coordinate out of range is the font's when the glyph alone, scaled,
/// reaches beyond the bound (a tiny cap height or huge glyph coordinates), else the text's
/// position (`at`, with the line's length).
fn path_error(e: SvgError, g: &Glyph, scale: f64, cap_height: f64) -> FontError {
    let alone = reach(g) * scale;
    let the_fonts = alone.is_nan() || alone > MAX_COORD / 2.0;
    match e {
        SvgError::TooLarge { what, limit } => FontError::TooLarge { what, limit },
        SvgError::OutOfRange { .. } if the_fonts => FontError::Path {
            line: g.line,
            message: format!(
                "the glyph, scaled by {scale:e} (the size over the font's cap height of \
                 {cap_height:e} units), reaches beyond {MAX_COORD} mm"
            ),
        },
        SvgError::OutOfRange { .. } => FontError::BadValue {
            what: "at",
            message: format!("the text reaches beyond {MAX_COORD} mm"),
        },
        other => FontError::Path {
            line: g.line,
            message: other.to_string(),
        },
    }
}

/// The largest coordinate of a glyph's path points (control points included), font units.
fn reach(g: &Glyph) -> f64 {
    use crate::svg::Seg;
    let mut m = 0.0_f64;
    let mut see = |p: Vec2| m = m.max(p.x.abs()).max(p.y.abs());
    for sp in &g.paths {
        see(sp.start);
        for s in &sp.segs {
            match *s {
                Seg::Line(p) => see(p),
                Seg::Cubic(a, b, p) => {
                    see(a);
                    see(b);
                    see(p);
                }
                Seg::Quad(a, p) => {
                    see(a);
                    see(p);
                }
                Seg::Arc { to, .. } => see(to),
            }
        }
    }
    m
}

/// The lowest and highest y of a glyph's path points (control points included), font units.
pub(crate) fn y_range(g: &Glyph) -> Option<(f64, f64)> {
    use crate::svg::Seg;
    let mut lo = f64::INFINITY;
    let mut hi = f64::NEG_INFINITY;
    let mut see = |p: Vec2| {
        lo = lo.min(p.y);
        hi = hi.max(p.y);
    };
    for sp in &g.paths {
        see(sp.start);
        for s in &sp.segs {
            match *s {
                Seg::Line(p) => see(p),
                Seg::Cubic(a, b, p) => {
                    see(a);
                    see(b);
                    see(p);
                }
                Seg::Quad(a, p) => {
                    see(a);
                    see(p);
                }
                Seg::Arc { to, .. } => see(to),
            }
        }
    }
    (lo <= hi).then_some((lo, hi))
}

#[cfg(test)]
mod tests;
