//! Lexical layer: lines, words, numbers, comments, line numbers, block delete, `%` delimiters.
//!
//! Source: T. Kramer, F. Proctor, E. Messina, "The NIST RS274NGC Interpreter – Version 3",
//! NISTIR 6556 (2000), §3.1 (program delimiters) and §3.3 (format of a line: words, numbers,
//! line numbers, comments); the rules and their tags in docs/gcode.md §3.

use crate::diag::Diagnostic;
use crate::diag::Sink;
use crate::diag::code;
use crate::profile::Limits;
use crate::profile::Profile;

/// Largest magnitude of any number (mm, inch, degrees, rpm, …). Larger values are `E-NUM`, so
/// arithmetic on coordinates can never overflow to infinity.
pub(crate) const MAX_ABS: f64 = 1e9;
/// Longest number text (sign, digits and point), in characters.
const MAX_NUMBER_LEN: usize = 40;

/// One word: an uppercase letter and its value.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Word {
    pub letter: u8,
    pub value: f64,
    pub column: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommentKind {
    /// `( … )`
    Paren,
    /// `; …` to the end of the line.
    Semicolon,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Comment {
    pub kind: CommentKind,
    /// The text between the delimiters, unchanged.
    pub text: String,
    pub column: usize,
}

/// One non-blank line.
#[derive(Debug, Clone, PartialEq)]
pub struct Block {
    pub line: usize,
    pub block_delete: bool,
    /// The `N` line number, if present (not a word, NIST §3.3.1).
    pub line_number: Option<f64>,
    pub words: Vec<Word>,
    pub comments: Vec<Comment>,
}

/// The lexed program: its blocks up to the closing `%` (or the end), and the lexer warnings.
#[derive(Debug, Clone, PartialEq)]
pub struct Lexed {
    pub blocks: Vec<Block>,
    pub warnings: Vec<Diagnostic>,
}

/// Lexes every line (including lines after M2/M30, which only [`crate::read`] knows about).
pub fn lex(text: &[u8], profile: &Profile, limits: &Limits) -> Result<Lexed, Diagnostic> {
    let mut sink = Sink::new(limits.max_warnings);
    let mut pct = Percent::default();
    let mut blocks = Vec::new();
    for item in Lines::new(text, limits.max_lines) {
        let (line, bytes) = item?;
        if pct.on_line(line, bytes, profile, &mut sink)? {
            let block = lex_line(bytes, line, profile, limits, &mut sink)?;
            if blocks.try_reserve(1).is_err() {
                return Err(Diagnostic::new(
                    code::E_LIMIT,
                    line,
                    1,
                    format!("out of memory after {} blocks", blocks.len()),
                ));
            }
            blocks.push(block);
        }
    }
    pct.finish()?;
    Ok(Lexed {
        blocks,
        warnings: sink.finish(),
    })
}

/// Splits text at CR, LF or CRLF (NIST §3.3), numbering lines from 1.
pub(crate) struct Lines<'a> {
    text: &'a [u8],
    pos: usize,
    line: usize,
    max_lines: usize,
}

impl<'a> Lines<'a> {
    pub(crate) fn new(text: &'a [u8], max_lines: usize) -> Self {
        Lines {
            text,
            pos: 0,
            line: 0,
            max_lines,
        }
    }
}

impl Lines<'_> {
    /// The number of the last line returned (0 before the first).
    pub(crate) fn line(&self) -> usize {
        self.line
    }
}

