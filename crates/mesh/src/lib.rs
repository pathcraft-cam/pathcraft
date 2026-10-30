//! Triangle mesh, STL, the BVH and the drop-cutter.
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

pub mod bvh;
mod mesh;
pub mod stl;

pub use bvh::Bvh;
pub use mesh::Mesh;
pub use mesh::MeshError;
