//! The oracle's plain inputs (docs/oracle.md §1). There is no `Job` type here: the engine or the
//! CLI converts job data into these, so the oracle cannot share the job model's bugs.

use crate::fixture::KeepOut;
use crate::tolerances::Tolerances;
use pathcraft_gcode::Profile;
use pathcraft_geom::UnitVec3;
use pathcraft_geom::Vec3;
use pathcraft_kin::Chain;
use pathcraft_mesh::Mesh;
use pathcraft_tool::Tool;
use std::collections::BTreeMap;

/// Everything the oracle needs besides the program text.
#[derive(Debug, Clone)]
pub struct VerifyInput {
    /// The part, in the WCS: exactly the mesh the job used.
    pub part: Mesh,
    /// The stock, in the WCS.
    pub stock: StockShape,
    /// The target controller's parser profile; the oracle always reads it strictly.
    pub dialect: Profile,
    /// Tools by T number (data only).
    pub tools: BTreeMap<u32, Tool>,
    /// The machine's kinematic chain (data only; the oracle has its own forward kinematics).
    pub kinematics: Chain,
    pub limits: Limits,
    pub expect: Expectations,
    pub resolution: Resolution,
    /// Where the tool tip is when a program starts, in the WCS (mm). Rotary axes start at 0.
    /// The text cannot say where the tool is before its first move.
    pub start: Vec3,
    /// The importer's tessellation tolerance (mm), when known; stated in the report.
    pub tessellation_tol: Option<f64>,
    /// Fixtures (clamps, vice jaws): no tool, shank or holder may touch them.
    pub fixtures: Vec<KeepOut>,
}

/// The stock shape in the WCS.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum StockShape {
    /// An axis-aligned box.
    Box { min: Vec3, max: Vec3 },
    /// A cylinder (rotary stock, M6): `base` is the centre of one end face. Held by the
    /// tri-dexel model of a rotary setup; the heightmap refuses it (`unsupported_axis_mode`).
    Cylinder {
        base: Vec3,
        axis: UnitVec3,
        radius: f64,
        length: f64,
    },
}

/// Machine limits.
#[derive(Debug, Clone, PartialEq)]
pub struct Limits {
    /// Travel and feed per axis, by G-code letter.
    pub axes: Vec<AxisLimit>,
    /// Largest cutting feed at the tool tip (mm/min).
    pub max_cut_feed: f64,
    /// Spindle speed range while the spindle is on (rpm).
    pub rpm_min: f64,
    pub rpm_max: f64,
    /// The WCS origin in machine coordinates (mm), if known. Without it the envelope is checked
    /// as a span only, with a warning.
    pub wcs_origin: Option<Vec3>,
}

/// One machine axis: travel in machine coordinates (mm for X/Y/Z, degrees for A/B/C; `None` for
/// no limit, such as a continuous rotary) and its largest feed (mm/min or deg/min).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AxisLimit {
    pub name: char,
    pub min: Option<f64>,
    pub max: Option<f64>,
    pub max_feed: f64,
}

/// What the result should look like.
#[derive(Debug, Clone, PartialEq)]
pub struct Expectations {
    /// Radial stock to leave on the part (mm).
    pub allowance_xy: f64,
    /// Axial stock to leave on the part (mm).
    pub allowance_z: f64,
    /// Declared scallop height (mm); see [`Tolerances::scallop_max_default_mm`].
    pub scallop_max: f64,
    /// The clearance surface rapids across the work must stay on or outside.
    pub clearance: Clearance,
    pub rapid_policy: RapidPolicy,
    /// Regions whose leftover the job declares acceptable; reported as metrics, never hidden.
    pub ignore_regions: Vec<IgnoreRegion>,
    /// The face of each of `part`'s triangles (M6.8): a rotary setup's coverage and leftover
    /// are reported per face (oracle.md §2 step 4, "On the tri-dexel rays"). `None`: the part is
    /// one face.
    pub faces: Option<Vec<u32>>,
    /// The part's triangles the program is to finish, as a mask over `part`'s triangles
    /// (`true`: target), from the faces the job selects (M2h.13, oracle.md §2 step 4;
    /// `pathcraft_reference::faces::target_triangles`). Leftover whose nearest part point lies
    /// on another triangle is `unselected_leftover`, a metric; every safety check, the gouge
    /// included, stays on the whole part. `None`: the whole part is the target.
    pub target_triangles: Option<Vec<bool>>,
}

