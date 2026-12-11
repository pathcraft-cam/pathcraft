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
mod arrange;
mod boolean;
pub mod cancel;
mod clearance;
mod curve;
mod isect;
mod iso;
pub mod m;
mod medial;
mod offset;
mod predicates;
mod triangulate;
mod vec;
mod vec2;

pub use aabb::Aabb3;
pub use arrange::ArrangeError;
pub use arrange::Arrangement;
pub use arrange::Edge;
pub use arrange::Face;
pub use arrange::arrange;
pub use arrange::arrange_cancellable;
pub use boolean::difference;
pub use cancel::Cancel;
pub use cancel::Cancelled;
pub use clearance::ClearanceError;
pub use clearance::ClearanceSurface;
pub use curve::ArcGeom;
pub use curve::GeomError;
pub use curve::MIN_SEGMENT;
pub use curve::Polyline;
pub use curve::Region;
pub use curve::Segment;
pub use curve::Side;
pub use curve::Vertex;
pub use isect::POINT_EPS;
pub use iso::Iso3;
pub use iso::Rot3;
pub use medial::MIN_SPACING as MEDIAL_MIN_SPACING;
pub use medial::MedialAxis;
pub use medial::MedialAxisError;
pub use medial::MedialEdge;
pub use medial::MedialLimits;
pub use medial::MedialNode;
pub use medial::MedialNodeKind;
pub use medial::MedialOptions;
pub use medial::MedialPoint;
pub use medial::UnresolvedCause;
pub use medial::medial_axis;
pub use medial::medial_axis_cancellable;
pub use offset::LoopCrossing;
pub use offset::LoopCrossings;
pub use offset::MAX_CROSSINGS;
pub use offset::OffsetLimits;
pub use offset::loop_crossings;
pub use offset::offset_loops;
pub use offset::offset_regions;
pub use offset::regions_from_loops;
pub use triangulate::triangulate;
pub use vec::Pose;
pub use vec::UnitVec3;
pub use vec::Vec3;
pub use vec2::Aabb2;
pub use vec2::Vec2;
