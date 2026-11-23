//! PathCraft's reader of the exchange structure of a STEP file: the clear text encoding of
//! ISO 10303-21, read into a tree of entity instances, records and parameters that the rest of
//! `step` maps to the solid (`model`, `brep`, `geometry`).
//!
//! Source: ISO 10303-21:2016, "Industrial automation systems and integration — Product data
//! representation and exchange — Part 21: Implementation methods: Clear text encoding of the
//! exchange structure", read for its clauses on the exchange structure (the `ISO-10303-21;` and
//! `END-ISO-10303-21;` brackets, the sections, comments `/* */` wherever a space may stand), the
//! HEADER section (header entities as simple records), the DATA section (entity instances
//! `#n=…;`, simple records `KEYWORD(…)` and complex ones `(A(…) B(…))`, user-defined keywords
//! `!KEYWORD`), and the tokens and parameters of its grammar in Wirth syntax notation: integers
//! and reals (`[sign] digits`, `digits . [digits] [E [sign] digits]`), strings in apostrophes
//! (`''` and `\\`, the control directives `\X\hh`, `\X2\…\X0\`, `\X4\…\X0\`, `\S\c` and
//! `\Pc\`), enumerations `.NAME.`, binaries `"…"` (the count of unused bits, then hex digits),
//! entity, value and constant names `#n`, `@n`, `#NAME`, `@NAME`, lists `(…)`, typed parameters
//! `KEYWORD(parameter)`, the unset parameter `$` and the derived one `*`.
//!
//! Hostile input (AGENTS.md rule 3): the byte size, the number of statements and the nesting
//! depth are capped by the linear pass of `statements` before the recursive descent of `record`
//! runs, which checks the depth again; the length of a list, of a string or binary, and the
//! number of parameters over the file are capped by [`Limits`]. An integer beyond 64 bits and a
//! real beyond the range of `f64` are errors of the file, never a panic or an infinity; every
//! position in the text is read with `get`.
//!
//! What the reader is lenient about, each without effect on the solid: a reverse solidus in a
//! string that starts no control directive is read as itself (file paths in `FILE_NAME`); hex
//! digits of strings and binaries may be lower case; line breaks inside a string are not part of
//! it. A statement of the DATA or HEADER section that breaks the grammar does not stop the file:
//! the instance is kept as [`Unread`], and the import fails only when the solid needs it and
//! warns otherwise. The import reads one DATA section; a file with several is `unsupported`.

mod record;
pub(crate) mod statements;
pub(crate) mod text;

use super::Limits;
use super::StepError;
use statements::Statement;
use statements::instance_id;
use statements::keyword;
use std::collections::BTreeMap;

/// A parameter of a record (one attribute value, or an element of a list).
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Parameter {
    /// `KEYWORD(parameter)`: a value of a defined type named by its keyword, such as
    /// `LENGTH_MEASURE(2.5)`.
    Typed {
        keyword: String,
        parameter: Box<Parameter>,
    },
    Integer(i64),
    /// Always finite.
    Real(f64),
    /// The decoded string.
    String(String),
    /// The bits of a binary, the first one first.
    Binary(Vec<bool>),
    /// `.NAME.`, without the dots (`.T.` is `T`).
    Enumeration(String),
    Ref(Name),
    List(Vec<Parameter>),
    /// `$`: no value (an unset optional attribute).
    Unset,
    /// `*`: the value is derived (an attribute redeclared as derived in a subtype).
    Derived,
}

/// The name an instance is referred to by.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Name {
    /// `#n`
    Entity(u64),
    /// `@n`
    Value(u64),
    /// `#NAME`
    ConstantEntity(String),
    /// `@NAME`
    ConstantValue(String),
}

/// A simple record: `KEYWORD(arguments)`.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Record {
    pub name: String,
    pub args: Vec<Parameter>,
}

/// An entity instance `#id=…;`: one record, or the partial records of a complex instance.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum EntityInstance {
    Simple { id: u64, record: Record },
    Complex { id: u64, records: Vec<Record> },
}

