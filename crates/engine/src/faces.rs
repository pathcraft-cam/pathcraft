//! The faces of a 3D part that a `faces` selection names (M2h.11, architecture §3 "Face
//! selections").
//!
//! A face is a run of the part's triangles: face `k` is the triangles after those of the faces
//! before it. For a STEP part the faces are its B-rep faces as the import tessellated them
//! (`pathcraft_import::step::StepReport::face_triangles`): the solids in the order of the
//! file's entity names, each solid's faces in the order of its shell. That order is read from
//! the file and does not depend on the tessellation, so a face's index is the same wherever
//! and whenever the same file is read. A mesh part (STL, 3MF) has no faces here: nothing in
//! the file says which triangles belong together ([`mesh_faces`] is where a finder of its
//! planar faces plugs in).
//!
//! A placement in the job frame, the workpiece frame and a mirror keep the triangles' order
//! (`load::transform`, `pipeline::solid_in_workpiece`), so the runs hold for the part wherever
//! it lies. They do not hold for a part with several instances in a setup, whose triangles are
//! every instance's one after another; `Job::validate` refuses an index selection there.
//!
//! **Identity.** A face is known by its index alone. What makes the index mean something is
//! the file: the job records the file a selection counts in (`geometry.faces_sha256`), and
//! `Job::validate` refuses a selection whose file is not the part's (`selection_stale`). The
//! engine reads a part for planning only when its file has the hash the job records
//! (`part_changed` otherwise), so the faces checked here are those of the selection's file.
//! Nothing ever maps an index to a face of another file.

use crate::CommandError;
use crate::Ctx;
use crate::code;
use crate::load::Loaded;
use pathcraft_job::Operation;
use pathcraft_job::PartFormat;
use pathcraft_job::Selection;
use pathcraft_mesh::Mesh;
use std::ops::Range;

/// The faces of a solid: each a run of its triangles, in face order.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Faces {
    /// The index after each face's last triangle, ascending: face `k` is `ends[k-1]..ends[k]`.
    ends: Vec<usize>,
}

impl Faces {
    /// The faces whose runs are `runs` triangles long, in order, of a mesh of `triangles`
    /// triangles: the runs must cover the mesh exactly (they come from an import; anything
    /// else is an error, never a face that reaches past the mesh).
    pub fn from_runs(runs: &[usize], triangles: usize) -> Result<Faces, String> {
        let mut ends = Vec::with_capacity(runs.len());
        let mut end = 0usize;
        for &n in runs {
            end = end
                .checked_add(n)
                .filter(|&e| e <= triangles)
                .ok_or_else(|| {
                    format!("the faces' triangles reach past the mesh's {triangles} triangles")
                })?;
            ends.push(end);
        }
        if end != triangles && !runs.is_empty() {
            return Err(format!(
                "the faces hold {end} triangles, the mesh {triangles}"
            ));
        }
        Ok(Faces { ends })
    }

    /// How many faces the part has.
    pub fn len(&self) -> usize {
        self.ends.len()
    }

    pub fn is_empty(&self) -> bool {
        self.ends.is_empty()
    }

    /// The triangles of face `face` (indices into the part's mesh); `None` when the part has
    /// no such face. A face may be empty (its triangles collapsed in the import).
    pub fn triangles(&self, face: usize) -> Option<Range<usize>> {
        let end = *self.ends.get(face)?;
        let start = match face.checked_sub(1) {
            Some(before) => *self.ends.get(before)?,
            None => 0,
        };
        Some(start..end)
    }

    /// The face triangle `triangle` belongs to; `None` when no face holds it.
    pub fn face_of(&self, triangle: usize) -> Option<usize> {
        let face = self.ends.partition_point(|&end| end <= triangle);
        (face < self.ends.len()).then_some(face)
    }

