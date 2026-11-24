//! The tessellation of the solids, PathCraft's own (D52, `mesher`).

use super::Limits;
use super::StepError;
use super::brep::Brep;
use super::mesher;
use super::model::Index;
use super::model::Part;
use super::work::Work;
use pathcraft_geom::Cancel;

/// One face's triangles in the file's units, oriented outwards.
#[derive(Debug, Clone, PartialEq, Default)]
pub(super) struct FaceMesh {
    pub positions: Vec<[f64; 3]>,
    pub triangles: Vec<[usize; 3]>,
}

/// A solid's outer shell, tessellated.
#[derive(Debug, Clone, PartialEq, Default)]
pub(super) struct SolidMesh {
    /// Each face's mesh in shell order.
    pub faces: Vec<Option<FaceMesh>>,
}

/// Reads the topology of every solid and tessellates its faces within `tolerance` (file units;
/// `scale` mm per unit).
pub(super) fn solids(
    index: &Index<'_>,
    part: &Part,
    tolerance: f64,
    scale: f64,
    limits: &Limits,
    cancel: &Cancel,
) -> Result<(Vec<SolidMesh>, u64), StepError> {
    let mut work = Work::cancellable(limits.max_work, cancel.clone());
    let mut out = Vec::with_capacity(part.solids.len());
    for solid in &part.solids {
        cancel.check().map_err(|_| StepError::Cancelled)?;
        let brep = Brep::read(index, solid)?;
        let faces = mesher::solid(
            index, &brep, part.angle, tolerance, scale, limits, &mut work,
        )?;
        out.push(SolidMesh {
            faces: faces.into_iter().map(Some).collect(),
        });
    }
    Ok((out, work.used()))
}
