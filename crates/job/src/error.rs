use std::fmt;

/// Error codes shared by job, machine and tool files (the engine passes them on unchanged).
pub mod code {
    /// The text is not valid JSON for this format (syntax, unknown field, wrong type).
    pub const PARSE: &str = "parse";
    /// The `schema` field names another format or version.
    pub const SCHEMA_VERSION: &str = "schema_version";
    pub const INVALID_VALUE: &str = "invalid_value";
    pub const DUPLICATE_ID: &str = "duplicate_id";
    pub const UNKNOWN_REFERENCE: &str = "unknown_reference";
    /// A multi-axis value this build cannot machine (architecture §12).
    pub const UNSUPPORTED_AXIS_MODE: &str = "unsupported_axis_mode";
    /// A value this build does not implement yet.
    pub const UNSUPPORTED: &str = "unsupported";
    /// A field the operation's kind does not read (D165): it would have no effect.
    pub const IGNORED_FIELD: &str = "ignored_field";
    pub const TOO_LARGE: &str = "too_large";
    /// A `faces` selection counts in another part file than the part's
    /// (`geometry.faces_sha256` differs from `parts[].source.sha256`).
    pub const SELECTION_STALE: &str = "selection_stale";
    /// A command stopped by its cancellation token (`geom::cancel`).
    pub use pathcraft_geom::cancel::CANCELLED;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Location {
    /// RFC 6901 JSON pointer into the file.
    Pointer(String),
    /// 1-based line and column (parse errors).
    Line { line: usize, column: usize },
}

impl fmt::Display for Location {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Location::Pointer(p) if p.is_empty() => write!(f, "/"),
            Location::Pointer(p) => write!(f, "{p}"),
            Location::Line { line, column } => write!(f, "line {line}, column {column}"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DataError {
    pub code: &'static str,
    pub location: Location,
    pub message: String,
}

impl DataError {
    pub fn at(code: &'static str, pointer: impl Into<String>, message: impl Into<String>) -> Self {
        DataError {
            code,
            location: Location::Pointer(pointer.into()),
            message: message.into(),
        }
    }

    pub(crate) fn parse(e: &serde_json::Error) -> Self {
        DataError {
            code: code::PARSE,
            location: Location::Line {
                line: e.line(),
                column: e.column(),
            },
            message: e.to_string(),
        }
    }
}

impl fmt::Display for DataError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} at {}: {}", self.code, self.location, self.message)
    }
}

impl std::error::Error for DataError {}

/// Appends one RFC 6901 reference token to a pointer.
pub(crate) fn ptr(base: &str, token: impl fmt::Display) -> String {
    let t = token.to_string().replace('~', "~0").replace('/', "~1");
    format!("{base}/{t}")
}

/// Largest data file the parsers accept (a cap on input-sized work, AGENTS.md rule 3).
pub const MAX_FILE_BYTES: usize = 16 * 1024 * 1024;

pub(crate) fn check_size(text: &str) -> Result<(), DataError> {
    if text.len() > MAX_FILE_BYTES {
        return Err(DataError::at(
            code::TOO_LARGE,
            "",
            format!(
                "{} bytes; data files are limited to {MAX_FILE_BYTES} bytes",
                text.len()
            ),
        ));
    }
    Ok(())
}

/// Reads the `schema` field, if any, to tell a version mismatch from other parse errors.
pub(crate) fn check_schema(text: &str, expected: &str) -> Result<(), DataError> {
    #[derive(serde::Deserialize)]
    struct Head {
        schema: Option<String>,
    }
    match serde_json::from_str::<Head>(text) {
        Ok(Head { schema: Some(s) }) if s != expected => Err(DataError::at(
            code::SCHEMA_VERSION,
            "/schema",
            format!("this build reads `{expected}`, the file is `{s}`"),
        )),
        Ok(Head { schema: None }) => Err(DataError::at(
            code::SCHEMA_VERSION,
            "/schema",
            format!("missing; expected `{expected}`"),
        )),
        // Correct schema, or a syntax error the full parse reports with its position.
        _ => Ok(()),
    }
}
