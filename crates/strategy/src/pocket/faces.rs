//! A pocket on picked faces of a 3D part (M2j.4; D132, D133): the picked floors give the
//! regions and the depth.
//!
//! Source: the reading of picked faces in `strategy::picked` (classification against the tool
//! axis, boundaries of the picked faces, the part's material over an area); the rules are
//! architecture §3, "Picked faces of 2.5D operations".
//!
//! - Every picked face is a floor or a wall: walls only widen the oracle's target (D135), a
//!   slope or a curved face is refused naming it, and a face turned away from the tool is
//!   `unsupported_axis_mode` (rule 7).
//! - The floors lie at one height (D133); floors at several heights are `unsupported`: one
//!   pocket per height.
//! - The regions are the floors' boundaries nested even-odd. An inner boundary where the part
//!   rises is an island, left standing; where it drops (a hole below the floor) or goes on level
//!   (an unpicked face at the floor's height), the hole is cleared with the rest, since the
//!   material above it must go. Where it does both, the hole is kept as an island and a
//!   warning says so: material the pocket leaves is never silently cleared or left.
//! - The part must not stand above the floor anywhere inside the regions (an undercut, a wall
//!   leaning in): that is an error with the place, never a cut into it.
//! - The depth is the floor's height. A `heights.bottom` the user gives above the floor is taken,
//!   with a `faces_differ` warning naming both (D132); the oracle judges the result against the
//!   part as always. One below the floor would cut the floor itself, which is the part: that is
//!   an `invalid_value` error at the bottom, naming both.

use crate::Context;
use crate::Diagnostic;
use crate::Severity;
use crate::StrategyError;
use crate::code;
use crate::picked;
use crate::picked::Beyond;
use crate::picked::FaceKind;
use pathcraft_geom::Polyline;
use pathcraft_geom::Region;
use pathcraft_mesh::Bvh;

/// What a pocket reads from its picked faces.
#[derive(Debug, Clone)]
pub(super) struct FromFaces {
    pub regions: Vec<Region>,
    /// The floor's height along the tool axis in the workpiece frame.
    pub floor: f64,
    pub diagnostics: Vec<Diagnostic>,
}

/// The pocket's regions and floor from its picked faces (module docs).
pub(super) fn read(ctx: &Context) -> Result<FromFaces, StrategyError> {
    let p = picked::read(ctx)?;
    if let Some((i, _)) = p.refused(|k| matches!(k, FaceKind::Floor { .. } | FaceKind::Wall)) {
        return Err(p.refuse(
            i,
            "a pocket takes floors, which give its region and depth, and the walls round them",
        ));
    }
    let floors = p.floors()?;
    let floor = match floors.as_slice() {
        [] => {
            return Err(StrategyError::new(
                code::INVALID_VALUE,
                p.select_pointer(),
                "the picked faces hold no floor: a pocket's region and depth come from its \
                 floor, so pick the floor too",
            ));
        }
        [one] => one,
        [first, .., last] => {
            return Err(StrategyError::new(
                code::UNSUPPORTED,
                p.select_pointer(),
                format!(
                    "the picked floors lie at {} heights, from {} to {} mm: a pocket clears to \
                     one floor; make one pocket for each height",
                    floors.len(),
                    round(first.height),
                    round(last.height)
                ),
            ));
        }
    };
    let mut diagnostics = Vec::new();
    let mut regions = Vec::with_capacity(floor.regions.len());
    for r in &floor.regions {
        let mut holes = Vec::new();
        for hole in r.holes() {
            match beyond(&floor.loops, hole) {
                Beyond::Rises => holes.push(hole.clone()),
                Beyond::Drops | Beyond::Level => {}
                Beyond::Mixed => {
                    let at = hole.vertices().first().map(|v| v.p);
                    diagnostics.push(Diagnostic {
                        severity: Severity::Warning,
                        code: code::UNREACHABLE,
                        pointer: p.select_pointer().to_owned(),
                        message: format!(
                            "the part rises along only part of the edge of a hole in the picked \
                             floor{}; the pocket leaves the hole standing as an island",
                            at.map_or(String::new(), |q| format!(
                                " (at {}, {})",
                                round(q.x),
                                round(q.y)
                            ))
                        ),
                        at: None,
                    });
                    holes.push(hole.clone());
                }
            }
        }
        regions.push(Region::new(r.outer().clone(), holes).map_err(|e| {
            StrategyError::new(
                code::INVALID_VALUE,
                p.select_pointer(),
                format!("the picked floor's region: {e}"),
            )
        })?);
    }
    let Some(mesh) = ctx.solid.as_deref() else {
        return Err(StrategyError::new(
            code::INVALID_VALUE,
            p.select_pointer(),
            "the picked faces need their 3D part's mesh, which was not given",
        ));
    };
    let bvh = Bvh::new(mesh).map_err(|e| {
        StrategyError::new(
            code::INVALID_VALUE,
            p.select_pointer(),
            format!("the part's mesh cannot be searched: {e}"),
        )
    })?;
    for r in &regions {
        if let Some(q) = p.material_over(&bvh, r, floor.height)? {
            return Err(StrategyError::new(
                code::INVALID_VALUE,
                p.select_pointer(),
                format!(
                    "the part stands above the picked floor at ({}, {}), inside the pocket's \
                     region (an undercut, or a wall leaning in): the pocket would cut into it. \
                     Pick a floor the part stands clear of, or machine the undercut from \
                     another side",
                    round(q.x),
                    round(q.y)
                ),
            ));
        }
    }
    Ok(FromFaces {
        regions,
        floor: floor.height,
        diagnostics,
    })
}

/// What lies beyond the floor's boundary loop that `hole` is: the loop with its first vertex.
fn beyond(loops: &[(Polyline, Beyond)], hole: &Polyline) -> Beyond {
    let Some(first) = hole.vertices().first().map(|v| v.p) else {
        return Beyond::Mixed;
    };
    loops
        .iter()
        .find(|(l, _)| l.vertices().iter().any(|v| v.p == first))
        .map_or(Beyond::Mixed, |(_, b)| *b)
}

/// The warning for a user's `heights.bottom` the floor contradicts (D132), if it does. A bottom
/// below the floor would cut the floor itself, which is the part: that is an error, never run.
pub(super) fn bottom_note(ctx: &Context, floor: f64) -> Result<Option<Diagnostic>, StrategyError> {
    let Some(given) = ctx.heights.bottom else {
        return Ok(None);
    };
    if given < floor - picked::FLAT_TOL {
        return Err(StrategyError::new(
            code::INVALID_VALUE,
            format!("{}/heights/bottom", ctx.op_pointer),
            format!(
                "heights.bottom is {} mm, below the picked floor at {} mm (faces_differ): the \
                 pocket would cut into the floor, which is the part; set it to {} mm or above, \
                 or leave it out to take the floor's",
                round(given),
                round(floor),
                round(floor)
            ),
        ));
    }
    Ok((given > floor + picked::FLAT_TOL).then(|| Diagnostic {
        severity: Severity::Warning,
        code: code::FACES_DIFFER,
        pointer: format!("{}/heights/bottom", ctx.op_pointer),
        message: format!(
            "heights.bottom is {} mm, but the picked floor lies at {} mm; the pocket runs to {} \
             mm as given",
            round(given),
            round(floor),
            round(given)
        ),
        at: None,
    }))
}

fn round(v: f64) -> f64 {
    let r = (v * 1000.0).round() / 1000.0;
    if r == 0.0 { 0.0 } else { r }
}

#[cfg(test)]
mod tests;