/// The clearance surface (architecture §12).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Clearance {
    /// `z ≥ z` in the WCS.
    Plane { z: f64 },
    /// `r ≥ radius` around a line (rotary work, M6): the line of the chain's one part-side
    /// rotary joint (architecture §12.1).
    Cylinder {
        point: Vec3,
        axis: UnitVec3,
        radius: f64,
        /// The caller's statement that the rotary unit's body (D44: its housing and tailstock)
        /// is among the machine-frame `fixtures`, or that the unit has none. A fail-closed
        /// guard: the oracle cannot check the statement, only refuse without it. Without it the
        /// oracle cannot tell a unit without a body from one whose body did not reach it, so it
        /// verifies no rotary setup (`unsupported_axis_mode`). The engine sets it beside the code
        /// that adds the body, with an end-to-end test (`engine::indexed_tests`).
        unit_body_in_fixtures: bool,
    },
}

/// How rapids may travel (oracle.md §3, "Rapid clearance").
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum RapidPolicy {
    /// Rapids across the work stay on or outside the clearance surface.
    Retract,
    /// Keep-down rapids (M2h.15): rapids may travel below the clearance plane, held to the
    /// stated clearance from the stock (oracle.md §2 step 3); `unsupported_axis_mode` under the
    /// clearance cylinder.
    KeepDown { clearance: f64 },
}

/// A region whose leftover the job declares intended, such as a profile's holding tab
/// (docs/oracle.md §2, step 4). Leftover inside `shape` up to `top` (plus the usual
/// `scallop_max + tol.leftover`) is reported as `ignored_leftover` with its area and counts as
/// covered; leftover outside it, or higher than `top`, is judged as everywhere else. The region
/// is exactly what the job declares: the oracle adds no margin.
#[derive(Debug, Clone, PartialEq)]
pub struct IgnoreRegion {
    pub shape: RegionShape,
    /// The highest final stock the region excuses (WCS z, mm); `None`: any height.
    pub top: Option<f64>,
}

/// The footprint of an [`IgnoreRegion`] in the WCS XY plane (mm).
#[derive(Debug, Clone, PartialEq)]
pub enum RegionShape {
    /// A polygon, closed implicitly, inside by the even-odd rule.
    Polygon(Vec<[f64; 2]>),
    /// A profile tab, exactly: the points within `radius` of the tool-centre path `span` (the
    /// slot over the tab) that lie farther than `radius` from both its ends (the tool cuts the
    /// discs there, at the ends of the stretches beside the tab).
    Tab { span: Vec<[f64; 2]>, radius: f64 },
    /// A triangular profile tab (D149, D150; docs/oracle.md §2 step 4d): the footprint of a
    /// [`RegionShape::Tab`], and inside it the material a flat end mill of `radius` leaves with
    /// its tip on a triangle over `span`, from `base` (WCS z, mm) at both ends to the region's
    /// `top` at the middle of the span's length ([`IgnoreRegion::tab_surface`]). The region
    /// needs a `top` above `base`. Leftover is excused up to `top`, as at a `Tab`; stock the
    /// program cuts more than `tol.gouge` below the triangle's material is a `gouge`.
    TriangleTab {
        span: Vec<[f64; 2]>,
        radius: f64,
        base: f64,
    },
}

impl IgnoreRegion {
    /// An axis-aligned rectangle up to `top`.
    pub fn rect(min_x: f64, min_y: f64, max_x: f64, max_y: f64, top: Option<f64>) -> Self {
        IgnoreRegion {
            shape: RegionShape::Polygon(vec![
                [min_x, min_y],
                [max_x, min_y],
                [max_x, max_y],
                [min_x, max_y],
            ]),
            top,
        }
    }

