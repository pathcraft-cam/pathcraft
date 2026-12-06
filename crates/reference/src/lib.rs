//! The verification reference (D30, D36; architecture §3, "What a 2D job is verified against"):
//! the part a setup cut from 2D drawings is verified against when it names no `verify_part`.
//!
//! It reads the job itself, not the strategies: what each operation removes comes from its
//! kind, selection, side and bottom alone ([`setup_cuts`]), with its own reading of the
//! selection rules ([`select`]: curve and region indices, even-odd nesting, circles), so that a
//! selection bug in `strategy::planar` cannot make the cut and its reference wrong in the same
//! way. [`derive::derived_part`] turns the removals into a closed mesh. The engine's test
//! `the_reference_and_the_strategies_read_every_corpus_selection_alike` checks that both readings
//! agree on the corpus. [`tabs::setup_tabs`] rebuilds each profile tab, which the engine hands
//! the oracle as intended leftover (D47).
//!
//! Like the oracle, this crate is an owner path (AGENTS.md, "Parallel agents"; docs/oracle.md,
//! "Enforcement"), at L4½ with an allow-list of dependencies.
#![forbid(unsafe_code)]
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::unreachable,
    clippy::todo,
    clippy::unimplemented
)]

pub mod derive;
pub mod select;
pub mod tabs;

use derive::Cut;
use derive::Removal;
use derive::Standing;
use pathcraft_geom::Polyline;
use pathcraft_geom::Side;
use pathcraft_geom::Vec2;
use pathcraft_job::Job;
use pathcraft_job::OpKind;
use pathcraft_job::ProfileSide;
use pathcraft_tool::Cutter;

/// Error codes (the engine's codes of the same names).
pub mod code {
    pub const INVALID_JOB: &str = "invalid_job";
    pub const INVALID_VALUE: &str = "invalid_value";
    pub const UNSUPPORTED: &str = "unsupported";
    pub const UNKNOWN_REFERENCE: &str = "unknown_reference";
    pub const TOO_LARGE: &str = "too_large";
}

/// Why no reference could be built, located by a JSON pointer into the job.
#[derive(Debug, Clone, PartialEq)]
pub struct Error {
    pub code: &'static str,
    pub pointer: String,
    pub message: String,
}

impl Error {
    pub fn new(code: &'static str, pointer: impl Into<String>, message: impl Into<String>) -> Self {
        Error {
            code,
            pointer: pointer.into(),
            message: message.into(),
        }
    }
}

/// A part as the reference sees it, in the setup's workpiece frame.
#[derive(Debug, Clone, Copy)]
pub struct PartView<'a> {
    /// The drawing's curves (every curve of the file, in file order, in the XY plane); `None`
    /// for a 3D part.
    pub curves: Option<&'a [Polyline]>,
    /// The part's highest point along the tool axis.
    pub top: f64,
}

/// The part an operation works on: its own, or the job's only part.
pub(crate) fn op_part<'a>(job: &'a Job, op: &'a pathcraft_job::Operation) -> Option<&'a str> {
    match (&op.geometry.part, job.parts.as_slice()) {
        (Some(id), _) => Some(id.as_str()),
        (None, [only]) => Some(only.id.as_str()),
        _ => None,
    }
}

