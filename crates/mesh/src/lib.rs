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
pub mod cylinder;
pub mod dropcutter;
pub mod hull;
pub mod lay;
mod mesh;
pub mod planar;
pub mod stl;

pub use bvh::Bvh;
pub use bvh::RayHit;
pub use dropcutter::Above;
pub use dropcutter::Contact;
pub use dropcutter::ContactKind;
pub use dropcutter::DropCutter;
pub use dropcutter::DropError;
pub use mesh::Mesh;
pub use mesh::MeshError;
