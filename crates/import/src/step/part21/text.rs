//! Strings and binaries of the exchange structure: the apostrophe and reverse solidus doubled,
//! the control directives `\X\hh` (one ISO 8859-1 character), `\X2\…\X0\` (UTF-16 code units in
//! four hex digits each), `\X4\…\X0\` (code points in eight), `\S\c` (the character `c` + 128
//! of the ISO 8859 part chosen by `\Pc\`, part 1 by default), and binaries `"…"` (see the
//! module documentation of `part21`).

use super::super::StepError;
use super::iso8859;
use super::record::Fail;

/// A string as read: its text, whether a control directive in it did not decode (each such
/// place holds U+FFFD), and the position after its closing apostrophe.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Decoded {
    pub text: String,
    pub lossy: bool,
    pub end: usize,
}

/// The characters of a string as they are decoded, counted against the cap.
struct Out {
    text: String,
    count: usize,
    max: usize,
    lossy: bool,
}

impl Out {
    fn put(&mut self, c: char) -> Result<(), Fail> {
        self.count = self.count.saturating_add(1);
        if self.count > self.max {
            return Err(too_long(self.max));
        }
        self.text.push(c);
        Ok(())
    }

    /// A directive that does not decode: U+FFFD in its place.
    fn bad(&mut self) -> Result<(), Fail> {
        self.lossy = true;
        self.put(char::REPLACEMENT_CHARACTER)
    }
}

fn too_long(max: usize) -> Fail {
    Fail::Fatal(StepError::TooLarge {
        what: "characters in a string",
        limit: max,
    })
}

/// Reads the string whose opening apostrophe is at byte `start` of `s`. More than `max_chars`
/// characters is an error of the file. A control directive that does not decode (a `\X\`
/// without two hex digits, an `\X2\` or `\X4\` without its `\X0\` or with a code that is no
/// character, an `\S\` without its character or of a code its ISO 8859 part leaves undefined)
/// becomes U+FFFD and marks the string lossy: the string is still read, so the instance that
/// holds it is too.
pub(super) fn string(s: &str, start: usize, max_chars: usize) -> Result<Decoded, Fail> {
    let b = s.as_bytes();
    let mut out = Out {
        text: String::new(),
        count: 0,
        max: max_chars,
        lossy: false,
    };
    // The ISO 8859 part chosen by `\P…\`: `A` is part 1, the default of every string.
    let mut page = b'A';
    let mut i = start.saturating_add(1);
    loop {
        let Some(&c) = b.get(i) else {
            return Err(syntax("a string without its closing apostrophe"));
        };
        match c {
            b'\'' if b.get(i.saturating_add(1)) == Some(&b'\'') => {
                out.put('\'')?;
                i = i.saturating_add(2);
            }
            b'\'' => {
                return Ok(Decoded {
                    text: out.text,
                    lossy: out.lossy,
                    end: i.saturating_add(1),
                });
            }
            // Line breaks only split the physical lines of the file.
            b'\r' | b'\n' => i = i.saturating_add(1),
            b'\\' => {
                let rest = s.get(i..).unwrap_or_default();
                if rest.starts_with("\\\\") {
                    out.put('\\')?;
                    i = i.saturating_add(2);
                } else if rest.starts_with("\\X2\\") || rest.starts_with("\\X4\\") {
                    i = wide(s, i, rest.starts_with("\\X4\\"), &mut out)?;
                } else if rest.starts_with("\\X\\") {
                    match hex(b, i.saturating_add(3), 2).and_then(|v| u8::try_from(v).ok()) {
                        Some(v) => {
                            out.put(char::from(v))?;
                            i = i.saturating_add(5);
                        }
                        None => {
                            out.bad()?;
                            i = i.saturating_add(3);
                        }
                    }
                } else if rest.starts_with("\\S\\") {
                    // The character is any of the basic alphabet; an apostrophe is written
                    // twice, as everywhere in a string.
                    let (code, len) = match b.get(i.saturating_add(3)).copied() {
                        Some(b'\'') if b.get(i.saturating_add(4)) == Some(&b'\'') => {
                            (Some(b'\''), 5)
                        }
                        Some(c) if c != b'\'' && (0x20..=0x7E).contains(&c) => (Some(c), 4),
                        _ => (None, 3),
                    };
                    match code.and_then(|c| iso8859::upper(page, c.saturating_add(0x80))) {
                        Some(ch) => out.put(ch)?,
                        None => out.bad()?,
                    }
                    i = i.saturating_add(len);
                } else if let (Some(b'P'), Some(p @ b'A'..=b'I'), Some(b'\\')) = (
                    b.get(i.saturating_add(1)),
                    b.get(i.saturating_add(2)).copied(),
                    b.get(i.saturating_add(3)),
                ) {
                    page = p;
                    i = i.saturating_add(4);
                } else {
                    out.put('\\')?;
                    i = i.saturating_add(1);
                }
            }
            _ => {
                let ch = s
                    .get(i..)
                    .and_then(|t| t.chars().next())
                    .ok_or_else(|| syntax("a string that is not text"))?;
                out.put(ch)?;
                i = i.saturating_add(ch.len_utf8());
            }
        }
    }
}

