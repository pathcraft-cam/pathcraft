//! The faces of a 3D part a setup is to finish (M2h.13; architecture §3 "Face selections";
//! docs/oracle.md §2 step 4): the oracle's target triangles, read from the job alone.
//!
//! A face selection (`geometry.select.faces`) names faces of the part's file:
//! - **a STEP part** by face index; each face is a run of the part's triangles, in face order
//!   (`face_runs`, as the import counts them);
//! - **an STL or 3MF part** by triangle index: each entry names the planar face that holds that
//!   triangle ([`pathcraft_mesh::planar`], read here from the mesh alone). The facets of a curved
//!   surface are no face, and a selection names each face once. A thread's entry on a curved
//!   facet names the whole smooth surface the facet lies on (`PlanarFaces::surfaces`, D139),
//!   as [`crate::thread`] reads it; its target triangles are that surface's.
//!
//! The target is the union of the faces the setup's enabled operations on the part select: its
//! 3D operations (a waterline's or a raster's picked faces, M2m.6), and the 2.5D operations that take their contours from picked faces
//! (`profile`, `pocket` and `chamfer`, M2j; D135: their target is their picked faces, as the
//! waterline's). One such operation on the whole part (`select: all`) makes the whole part the
//! target. Leftover on the other faces is `unselected_leftover`; gouges are judged against the
//! whole part.
//! Nothing here reads a toolpath or the engine's own reading of the selection
//! (`engine::faces`), so a selection bug there cannot move the target with the cut (D36).
//!
//! Source: architecture §3 "Face selections" (the indices, `faces_sha256`, the runs, a mesh
//! part's faces by triangle).

use crate::Error;
use crate::code;
use crate::op_part;
use pathcraft_job::Job;
use pathcraft_job::PartFormat;
use pathcraft_job::Selection;
use pathcraft_mesh::Mesh;
use pathcraft_mesh::planar::PlanarFaces;
use pathcraft_mesh::planar::planar_faces;

/// The part's faces as the target needs them, by the part's format.
#[derive(Debug, Clone, Copy)]
pub enum PartFaces<'a> {
    /// A STEP part: its faces as runs of its `triangles` triangles, in face order, covering
    /// them exactly.
    Step {
        face_runs: &'a [usize],
        triangles: usize,
    },
    /// An STL or 3MF part: its mesh, whose planar faces a selection names by triangle.
    Mesh(&'a Mesh),
}

/// The target triangles of part `part` in setup `setup`, as a mask over its triangles (`true`:
/// of a selected face), or `None` when the whole part is the target: an enabled 3D operation on
/// it selects `all`, or none selects faces.
///
/// `faces` must match the part's format (STEP: runs; STL, 3MF: the mesh). An index past the
/// faces or triangles, a triangle of no area or on a curved surface's facet, two entries on
/// one planar face, a selection counted in another file (`faces_sha256`), a part with several
/// instances in the setup, another selection on a 3D operation, and selected faces without
/// triangles are errors at the selection, never a clamp.
pub fn target_triangles(
    job: &Job,
    setup: usize,
    part: &str,
    faces: PartFaces<'_>,
) -> Result<Option<Vec<bool>>, Error> {
    triangles_of(job, setup, part, faces, None, &[])
}

/// [`target_triangles`] over a part with bevels taken off (M2j.15, [`crate::bevel::Bevelled`]):
/// its faces are the part's, then one per chamfer on picked edges, `bevels` naming each such
/// operation's index in the setup and its face. Such a chamfer selects its bevel's face; a face
/// selection names the part's faces only.
pub fn target_triangles_bevelled(
    job: &Job,
    setup: usize,
    part: &str,
    faces: PartFaces<'_>,
    bevels: &[(usize, usize)],
) -> Result<Option<Vec<bool>>, Error> {
    triangles_of(job, setup, part, faces, None, bevels)
}

/// The triangles operation `op` of setup `setup` picks on part `part`, as
/// [`target_triangles`] reads them for it alone: `None` when it selects the whole part or does
/// not work on the part's faces (M2j.3: a profile's walls for its tabs).
pub fn op_triangles(
    job: &Job,
    setup: usize,
    op: usize,
    part: &str,
    faces: PartFaces<'_>,
) -> Result<Option<Vec<bool>>, Error> {
    triangles_of(job, setup, part, faces, Some(op), &[])
}

