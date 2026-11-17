//! The panic boundary around the ISO 10303-21 parser (`ruststep`), which panics on some
//! malformed numbers (architecture §3, the one documented place PathCraft catches a
//! dependency's panic; the native front ends' last-resort guard is separate, §13); and the
//! tessellation of the solids, PathCraft's own (D52, `mesher`).

use super::Limits;
use super::StepError;
use super::brep::Brep;
use super::mesher;
use super::model::Index;
use super::model::Part;
use super::shorten;
use super::work::Work;
use pathcraft_geom::Cancel;
use std::any::Any;
use std::panic::AssertUnwindSafe;
use std::panic::catch_unwind;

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
