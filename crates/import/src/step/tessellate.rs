//! The calls into truck: converting the solids and tessellating their faces, with truck's panics
//! caught at this boundary (architecture §3, the one documented place PathCraft catches a
//! dependency's panic; the native front ends' last-resort guard is separate, §13).

use super::StepError;
use super::model::Part;
use super::shorten;
use std::any::Any;
use std::panic::AssertUnwindSafe;
use std::panic::catch_unwind;
use truck_meshalgo::prelude::RobustMeshableShape;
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

/// One face's triangles in the file's units, oriented as the face is used by the shell.
#[derive(Debug, Clone, PartialEq, Default)]
pub(super) struct FaceMesh {
    pub positions: Vec<[f64; 3]>,
    pub triangles: Vec<[usize; 3]>,
}

/// A solid's outer shell as truck tessellated it.
#[derive(Debug, Clone, PartialEq, Default)]
pub(super) struct SolidMesh {
    /// Faces truck converted from the file; fewer than declared means it dropped some.
    pub converted: usize,
    /// Each converted face's mesh in shell order, `None` where truck could not tessellate it.
    pub faces: Vec<Option<FaceMesh>>,
}

/// Converts and tessellates every solid of `part` within `tolerance` (file units).
pub(super) fn solids(
    data: &DataSection,
    part: &Part,
    tolerance: f64,
) -> Result<Vec<SolidMesh>, StepError> {
    guarded(|| {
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
                    return Ok(SolidMesh::default());
                };
                let converted = shell.faces.len();
                // The robust variant projects boundary points that do not lie exactly on the
                // surface; on the NIST corpus it meshes more files than the plain one (9 of 33
                // against 6).
                let meshed = shell.robust_triangulation(tolerance);
                let faces = meshed
                    .faces
                    .iter()
                    .map(|f| {
                        f.surface
                            .as_ref()
                            .map(|poly| face_mesh(poly, f.orientation))
                    })
                    .collect();
                Ok(SolidMesh { converted, faces })
            })
            .collect::<Result<Vec<_>, StepError>>()
    })?
}

/// A face's polygons as triangles (fans), reversed where the shell uses the face reversed.
fn face_mesh(poly: &truck_meshalgo::prelude::PolygonMesh, orientation: bool) -> FaceMesh {
    let positions = poly.positions().iter().map(|p| [p.x, p.y, p.z]).collect();
    let mut triangles = Vec::new();
    for face in poly.face_iter() {
        let Some((first, rest)) = face.split_first() else {
            continue;
        };
        for pair in rest.windows(2) {
            if let [b, c] = pair {
                triangles.push(if orientation {
                    [first.pos, b.pos, c.pos]
                } else {
                    [first.pos, c.pos, b.pos]
                });
            }
        }
    }
    FaceMesh {
        positions,
        triangles,
    }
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