    /// How many triangles each face has, in face order (`view.scene`'s `face_triangles`).
    pub fn runs(&self) -> Vec<usize> {
        let mut before = 0usize;
        self.ends
            .iter()
            .map(|&end| {
                let n = end.saturating_sub(before);
                before = end;
                n
            })
            .collect()
    }
}

/// The faces of a mesh part (STL, 3MF): none. A mesh states no faces; its planar faces (its
/// coplanar triangles, M2h.8) would be found here, in an order that the file alone fixes.
pub(crate) fn mesh_faces(_mesh: &Mesh) -> Faces {
    Faces::default()
}

/// Why a part of `format` offers no faces to select, for a message; `None` for a format whose
/// parts have faces.
pub fn no_faces_reason(format: PartFormat) -> Option<&'static str> {
    match format {
        PartFormat::Step => None,
        PartFormat::Stl | PartFormat::ThreeMf => Some(
            "it is a mesh (STL or 3MF), which states no faces; a STEP file of the part has \
             them",
        ),
        PartFormat::Dxf | PartFormat::Svg => {
            Some("it is a 2D drawing, which has curves and regions")
        }
    }
}

/// The triangles of the part that the faces `selected` name, as a mask over the part's
/// triangles (`true`: of a selected face), or the first index that names no face of the part.
pub fn selected_triangles(
    faces: &Faces,
    selected: &[u32],
    triangles: usize,
) -> Result<Vec<bool>, (usize, u32)> {
    let mut mask = vec![false; triangles];
    for (i, &face) in selected.iter().enumerate() {
        let run = usize::try_from(face)
            .ok()
            .and_then(|f| faces.triangles(f))
            .ok_or((i, face))?;
        for t in mask.get_mut(run).ok_or((i, face))? {
            *t = true;
        }
    }
    Ok(mask)
}

/// The selected face each of the part's `triangles` triangles belongs to (`None`: none), for
/// the faces `selected` (M2h.12, `Context::faces`), or the first index that names no face of
/// the part. A triangle of two selected faces cannot be: the runs do not overlap.
pub fn selected_face_of(
    faces: &Faces,
    selected: &[u32],
    triangles: usize,
) -> Result<Vec<Option<u32>>, (usize, u32)> {
    let mut of = vec![None; triangles];
    for (i, &face) in selected.iter().enumerate() {
        let run = usize::try_from(face)
            .ok()
            .and_then(|f| faces.triangles(f))
            .ok_or((i, face))?;
        for t in of.get_mut(run).ok_or((i, face))? {
            *t = Some(face);
        }
    }
    Ok(of)
}