    /// Whether `(x, y)` lies inside the footprint (points on its boundary may go either way).
    pub fn contains(&self, x: f64, y: f64) -> bool {
        match &self.shape {
            RegionShape::Polygon(outline) => {
                let n = outline.len();
                let mut inside = false;
                for i in 0..n {
                    let (Some(a), Some(b)) = (outline.get(i), outline.get((i + 1) % n)) else {
                        continue;
                    };
                    if (a[1] > y) != (b[1] > y) {
                        let xc = a[0] + (y - a[1]) / (b[1] - a[1]) * (b[0] - a[0]);
                        if xc > x {
                            inside = !inside;
                        }
                    }
                }
                inside
            }
            RegionShape::Tab { span, radius } | RegionShape::TriangleTab { span, radius, .. } => {
                let r2 = radius * radius;
                let d2 = |q: &[f64; 2]| (x - q[0]) * (x - q[0]) + (y - q[1]) * (y - q[1]);
                let (Some(first), Some(last)) = (span.first(), span.last()) else {
                    return false;
                };
                if d2(first) <= r2 || d2(last) <= r2 {
                    return false;
                }
                span.windows(2).any(|w| match w {
                    [a, b] => segment_d2([x, y], *a, *b) <= r2,
                    _ => false,
                })
            }
        }
    }

    /// A profile tab's tool-centre span and tool radius (either tab shape).
    pub(crate) fn tab(&self) -> Option<(&[[f64; 2]], f64)> {
        match &self.shape {
            RegionShape::Tab { span, radius } | RegionShape::TriangleTab { span, radius, .. } => {
                Some((span, *radius))
            }
            RegionShape::Polygon(_) => None,
        }
    }

    /// A triangular tab's bottom (`base`) and top; `None` for every other region.
    pub(crate) fn triangle(&self) -> Option<(f64, f64)> {
        match (&self.shape, self.top) {
            (RegionShape::TriangleTab { base, .. }, Some(top)) => Some((*base, top)),
            _ => None,
        }
    }

    /// The top of a triangular tab's material at `(x, y)` (WCS z, mm): what a flat end mill
    /// leaves with its tip on the triangle over the span. The tool at a point of the span cuts
    /// every point within its radius down to the triangle's height there, so the material at
    /// `(x, y)` stands at the lowest height of the triangle over the stretches of the span
    /// within the radius; the triangle's height is piecewise linear along the span with one
    /// peak, so the lowest is at an end of such a stretch. `None` for a region that is not a
    /// well-formed triangular tab, and outside its footprint ([`IgnoreRegion::contains`]: the
    /// stretches beside the tab cut the discs at its ends down to `base`).
    pub fn tab_surface(&self, x: f64, y: f64) -> Option<f64> {
        if !(self.is_valid() && self.contains(x, y)) {
            return None;
        }
        self.under_triangle(x, y)
    }

