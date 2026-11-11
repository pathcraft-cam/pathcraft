//! The calls into truck, which reads the file and builds the solids' B-rep, with truck's
//! panics caught at this boundary (architecture §3, the one documented place PathCraft catches
//! a dependency's panic; the native front ends' last-resort guard is separate, §13); and the
//! tessellation of the solids, PathCraft's own (D52, `mesher`).

use super::Limits;
use super::StepError;
use super::brep::Brep;
use super::brep::TruckShell;
use super::brep::check_truck;
use super::mesher;
use super::model::Index;
use super::model::Part;
use super::shorten;
use super::work::Work;
use pathcraft_geom::Cancel;
use std::any::Any;
use std::panic::AssertUnwindSafe;
use std::panic::catch_unwind;
use truck_stepio::r#in::Table;
use truck_stepio::r#in::ruststep::ast::DataSection;

/// Runs `f`, turning a panic into an error. Only plain data crosses the boundary: what `f`
/// builds is dropped with it, and its inputs are only read.
pub(super) fn guarded<T>(f: impl FnOnce() -> T) -> Result<T, StepError> {
    catch_unwind(AssertUnwindSafe(f)).map_err(|p| StepError::Panicked {
        message: panic_message(p.as_ref()),
    })
}

fn panic_message(p: &(dyn Any + Send)) -> String {
    if let Some(s) = p.downcast_ref::<&str>() {
        shorten(s)
    } else if let Some(s) = p.downcast_ref::<String>() {
        shorten(s)
    } else {
        "a panic without a message".into()
    }
}

/// One face's triangles in the file's units, oriented outwards.
#[derive(Debug, Clone, PartialEq, Default)]
pub(super) struct FaceMesh {
    pub positions: Vec<[f64; 3]>,
    pub triangles: Vec<[usize; 3]>,
}

/// A solid's outer shell, tessellated.
#[derive(Debug, Clone, PartialEq, Default)]
pub(super) struct SolidMesh {
    /// Faces truck converted from the file; fewer than declared means it dropped some.
    pub converted: usize,
    /// Each face's mesh in shell order.
    pub faces: Vec<Option<FaceMesh>>,
}

/// truck's B-rep of every solid of `part`: what [`check_truck`] compares with the file.
fn convert(data: &DataSection, part: &Part) -> Result<Vec<TruckShell>, StepError> {
    let table = Table::from_data_section(data);
    part.solids
        .iter()
        .map(|s| {
            let step_solid =
                table
                    .manifold_solid_brep
                    .get(&s.id)
                    .ok_or_else(|| StepError::Conversion {
                        id: s.id,
                        message: "truck did not read it".into(),
                    })?;
            let solid =
                table
                    .to_compressed_solid(step_solid)
                    .map_err(|e| StepError::Conversion {
                        id: s.id,
                        message: shorten(&e.to_string()),
                    })?;
            // A MANIFOLD_SOLID_BREP has one shell (voids are BREP_WITH_VOIDS, refused).
            let Some(shell) = solid.boundaries.first() else {
                return Ok(TruckShell::default());
            };
            Ok(TruckShell {
                vertices: shell.vertices.iter().map(|p| [p.x, p.y, p.z]).collect(),
                edges: shell.edges.iter().map(|e| e.vertices).collect(),
                faces: shell
                    .faces
                    .iter()
                    .map(|f| {
                        let loops = f
                            .boundaries
                            .iter()
                            .map(|b| b.iter().map(|e| (e.index, e.orientation)).collect())
                            .collect();
                        (f.orientation, loops)
                    })
                    .collect(),
            })
        })
        .collect()
}

/// Has truck build the B-rep of every solid (its panics caught), checks it against the file,
/// and tessellates each solid's faces within `tolerance` (file units; `scale` mm per unit).
pub(super) fn solids(
    index: &Index<'_>,
    data: &DataSection,
    part: &Part,
    tolerance: f64,
    scale: f64,
    limits: &Limits,
    cancel: &Cancel,
) -> Result<(Vec<SolidMesh>, u64), StepError> {
    let truck = guarded(|| convert(data, part))??;
    cancel.check().map_err(|_| StepError::Cancelled)?;
    let mut work = Work::cancellable(limits.max_work, cancel.clone());
    let mut out = Vec::with_capacity(part.solids.len());
    for (solid, shell) in part.solids.iter().zip(&truck) {
        let brep = Brep::read(index, solid)?;
        check_truck(&brep, shell, solid.id)?;
        let faces = mesher::solid(
            index, &brep, part.angle, tolerance, scale, limits, &mut work,
        )?;
        out.push(SolidMesh {
            converted: shell.faces.len(),
            faces: faces.into_iter().map(Some).collect(),
        });
    }
    Ok((out, work.used()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_panic_becomes_an_error() {
        assert_eq!(guarded(|| 7), Ok(7));
        let e = guarded(|| -> u8 { panic!("boom {}", 1) }).unwrap_err();
        assert_eq!(
            e,
            StepError::Panicked {
                message: "boom 1".into()
            }
        );
        let e = guarded(|| -> u8 { std::panic::panic_any(5_i32) }).unwrap_err();
        assert!(e.to_string().contains("without a message"), "{e}");
    }
}
