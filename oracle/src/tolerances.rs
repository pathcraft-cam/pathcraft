//! The owner's tolerances (docs/oracle.md §3), read from `oracle/tolerances.json`, which is
//! compiled in so the values cannot drift between builds.

use serde::Deserialize;

const TOLERANCES_JSON: &str = include_str!("../tolerances.json");

/// The values of `oracle/tolerances.json`. Field names are those of the file.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Tolerances {
    pub schema: String,
    pub note: String,
    /// Heightmap cell size (mm), corpus and default verify.
    pub cell_mm: f64,
    /// Largest number of heightmap cells; above it the cell coarsens.
    pub cell_cap: u64,
    /// The coarser cells tried in order when the cap is exceeded (mm).
    pub cell_coarsening_mm: Vec<f64>,
    /// Cell size for V-bit and engraver moves (M3/M5).
    pub cell_vbit_engraver_mm: f64,
    /// Accuracy of the per-cell search for non-flat cutters (mm).
    pub sweep_search_mm: f64,
    /// Arc chordal error in the simulator, as a fraction of the cell (M1).
    pub arc_chord_cell_fraction: f64,
    pub gouge_mm: f64,
    pub leftover_mm: f64,
    pub scallop_max_default_mm: f64,
    /// Removed cells a rapid may cause.
    pub rapid_contact_cells: u64,
    /// How far above the simulated stock a vertical G0 descent must stop (mm).
    pub rapid_standoff_mm: f64,
    /// The smallest clearance a keep-down rapid policy may state (mm, M2h.15): a rapid under
    /// `RapidPolicy::KeepDown { clearance }` keeps its stated clearance from the stock, and a
    /// clearance below this is `rapid_clearance` (oracle.md §2 step 3, §3).
    pub rapid_keep_down_min_mm: f64,
    /// Height differences below this (mm) are noise, not contact: half the post resolution,
    /// far above the f32 rounding of stock heights (rapid checks, issue #12).
    pub height_noise_mm: f64,
    /// Relative tolerance of feed limits after unit conversion.
    pub feed_relative: f64,
    pub ramp_angle_deg: f64,
    /// How far above an operation's engagement target its largest measured engagement may be
    /// before `engagement_over_target` is reported (degrees; D71).
    pub engagement_over_target_deg: f64,
    pub rpm: f64,
    pub envelope_mm: f64,
    pub post_arc_radius_mm: f64,
    pub post_arc_max_sweep_deg: f64,
    /// Analytic volume tests: largest relative error (besides the boundary-cell bound).
    pub volume_relative_max: f64,
    pub scallop_abs_mm: f64,
    pub hole_centroid_cells: f64,
    /// Laser programs (oracle.md §2b, §3): how far the centre of a burning move may stray from
    /// the drawing (mm). Proposed in M5.11, open for the owner.
    pub laser_track_mm: f64,
    /// Largest number of rays of the tri-dexel stock, all three directions together; above it
    /// the cell coarsens along `cell_coarsening_mm` (oracle.md §3, D91).
    pub tridexel_rays_max: u64,
    /// Cell of the thread region's tri-dexel tiles (oracle.md §2c, §3; D89, D91).
    pub cell_thread_mm: f64,
    /// Largest number of material intervals on one dexel; more is an `unsupported` finding,
    /// never a truncation (oracle.md §3, D91).
    pub dexel_intervals_max: u32,
    /// Closed curves of a drawing closer than this touch (mm): under `geometry.overlaps`
    /// `join` they are joined, their gap closed (oracle.md §3, D97).
    pub curve_touch_mm: f64,
}

impl Tolerances {
    /// The compiled-in owner values. The file is part of the crate, so a parse failure is a
    /// build-time mistake; it is still returned as an error rather than a panic.
    pub fn owner() -> Result<Tolerances, String> {
        serde_json::from_str(TOLERANCES_JSON)
            .map_err(|e| format!("oracle/tolerances.json is invalid: {e}"))
    }
}
