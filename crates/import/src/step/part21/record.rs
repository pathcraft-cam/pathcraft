//! The recursive descent over one statement: an entity instance of the DATA section or an
//! entity of the HEADER section, its records and their parameters (see the module documentation
//! of `part21` for the grammar). Spaces separate tokens; the statement has no comments left.

use super::super::Limits;
use super::super::StepError;
use super::EntityInstance;
use super::Name;
use super::Parameter;
use super::Record;
use super::text;
use pathcraft_geom::Cancel;

/// Why a statement was not read.
#[derive(Debug)]
pub(super) enum Fail {
    /// The statement breaks the grammar: it becomes [`super::Unread`].
    Syntax(String),
    /// A limit or a number out of range: the file is not read.
    Fatal(StepError),
}

/// What reading a statement gives: `Err` stops the file, `Ok(Err(reason))` leaves the one
/// statement unread.
type Outcome<T> = Result<Result<T, String>, StepError>;

fn outcome<T>(r: Result<T, Fail>) -> Outcome<T> {
    match r {
        Ok(v) => Ok(Ok(v)),
        Err(Fail::Syntax(m)) => Ok(Err(m)),
        Err(Fail::Fatal(e)) => Err(e),
    }
}

/// Parameters and statements between two checks of the cancellation token.
const CHECK_EVERY: usize = 1 << 16;

/// What reading the statements so far has counted over the file, and the cancellation token
/// it checks.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Tally {
    /// The parameters the file may still hold (of [`Limits::max_parameters`]).
    pub parameters_left: usize,
    /// Strings with a control directive that did not decode (see `text::string`).
    pub lossy_strings: usize,
    cancel: Cancel,
    until_check: usize,
}

impl Tally {
    /// A tally that nothing cancels.
    #[cfg(test)]
    pub(super) fn new(limits: &Limits) -> Tally {
        Tally::with_cancel(limits, Cancel::never())
    }

    pub(super) fn with_cancel(limits: &Limits, cancel: Cancel) -> Tally {
        Tally {
            parameters_left: limits.max_parameters,
            lossy_strings: 0,
            cancel,
            until_check: 0,
        }
    }

    /// One statement or parameter read: a checkpoint of the token every [`CHECK_EVERY`].
    pub(super) fn tick(&mut self) -> Result<(), StepError> {
        if self.until_check == 0 {
            self.cancel.check().map_err(|_| StepError::Cancelled)?;
            self.until_check = CHECK_EVERY;
        }
        self.until_check = self.until_check.saturating_sub(1);
        Ok(())
    }
}

/// Reads the entity instance `#id=…` (its id already read by `statements::instance_id`).
pub(super) fn instance(
    id: u64,
    text: &str,
    line: usize,
    limits: &Limits,
    tally: &mut Tally,
) -> Outcome<EntityInstance> {
    let mut p = Parser::new(text, line, Some(id), limits, tally);
    outcome(p.instance(id))
}

/// Reads a header entity `KEYWORD(…)`.
pub(super) fn header_entity(
    text: &str,
    line: usize,
    limits: &Limits,
    tally: &mut Tally,
) -> Outcome<Record> {
    let mut p = Parser::new(text, line, None, limits, tally);
    outcome(p.whole(Parser::simple_record))
}

struct Parser<'a> {
    text: &'a str,
    b: &'a [u8],
    pos: usize,
    depth: usize,
    line: usize,
    id: Option<u64>,
    limits: &'a Limits,
    tally: &'a mut Tally,
}

fn upper(c: u8) -> bool {
    c.is_ascii_uppercase() || c == b'_'
}

/// The first characters of a token, for a message.
fn excerpt(s: &str) -> String {
    let mut out: String = s.chars().take(40).collect();
    if out.len() < s.len() {
        out.push('…');
    }
    out
}

impl<'a> Parser<'a> {
    fn new(
        text: &'a str,
        line: usize,
        id: Option<u64>,
        limits: &'a Limits,
        tally: &'a mut Tally,
    ) -> Self {
        Parser {
            text,
            b: text.as_bytes(),
            pos: 0,
            depth: 0,
            line,
            id,
            limits,
            tally,
        }
    }

    fn peek(&self) -> Option<u8> {
        self.b.get(self.pos).copied()
    }

    fn bump(&mut self) {
        self.pos = self.pos.saturating_add(1);
    }