impl<'a> Iterator for Lines<'a> {
    type Item = Result<(usize, &'a [u8]), Diagnostic>;

    fn next(&mut self) -> Option<Self::Item> {
        let rest = self.text.get(self.pos..)?;
        if rest.is_empty() {
            return None;
        }
        self.line = self.line.saturating_add(1);
        if self.line > self.max_lines {
            self.pos = self.text.len();
            return Some(Err(Diagnostic::new(
                code::E_LIMIT,
                self.line,
                1,
                format!("more than {} lines", self.max_lines),
            )));
        }
        let end = rest
            .iter()
            .position(|&b| b == b'\n' || b == b'\r')
            .unwrap_or(rest.len());
        let line = rest.get(..end).unwrap_or_default();
        let mut next = end.saturating_add(1);
        if rest.get(end) == Some(&b'\r') && rest.get(next) == Some(&b'\n') {
            next = next.saturating_add(1);
        }
        self.pos = self.pos.saturating_add(next);
        Some(Ok((self.line, line)))
    }
}

fn is_ws(b: u8) -> bool {
    b == b' ' || b == b'\t'
}

fn trim(bytes: &[u8]) -> &[u8] {
    let start = bytes.iter().position(|&b| !is_ws(b)).unwrap_or(bytes.len());
    let end = bytes.iter().rposition(|&b| !is_ws(b)).map_or(0, |e| e + 1);
    bytes.get(start..end).unwrap_or_default()
}

#[derive(Default, Clone, Copy, PartialEq, Eq)]
enum PctState {
    /// Nothing but blank lines yet.
    #[default]
    Start,
    Open {
        line: usize,
    },
    /// Program content without an opening `%`.
    Unframed,
    Closed,
}

/// The `%` program delimiters (NIST §3.1), and blank lines.
#[derive(Default)]
pub(crate) struct Percent {
    state: PctState,
    after_end_warned: bool,
}

impl Percent {
    /// Whether the line is program content to lex.
    pub(crate) fn on_line(
        &mut self,
        line: usize,
        bytes: &[u8],
        profile: &Profile,
        sink: &mut Sink,
    ) -> Result<bool, Diagnostic> {
        let strict = profile.strict;
        let t = trim(bytes);
        if self.state == PctState::Closed {
            if has_code(t, profile.paren_comments) && !self.after_end_warned {
                self.after_end_warned = true;
                sink.push(Diagnostic::new(
                    code::W_AFTEREND,
                    line,
                    1,
                    "words after the closing % are not read",
                ));
            }
            return Ok(false);
        }
        if t.is_empty() {
            return Ok(false);
        }
        if t.first() == Some(&b'%') {
            if !profile.percent {
                return Err(Diagnostic::new(
                    code::E_PERCENT,
                    line,
                    1,
                    format!("% lines are not documented for {}", profile.id),
                ));
            }
            if t.len() == 1 {
                self.state = match self.state {
                    PctState::Start => PctState::Open { line },
                    PctState::Open { .. } => PctState::Closed,
                    PctState::Unframed | PctState::Closed => {
                        return Err(Diagnostic::new(
                            code::E_PERCENT,
                            line,
                            1,
                            "% after program content without an opening % on the first line",
                        ));
                    }
                };
                return Ok(false);
            }
            if strict {
                return Err(Diagnostic::new(
                    code::E_PERCENT,
                    line,
                    1,
                    "a % line must contain nothing but %",
                ));
            }
            sink.push(Diagnostic::new(
                code::W_PCTCOMMENT,
                line,
                1,
                "line starting with % read as a comment and ignored",
            ));
            return Ok(false);
        }
        if self.state == PctState::Start {
            self.state = PctState::Unframed;
        }
        Ok(true)
    }