/// Checks the `faces` selection of operation `op` (operation `j` of setup `setup`) against the
/// faces of its part, read again here (from the session's kept import when it has one): every
/// index names a face of the part. An index beyond the part's faces, and a selection on a part
/// without faces, are errors at the index; nothing is clamped or dropped (rule 2). Gives the
/// selected face of each of the part's triangles ([`selected_face_of`]); `None` for another
/// selection.
pub(crate) fn check_selection(
    ctx: &Ctx,
    loaded: &Loaded,
    setup: usize,
    j: usize,
    op: &Operation,
) -> Result<Option<Vec<Option<u32>>>, CommandError> {
    let Selection::Faces(selected) = &op.geometry.select else {
        return Ok(None);
    };
    let job = &loaded.job;
    let select = format!("/setups/{setup}/operations/{j}/geometry/select/faces");
    let id = match &op.geometry.part {
        Some(id) => Some(id.as_str()),
        None => match job.parts.as_slice() {
            [only] => Some(only.id.as_str()),
            _ => None,
        },
    };
    let Some((index, part)) = job
        .parts
        .iter()
        .enumerate()
        .find(|(_, p)| Some(p.id.as_str()) == id)
    else {
        return Err(CommandError::new(
            code::UNKNOWN_REFERENCE,
            format!("operation {} names no part whose faces it selects", op.id),
        )
        .at(loaded.locate(&select)));
    };
    let read = crate::load::load_part_with_faces(ctx, loaded, index, part, true)?;
    let triangles = match &read.geom {
        crate::PartGeom::Solid(m) => m.triangle_count(),
        crate::PartGeom::Drawing { .. } => 0,
    };
    if read.faces.is_empty() {
        let why = no_faces_reason(part.source.format).unwrap_or("its import found none");
        return Err(CommandError::new(
            code::INVALID_JOB,
            format!(
                "operation {} selects faces of part `{}`, which has none: {why}",
                op.id, part.id
            ),
        )
        .at(loaded.locate(&select)));
    }
    selected_face_of(&read.faces, selected, triangles)
        .map(Some)
        .map_err(|(i, face)| {
            CommandError::new(
                code::INVALID_JOB,
                format!(
                    "operation {} selects face {face}, but part `{}` has {} faces (0 to {})",
                    op.id,
                    part.id,
                    read.faces.len(),
                    read.faces.len().saturating_sub(1)
                ),
            )
            .at(loaded.locate(&format!("{select}/{i}")))
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_face_is_a_run_of_triangles() {
        let f = Faces::from_runs(&[2, 0, 3], 5).unwrap();
        assert_eq!(f.len(), 3);
        assert_eq!(f.triangles(0), Some(0..2));
        assert_eq!(f.triangles(1), Some(2..2));
        assert_eq!(f.triangles(2), Some(2..5));
        assert_eq!(f.triangles(3), None);
        assert_eq!(f.triangles(usize::MAX), None);
        assert_eq!(f.runs(), vec![2, 0, 3]);
        // The empty face holds no triangle: triangle 2 is face 2's.
        assert_eq!(
            (0..6).map(|t| f.face_of(t)).collect::<Vec<_>>(),
            vec![Some(0), Some(0), Some(2), Some(2), Some(2), None]
        );
        assert_eq!(f.face_of(usize::MAX), None);
    }

    #[test]
    fn runs_that_do_not_cover_the_mesh_are_an_error() {
        assert!(Faces::from_runs(&[2, 2], 5).is_err());
        assert!(Faces::from_runs(&[4, 2], 5).is_err());
        assert!(Faces::from_runs(&[usize::MAX, 2], 5).is_err());
        // No runs: a part without faces, whatever its mesh.
        let none = Faces::from_runs(&[], 5).unwrap();
        assert!(none.is_empty());
        assert_eq!(none.face_of(0), None);
        assert_eq!(none.triangles(0), None);
        assert_eq!(none, mesh_faces(&unit_triangle()));
    }

    fn unit_triangle() -> Mesh {
        use pathcraft_geom::Vec3;
        Mesh::new(
            vec![
                Vec3::new(0.0, 0.0, 0.0),
                Vec3::new(1.0, 0.0, 0.0),
                Vec3::new(0.0, 1.0, 0.0),
            ],
            vec![[0, 1, 2]],
        )
        .unwrap()
    }

    #[test]
    fn a_selection_is_a_mask_or_its_first_bad_index() {
        let f = Faces::from_runs(&[2, 1, 3], 6).unwrap();
        assert_eq!(
            selected_triangles(&f, &[2, 0], 6),
            Ok(vec![true, true, false, true, true, true])
        );
        assert_eq!(
            selected_triangles(&f, &[1, 1], 6),
            Ok(vec![false, false, true, false, false, false])
        );
        assert_eq!(selected_triangles(&f, &[0, 3, 9], 6), Err((1, 3)));
        assert_eq!(selected_triangles(&f, &[u32::MAX], 6), Err((0, u32::MAX)));
        // Runs of another mesh than the one masked: an error, never an index out of range.
        assert_eq!(selected_triangles(&f, &[2], 4), Err((0, 2)));
        assert_eq!(selected_triangles(&Faces::default(), &[0], 6), Err((0, 0)));
    }
}