    fn ws(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\t' | b'\r' | b'\n')) {
            self.bump();
        }
    }

    fn syntax<T>(&self, what: &str) -> Result<T, Fail> {
        let near = excerpt(self.text.get(self.pos..).unwrap_or_default());
        let at = if near.is_empty() {
            "at the end".to_owned()
        } else {
            format!("at `{near}`")
        };
        Err(Fail::Syntax(format!("expected {what} {at}")))
    }

    fn expect(&mut self, c: u8, what: &str) -> Result<(), Fail> {
        self.ws();
        if self.peek() == Some(c) {
            self.bump();
            Ok(())
        } else {
            self.syntax(what)
        }
    }

    /// `f`, then nothing but spaces to the end of the statement.
    fn whole<T>(&mut self, f: impl FnOnce(&mut Self) -> Result<T, Fail>) -> Result<T, Fail> {
        let v = f(self)?;
        self.ws();
        if self.peek().is_some() {
            return self.syntax("the end of the statement");
        }
        Ok(v)
    }

    fn instance(&mut self, id: u64) -> Result<EntityInstance, Fail> {
        // `#digits` and `=`, as `instance_id` found them.
        self.ws();
        self.expect(b'#', "`#`")?;
        while self.peek().is_some_and(|c| c.is_ascii_digit()) {
            self.bump();
        }
        self.expect(b'=', "`=`")?;
        self.ws();
        self.whole(|p| {
            if p.peek() == Some(b'(') {
                p.open()?;
                let mut records = Vec::new();
                loop {
                    p.ws();
                    if p.peek() == Some(b')') {
                        break;
                    }
                    if records.len() >= p.limits.max_list_len {
                        return Err(p.too_many("records in a complex instance"));
                    }
                    records.push(p.simple_record()?);
                }
                p.close()?;
                if records.is_empty() {
                    return p.syntax("a record in the complex instance");
                }
                Ok(EntityInstance::Complex { id, records })
            } else {
                Ok(EntityInstance::Simple {
                    id,
                    record: p.simple_record()?,
                })
            }
        })
    }

    fn too_many(&self, what: &'static str) -> Fail {
        Fail::Fatal(StepError::TooLarge {
            what,
            limit: self.limits.max_list_len,
        })
    }

    fn open(&mut self) -> Result<(), Fail> {
        self.expect(b'(', "`(`")?;
        self.depth = self.depth.saturating_add(1);
        if self.depth > self.limits.max_nesting {
            return Err(Fail::Fatal(StepError::TooDeep {
                line: self.line,
                limit: self.limits.max_nesting,
            }));
        }
        Ok(())
    }

    fn close(&mut self) -> Result<(), Fail> {
        self.expect(b')', "`)`")?;
        self.depth = self.depth.saturating_sub(1);
        Ok(())
    }

    /// `KEYWORD` or `!KEYWORD`.
    fn keyword(&mut self) -> Result<String, Fail> {
        self.ws();
        let start = self.pos;
        if self.peek() == Some(b'!') {
            self.bump();
        }
        if !self.peek().is_some_and(upper) {
            return self.syntax("a keyword");
        }
        while self.peek().is_some_and(|c| upper(c) || c.is_ascii_digit()) {
            self.bump();
        }
        Ok(self
            .text
            .get(start..self.pos)
            .unwrap_or_default()
            .to_owned())
    }

    /// `KEYWORD(parameters)`.
    fn simple_record(&mut self) -> Result<Record, Fail> {
        let name = self.keyword()?;
        let args = self.list()?;
        Ok(Record { name, args })
    }

    /// `(parameter, …)`, possibly empty.
    fn list(&mut self) -> Result<Vec<Parameter>, Fail> {
        self.open()?;
        let mut out = Vec::new();
        self.ws();
        if self.peek() == Some(b')') {
            self.close()?;
            return Ok(out);
        }
        loop {
            if out.len() >= self.limits.max_list_len {
                return Err(self.too_many("parameters in a list"));
            }
            out.push(self.parameter()?);
            self.ws();
            match self.peek() {
                Some(b',') => self.bump(),
                Some(b')') => break,
                _ => return self.syntax("`,` or `)`"),
            }
        }
        self.close()?;
        Ok(out)
    }

    fn parameter(&mut self) -> Result<Parameter, Fail> {
        self.tally.tick().map_err(Fail::Fatal)?;
        if self.tally.parameters_left == 0 {
            return Err(Fail::Fatal(StepError::TooLarge {
                what: "parameters",
                limit: self.limits.max_parameters,
            }));
        }
        self.tally.parameters_left = self.tally.parameters_left.saturating_sub(1);
        self.ws();
        let Some(c) = self.peek() else {
            return self.syntax("a parameter");
        };
        Ok(match c {
            b'$' => {
                self.bump();
                Parameter::Unset
            }
            b'*' => {
                self.bump();
                Parameter::Derived
            }
            b'#' | b'@' => Parameter::Ref(self.name()?),
            b'\'' => {
                let s = text::string(self.text, self.pos, self.limits.max_string_len)?;
                self.pos = s.end;
                if s.lossy {
                    self.tally.lossy_strings = self.tally.lossy_strings.saturating_add(1);
                }
                Parameter::String(s.text)
            }
            b'"' => {
                let (bits, end) = text::binary(self.b, self.pos, self.limits.max_string_len)?;
                self.pos = end;
                Parameter::Binary(bits)
            }
            b'.' => {
                self.bump();
                let start = self.pos;
                if !self.peek().is_some_and(upper) {
                    return self.syntax("an enumeration");
                }
                while self.peek().is_some_and(|c| upper(c) || c.is_ascii_digit()) {
                    self.bump();
                }
                let e = self
                    .text
                    .get(start..self.pos)
                    .unwrap_or_default()
                    .to_owned();
                if self.peek() != Some(b'.') {
                    return self.syntax("the `.` that ends an enumeration");
                }
                self.bump();
                Parameter::Enumeration(e)
            }
            b'(' => Parameter::List(self.list()?),
            b'+' | b'-' | b'0'..=b'9' => self.number()?,
            c if upper(c) || c == b'!' => {
                let keyword = self.keyword()?;
                self.open()?;
                let parameter = Box::new(self.parameter()?);
                self.close()?;
                Parameter::Typed { keyword, parameter }
            }
            _ => return self.syntax("a parameter"),
        })
    }

    /// `#n`, `@n`, `#NAME` or `@NAME`.
    fn name(&mut self) -> Result<Name, Fail> {
        let value = self.peek() == Some(b'@');
        self.bump();
        let start = self.pos;
        if self.peek().is_some_and(|c| c.is_ascii_digit()) {
            while self.peek().is_some_and(|c| c.is_ascii_digit()) {
                self.bump();
            }
            let digits = self.text.get(start..self.pos).unwrap_or_default();
            let n: u64 = digits.parse().map_err(|_| {
                self.out_of_range(format!(
                    "the instance name #{} is beyond 64 bits",
                    excerpt(digits)
                ))
            })?;
            return Ok(if value {
                Name::Value(n)
            } else {
                Name::Entity(n)
            });
        }
        if !self.peek().is_some_and(upper) {
            return self.syntax("an instance name");
        }
        while self.peek().is_some_and(|c| upper(c) || c.is_ascii_digit()) {
            self.bump();
        }
        let s = self
            .text
            .get(start..self.pos)
            .unwrap_or_default()
            .to_owned();
        Ok(if value {
            Name::ConstantValue(s)
        } else {
            Name::ConstantEntity(s)
        })
    }

    fn out_of_range(&self, message: String) -> Fail {
        Fail::Fatal(StepError::Malformed {
            id: self.id,
            message: format!("line {}: {message}", self.line),
        })
    }

    /// An integer `[sign] digits` or a real `[sign] digits . [digits] [E [sign] digits]`.
    fn number(&mut self) -> Result<Parameter, Fail> {
        let start = self.pos;
        let digits = |p: &mut Self| {
            let s = p.pos;
            while p.peek().is_some_and(|c| c.is_ascii_digit()) {
                p.bump();
            }
            p.pos > s
        };
        if matches!(self.peek(), Some(b'+' | b'-')) {
            self.bump();
        }
        if !digits(self) {
            return self.syntax("a digit");
        }
        if self.peek() != Some(b'.') {
            let t = self.text.get(start..self.pos).unwrap_or_default();
            return t.parse::<i64>().map(Parameter::Integer).map_err(|_| {
                self.out_of_range(format!("the integer {} is beyond 64 bits", excerpt(t)))
            });
        }
        self.bump();
        digits(self);
        if self.peek() == Some(b'E') {
            self.bump();
            if matches!(self.peek(), Some(b'+' | b'-')) {
                self.bump();
            }
            if !digits(self) {
                return self.syntax("the digits of an exponent");
            }
        }
        let t = self.text.get(start..self.pos).unwrap_or_default();
        match t.parse::<f64>() {
            Ok(x) if x.is_finite() => Ok(Parameter::Real(x)),
            _ => Err(self.out_of_range(format!(
                "the real {} is beyond the range of a 64-bit float",
                excerpt(t)
            ))),
        }
    }
}