/// A statement the reader could not read: its line, its entity name and why.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Unread {
    pub line: usize,
    pub name: String,
    pub reason: String,
}

/// The file as read: the entity instances of its DATA section in file order, the ones that
/// break the grammar by their instance id, and the header entities that break it.
#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) struct Exchange {
    pub instances: Vec<EntityInstance>,
    pub unread: BTreeMap<u64, Unread>,
    pub header_unread: Vec<Unread>,
}

/// Reads the exchange structure of `bytes`. A file larger than [`Limits::max_bytes`] is the
/// caller's to reject.
pub(crate) fn read(bytes: &[u8], limits: &Limits) -> Result<Exchange, StepError> {
    let text = statements::decode(bytes);
    let stmts = statements::statements(&text, limits)?;
    let (header, data) = sections(&stmts)?;
    let mut budget = limits.max_parameters;
    let mut out = Exchange::default();
    for s in header {
        if let Err(reason) = record::header_entity(&s.text, s.line, limits, &mut budget)? {
            out.header_unread.push(unread(s, reason));
        }
    }
    out.instances.reserve(data.len());
    for s in data {
        let id = instance_id(s).ok_or_else(|| StepError::Syntax {
            message: format!("line {}: not an entity instance", s.line),
        })?;
        match record::instance(id, &s.text, s.line, limits, &mut budget)? {
            Ok(e) => out.instances.push(e),
            Err(reason) => {
                out.unread.insert(id, unread(s, reason));
            }
        }
    }
    Ok(out)
}

/// The entity name at the start of a statement that could not be read.
fn unread(s: &Statement, reason: String) -> Unread {
    let body = s
        .text
        .split_once('=')
        .filter(|_| s.text.starts_with('#'))
        .map_or(s.text.as_str(), |(_, r)| r)
        .trim_start();
    let name: String = body
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '!')
        .take(80)
        .collect();
    let name = if name.is_empty() {
        "a complex instance".to_owned()
    } else {
        name
    };
    Unread {
        line: s.line,
        name,
        reason,
    }
}

/// The statements of the HEADER section (empty when the file has none) and of the one DATA
/// section, without their `HEADER`, `DATA` and `ENDSEC`.
pub(crate) fn sections(stmts: &[Statement]) -> Result<(&[Statement], &[Statement]), StepError> {
    let syntax = |message: &str| StepError::Syntax {
        message: message.into(),
    };
    if stmts.first().map(keyword).as_deref() != Some("ISO-10303-21") {
        return Err(syntax("the file does not start with ISO-10303-21;"));
    }
    let datas: Vec<usize> = stmts
        .iter()
        .enumerate()
        .filter(|(_, s)| keyword(s) == "DATA")
        .map(|(i, _)| i)
        .collect();
    let first = match datas.as_slice() {
        [i] => i.saturating_add(1),
        [] => return Err(syntax("no DATA section")),
        _ => {
            return Err(StepError::Unsupported {
                id: None,
                what: "a file with several DATA sections".into(),
            });
        }
    };
    let rest = stmts.get(first..).unwrap_or_default();
    let end = rest
        .iter()
        .position(|s| keyword(s) == "ENDSEC")
        .ok_or_else(|| syntax("the DATA section has no ENDSEC"))?;
    let data = rest.get(..end).unwrap_or_default();

    let before = stmts.get(..first.saturating_sub(1)).unwrap_or_default();
    let header = match before.iter().position(|s| keyword(s) == "HEADER") {
        None => &[][..],
        Some(h) => {
            let after = before.get(h.saturating_add(1)..).unwrap_or_default();
            let end = after
                .iter()
                .position(|s| keyword(s) == "ENDSEC")
                .ok_or_else(|| syntax("the HEADER section has no ENDSEC"))?;
            after.get(..end).unwrap_or_default()
        }
    };
    Ok((header, data))
}

#[cfg(test)]
mod tests;
