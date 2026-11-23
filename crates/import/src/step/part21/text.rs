//! Strings and binaries of the exchange structure: the apostrophe and reverse solidus doubled,
//! the control directives `\X\hh` (one ISO 8859-1 character), `\X2\…\X0\` (UTF-16 code units in
//! four hex digits each), `\X4\…\X0\` (code points in eight), `\S\c` (the character `c` + 128
//! of the ISO 8859 part chosen by `\Pc\`, part 1 by default), and binaries `"…"` (see the
//! module documentation of `part21`).

use super::super::StepError;
use super::record::Fail;

/// Reads the string whose opening apostrophe is at byte `start` of `s`; returns it decoded and
/// the position after its closing apostrophe. More than `max_chars` characters is an error of
/// the file.
pub(super) fn string(s: &str, start: usize, max_chars: usize) -> Result<(String, usize), Fail> {
    let b = s.as_bytes();
    let mut out = String::new();
    let mut count = 0usize;
    let mut put = |out: &mut String, c: char| -> Result<(), Fail> {
        count = count.saturating_add(1);
        if count > max_chars {
            return Err(Fail::Fatal(StepError::TooLarge {
                what: "characters in a string",
                limit: max_chars,
            }));
        }
        out.push(c);
        Ok(())
    };
    // ISO 8859 part chosen by `\P…\`: `A` is part 1.
    let mut page = b'A';
    let mut i = start.saturating_add(1);
    loop {
        let Some(&c) = b.get(i) else {
            return Err(syntax("a string without its closing apostrophe"));
        };
        match c {
            b'\'' if b.get(i.saturating_add(1)) == Some(&b'\'') => {
                put(&mut out, '\'')?;
                i = i.saturating_add(2);
            }
            b'\'' => return Ok((out, i.saturating_add(1))),
            // Line breaks only split the physical lines of the file.
            b'\r' | b'\n' => i = i.saturating_add(1),
            b'\\' => {
                let rest = s.get(i..).unwrap_or_default();
                if rest.starts_with("\\\\") {
                    put(&mut out, '\\')?;
                    i = i.saturating_add(2);
                } else if rest.starts_with("\\X2\\") || rest.starts_with("\\X4\\") {
                    let wide = rest.starts_with("\\X4\\");
                    let digits = if wide { 8 } else { 4 };
                    i = i.saturating_add(4);
                    let mut units = Vec::new();
                    while !s.get(i..).unwrap_or_default().starts_with("\\X0\\") {
                        let v = hex(b, i, digits).ok_or_else(|| {
                            syntax("a \\X2\\ or \\X4\\ directive without its \\X0\\")
                        })?;
                        units.push(v);
                        if units.len() > max_chars {
                            return Err(Fail::Fatal(StepError::TooLarge {
                                what: "characters in a string",
                                limit: max_chars,
                            }));
                        }
                        i = i.saturating_add(digits);
                    }
                    i = i.saturating_add(4);
                    if units.is_empty() {
                        return Err(syntax("an empty \\X2\\ or \\X4\\ directive"));
                    }
                    if wide {
                        for u in units {
                            let ch = char::from_u32(u)
                                .ok_or_else(|| syntax("a \\X4\\ code that is not a character"))?;
                            put(&mut out, ch)?;
                        }
                    } else {
                        let codes = units.iter().map(|&u| u16::try_from(u).unwrap_or(0xFFFF));
                        for ch in char::decode_utf16(codes) {
                            let ch =
                                ch.map_err(|_| syntax("a \\X2\\ code that is not a character"))?;
                            put(&mut out, ch)?;
                        }
                    }
                } else if rest.starts_with("\\X\\") {
                    let v = hex(b, i.saturating_add(3), 2)
                        .ok_or_else(|| syntax("a \\X\\ directive without two hex digits"))?;
                    put(&mut out, char::from(u8::try_from(v).unwrap_or(b'?')))?;
                    i = i.saturating_add(5);
                } else if rest.starts_with("\\S\\") {
                    let c = b
                        .get(i.saturating_add(3))
                        .copied()
                        .filter(|c| (0x20..=0x7E).contains(c))
                        .ok_or_else(|| syntax("a \\S\\ directive without its character"))?;
                    if page != b'A' {
                        return Err(syntax(
                            "a \\S\\ character of an ISO 8859 part other than 1 (not decoded)",
                        ));
                    }
                    put(&mut out, char::from(c.saturating_add(0x80)))?;
                    i = i.saturating_add(4);
                } else if let (Some(b'P'), Some(p @ b'A'..=b'I'), Some(b'\\')) = (
                    b.get(i.saturating_add(1)),
                    b.get(i.saturating_add(2)).copied(),
                    b.get(i.saturating_add(3)),
                ) {
                    page = p;
                    i = i.saturating_add(4);
                } else {
                    put(&mut out, '\\')?;
                    i = i.saturating_add(1);
                }
            }
            _ => {
                let ch = s
                    .get(i..)
                    .and_then(|t| t.chars().next())
                    .ok_or_else(|| syntax("a string that is not text"))?;
                put(&mut out, ch)?;
                i = i.saturating_add(ch.len_utf8());
            }
        }
    }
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
