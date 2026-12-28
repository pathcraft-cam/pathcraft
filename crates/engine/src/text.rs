//! Engraved text (architecture §3 "Engraved text", D78): an operation's `geometry.text` laid
//! out with its font into the curves `engrave` follows.
//!
//! The font is a file stem: `<stem>.svg` (an SVG 1.1 font) or `<stem>.jhf` (a Hershey font) in
//! the directory the front end names (`Ctx::fonts_dir`, from `PATHCRAFT_FONTS_DIR`), read
//! through the host, so the engine touches no file system or environment itself. A stem the
//! directory does not hold, or any stem without a directory, is looked up among the fonts built
//! into PathCraft ([`crate::bundled_fonts`], D153), so the directory's font of a stem is used
//! in place of the built-in one; a stem in neither stops the run with `font_missing`, and a
//! stem with a file of each format in the directory is `font_invalid`, never a silent choice
//! (golden rule 2). The text lies in the plane of the
//! setup's workpiece frame normal to the tool axis; the engrave strategy refuses every tool axis
//! but +Z (`unsupported_axis_mode`, golden rule 7).

use pathcraft_geom::Aabb3;
use pathcraft_geom::Polyline;
use pathcraft_geom::Vec2;
use pathcraft_import::font;
use pathcraft_job::Text;
use pathcraft_job::TextAlign;

use crate::CommandError;
use crate::Ctx;
use crate::Diagnostic;
use crate::Location;
use crate::Severity;
use crate::code;

/// What a setup with engraved text is verified against, from the job alone (D75; architecture
/// §3 "What a 2D job is verified against"): what `job.run` will judge the setup's program
/// against, for a front end to say before anything is calculated.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VerifiedAgainst {
    /// The setup's `verify_part`, by its id.
    VerifyPart(String),
    /// No `verify_part`, and the setup's operations machine this one 3D part.
    OperationsPart(String),
    /// Nothing the text can be verified against: the run is `unsupported` and writes no
    /// G-code until the setup names a `verify_part`.
    Nothing,
}

/// What setup `setup` of `job` (a `pathcraft.job/1` value), which engraves text, is verified
/// against. It reads the job as `job.run` does (`pipeline::verification_part`; a test of
/// `text_tests` runs both): the setup's `verify_part`; else the one 3D part its operations
/// name; else nothing, since no part is derived for an engraving. `None` for a value that is no
/// job or has no such setup.
pub fn verified_against(job: &serde_json::Value, setup: usize) -> Option<VerifiedAgainst> {
    use pathcraft_job::PartFormat;
    let job: pathcraft_job::Job = serde_json::from_value(job.clone()).ok()?;
    let s = job.setups.get(setup)?;
    if let Some(id) = &s.verify_part {
        return Some(VerifiedAgainst::VerifyPart(id.clone()));
    }
    let mut ids: Vec<&str> = s
        .operations
        .iter()
        .filter_map(|o| job.operation_part(o))
        .collect();
    ids.sort_unstable();
    ids.dedup();
    let solid = |id: &str| {
        job.parts.iter().any(|p| {
            p.id == id
                && matches!(
                    p.source.format,
                    PartFormat::Stl | PartFormat::Step | PartFormat::ThreeMf
                )
        })
    };
    Some(match ids.as_slice() {
        [one] if solid(one) => VerifiedAgainst::OperationsPart((*one).to_owned()),
        _ => VerifiedAgainst::Nothing,
    })
}

/// A font read through the host, and what names it in a plan's key.
pub(crate) struct Loaded {
    pub(crate) font: font::Font,
    /// The file read, and the SHA-256 of its bytes (hex).
    pub(crate) path: String,
    pub(crate) sha256: String,
}

/// The files a stem may name in `dir`.
fn candidates(dir: &str, stem: &str) -> [(String, bool); 2] {
    let dir = dir.trim_end_matches(['/', '\\']);
    [
        (format!("{dir}/{stem}.svg"), true),
        (format!("{dir}/{stem}.jhf"), false),
    ]
}

