//! A linear scan of the exchange structure before truck's recursive parser sees it: the file is
//! split into statements outside strings and comments, the number of statements and the nesting
//! depth of parentheses are capped, and the DATA section is found (ISO 10303-21:2016, §5.6 on
//! comments, §6.4 on strings, §8 and §9 on the header and data sections).
//!
//! The parser then reads one entity instance at a time, so an instance it cannot read (it
//! rejects some legal syntax, such as the empty lists of AP242's tessellated PMI) is reported by
//! its name instead of failing the whole file; only instances the solid needs must be readable.

use super::Limits;
use super::StepError;
use std::borrow::Cow;

/// The file as text. ISO 10303-21 files are 8-bit; bytes that are not UTF-8 are read as
/// ISO 8859-1, so a stray accented byte in a name does not stop the import.
pub(super) fn decode(bytes: &[u8]) -> Cow<'_, str> {
    match std::str::from_utf8(bytes) {
        Ok(s) => Cow::Borrowed(s),
        Err(_) => Cow::Owned(bytes.iter().map(|&b| char::from(b)).collect()),
    }
}

/// A statement up to and without its `;`, comments replaced by a space, and the 1-based line it
/// starts on.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Statement {
    pub text: String,
    pub line: usize,
}

#[derive(Clone, Copy, PartialEq)]
enum State {
    Normal,
    String,
    Comment,
}

/// Splits `text` into statements; rejects nesting deeper than `max_nesting` and more than
/// `max_entities` statements.
pub(super) fn statements(text: &str, limits: &Limits) -> Result<Vec<Statement>, StepError> {
    let mut out = Vec::new();
    let mut state = State::Normal;
    let mut depth = 0usize;
    let mut line = 1usize;
    let mut current = String::new();
    let mut start = 1usize;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if current.trim().is_empty() {
            start = line;
        }
        if c == '\n' {
            line = line.saturating_add(1);
        }
        match state {
            State::Normal => match c {
                '\'' => {
                    state = State::String;
                    current.push(c);
                }
                '/' if chars.peek() == Some(&'*') => {
                    chars.next();
                    state = State::Comment;
                    current.push(' ');
                }
                '(' => {
                    depth = depth.saturating_add(1);
                    if depth > limits.max_nesting {
                        return Err(StepError::TooDeep {
                            line,
                            limit: limits.max_nesting,
                        });
                    }
                    current.push(c);
                }
                ')' => {
                    depth = depth.saturating_sub(1);
                    current.push(c);
                }
                ';' => {
                    if out.len() >= limits.max_entities {
                        return Err(StepError::TooLarge {
                            what: "entity instances",
                            limit: limits.max_entities,
                        });
                    }
                    out.push(Statement {
                        text: std::mem::take(&mut current).trim().to_owned(),
                        line: start,
                    });
                    depth = 0;
                }
                _ => current.push(c),
            },
            // A quote inside a string is written twice; the second quote of the pair opens
            // the string again, which is the same as staying in it.
            State::String => {
                if c == '\'' {
                    state = State::Normal;
                }
                current.push(c);
            }
            State::Comment => {
                if c == '*' && chars.peek() == Some(&'/') {
                    chars.next();
                    state = State::Normal;
                }
            }
        }
    }
    if state != State::Normal || !current.trim().is_empty() {
        return Err(StepError::Syntax {
            message: format!("the file ends inside a statement that starts on line {start}"),
        });
    }
    Ok(out)
}

fn keyword(s: &Statement) -> String {
    s.text
        .chars()
        .take_while(|c| !c.is_whitespace() && *c != '(')
        .collect::<String>()
        .to_ascii_uppercase()
}

/// The entity instances of the file's one DATA section.
pub(super) fn data_section(stmts: &[Statement]) -> Result<&[Statement], StepError> {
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
        [i] => i + 1,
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
    Ok(rest.get(..end).unwrap_or_default())
}

/// The instance name `#n` that starts an entity instance statement.
pub(super) fn instance_id(s: &Statement) -> Option<u64> {
    let t = s.text.strip_prefix('#')?;
    let digits: String = t.chars().take_while(char::is_ascii_digit).collect();
    let after = t.get(digits.len()..)?.trim_start();
    after.starts_with('=').then_some(())?;
    digits.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn limits(nesting: usize, entities: usize) -> Limits {
        Limits {
            max_nesting: nesting,
            max_entities: entities,
            ..Limits::default()
        }
    }

    fn texts(s: &str, l: &Limits) -> Vec<String> {
        statements(s, l)
            .unwrap()
            .into_iter()
            .map(|s| s.text)
            .collect()
    }

    #[test]
    fn splits_outside_strings_and_comments() {
        let l = limits(2, 10);
        assert_eq!(texts("#1=A((1.,2.));", &l), ["#1=A((1.,2.))"]);
        assert_eq!(texts("#1=A('((;((',(1.));", &l), ["#1=A('((;((',(1.))"]);
        assert_eq!(texts("/* ((;((( */ #1=A((1.));", &l), ["#1=A((1.))"]);
        assert_eq!(
            texts("#1=A('it''s ((;((',(1.));\n#2=B();", &l),
            ["#1=A('it''s ((;((',(1.))", "#2=B()"]
        );
        assert_eq!(
            statements("#1=A(\n(((1.))));", &l),
            Err(StepError::TooDeep { line: 2, limit: 2 })
        );
        assert!(matches!(
            statements("#1=A('open", &l),
            Err(StepError::Syntax { .. })
        ));
    }

    #[test]
    fn counts_statements_and_lines() {
        let l = limits(8, 2);
        let s = statements("#1=A();\n\n#2=B(\n);", &l).unwrap();
        assert_eq!(s[1].line, 3);
        assert_eq!(
            statements("#1=A();#2=B();#3=C();", &l),
            Err(StepError::TooLarge {
                what: "entity instances",
                limit: 2
            })
        );
    }

    #[test]
    fn finds_the_data_section_and_instance_names() {
        let l = Limits::default();
        let s = statements(
            "ISO-10303-21;HEADER;FILE_NAME('a');ENDSEC;DATA;#1=A();#22 = B();ENDSEC;END-ISO-10303-21;",
            &l,
        )
        .unwrap();
        let d = data_section(&s).unwrap();
        assert_eq!(d.len(), 2);
        assert_eq!(instance_id(&d[0]), Some(1));
        assert_eq!(instance_id(&d[1]), Some(22));
        assert!(data_section(&s[1..]).is_err());
        let no_data = statements("ISO-10303-21;HEADER;ENDSEC;", &l).unwrap();
        assert!(data_section(&no_data).is_err());
    }

    #[test]
    fn reads_latin1_bytes() {
        assert_eq!(decode(b"caf\xe9"), "café");
        assert_eq!(decode("café".as_bytes()), "café");
    }
}
