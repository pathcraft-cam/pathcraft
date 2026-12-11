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

mod drawing;
pub mod dxf;
pub mod font;
#[cfg(feature = "step")]
pub mod step;
pub mod svg;
pub mod threemf;

pub use drawing::CHAIN_TOL;
pub use drawing::Curve;
pub use drawing::Drawing;
pub use drawing::Warning;