/// [`target_triangles`] over every operation, or over operation `only` alone.
fn triangles_of(
    job: &Job,
    setup: usize,
    part: &str,
    faces: PartFaces<'_>,
    only: Option<usize>,
    bevels: &[(usize, usize)],
) -> Result<Option<Vec<bool>>, Error> {
    let at_setup = format!("/setups/{setup}");
    let s = job.setups.get(setup).ok_or_else(|| {
        Error::new(
            code::INVALID_VALUE,
            at_setup.clone(),
            format!("the job has no setup {setup}"),
        )
    })?;
    let file = job.parts.iter().find(|p| p.id == part).ok_or_else(|| {
        Error::new(
            code::UNKNOWN_REFERENCE,
            at_setup.clone(),
            format!("the job has no part `{part}`"),
        )
    })?;
    let mesh_part = matches!(file.source.format, PartFormat::Stl | PartFormat::ThreeMf);
    let triangles = match faces {
        PartFaces::Step { triangles, .. } => triangles,
        PartFaces::Mesh(m) => m.triangle_count(),
    };
    if mesh_part != matches!(faces, PartFaces::Mesh(_)) {
        return Err(Error::new(
            code::INVALID_VALUE,
            at_setup,
            format!(
                "part `{part}` is a {:?} file, but its faces were given as {}",
                file.source.format,
                if mesh_part {
                    "STEP face runs"
                } else {
                    "a mesh"
                }
            ),
        ));
    }
    // A mesh part's planar faces, grouped once when a selection needs them.
    let mut planar: Option<PlanarFaces> = None;
    let mut mask: Option<Vec<bool>> = None;
    for (j, op) in s.operations.iter().enumerate() {
        let on_solid = op.kind.needs_solid() || op.kind.reads_faces();
        if !op.enabled
            || !on_solid
            || op_part(job, op) != Some(part)
            || only.is_some_and(|o| o != j)
        {
            continue;
        }
        let at = format!("{at_setup}/operations/{j}/geometry/select");
        // A chamfer on picked edges selects the face of its bevel, where the part has one.
        let bevel = bevels.iter().find(|&&(o, _)| o == j).map(|&(_, f)| f);
        let bevel_face;
        let selected = match (&op.geometry.select, bevel) {
            (Selection::All, _) => return Ok(None),
            (Selection::Faces(f), _) => f,
            (Selection::Edges(_), Some(f)) => {
                bevel_face = [u32::try_from(f).unwrap_or(u32::MAX)];
                &bevel_face[..]
            }
            _ => {
                return Err(Error::new(
                    code::UNSUPPORTED,
                    at,
                    format!(
                        "operation {} machines a 3D part, which it selects whole or by faces",
                        op.id
                    ),
                ));
            }
        };
        if op.geometry.faces_sha256.as_deref() != Some(file.source.sha256.as_str()) {
            return Err(Error::new(
                code::INVALID_JOB,
                format!("{at_setup}/operations/{j}/geometry/faces_sha256"),
                format!(
                    "operation {}'s faces count in another file than part `{part}`'s; choose \
                     them again",
                    op.id
                ),
            ));
        }
        if s.instances_of(part).nth(1).is_some() {
            return Err(Error::new(
                code::UNSUPPORTED,
                at,
                format!(
                    "part `{part}` has several instances in this setup; a face selection over \
                     several instances is not defined"
                ),
            ));
        }
        let m = mask.get_or_insert_with(|| vec![false; triangles]);
        let face_runs = match faces {
            PartFaces::Step { face_runs, .. } => face_runs,
            PartFaces::Mesh(mesh) => {
                let p = planar.get_or_insert_with(|| planar_faces(mesh));
                let thread = matches!(op.kind, pathcraft_job::OpKind::Thread(_));
                mesh_faces(p, selected, triangles, m, &at, &op.id, part, thread)?;
                if !m.iter().any(|&t| t) {
                    return Err(Error::new(
                        code::INVALID_JOB,
                        at,
                        format!("operation {} selects no face of part `{part}`", op.id),
                    ));
                }
                continue;
            }
        };
        let ends = runs_end(face_runs, triangles, &at)?;
        // A face selection names the part's own faces, never a bevel's.
        let own = ends.len().saturating_sub(bevels.len());
        let named = if bevel.is_some() { ends.len() } else { own };
        for (i, &face) in selected.iter().enumerate() {
            let range = usize::try_from(face)
                .ok()
                .filter(|&f| f < named)
                .and_then(|f| {
                    let end = *ends.get(f)?;
                    let start = match f.checked_sub(1) {
                        Some(b) => *ends.get(b)?,
                        None => 0,
                    };
                    Some(start..end)
                })
                .ok_or_else(|| {
                    Error::new(
                        code::INVALID_JOB,
                        format!("{at}/faces/{i}"),
                        format!(
                            "operation {} selects face {face}, but part `{part}` has {own} faces",
                            op.id,
                        ),
                    )
                })?;
            for t in m.get_mut(range).unwrap_or(&mut []) {
                *t = true;
            }
        }
        if !m.iter().any(|&t| t) {
            return Err(Error::new(
                code::INVALID_JOB,
                at,
                format!(
                    "the faces operation {} selects have no triangles in part `{part}`'s mesh",
                    op.id
                ),
            ));
        }
    }
    Ok(mask)
}

