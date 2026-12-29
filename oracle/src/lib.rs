//! The oracle: an independent simulator and verifier that judges every G-code program before it
//! may be written (docs/oracle.md, architecture §8). It never generates programs.
//!
//! Design priorities, in order: independent, simple, correct, then fast. The oracle reads the
//! emitted text through `pathcraft-gcode` only, turns joint values into poses with its own
//! forward kinematics ([`fk`]), re-derives the cutter shape itself ([`profile`]), and uses the
//! tool and kinematics crates for their data types alone (`cargo xtask layers` checks a deny-list
//! of their methods).
//!
//! Entry points: [`verify`] for one program and [`verify_sequence`] for a split job (one file per
//! tool, verified as one sequence on one stock model, oracle.md §1). Both return a [`Report`];
//! a program passes only when the report has no `block` finding. Simulation playback reads the
//! stock part-way through a sequence: [`stock_snapshots`] at a set of points in one pass, and
//! [`StockPlayer`] advanced forward on demand.
//!
//! Scope (docs/oracle.md §1–§2c): flat, ball, bull-nose and cone cutters (V-bit, chamfer mill,
//! engraver) and thread mills ([`thread`]); line, arc and helix moves on a table setup (the
//! [`heightmap`]) and on a rotary setup with one part-side rotary joint (the [`tridexel`] stock
//! under the clearance cylinder), at fixed tool axes and along feed moves that turn the joint
//! (`turning`, M7.6: in pieces within a bound, timed in G93 and G94); fixtures, shank and holder;
//! leftover judged against the achievable surface; the radial engagement ([`engagement`]);
//! laser programs ([`laser`]). What it does not simulate (the checks a rotary setup does not
//! judge yet, the burnt track of a turned laser move without a wrapped drawing, M7.22) is an
//! explicit `block` finding
//! (`invalid_input`, `unsupported_axis_mode`), never a silent pass.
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

pub mod achievable;
pub mod arc;
pub mod dexel;
pub mod engagement;
pub mod exact;
pub mod fine;
pub mod fixture;
pub mod fk;
pub mod focus;
pub mod heightmap;
mod hold;
mod holder;
mod input;
pub mod laser;
pub mod laser_rotary;
pub mod par;
mod play;
pub mod profile;
mod ray_judge;
pub mod ray_sweep;
mod reach;
mod report;
mod rotary;
mod scrap;
pub mod solid;
mod targets;
pub mod thread;
pub mod thread_achievable;
pub mod thread_exact;
pub mod thread_region;
mod tilted;
mod tolerances;
pub mod tridexel;
mod turned;
mod turning;
mod verify;

pub use engagement::EngagementAt;
pub use engagement::EngagementReport;
pub use engagement::OpEngagement;
pub use engagement::OpSpan;
pub use fixture::FixtureFrame;
pub use fixture::KeepOut;
pub use focus::FocusInput;
pub use focus::FocusLine;
pub use focus::FocusSurface;
pub use input::AxisLimit;
pub use input::Clearance;
pub use input::Expectations;
pub use input::IgnoreRegion;
pub use input::Limits;
pub use input::ProgramFile;
pub use input::RapidPolicy;
pub use input::RegionShape;
pub use input::Resolution;
pub use input::StockShape;
pub use input::VerifyInput;
pub use laser::LaserInput;
pub use laser::LaserLine;
pub use laser_rotary::Wrap;
pub use play::StockPlayer;
pub use report::FileReport;
pub use report::Finding;
pub use report::Metrics;
pub use report::MoveRecord;
pub use report::PathPoint;
pub use report::Report;
pub use report::Severity;
pub use report::code;
pub use thread_region::RegionRect;
pub use thread_region::RegionStock;
pub use tolerances::Tolerances;
pub use verify::MAX_SNAPSHOT_CELLS;
pub use verify::SnapshotAt;
pub use verify::StockAgreement;
pub use verify::SweepLog;
pub use verify::SweepMove;
pub use verify::first_lines;
pub use verify::prefix_files;
pub use verify::region_snapshots;
pub use verify::stock_agreement;
pub use verify::stock_snapshots;
pub use verify::stock_snapshots_cancellable;
pub use verify::sweep_log;
pub use verify::tri_dexel_snapshots;
pub use verify::verify;
pub use verify::verify_laser;
pub use verify::verify_laser_cancellable;
pub use verify::verify_laser_focus;
pub use verify::verify_laser_focus_cancellable;
pub use verify::verify_laser_wrapped;
pub use verify::verify_laser_wrapped_cancellable;
pub use verify::verify_operations;
pub use verify::verify_sequence;
pub use verify::verify_sequence_cancellable;
pub use verify::verify_sequence_with_profile_work;
pub use verify::verify_sequence_with_stock;
pub use verify::verify_sequence_with_tri_dexel;
pub use verify::verify_threads;