/// The font of `text`, read through the host; errors are located at `at` (the text's `font`).
/// A candidate file the host says is absent is not there; one it cannot read for any other
/// reason (outside a workspace root, no permission, too large) is `font_invalid` with the host's
/// reason, never passed over for the other format (golden rule 2).
pub(crate) fn load(ctx: &Ctx, text: &Text, at: &Location) -> Result<Loaded, CommandError> {
    let stem = &text.font;
    let built_in = || {
        crate::bundled_fonts::font(stem).map(|bytes| {
            (
                format!("{}{stem}.svg", crate::bundled_fonts::BUILTIN_FONTS),
                true,
                bytes.to_vec(),
            )
        })
    };
    let names = || crate::bundled_fonts::stems().join(", ");
    let Some(dir) = ctx.fonts_dir.as_deref().filter(|d| !d.is_empty()) else {
        let Some(found) = built_in() else {
            return Err(CommandError::new(
                code::FONT_MISSING,
                format!(
                    "engraved text needs the font `{stem}`, which is not built in ({}), and no \
                     font directory is set: set PATHCRAFT_FONTS_DIR to a directory holding \
                     `{stem}.svg` or `{stem}.jhf`",
                    names()
                ),
            )
            .at(at.clone()));
        };
        return finish(found, at);
    };
    let mut found: Vec<(String, bool, Vec<u8>)> = Vec::new();
    let mut absent: Vec<String> = Vec::new();
    for (path, svg) in candidates(dir, stem) {
        match ctx.host.read(&path) {
            Ok(bytes) => found.push((path, svg, bytes)),
            Err(_) if ctx.host.absent(&path) => absent.push(path),
            Err(e) => {
                return Err(CommandError::new(
                    code::FONT_INVALID,
                    format!("the font file {path} is there but cannot be read: {e}"),
                )
                .at(at.clone()));
            }
        }
    }
    let found = match found.len() {
        0 => match built_in() {
            Some(f) => f,
            None => {
                return Err(CommandError::new(
                    code::FONT_MISSING,
                    format!(
                        "no font `{stem}` in PATHCRAFT_FONTS_DIR ({dir}): neither `{stem}.svg` \
                         nor `{stem}.jhf` is there ({}), and it is not built in ({})",
                        absent.join(", "),
                        names()
                    ),
                )
                .at(at.clone()));
            }
        },
        1 => found.remove(0),
        _ => {
            return Err(CommandError::new(
                code::FONT_INVALID,
                format!(
                    "the font `{stem}` is in PATHCRAFT_FONTS_DIR ({dir}) twice, as `{stem}.svg` \
                     and `{stem}.jhf`; keep one"
                ),
            )
            .at(at.clone()));
        }
    };
    finish(found, at)
}

/// Reads the font file found: (its path, whether it is an SVG font, its bytes).
fn finish(
    (path, svg, bytes): (String, bool, Vec<u8>),
    at: &Location,
) -> Result<Loaded, CommandError> {
    let read = if svg {
        font::svg_font::read(&bytes)
    } else {
        font::hershey::read(&bytes)
    };
    let font = read.map_err(|e| {
        CommandError::new(code::FONT_INVALID, format!("the font {path}: {e}")).at(at.clone())
    })?;
    Ok(Loaded {
        font,
        sha256: crate::sha256::hex(&bytes),
        path,
    })
}

/// The line of `text` in `loaded`'s font as curves in the setup's workpiece frame, and the
/// font's and the layout's warnings as diagnostics. `field` locates a field of the text
/// (`content`, `size`, `spacing`, `at`, `font`): each error and warning points at the field
/// that sets what it is about. Text reaching beyond the outline of `stock` is a
/// `text_off_stock` warning at `at`.
pub(crate) fn curves(
    loaded: &Loaded,
    text: &Text,
    stock: &Aabb3,
    field: &dyn Fn(&str) -> Location,
) -> Result<(Vec<Polyline>, Vec<Diagnostic>), CommandError> {
    let layout = font::Layout {
        size: text.size,
        spacing: text.spacing,
        align: match text.align {
            TextAlign::Left => font::Align::Left,
            TextAlign::Center => font::Align::Center,
            TextAlign::Right => font::Align::Right,
        },
        at: Vec2::new(text.at[0], text.at[1]),
    };
    let (drawing, warnings) = font::layout(&loaded.font, &text.content, &layout).map_err(|e| {
        let (c, f) = match &e {
            font::FontError::GlyphsMissing { .. } | font::FontError::GlyphsEmpty { .. } => {
                (code::GLYPH_MISSING, "content")
            }
            font::FontError::BadValue { what, .. } => (code::INVALID_JOB, *what),
            font::FontError::TooLarge { .. } => (code::INVALID_JOB, "content"),
            _ => (code::FONT_INVALID, "font"),
        };
        CommandError::new(c, format!("engraved text in the font {}: {e}", loaded.path)).at(field(f))
    })?;
    let mut diagnostics: Vec<Diagnostic> = loaded
        .font
        .warnings
        .iter()
        .chain(&warnings)
        .map(|w| {
            Diagnostic::new(
                Severity::Warning,
                code::IMPORT_WARNING,
                format!("the font {}: {w}", loaded.path),
                Some(field("font")),
            )
        })
        .collect();
    let polylines: Vec<Polyline> = drawing
        .loops
        .into_iter()
        .chain(drawing.curves)
        .map(|c| c.polyline)
        .collect();
    if let Some(b) = polylines
        .iter()
        .map(Polyline::bbox)
        .reduce(pathcraft_geom::Aabb2::union)
        && (b.min.x < stock.min.x
            || b.min.y < stock.min.y
            || b.max.x > stock.max.x
            || b.max.y > stock.max.y)
    {
        diagnostics.push(Diagnostic::new(
            Severity::Warning,
            code::TEXT_OFF_STOCK,
            format!(
                "the engraved text spans {} to {} mm, beyond the stock's outline {} to {} mm",
                b.min,
                b.max,
                Vec2::new(stock.min.x, stock.min.y),
                Vec2::new(stock.max.x, stock.max.y)
            ),
            Some(field("at")),
        ));
    }
    Ok((polylines, diagnostics))
}
