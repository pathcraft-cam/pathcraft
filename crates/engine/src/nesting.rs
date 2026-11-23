//! A setup's instances placed on its stock (`setups[].nesting`, architecture §3 "Nesting").
//!
//! The pipeline reads a setup's parts through [`placed_parts`]: a part with instances in the
//! setup is, for that setup, all its instances together, in the order of
//! `nesting.instances` (a drawing's curves instance after instance, a solid's triangles
//! likewise), and no longer the part where it lies. Everything after it (the strategies, the
//! part the oracle judges against, the scene) reads the placed parts, so every instance is
//! machined by the part's operations and judged like a part. A setup without instances gets
//! its parts back unchanged.
//!
//! Where a setup is machined or verified, an instance that reaches beyond the stock, seen
//! along the placement's axis, is refused ([`Stock::Holds`]). Whether two instances overlap,
//! or one lies on a keep-out, a flaw or a fixture, is not checked here: that needs the parts'
//! outlines.
//!
//! Source: a rigid motion in homogeneous coordinates, a turn about an axis through the origin
//! followed by a move (Shirley and Marschner, *Fundamentals of Computer Graphics*, 3rd ed.,
//! §6.2–6.3), built with [`crate::transform`].

use crate::CommandError;
use crate::code;
use crate::load::Loaded;
use crate::load::PartGeom;
use crate::transform as tf;
use pathcraft_job::Instance;
use pathcraft_job::Placement;
use pathcraft_job::Setup;
use pathcraft_job::StockShape;
use pathcraft_mesh::Mesh;
use std::collections::BTreeMap;
use std::sync::Arc;

/// How far (mm) an instance may reach beyond the stock before it counts as outside: room for
/// the rounding of a turn.
pub const ON_STOCK_TOL: f64 = 1e-6;

/// The placement as an affine map of the job frame: the turn about the axis through the
/// origin, then the move. A turn by a multiple of 90° is exact (`m::sin_cos_deg`).
pub fn affine(p: &Placement) -> tf::Affine {
    let mut t = tf::about(&tf::turn(p.axis, p.rotation_deg), [0.0; 3]);
    for (row, d) in t.iter_mut().zip(p.offset) {
        row[3] = d;
    }
    t
}

fn setup(loaded: &Loaded, index: usize) -> Result<&Setup, CommandError> {
    loaded
        .job
        .setups
        .get(index)
        .ok_or_else(|| CommandError::new(code::INVALID_PARAMS, "no setup"))
}

/// `part` (in the job frame) as instance `inst` places it.
fn place(part: &PartGeom, inst: &Instance) -> Result<PartGeom, String> {
    if inst.placement.is_identity() {
        return Ok(part.clone());
    }
    let t = affine(&inst.placement);
    match part {
        PartGeom::Solid(m) => crate::load::transform(m, &t)
            .map(PartGeom::Solid)
            .map_err(|e| e.message),
        PartGeom::Drawing { curves, z } => {
            // A placement keeps the drawing's plane: it turns about the plane's normal and
            // moves within it (`Job::validate`).
            let (curves, _) = crate::load::transform_drawing(curves.clone(), &t)?;
            Ok(PartGeom::Drawing { curves, z: *z })
        }
    }
}

/// Several placed instances of one part as one part: the curves, or the triangles, of each in
/// turn.
fn join(mut placed: Vec<PartGeom>) -> Result<PartGeom, String> {
    if placed.len() == 1
        && let Some(only) = placed.pop()
    {
        return Ok(only);
    }
    let mut all_curves = Vec::new();
    let mut plane = None;
    let mut vertices = Vec::new();
    let mut triangles: Vec<[u32; 3]> = Vec::new();
    let limit = pathcraft_mesh::stl::Limits::default().max_triangles;
    for p in placed {
        match p {
            PartGeom::Drawing { curves, z } => {
                all_curves.extend(curves);
                plane = Some(z);
            }
            PartGeom::Solid(m) => {
                let base = u32::try_from(vertices.len()).map_err(|_| too_large(limit))?;
                if triangles.len().saturating_add(m.triangle_count()) > limit {
                    return Err(too_large(limit));
                }
                vertices.extend_from_slice(m.vertices());
                for tri in m.triangles() {
                    let mut moved = [0u32; 3];
                    for (o, i) in moved.iter_mut().zip(tri) {
                        *o = base.checked_add(*i).ok_or_else(|| too_large(limit))?;
                    }
                    triangles.push(moved);
                }
            }
        }
    }
    match plane {
        Some(z) => Ok(PartGeom::Drawing {
            curves: all_curves,
            z,
        }),
        None => Mesh::new(vertices, triangles)
            .map(|m| PartGeom::Solid(Arc::new(m)))
            .map_err(|e| e.to_string()),
    }
}

