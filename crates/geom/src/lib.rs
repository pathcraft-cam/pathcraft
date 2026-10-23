//! Vectors, poses, curves, polygons, offsets and deterministic math (`geom::m`).
//!
//! Lengths are millimetres and angles radians in code (architecture §3). Positions are `Pose`s,
//! a tool tip plus a tool-axis vector, never a bare Z (golden rule 7).
#![forbid(unsafe_code)]
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::unreachable,
    clippy::todo,
    clippy::unimplemented
)]

mod aabb;
mod iso;
pub mod m;
mod vec;

pub use aabb::Aabb3;
pub use iso::Iso3;
pub use iso::Rot3;
pub use vec::Pose;
pub use vec::UnitVec3;
pub use vec::Vec3;
