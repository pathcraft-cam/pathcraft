//! Hershey fonts in their `.jhf` form.
//!
//! Source: the format of the Hershey font files as distributed with the public-domain Hershey
//! font data (A. V. Hershey, "Calligraphy for Computers", NWL Report 2101, 1967; the `.jhf`
//! layout as documented by P. Bourke, "Hershey Vector Font", 1997). A glyph is a record of
//! printable ASCII: columns 1–5 its number, columns 6–8 how many coordinate pairs follow, then
//! the pairs, two characters each. A coordinate is the character's code less that of `R`; the
//! first pair is the glyph's left and right extent, and the pair ` R` lifts the pen. A record
//! longer than a line continues on the next lines, so line breaks inside a record are skipped.
//! The y axis points down.
//!
//! A `.jhf` font file lists the glyphs of the printable ASCII characters in order, from the
//! space (32) to `~` (126): the k-th record is the character 32 + k. Records after the 95th have
//! no character and are reported in the font's warnings, never mapped by guess. The cap height
//! and the baseline are measured from the glyph of `H` (its top and its bottom), since the
//! format states neither.

use std::collections::BTreeMap;

use pathcraft_geom::Vec2;

use super::Font;
use super::FontError;
use super::Glyph;
use super::MAX_GLYPHS;
use super::check_size;
use super::y_range;
use crate::drawing::Warning;
use crate::svg::Seg;
use crate::svg::SubPath;

/// The most coordinate pairs of one record (the glyphs of the distributed fonts have under 150).
pub const MAX_PAIRS: usize = 4_096;

/// The first character a `.jhf` record maps to, and how many records map to one.
const FIRST: u32 = 32;
const MAPPED: usize = 95;

/// Reads a `.jhf` font.
pub fn read(bytes: &[u8]) -> Result<Font, FontError> {
    check_size(bytes)?;
    let mut sc = Records {
        bytes,
        i: 0,
        line: 1,
    };
    let mut glyphs: BTreeMap<char, Glyph> = BTreeMap::new();
    let mut warnings = Vec::new();
    let mut records = 0usize;
    let mut unmapped = 0usize;
    while sc.skip_breaks() {
        records += 1;
        if records > MAX_GLYPHS {
            return Err(FontError::TooLarge {
                what: "glyphs",
                limit: MAX_GLYPHS,
            });
        }
        let line = sc.line;
        let glyph = sc.record()?;
        let k = records - 1;
        let c = if k < MAPPED {
            u32::try_from(k)
                .ok()
                .and_then(|k| char::from_u32(FIRST + k))
        } else {
            None
        };
        match c {
            Some(c) => {
                glyphs.insert(c, Glyph { line, ..glyph });
            }
            None => unmapped += 1,
        }
    }
    if records == 0 {
        return Err(FontError::NoFont {
            message: "the file holds no glyph record".to_owned(),
        });
    }
    if unmapped > 0 {
        warnings.push(Warning {
            line: None,
            message: format!(
                "{unmapped} glyph records after the {MAPPED} of printable ASCII have no character and are not used"
            ),
        });
    }
    let h = glyphs.get(&'H').ok_or(FontError::NoCapHeight)?;
    let (bottom, top) = y_range(h).ok_or(FontError::NoCapHeight)?;
    if top - bottom <= 0.0 || (top - bottom).is_nan() {
        return Err(FontError::NoCapHeight);
    }
    Ok(Font {
        glyphs,
        space: None,
        cap_height: top - bottom,
        baseline: bottom,
        warnings,
    })
}

/// The records of a `.jhf` file, read in order.
struct Records<'a> {
    bytes: &'a [u8],
    i: usize,
    /// The 1-based line of `i`.
    line: usize,
}

impl Records<'_> {
    /// Skips line breaks; whether a record follows.
    fn skip_breaks(&mut self) -> bool {
        while let Some(&c) = self.bytes.get(self.i) {
            match c {
                b'\n' => {
                    self.line += 1;
                    self.i += 1;
                }
                b'\r' => self.i += 1,
                _ => return true,
            }
        }
        false
    }

    /// The next character of the record, line breaks skipped; printable ASCII only.
    fn next(&mut self) -> Result<u8, FontError> {
        self.skip_breaks();
        let line = self.line;
        let c = *self.bytes.get(self.i).ok_or(FontError::Syntax {
            line,
            message: "the file ends inside a glyph record".to_owned(),
        })?;
        if !(b' '..=b'~').contains(&c) {
            return Err(FontError::Syntax {
                line,
                message: format!("the byte 0x{c:02x} is not printable ASCII"),
            });
        }
        self.i += 1;
        Ok(c)
    }

    /// A right-aligned decimal field of `width` columns (spaces before the digits).
    fn field(&mut self, width: usize, what: &str) -> Result<usize, FontError> {
        let line = self.line;
        let mut n: usize = 0;
        let mut digits = 0;
        for _ in 0..width {
            match self.next()? {
                b' ' if digits == 0 => {}
                c @ b'0'..=b'9' => {
                    digits += 1;
                    n = n.saturating_mul(10).saturating_add(usize::from(c - b'0'));
                }
                c => {
                    return Err(FontError::Syntax {
                        line,
                        message: format!("{what}: {:?} is not a digit", c as char),
                    });
                }
            }
        }
        if digits == 0 {
            return Err(FontError::Syntax {
                line,
                message: format!("{what}: no digits"),
            });
        }
        Ok(n)
    }

    /// One record: its number (read, not used: the order maps it), its pairs, its strokes.
    fn record(&mut self) -> Result<Glyph, FontError> {
        let line = self.line;
        self.field(5, "the glyph number")?;
        let pairs = self.field(3, "the pair count")?;
        if pairs == 0 {
            return Err(FontError::Syntax {
                line,
                message: "a glyph without its extent pair".to_owned(),
            });
        }
        if pairs > MAX_PAIRS {
            return Err(FontError::TooLarge {
                what: "coordinate pairs in a glyph",
                limit: MAX_PAIRS,
            });
        }
        let coord = |c: u8| f64::from(i32::from(c) - i32::from(b'R'));
        let left = coord(self.next()?);
        let right = coord(self.next()?);
        if right < left {
            return Err(FontError::Syntax {
                line,
                message: "the right extent is left of the left one".to_owned(),
            });
        }
        let mut paths: Vec<SubPath> = Vec::new();
        let mut pen_down = false;
        for _ in 1..pairs {
            let (x, y) = (self.next()?, self.next()?);
            if (x, y) == (b' ', b'R') {
                pen_down = false;
                continue;
            }
            // Relative to the left extent, y up.
            let p = Vec2::new(coord(x) - left, -coord(y));
            match paths.last_mut() {
                Some(sp) if pen_down => sp.segs.push(Seg::Line(p)),
                _ => {
                    paths.push(SubPath {
                        start: p,
                        segs: Vec::new(),
                        closed: false,
                    });
                    pen_down = true;
                }
            }
        }
        // A lone point draws nothing.
        paths.retain(|sp| !sp.segs.is_empty());
        Ok(Glyph {
            advance: right - left,
            paths,
            line,
        })
    }
}