fn too_large(limit: usize) -> String {
    format!("the instances together have more than {limit} triangles")
}

/// Whether [`placed_parts`] refuses instances beyond the stock.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Stock {
    /// An instance that reaches beyond the stock is an error (machining, verifying).
    Holds,
    /// Instances are placed wherever they lie (looking at the setup).
    Any,
}

/// The parts of setup `setup_index` as the setup machines them: `parts` (parts of the job in
/// the job frame, by id), each part with instances in the setup replaced by its instances
/// together. An instance of a part that `parts` does not hold is left out (a command that
/// reads only some parts).
///
/// With [`Stock::Holds`], the first instance that reaches beyond the stock, seen along its
/// placement's axis (+Z in this build: the stock box in X and Y, with [`ON_STOCK_TOL`]), is an
/// `invalid_job` error at its `placement`.
pub(crate) fn placed_parts(
    loaded: &Loaded,
    setup_index: usize,
    mut parts: BTreeMap<String, PartGeom>,
    stock: Stock,
) -> Result<BTreeMap<String, PartGeom>, CommandError> {
    let s = setup(loaded, setup_index)?;
    let Some(n) = s.nesting.as_ref().filter(|n| !n.instances.is_empty()) else {
        return Ok(parts);
    };
    // `Job::validate` leaves a setup with instances no other stock than a box.
    let sheet = match (stock, &s.stock.shape) {
        (Stock::Holds, StockShape::Box { min, max }) => Some((*min, *max)),
        _ => None,
    };
    let at = |k: usize| format!("/setups/{setup_index}/nesting/instances/{k}");
    let mut by_part: BTreeMap<&str, Vec<PartGeom>> = BTreeMap::new();
    let mut last: BTreeMap<&str, usize> = BTreeMap::new();
    for (k, inst) in n.instances.iter().enumerate() {
        let Some(part) = parts.get(&inst.part) else {
            continue;
        };
        let placed = place(part, inst).map_err(|e| {
            CommandError::new(code::INVALID_JOB, format!("instance `{}`: {e}", inst.id))
                .at(loaded.locate(&at(k)))
        })?;
        if let Some((min, max)) = sheet {
            on_stock(inst, &placed, min, max)
                .map_err(|e| e.at(loaded.locate(&format!("{}/placement", at(k)))))?;
        }
        by_part.entry(inst.part.as_str()).or_default().push(placed);
        last.insert(inst.part.as_str(), k);
    }
    for (id, placed) in by_part {
        let joined = join(placed).map_err(|e| {
            let k = last.get(id).copied().unwrap_or_default();
            CommandError::new(code::INVALID_JOB, format!("part `{id}`: {e}"))
                .at(loaded.locate(&at(k)))
        })?;
        parts.insert(id.to_owned(), joined);
    }
    Ok(parts)
}

/// An error when `placed`, instance `inst` on the stock, reaches beyond the stock box
/// `[min, max]` in X or Y.
fn on_stock(
    inst: &Instance,
    placed: &PartGeom,
    min: [f64; 3],
    max: [f64; 3],
) -> Result<(), CommandError> {
    let b = placed.bbox();
    let span = [
        ("X", b.min.x, b.max.x, min[0], max[0]),
        ("Y", b.min.y, b.max.y, min[1], max[1]),
    ];
    for (axis, lo, hi, stock_lo, stock_hi) in span {
        // Written so that a NaN counts as outside.
        let inside = lo >= stock_lo - ON_STOCK_TOL && hi <= stock_hi + ON_STOCK_TOL;
        if !inside {
            return Err(CommandError::new(
                code::INVALID_JOB,
                format!(
                    "instance `{}` of part `{}` lies outside the stock: it spans {lo} to {hi} \
                     mm in {axis}, the stock {stock_lo} to {stock_hi} mm",
                    inst.id, inst.part
                ),
            ));
        }
    }
    Ok(())
}
