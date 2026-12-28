//! Serde job model and machine definitions (architecture §3 and §5).
//!
//! Pure data plus validation. Lengths are mm and angles degrees in files. Every file has a
//! versioned `schema` field; unknown fields are errors. Validation reports every problem with a
//! JSON pointer, and multi-axis values that v1 cannot machine return `unsupported_axis_mode`
//! (golden rule 7).
#![forbid(unsafe_code)]
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::unreachable,
    clippy::todo,
    clippy::unimplemented
)]

mod cutter;
mod demo_tools;
mod error;
mod head;
mod ignored;
mod job;
mod library;
mod machine;
mod rename;
pub mod rotary;
pub mod schema;
mod validate;

pub use validate::MAX_JOB_LIBRARIES;
pub use validate::MAX_NAME_CHARS;
pub use validate::MAX_SELECTED_FACES;
pub use validate::OpAt;
pub use validate::stale_selection;

pub use cutter::cutter_problem;
pub use cutter::some_operation_takes;
pub use demo_tools::DEMO_NOTE;
pub use demo_tools::demo_library;
pub use error::DataError;
pub use error::Location;
pub use error::code;
pub use head::Head;
pub use head::ToolRef;
pub use head::head_problem;
pub use ignored::SharedField;
pub use ignored::ignored_message;
pub use job::*;
pub use library::*;
pub use machine::*;
pub use rename::ItemKind;
