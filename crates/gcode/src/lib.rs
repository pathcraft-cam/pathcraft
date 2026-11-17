//! G-code lexer, parser and modal interpreter (architecture §7, gcode.md §3–6).
//!
//! [`read`] turns G-code text into a stream of canonical [`Event`]s in joint space: X/Y/Z in
//! absolute WCS millimetres and A/B/C in degrees for the rotary axes the machine has. It is the
//! oracle's reader, so it never guesses: anything it cannot interpret exactly is an error with a
//! line and column, and anything whose meaning depends on controller configuration is a warning
//! the oracle can turn into a blocking finding (oracle.md §2, step 1). [`Reader`] is [`read`]
//! one line at a time: lines are read forward only, so the text cut after any line reads
//! exactly as the reader stands there (the oracle's simulation playback relies on it). [`lex`]
//! gives the lexical layer alone (words and comments per block) for tools that need the text
//! structure.
//!
//! Every input is hostile: any bytes give `Ok` or `Err`, never a panic, and every input-sized
//! quantity is capped by [`Limits`].
#![forbid(unsafe_code)]
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::unreachable,
    clippy::todo,
    clippy::unimplemented,
    clippy::indexing_slicing
)]

mod diag;
mod event;
mod interp;
mod lexer;
mod profile;

pub use diag::Diagnostic;
pub use diag::code;
pub use event::Distance;
pub use event::EndKind;
pub use event::Event;
pub use event::EventKind;
pub use event::FeedMode;
pub use event::Joints;
pub use event::Mode;
pub use event::PathControl;
pub use event::Plane;
pub use event::SpindleDir;
pub use event::StopKind;
pub use interp::Program;
pub use interp::Reader;
pub use interp::read;
pub use lexer::Block;
pub use lexer::Comment;
pub use lexer::CommentKind;
pub use lexer::Lexed;
pub use lexer::Word;
pub use lexer::lex;
pub use profile::DEFAULT_MAX_EVENTS;
pub use profile::Limits;
pub use profile::MAX_DEFAULT_EVENT_BYTES;
pub use profile::Machine;
pub use profile::Profile;
pub use profile::Units;

#[cfg(test)]
mod tests;