/// What each enabled operation of setup `setup` removes, in operation order. `parts` gives each
/// part by id in the setup's workpiece frame. Reads the job only, never a toolpath.
pub fn setup_cuts<'p>(
    job: &Job,
    setup: usize,
    parts: &dyn Fn(&str) -> Option<PartView<'p>>,
) -> Result<Vec<Cut>, Error> {
    let Some(s) = job.setups.get(setup) else {
        return Ok(Vec::new());
    };
    let mut cuts = Vec::new();
    for (j, op) in s.operations.iter().enumerate() {
        if !op.enabled {
            continue;
        }
        let at = format!("/setups/{setup}/operations/{j}");
        // The part the operation works on, recorded on its cuts (issue #305).
        let own = op_part(job, op).map(str::to_owned);
        let part = op_part(job, op).and_then(parts);
        let curves = || -> Result<&[Polyline], Error> {
            part.and_then(|p| p.curves).ok_or_else(|| {
                Error::new(
                    code::INVALID_VALUE,
                    format!("{at}/geometry/part"),
                    "this operation reads the curves of a 2D drawing (DXF or SVG)",
                )
            })
        };
        // Arcs become polygons that never enter the removed side, so the removal polygon holds
        // all the operation may cut: the derived part can be smaller than drawn (leftover
        // warnings), never larger (false gouges).
        let ring = |pl: &Polyline, removed: Side| -> Result<Vec<Vec2>, Error> {
            pl.linearize_avoiding(
                derive::LINEAR_TOL,
                derive::MAX_POINTS_PER_CURVE,
                Some(removed),
            )
            .map_err(|e| {
                Error::new(
                    code::TOO_LARGE,
                    format!("{at}/geometry"),
                    format!("the derived part: {e}"),
                )
            })
        };
        // A region lies left of all its boundaries.
        let region_rings = |removed: Side| -> Result<Vec<Vec<Vec2>>, Error> {
            let mut out = Vec::new();
            for r in select::regions(curves()?, &op.geometry.select, &at)? {
                for b in std::iter::once(&r.outer).chain(&r.holes) {
                    out.push(ring(b, removed)?);
                }
            }
            Ok(out)
        };
        let bottom = op.heights.bottom;
        let need_bottom = || {
            bottom.ok_or_else(|| {
                Error::new(
                    code::INVALID_JOB,
                    format!("{at}/heights/bottom"),
                    "this operation needs heights.bottom",
                )
            })
        };
        match &op.kind {
            OpKind::Facing(_) => {
                let Some(b) = bottom.or(part.map(|p| p.top)) else {
                    return Err(Error::new(
                        code::INVALID_JOB,
                        format!("{at}/heights/bottom"),
                        "facing needs heights.bottom or a part",
                    ));
                };
                cuts.push(Cut {
                    removal: Removal::Everywhere,
                    bottom: b,
                    part: own.clone(),
                });
            }
            // Adaptive clearing removes what a pocket removes: its regions down to its bottom.
            // Its engagement target, step-over, radii, direction and feed modulation shape the
            // path, not the part. What it leaves in the walls' corners makes the cut part smaller
            // than this one (a leftover warning), never larger.
            OpKind::Pocket(_) | OpKind::Adaptive(_) => cuts.push(Cut {
                removal: Removal::Inside(region_rings(Side::Left)?),
                bottom: need_bottom()?,
                part: own.clone(),
            }),
            OpKind::Profile(p) => match p.side {
                ProfileSide::Outside => cuts.push(Cut {
                    removal: Removal::Outside(region_rings(Side::Right)?),
                    bottom: need_bottom()?,
                    part: own.clone(),
                }),
                ProfileSide::Inside => cuts.push(Cut {
                    removal: Removal::Inside(region_rings(Side::Left)?),
                    bottom: need_bottom()?,
                    part: own.clone(),
                }),
                ProfileSide::On => {
                    // The band the tool sweeps with its centre on the curves; chords stay
                    // within LINEAR_TOL of the arcs, so the band is grown by that much.
                    let b = need_bottom()?;
                    let r = tool_diameter(job, op, &at)? / 2.0 + derive::LINEAR_TOL;
                    for (_, curve) in select::curves(curves()?, &op.geometry.select, &at)? {
                        let pts = curve
                            .linearize(derive::LINEAR_TOL, derive::MAX_POINTS_PER_CURVE)
                            .map_err(|e| {
                                Error::new(
                                    code::TOO_LARGE,
                                    format!("{at}/geometry"),
                                    format!("the derived part: {e}"),
                                )
                            })?;
                        for ring in derive::band(&pts, curve.is_closed(), r) {
                            cuts.push(Cut {
                                removal: Removal::Inside(vec![ring]),
                                bottom: b,
                                part: own.clone(),
                            });
                        }
                    }
                }
            },
            OpKind::Drill(d) => {
                let b = need_bottom()?;
                for (_, curve) in select::curves(curves()?, &op.geometry.select, &at)? {
                    let Some((_, dia)) = select::circle(curve) else {
                        continue;
                    };
                    if let Some([lo, hi]) = d.diameters
                        && (dia < lo - 1e-9 || dia > hi + 1e-9)
                    {
                        continue;
                    }
                    let inside = if curve.signed_area().unwrap_or(0.0) > 0.0 {
                        Side::Left
                    } else {
                        Side::Right
                    };
                    cuts.push(Cut {
                        removal: Removal::Inside(vec![ring(curve, inside)?]),
                        bottom: b,
                        part: own.clone(),
                    });
                }
            }
            // Operation kinds the reference does not derive (the 3D operations of M3.10): the
            // engine derives a part only when every operation is on a drawing, so a job reaches
            // this arm only when it mixes a drawing with a 3D operation.
            #[allow(unreachable_patterns)]
            _ => {
                return Err(Error::new(
                    code::UNSUPPORTED,
                    format!("{at}/kind"),
                    "a 3D operation (dropcutter, waterline, zlevel) is verified against its own \
                     part, not a part derived from a drawing: set `verify_part` to that part",
                ));
            }
        }
    }
    Ok(cuts)
}

