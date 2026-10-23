//! PathCraft command-line interface, including `pathcraft-cli mcp`.
#![forbid(unsafe_code)]
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::unreachable,
    clippy::todo,
    clippy::unimplemented
)]

use std::process::ExitCode;

fn main() -> ExitCode {
    // Unfinished features return an "unsupported" error (AGENTS.md rule 3).
    eprintln!("pathcraft-cli: unsupported: not implemented yet (work package M0.9)");
    ExitCode::FAILURE
}