    pub(crate) fn finish(&self) -> Result<(), Diagnostic> {
        match self.state {
            PctState::Open { line } => Err(Diagnostic::new(
                code::E_PERCENT,
                line,
                1,
                "opening % without a closing %",
            )),
            _ => Ok(()),
        }
    }
}

/// Whether a line past the program end holds more than blanks and comments: text a controller
/// or a sender that does not stop at the end could run (`W-AFTEREND`). The line is not lexed,
/// so anything that is not a closed `( … )` comment or a `;` comment counts, an unclosed `(`
/// included, and every `(` where the profile reads no comments in parentheses
/// (`paren_comments` off: the controller may run what stands between them).
pub(crate) fn has_code(bytes: &[u8], paren_comments: bool) -> bool {
    let mut i = 0usize;
    loop {
        i = skip_ws(bytes, i);
        match bytes.get(i) {
            None | Some(b';') => return false,
            Some(b'(') if paren_comments => {
                let Some(close) = bytes
                    .get(i..)
                    .and_then(|r| r.iter().position(|&b| b == b')'))
                else {
                    return true;
                };
                i = i.saturating_add(close).saturating_add(1);
            }
            Some(_) => return true,
        }
    }
}

fn skip_ws(bytes: &[u8], mut i: usize) -> usize {
    while bytes.get(i).is_some_and(|&b| is_ws(b)) {
        i += 1;
    }
    i
}

/// Lexes one non-blank, non-`%` line.
pub(crate) fn lex_line(
    bytes: &[u8],
    line: usize,
    profile: &Profile,
    limits: &Limits,
    sink: &mut Sink,
) -> Result<Block, Diagnostic> {
    let err = |c: &'static str, col: usize, msg: String| Diagnostic::new(c, line, col, msg);
    if bytes.len() > limits.max_line_len {
        return Err(err(
            code::E_LIMIT,
            limits.max_line_len.saturating_add(1),
            format!("line longer than {} bytes", limits.max_line_len),
        ));
    }
    if bytes.len() > profile.line_len_warn {
        sink.push(err(
            code::W_LONGLINE,
            profile.line_len_warn.saturating_add(1),
            format!(
                "line longer than {} characters ({})",
                profile.line_len_warn, profile.id
            ),
        ));
    }
    let mut block = Block {
        line,
        block_delete: false,
        line_number: None,
        words: Vec::new(),
        comments: Vec::new(),
    };
    let mut i = skip_ws(bytes, 0);
    if bytes.get(i) == Some(&b'/') {
        block.block_delete = true;
        sink.push(err(
            code::W_BLOCKDEL,
            i + 1,
            "block delete: the line is executed; the controller's switch decides".to_owned(),
        ));
        i = skip_ws(bytes, i + 1);
    }
    if bytes.get(i).is_some_and(|b| b.eq_ignore_ascii_case(&b'N')) {
        let col = i + 1;
        if !profile.line_numbers {
            return Err(err(
                code::E_UNSUPPORTED,
                col,
                format!("N line numbers are not documented for {}", profile.id),
            ));
        }
        let n = read_number(bytes, i + 1, line, col, profile.strict)?;
        if n.signed {
            return Err(err(code::E_NUM, col, "line number with a sign".to_owned()));
        }
        if n.int_digits > 7 {
            return Err(err(
                code::E_NUM,
                col,
                "line number with more than 7 digits".to_owned(),
            ));
        }
        if n.int_digits > 5 {
            sink.push(err(
                code::W_NDIGITS,
                col,
                "line number with more than 5 digits".to_owned(),
            ));
        }
        block.line_number = Some(n.value);
        i = n.end;
    }
    loop {
        i = skip_ws(bytes, i);
        let Some(&c) = bytes.get(i) else { break };
        let col = i + 1;
        match c {
            b'(' | b')' if !profile.paren_comments => {
                return Err(err(
                    code::E_PAREN,
                    col,
                    format!(
                        "comments in parentheses are not documented for {}: write the comment \
                         after ';'",
                        profile.id
                    ),
                ));
            }
            b'(' => {
                let mut j = i + 1;
                loop {
                    match bytes.get(j) {
                        None => {
                            return Err(err(
                                code::E_PAREN,
                                col,
                                "comment not closed by ')' on its line".to_owned(),
                            ));
                        }
                        Some(b'(') => {
                            return Err(err(
                                code::E_PAREN,
                                j + 1,
                                "'(' inside a comment".to_owned(),
                            ));
                        }
                        Some(b')') => break,
                        Some(_) => j += 1,
                    }
                }
                let text = comment_text(bytes.get(i + 1..j).unwrap_or_default(), line, col)?;
                block.comments.push(Comment {
                    kind: CommentKind::Paren,
                    text,
                    column: col,
                });
                i = j + 1;
            }
            b')' => {
                return Err(err(
                    code::E_PAREN,
                    col,
                    "')' without an opening '('".to_owned(),
                ));
            }
            b';' => {
                let text = comment_text(bytes.get(i + 1..).unwrap_or_default(), line, col)?;
                block.comments.push(Comment {
                    kind: CommentKind::Semicolon,
                    text,
                    column: col,
                });
                break;
            }
            b'#' | b'[' | b']' | b'*' => {
                return Err(err(
                    code::E_CONSTRUCT,
                    col,
                    format!(
                        "'{}': expressions, parameters and checksums are not supported",
                        c as char
                    ),
                ));
            }
            _ if c.is_ascii_lowercase() && !profile.lowercase => {
                return Err(err(
                    code::E_WORD,
                    col,
                    format!(
                        "lowercase '{}': {} reads G-code in uppercase only",
                        c as char, profile.id
                    ),
                ));
            }
            _ if c.is_ascii_alphabetic() => {
                let letter = c.to_ascii_uppercase();
                match letter {
                    b'O' => {
                        return Err(err(
                            code::E_CONSTRUCT,
                            col,
                            "O-words (subroutines) are not supported".to_owned(),
                        ));
                    }
                    b'N' => {
                        return Err(err(
                            code::E_WORD,
                            col,
                            "N must come first on the line (after '/')".to_owned(),
                        ));
                    }
                    b'A' | b'B' | b'C' | b'D' | b'F' | b'G' | b'H' | b'I' | b'J' | b'K' | b'L'
                    | b'M' | b'P' | b'Q' | b'R' | b'S' | b'T' | b'X' | b'Y' | b'Z' | b'U'
                    | b'V' | b'W' => {}
                    _ => {
                        return Err(err(
                            code::E_WORD,
                            col,
                            format!("unknown word letter '{}'", letter as char),
                        ));
                    }
                }
                let n = read_number(bytes, i + 1, line, col, profile.strict)?;
                block.words.push(Word {
                    letter,
                    value: n.value,
                    column: col,
                });
                i = n.end;
            }
            _ if !c.is_ascii() => {
                return Err(err(
                    code::E_WORD,
                    col,
                    "non-ASCII byte outside a comment".to_owned(),
                ));
            }
            _ => {
                return Err(err(
                    code::E_WORD,
                    col,
                    format!("unexpected character {:?}", c as char),
                ));
            }
        }
    }
    Ok(block)
}

fn comment_text(raw: &[u8], line: usize, col: usize) -> Result<String, Diagnostic> {
    std::str::from_utf8(raw)
        .map(str::to_owned)
        .map_err(|_| Diagnostic::new(code::E_WORD, line, col, "comment is not valid UTF-8"))
}

struct Number {
    value: f64,
    end: usize,
    signed: bool,
    int_digits: usize,
}

/// Reads `[+-]? digits* ('.' digits*)?` with at least one digit, starting at `start` (just after
/// the letter at `col`). Whitespace inside the number is legal in RS274NGC (NIST §3.3) and an
/// error in strict mode.
fn read_number(
    bytes: &[u8],
    start: usize,
    line: usize,
    col: usize,
    strict: bool,
) -> Result<Number, Diagnostic> {
    let err = |c: &'static str, msg: &str| Diagnostic::new(c, line, col, msg);
    let starts_number = |b: Option<&u8>| {
        b.is_some_and(|&b| b.is_ascii_digit() || b == b'.' || b == b'+' || b == b'-')
    };
    let mut i = skip_ws(bytes, start);
    if bytes.get(i).is_some_and(|&b| b == b'#' || b == b'[') {
        return Err(err(
            code::E_CONSTRUCT,
            "expressions and parameters are not supported",
        ));
    }
    if !starts_number(bytes.get(i)) {
        return Err(err(code::E_WORD, "word letter without a value"));
    }
    if strict && i > start {
        return Err(err(code::E_NUM, "whitespace inside a word (strict)"));
    }
    let mut text = String::new();
    let mut signed = false;
    if let Some(&s) = bytes.get(i).filter(|&&b| b == b'+' || b == b'-') {
        text.push(s as char);
        signed = true;
        let j = skip_ws(bytes, i + 1);
        if strict && j > i + 1 {
            return Err(err(code::E_NUM, "whitespace inside a number (strict)"));
        }
        i = j;
    }
    let mut digits = 0usize;
    let mut int_digits = 0usize;
    let mut dot = false;
    loop {
        match bytes.get(i) {
            Some(&d) if d.is_ascii_digit() => {
                text.push(d as char);
                digits += 1;
                if !dot {
                    int_digits += 1;
                }
                i += 1;
            }
            Some(b'.') => {
                if dot {
                    return Err(err(code::E_NUM, "number with two decimal points"));
                }
                dot = true;
                text.push('.');
                i += 1;
            }
            Some(&b) if is_ws(b) => {
                let j = skip_ws(bytes, i);
                if bytes
                    .get(j)
                    .is_some_and(|&b| b.is_ascii_digit() || b == b'.')
                {
                    if strict {
                        return Err(err(code::E_NUM, "whitespace inside a number (strict)"));
                    }
                    i = j;
                } else {
                    break;
                }
            }
            _ => break,
        }
        if text.len() > MAX_NUMBER_LEN {
            return Err(err(code::E_NUM, "number too long"));
        }
    }
    if digits == 0 {
        return Err(err(code::E_NUM, "number without digits"));
    }
    let value: f64 = text
        .parse()
        .map_err(|_| err(code::E_NUM, "malformed number"))?;
    if !value.is_finite() || value.abs() > MAX_ABS {
        return Err(err(code::E_NUM, "number out of range (|x| > 1e9)"));
    }
    Ok(Number {
        value,
        end: i,
        signed,
        int_digits,
    })
}
