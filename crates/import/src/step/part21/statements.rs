//! The first, linear pass of the reader: the file is split into statements at the `;` outside
//! strings and comments, comments are replaced by a space, and the number of statements and the
//! nesting depth of parentheses are capped before the recursive descent of `record` sees any of
//! it. The sections are then found by their keywords (`HEADER`, `DATA`, `ENDSEC`).

use super::super::Limits;
use super::super::StepError;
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

/// Splits `text` into statements; rejects nesting deeper than `max_nesting`, more than
/// `max_entities` statements, and a file that ends inside a string, a comment or a statement.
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
    let inside = match state {
        State::String => "a string",
        State::Comment => "a comment",
        State::Normal if !current.trim().is_empty() => "a statement",
        State::Normal => return Ok(out),
    };
    Err(StepError::Syntax {
        message: format!("the file ends inside {inside} that starts on line {start}"),
    })
}

/// The statement's first word in upper case (`DATA` of `DATA;` and of `DATA('name',(…));`).
pub(super) fn keyword(s: &Statement) -> String {
    s.text
        .chars()
        .take_while(|c| !c.is_whitespace() && *c != '(')
        .collect::<String>()
        .to_ascii_uppercase()
}

/// The instance name `#n` that starts an entity instance statement.
pub(super) fn instance_id(s: &Statement) -> Option<u64> {
    let t = s.text.strip_prefix('#')?;
    let digits: String = t.chars().take_while(char::is_ascii_digit).collect();
    let after = t.get(digits.len()..)?.trim_start();
    after.starts_with('=').then_some(())?;
    digits.parse().ok()
}

/// The keywords and entity references of an entity instance statement, found without its
/// grammar: what the import still knows of an instance the recursive descent could not read.
#[derive(Debug, Clone, PartialEq, Default)]
pub(super) struct Outline {
    /// The keywords of its records, in order: the one of a simple instance (and of anything
    /// after its record), the partial records' of a complex one.
    pub keywords: Vec<String>,
    /// The entity names `#n` it refers to, in order.
    pub refs: Vec<u64>,
}

/// The [`Outline`] of the entity instance statement `s` (`#n=…`), outside its strings. Each
/// keyword and reference counts as a parameter against `parameters_left`; `None` once it runs
/// out. A keyword is cut to its first 80 characters.
pub(super) fn outline(s: &Statement, parameters_left: &mut usize) -> Option<Outline> {
    let body = s.text.split_once('=').map_or("", |(_, r)| r).trim_start();
    // Records are at depth 0 in a simple instance, at depth 1 in a complex one.
    let level = usize::from(body.starts_with('('));
    let mut out = Outline::default();
    let mut depth = 0usize;
    let mut in_string = false;
    let mut word = String::new();
    let mut words = 0usize;
    // The digits of a reference `#n` being read: its value (`None` beyond 64 bits, a name the
    // file cannot define) and how many there are.
    let mut reference: Option<(Option<u64>, usize)> = None;
    let take = |n: &mut usize| -> Option<()> {
        *n = n.checked_sub(1)?;
        Some(())
    };
    for c in body.chars().chain(std::iter::once(' ')) {
        if in_string {
            in_string = c != '\'';
            continue;
        }
        if let Some((value, digits)) = reference {
            if let Some(d) = c.to_digit(10) {
                let value = value
                    .and_then(|v| v.checked_mul(10))
                    .and_then(|v| v.checked_add(u64::from(d)));
                reference = Some((value, digits.saturating_add(1)));
                continue;
            }
            if let (Some(n), true) = (value, digits > 0) {
                take(parameters_left)?;
                out.refs.push(n);
            }
            reference = None;
        }
        let in_word = c.is_ascii_alphanumeric() || c == '_' || c == '!';
        if in_word && (depth == level || words > 0) {
            words = words.saturating_add(1);
            if word.len() < 80 {
                word.push(c);
            }
            continue;
        }
        if words > 0 {
            let w = std::mem::take(&mut word);
            words = 0;
            let first = w.strip_prefix('!').unwrap_or(&w).chars().next();
            if depth == level && first.is_some_and(|f| f.is_ascii_uppercase()) {
                take(parameters_left)?;
                out.keywords.push(w);
            }
        }
        match c {
            '\'' => in_string = true,
            '(' => depth = depth.saturating_add(1),
            ')' => depth = depth.saturating_sub(1),
            '#' => reference = Some((Some(0), 0)),
            _ => {}
        }
    }
    Some(out)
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
        assert_eq!(texts("#1=A(1./*;*/,2.);", &l), ["#1=A(1. ,2.)"]);
        assert_eq!(texts("#1=A('/*;*/');", &l), ["#1=A('/*;*/')"]);
        assert_eq!(
            texts("#1=A('it''s ((;((',(1.));\n#2=B();", &l),
            ["#1=A('it''s ((;((',(1.))", "#2=B()"]
        );
        assert_eq!(
            statements("#1=A(\n(((1.))));", &l),
            Err(StepError::TooDeep { line: 2, limit: 2 })
        );
    }

    #[test]
    fn a_file_that_ends_inside_something_is_an_error() {
        let l = Limits::default();
        for (text, inside) in [
            ("#1=A('open", "a string"),
            ("#1=A(1.);\n/* open", "a comment"),
            ("#1=A(1.);\n#2=B(", "a statement"),
        ] {
            let e = statements(text, &l).unwrap_err();
            assert!(
                matches!(&e, StepError::Syntax { message } if message.contains(inside)),
                "{text}: {e}"
            );
        }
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
    fn finds_keywords_and_instance_names() {
        let l = Limits::default();
        let s = statements("DATA('x',('y'));#1=A();#22 = B();# 3=C();#4A=D();", &l).unwrap();
        assert_eq!(keyword(&s[0]), "DATA");
        assert_eq!(instance_id(&s[1]), Some(1));
        assert_eq!(instance_id(&s[2]), Some(22));
        assert_eq!(instance_id(&s[3]), None);
        assert_eq!(instance_id(&s[4]), None);
        let huge = statements("#99999999999999999999999=A();", &l).unwrap();
        assert_eq!(instance_id(&huge[0]), None);
    }

    #[test]
    fn reads_latin1_bytes() {
        assert_eq!(decode(b"caf\xe9"), "café");
        assert_eq!(decode("café".as_bytes()), "café");
    }
}