/// Reads the directive `\X2\…\X0\` (`wide` false: UTF-16 code units in four hex digits) or
/// `\X4\…\X0\` (code points in eight) that starts at byte `i` of `s`; returns the position
/// after it. Where the hex digits stop before an `\X0\`, the directive ends there, lossy, and
/// the string goes on as text.
fn wide(s: &str, i: usize, wide: bool, out: &mut Out) -> Result<usize, Fail> {
    let b = s.as_bytes();
    let digits = if wide { 8 } else { 4 };
    let mut i = i.saturating_add(4);
    let mut units = Vec::new();
    let mut closed = false;
    loop {
        if s.get(i..).unwrap_or_default().starts_with("\\X0\\") {
            i = i.saturating_add(4);
            closed = true;
            break;
        }
        let Some(v) = hex(b, i, digits) else {
            break;
        };
        units.push(v);
        if units.len() > out.max {
            return Err(too_long(out.max));
        }
        i = i.saturating_add(digits);
    }
    if wide {
        for &u in &units {
            match char::from_u32(u) {
                Some(ch) => out.put(ch)?,
                None => out.bad()?,
            }
        }
    } else {
        let codes = units.iter().map(|&u| u16::try_from(u).unwrap_or(0xFFFF));
        for ch in char::decode_utf16(codes) {
            match ch {
                Ok(ch) => out.put(ch)?,
                Err(_) => out.bad()?,
            }
        }
    }
    if !closed || units.is_empty() {
        out.bad()?;
    }
    Ok(i)
}

/// Reads the binary whose opening quote is at byte `start` of `b`; returns its bits and the
/// position after its closing quote. More than `max_digits` hex digits is an error of the file.
pub(super) fn binary(
    b: &[u8],
    start: usize,
    max_digits: usize,
) -> Result<(Vec<bool>, usize), Fail> {
    let unused = match b.get(start.saturating_add(1)) {
        Some(d @ b'0'..=b'3') => usize::from(d - b'0'),
        _ => return Err(syntax("a binary that does not start with 0, 1, 2 or 3")),
    };
    let mut i = start.saturating_add(2);
    let mut bits = Vec::new();
    let mut digits = 0usize;
    loop {
        match b.get(i) {
            Some(b'"') => break,
            Some(&c) => {
                let v = char::from(c)
                    .to_digit(16)
                    .ok_or_else(|| syntax("a binary with a character that is not a hex digit"))?;
                digits = digits.saturating_add(1);
                if digits > max_digits {
                    return Err(Fail::Fatal(StepError::TooLarge {
                        what: "hex digits in a binary",
                        limit: max_digits,
                    }));
                }
                bits.extend((0..4).rev().map(|k| v >> k & 1 == 1));
                i = i.saturating_add(1);
            }
            None => return Err(syntax("a binary without its closing quote")),
        }
    }
    if digits == 0 && unused > 0 {
        return Err(syntax("an empty binary with unused bits"));
    }
    Ok((bits.split_off(unused.min(bits.len())), i.saturating_add(1)))
}

/// `n` hex digits at `i` as a number.
fn hex(b: &[u8], i: usize, n: usize) -> Option<u32> {
    let mut v = 0u32;
    for k in 0..n {
        let d = char::from(*b.get(i.checked_add(k)?)?).to_digit(16)?;
        v = v.checked_mul(16)?.checked_add(d)?;
    }
    Some(v)
}

fn syntax(message: &str) -> Fail {
    Fail::Syntax(message.to_owned())
}
