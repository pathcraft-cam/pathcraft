//! Nesting: part outlines packed onto one sheet (M5; the `job.nest` command of
//! `pathcraft-engine`).
//!
//! Three steps, each in a module of its own:
//!
//! 1. [`shape`]: a part's outline (`pathcraft_strategy::outline`, grown by half the separation)
//!    as one simple polygon that holds it, for the packer; several regions are joined by thin
//!    bridges ([`bridge`]).
//! 2. [`pack`] (the `nest` feature): the polygons placed on the sheet, a rectangle with holes
//!    (clamps, keep-outs, flaws), by sparrow's placement search (Gardeyn and Vanden Berghe, "An
//!    open-source heuristic for the 2D irregular strip packing problem", arXiv:2509.13329, §4,
//!    Algorithm 6) on the jagua-rs collision detection engine, both used unmodified
//!    (ATTRIBUTION.md, "Nesting"). The search is seeded by the caller and bounded by a count of
//!    attempts, never by the clock.
//! 3. [`check`]: the placements checked with PathCraft's own `f64` geometry against the parts'
//!    true outlines, whatever the packer's `f32` arithmetic did: every part on the sheet, clear
//!    of the holes, and no two parts closer than the separation. Placements that fail are never
//!    stored; the engine runs the same check on placements stored by hand (`job.run`).
//!
//! The placements are a command's result stored in the job, so G-code never depends on the
//! search (architecture §10).
#![forbid(unsafe_code)]
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::unreachable,
    clippy::todo,
    clippy::unimplemented
)]

pub mod bridge;
pub mod check;
#[cfg(feature = "nest")]
pub mod pack;
pub mod shape;

#[cfg(test)]
#[cfg(feature = "nest")]
mod smoke_tests;

use pathcraft_geom::Vec2;

/// The most items (instances) one packing places: a setup's most instances
/// (`pathcraft_job::MAX_INSTANCES`).
pub const MAX_ITEMS: usize = 4096;
/// The most vertices of one item's polygon; jagua-rs checks a polygon for self-intersection
/// pair by pair, so this bounds the work quadratically.
pub const MAX_VERTICES: usize = 4096;
/// The most holes of a sheet.
pub const MAX_HOLES: usize = 4096;
/// The most rotations one item may take.
pub const MAX_ROTATIONS: usize = 360;
/// The largest coordinate (mm) of a sheet or a polygon, from the job frame's origin: 100 m. The
/// packer works in `f32`, where 100 m keeps a resolution of about 4 µm.
pub const MAX_COORD: f64 = 100_000.0;
/// The most attempts one packing may make.
pub const MAX_ATTEMPTS: u32 = 1000;

/// Why a packing or a check could not be done.
#[derive(Debug, Clone, PartialEq)]
pub enum NestError {
    /// An input is not valid (not finite, too small, empty); `item` names the item at fault.
    Invalid {
        item: Option<usize>,
        message: String,
    },
    /// An input is above a limit of this module.
    TooLarge {
        item: Option<usize>,
        message: String,
    },
    /// The command's cancellation token was set.
    Cancelled,
}

impl std::fmt::Display for NestError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            NestError::Invalid { message, .. } | NestError::TooLarge { message, .. } => {
                f.write_str(message)
            }
            NestError::Cancelled => f.write_str("cancelled"),
        }
    }
}

impl std::error::Error for NestError {}

/// An axis-aligned rectangle of the sheet (mm, job frame).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub min: Vec2,
    pub max: Vec2,
}

impl Rect {
    /// The rectangle grown by `d` on every side.
    pub fn grown(&self, d: f64) -> Rect {
        Rect {
            min: self.min - Vec2::new(d, d),
            max: self.max + Vec2::new(d, d),
        }
    }

    /// Finite, with `min` below `max` in X and Y.
    pub fn is_valid(&self) -> bool {
        self.min.is_finite()
            && self.max.is_finite()
            && self.min.x < self.max.x
            && self.min.y < self.max.y
    }

    /// The common part with `o`, if it has an area.
    pub fn intersection(&self, o: &Rect) -> Option<Rect> {
        let r = Rect {
            min: self.min.max(o.min),
            max: self.max.min(o.max),
        };
        r.is_valid().then_some(r)
    }
}

/// Where an item lies: turned by `angle_deg` (degrees, counter-clockwise) about the job frame's
/// origin, then moved by `offset` (mm), as a job's `placement` about +Z.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Placement {
    pub angle_deg: f64,
    pub offset: Vec2,
}

impl Placement {
    /// `p` moved by the placement.
    pub fn apply(&self, p: Vec2) -> Vec2 {
        let (s, c) = pathcraft_geom::m::sin_cos_deg(self.angle_deg);
        Vec2::new(c * p.x - s * p.y, s * p.x + c * p.y) + self.offset
    }
}

/// The room (mm) the packer keeps beyond the separation, on each side of a part: it covers the
/// packer's `f32` coordinates and turns (about 1e-7 of a coordinate), and jagua-rs dropping
/// vertices closer than 1e-5 of a polygon's diameter to their neighbour, so its placements pass
/// [`check`] with the exact separation. `half_diagonal` is half the sheet's diagonal (the packer
/// works from the sheet's centre) and `diameter` the largest part's, both in mm.
pub fn margin(half_diagonal: f64, diameter: f64) -> f64 {
    0.002 + 2e-5 * diameter.max(0.0) + 4e-6 * half_diagonal.max(0.0)
}
