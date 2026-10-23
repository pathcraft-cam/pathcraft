//! Triangle mesh, STL, BVH and slicing.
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

mod mesh;
pub mod stl;

pub use mesh::Mesh;
pub use mesh::MeshError;