/// Marks the planar faces a mesh part's selection `selected` names by triangle (#579's
/// reading, architecture §3): each entry names the face holding that triangle. For a thread
/// (`thread`, D139, architecture §3 "A thread's faces") an entry on a curved surface's facet
/// names the whole smooth surface that facet lies on (`PlanarFaces::surfaces`), as
/// [`crate::thread`] reads it. A triangle past the mesh or of no area, any other operation's
/// entry on a curved surface's facet, and two entries on one face or surface are errors at the
/// entry.
#[allow(clippy::too_many_arguments)]
fn mesh_faces(
    p: &PlanarFaces,
    selected: &[u32],
    triangles: usize,
    m: &mut [bool],
    at: &str,
    op: &str,
    part: &str,
    thread: bool,
) -> Result<(), Error> {
    // The entry that named each face (`false`) or smooth surface (`true`) so far.
    let mut named: std::collections::BTreeMap<(bool, usize), usize> =
        std::collections::BTreeMap::new();
    for (i, &t) in selected.iter().enumerate() {
        let bad = |why: String| Error::new(code::INVALID_JOB, format!("{at}/faces/{i}"), why);
        let ti = usize::try_from(t).ok().filter(|&ti| ti < triangles).ok_or_else(|| {
            bad(format!(
                "operation {op} selects triangle {t}, but part `{part}` has {triangles} triangles"
            ))
        })?;
        let g = p.of_triangle.get(ti).copied().flatten().ok_or_else(|| {
            bad(format!(
                "operation {op} selects triangle {t} of part `{part}`, which has no area and lies on no face"
            ))
        })?;
        let face = p.faces.get(g).ok_or_else(|| {
            bad(format!(
                "triangle {t} of part `{part}` names no face (internal)"
            ))
        })?;
        let surface = p
            .surface_of(ti)
            .filter(|_| thread)
            .and_then(|s| p.surfaces.get(s).map(|tris| (s, tris)));
        let (key, tris) = match surface {
            Some((s, tris)) => ((true, s), tris),
            None if face.curved => {
                return Err(bad(format!(
                    "operation {op} selects triangle {t} of part `{part}`, a facet of a curved surface, which is no face"
                )));
            }
            None => ((false, g), &face.triangles),
        };
        if let Some(first) = named.insert(key, i) {
            return Err(bad(format!(
                "operation {op} names one face of part `{part}` twice: entries {first} and {i}"
            )));
        }
        for &k in tris {
            if let Some(x) = m.get_mut(k) {
                *x = true;
            }
        }
    }
    Ok(())
}

/// The index after each face's last triangle; an error unless the runs cover `triangles`
/// exactly.
fn runs_end(face_runs: &[usize], triangles: usize, at: &str) -> Result<Vec<usize>, Error> {
    let mut ends = Vec::with_capacity(face_runs.len());
    let mut end = 0usize;
    for &n in face_runs {
        end = end
            .checked_add(n)
            .filter(|&e| e <= triangles)
            .ok_or_else(|| {
                Error::new(
                    code::INVALID_VALUE,
                    at,
                    format!("the part's faces reach past its {triangles} triangles"),
                )
            })?;
        ends.push(end);
    }
    if end != triangles {
        return Err(Error::new(
            code::INVALID_VALUE,
            at,
            format!("the part's faces hold {end} triangles, its mesh {triangles}"),
        ));
    }
    Ok(ends)
}

#[cfg(test)]
mod tests;
