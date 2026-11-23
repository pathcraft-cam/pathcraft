//! Nesting: part outlines packed onto a sheet (M5).
//!
//! The search is sparrow's (Gardeyn and Vanden Berghe, "An open-source heuristic for the 2D
//! irregular strip packing problem", arXiv:2509.13329) on the jagua-rs collision detection
//! engine, both used unmodified behind the `nest` feature (ATTRIBUTION.md, "Nesting"). That
//! section records the audit M5.19's `job.nest` builds on: the search is seeded by the caller,
//! bounded by a deterministic budget instead of the wall clock, and its placements are stored in
//! the job, so G-code never depends on the search (architecture §10).
//!
//! The crate holds no API yet; `smoke_tests` packs two rectangles from a fixed seed.
#![forbid(unsafe_code)]
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::unreachable,
    clippy::todo,
    clippy::unimplemented
)]

#[cfg(test)]
#[cfg(feature = "nest")]
mod smoke_tests;