    /// A triangular tab's material at `(x, y)` and the lowest final stock there that is still
    /// within `slack` of it: `(surface, floor)`. Stock is within `slack` of the material when
    /// it stands at most `slack` below it, or no lower than the material `slack` nearer the
    /// tool-centre span, where the tool reaches farther along the triangle: the material's
    /// surface then passes within `slack` of the stock's top, across the span. At the slot's
    /// edge the material falls off steeply towards the span, so a tool path a few µm off the
    /// span (an arc's chords) would otherwise read as a cut far below it. `None` as
    /// [`IgnoreRegion::tab_surface`].
    pub(crate) fn tab_floor(&self, x: f64, y: f64, slack: f64) -> Option<(f64, f64)> {
        let surface = self.tab_surface(x, y)?;
        let (span, _) = self.tab()?;
        // The span's point nearest `(x, y)`.
        let mut near = (f64::INFINITY, [x, y]);
        for w in span.windows(2) {
            let [a, b] = w else { continue };
            let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
            let len2 = dx * dx + dy * dy;
            let u = if len2 > 0.0 {
                (((x - a[0]) * dx + (y - a[1]) * dy) / len2).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let q = [a[0] + u * dx, a[1] + u * dy];
            let d2 = (q[0] - x) * (q[0] - x) + (q[1] - y) * (q[1] - y);
            if d2 < near.0 {
                near = (d2, q);
            }
        }
        let d = near.0.sqrt();
        let nearer = if d.is_finite() && d > 0.0 {
            let t = (slack / d).clamp(0.0, 1.0);
            self.under_triangle(x + (near.1[0] - x) * t, y + (near.1[1] - y) * t)
        } else {
            None
        };
        let floor = (surface - slack).min(nearer.unwrap_or(surface));
        Some((surface, floor))
    }

    /// The triangle's lowest height over the stretches of the span within the tool's radius of
    /// `(x, y)`; `None` when the span is nowhere that near, and for any other region.
    fn under_triangle(&self, x: f64, y: f64) -> Option<f64> {
        let (RegionShape::TriangleTab { span, radius, base }, Some(top)) = (&self.shape, self.top)
        else {
            return None;
        };
        let total: f64 = span
            .windows(2)
            .map(|w| match w {
                [a, b] => {
                    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
                    (dx * dx + dy * dy).sqrt()
                }
                _ => 0.0,
            })
            .sum();
        if !(total.is_finite() && total > 0.0) {
            return None;
        }
        // The triangle's height above `base` at length `s` along the span, as a share of its
        // height: 0 at both ends, 1 at the middle.
        let share = |s: f64| (1.0 - (2.0 * s / total - 1.0).abs()).clamp(0.0, 1.0);
        let r2 = radius * radius;
        let mut low = f64::INFINITY;
        let mut s0 = 0.0;
        for w in span.windows(2) {
            let [a, b] = w else { continue };
            let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
            let len2 = dx * dx + dy * dy;
            let len = len2.sqrt();
            if len > 0.0 {
                // |a + u (b − a) − p|² ≤ r²: the stretch u0..=u1 of the piece within the radius.
                let (px, py) = (a[0] - x, a[1] - y);
                let half_b = px * dx + py * dy;
                let disc = half_b * half_b - len2 * (px * px + py * py - r2);
                if disc >= 0.0 {
                    let root = disc.sqrt();
                    let u0 = ((-half_b - root) / len2).max(0.0);
                    let u1 = ((-half_b + root) / len2).min(1.0);
                    if u0 <= u1 {
                        low = low.min(share(s0 + u0 * len)).min(share(s0 + u1 * len));
                    }
                }
            }
            s0 += len;
        }
        low.is_finite().then(|| base + (top - base) * low)
    }

    /// Whether the region excuses final stock at height `h` at `(x, y)`, with `slack` the
    /// leftover allowance (`scallop_max + tol.leftover`).
    pub fn excuses(&self, x: f64, y: f64, h: f64, slack: f64) -> bool {
        self.top.is_none_or(|t| h <= t + slack) && self.contains(x, y)
    }

    /// The points that define the footprint.
    pub(crate) fn points(&self) -> &[[f64; 2]] {
        match &self.shape {
            RegionShape::Polygon(p) => p,
            RegionShape::Tab { span, .. } | RegionShape::TriangleTab { span, .. } => span,
        }
    }

    /// Whether the footprint is well formed: finite points (at least 3 for a polygon, 2 for a
    /// tab), a finite positive tab radius, a finite top; a triangular tab also a finite base
    /// below its top.
    pub(crate) fn is_valid(&self) -> bool {
        let fin = |v: &f64| v.is_finite();
        let pts = self.points().iter().flatten().all(fin);
        let shape = match &self.shape {
            RegionShape::Polygon(p) => p.len() >= 3,
            RegionShape::Tab { span, radius } => span.len() >= 2 && fin(radius) && *radius > 0.0,
            RegionShape::TriangleTab { span, radius, base } => {
                span.len() >= 2
                    && fin(radius)
                    && *radius > 0.0
                    && fin(base)
                    && self.top.is_some_and(|t| *base < t)
            }
        };
        pts && shape && self.top.is_none_or(|t| t.is_finite())
    }
}

/// Squared distance from `p` to the segment `a b`.
pub(crate) fn segment_d2(p: [f64; 2], a: [f64; 2], b: [f64; 2]) -> f64 {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let len2 = dx * dx + dy * dy;
    let t = if len2 > 0.0 {
        (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / len2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let (qx, qy) = (a[0] + t * dx - p[0], a[1] + t * dy - p[1]);
    qx * qx + qy * qy
}

/// The most footprint points over all ignore regions (AGENTS.md rule 3).
pub const MAX_IGNORE_VERTICES: usize = 1_000_000;

/// Simulator resolution.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Resolution {
    /// Heightmap cell size (mm) before any coarsening by the cell cap.
    pub cell: f64,
}

impl Resolution {
    /// The owner's resolution from `oracle/tolerances.json`.
    pub fn owner(t: &Tolerances) -> Resolution {
        Resolution { cell: t.cell_mm }
    }
}

/// One file of a split job: its text and the tool loaded for it. `tool: None` means the file
/// selects its tool with M6, or the job has exactly one tool.
#[derive(Debug, Clone, PartialEq)]
pub struct ProgramFile {
    pub name: String,
    pub text: Vec<u8>,
    pub tool: Option<u32>,
}