/// The outline of every instance of every part on setup `setup`'s nested sheet (issue #305,
/// proposed): what [`derive::derived_part_standing`] keeps standing against the other parts'
/// operations, so a cut into a neighbouring instance is a gouge. Empty when the setup has no
/// nesting. Every part with an instance counts, machined or not.
///
/// A drawing's outline is read here, from its curves as `parts` gives them (every instance
/// placed): the outer boundaries of its regions (even-odd, [`select::regions`]), as polygons
/// that hold the curves (arcs as chords outside them). A part without curves (a mesh or STEP
/// part) takes `footprint`'s rings, its silhouette on XY with every instance placed, from the
/// caller; without them the part's material cannot be kept, which is `unsupported`, never a
/// part dropped silently.
pub fn setup_standing<'p>(
    job: &Job,
    setup: usize,
    parts: &dyn Fn(&str) -> Option<PartView<'p>>,
    footprint: &dyn Fn(&str) -> Option<Vec<Vec<Vec2>>>,
) -> Result<Vec<Standing>, Error> {
    let Some(nesting) = job.setups.get(setup).and_then(|s| s.nesting.as_ref()) else {
        return Ok(Vec::new());
    };
    let mut ids: Vec<&str> = nesting.instances.iter().map(|i| i.part.as_str()).collect();
    ids.sort_unstable();
    ids.dedup();
    let at = format!("/setups/{setup}/nesting/instances");
    let mut out = Vec::new();
    for id in ids {
        let view = parts(id);
        let rings = match view.and_then(|v| v.curves) {
            Some(curves) => {
                let mut rings = Vec::new();
                for r in select::regions(curves, &pathcraft_job::Selection::All, &at)? {
                    // A region lies left of its outer boundary: chords kept off that side hold
                    // the true outline.
                    let ring = r
                        .outer
                        .linearize_avoiding(
                            derive::LINEAR_TOL,
                            derive::MAX_POINTS_PER_CURVE,
                            Some(Side::Left),
                        )
                        .map_err(|e| {
                            Error::new(
                                code::TOO_LARGE,
                                at.clone(),
                                format!("the outline of part `{id}`: {e}"),
                            )
                        })?;
                    rings.push(ring);
                }
                rings
            }
            None => footprint(id).ok_or_else(|| {
                Error::new(
                    code::UNSUPPORTED,
                    at.clone(),
                    format!(
                        "part `{id}` has instances on the sheet but no outline the derived part can keep standing: \
                         give its silhouette, or set the setup's `verify_part`"
                    ),
                )
            })?,
        };
        out.push(Standing {
            part: id.to_owned(),
            rings,
        });
    }
    Ok(out)
}

/// The diameter the operation's tool cuts: its measured diameter, else the nominal one.
pub(crate) fn tool_diameter(
    job: &Job,
    op: &pathcraft_job::Operation,
    at: &str,
) -> Result<f64, Error> {
    let t = job.tools.iter().find(|t| t.id == op.tool).ok_or_else(|| {
        Error::new(
            code::UNKNOWN_REFERENCE,
            format!("{at}/tool"),
            format!("no tool `{}`", op.tool),
        )
    })?;
    // The derived part takes every removal down to a flat bottom, which only a flat end mill
    // cuts: any other kind is unsupported here (a 3D part with `verify_part` judges it instead).
    // Unreachable while `Flat` is the only kind.
    #[allow(unreachable_patterns)]
    let nominal = match t.tool.cutter {
        Cutter::Flat { d } => d,
        _ => {
            return Err(Error::new(
                code::UNSUPPORTED,
                format!("{at}/tool"),
                format!(
                    "tool `{}`: the 2D verification reference models flat end mills only",
                    op.tool
                ),
            ));
        }
    };
    let d = t.tool.measured_d.unwrap_or(nominal);
    if d.is_finite() && d > 0.0 {
        Ok(d)
    } else {
        Err(Error::new(
            code::INVALID_JOB,
            format!("{at}/tool"),
            format!("tool `{}` has no usable diameter ({d})", op.tool),
        ))
    }
}

#[cfg(test)]
mod tests;
