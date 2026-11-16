//! DXF, SVG, 3MF and STEP import (bytes in).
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

// The STEP reader catches its parser's panics, which wasm cannot (architecture §3, §11).
#[cfg(all(feature = "step", target_arch = "wasm32"))]
compile_error!("the `step` feature is native-only (architecture §11)");

mod drawing;
pub mod dxf;
#[cfg(feature = "step")]
pub mod step;
pub mod svg;
pub mod threemf;

pub use drawing::CHAIN_TOL;
pub use drawing::Curve;
pub use drawing::Drawing;
pub use drawing::Warning;
