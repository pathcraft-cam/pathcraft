//! The faces of a 3D part that a `faces` selection names (M2h.11, architecture §3 "Face
//! selections").
//!
//! A face is a run of the part's triangles: face `k` is the triangles after those of the faces
//! before it. For a STEP part the faces are its B-rep faces as the import tessellated them
//! (`pathcraft_import::step::StepReport::face_triangles`): the solids in the order of the
//! file's entity names, each solid's faces in the order of its shell. That order is read from
//! the file and does not depend on the tessellation, so a face's index is the same wherever
//! and whenever the same file is read.
//!
//! A mesh part (STL, 3MF) states no faces, so its faces are its planar faces as
//! `pathcraft_mesh::planar::planar_faces` groups its triangles ([`mesh_faces`]): the groups of
//! coplanar triangles, without the facets of curved surfaces, which are not offered. Their
//! triangles are not runs, and the group order is the grouping's, so a selection does not count
//! them: it names a face by one of its triangles, any of them, by the triangle's index in the
//! file ([`Faces::is_by_triangle`]). Which group a triangle falls in depends on the mesh alone
//! (the planar module's contract), so the name holds wherever and whenever the same file is
//! read; a front end records each face's first triangle.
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

/// The faces of a solid: a STEP part's as runs of its triangles in face order, or a mesh's
/// planar faces as sets of its triangles.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Faces {
    /// The index after each face's last triangle, ascending: face `k` is `ends[k-1]..ends[k]`.
    /// Empty for a mesh's faces.
    ends: Vec<usize>,
    /// A mesh's planar faces: each its triangles, ascending, the faces in the order of their
    /// first triangles. Empty for a STEP part's faces.
    sets: Vec<Vec<usize>>,
    /// With `sets`: for each triangle, its face (an index into `sets`), `None` for a triangle of
    /// a curved surface.
    of_set: Vec<Option<usize>>,
    /// A STEP part's B-rep edges (M2j.13), in the import's order
    /// (`pathcraft_import::step::StepReport::edges`); none for a mesh's faces.
    edges: Vec<PartEdge>,
}

/// One B-rep edge of a STEP part: its chain of the mesh's vertices (indices, which a placement
/// keeps) and the faces whose bounds use it, ascending.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PartEdge {
    pub vertices: Vec<u32>,
    pub faces: Vec<usize>,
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
        Ok(Faces {
            ends,
            ..Faces::default()
        })
    }

    /// The faces that are the triangle sets `sets` of a mesh of `triangles` triangles: each set
    /// one face, none twice, no triangle past the mesh (anything else is an error). The faces
    /// are ordered by their first triangles; an empty set is dropped.
    pub fn from_sets(mut sets: Vec<Vec<usize>>, triangles: usize) -> Result<Faces, String> {
        sets.retain(|s| !s.is_empty());
        for s in &mut sets {
            s.sort_unstable();
            s.dedup();
        }
        sets.sort_unstable_by_key(|s| s.first().copied());
        let mut of_set = vec![None; triangles];
        for (k, set) in sets.iter().enumerate() {
            for &t in set {
                match of_set.get_mut(t) {
                    Some(slot @ None) => *slot = Some(k),
                    Some(Some(_)) => {
                        return Err(format!("triangle {t} is in two faces"));
                    }
                    None => {
                        return Err(format!(
                            "triangle {t} of a face is past the mesh's {triangles} triangles"
                        ));
                    }
                }
            }
        }
        Ok(Faces {
            ends: Vec::new(),
            sets,
            of_set,
            edges: Vec::new(),
        })
    }

    /// The faces with the part's B-rep edges `edges`, checked against a mesh of `vertices`
    /// vertices: an edge naming a vertex past the mesh, a face past the faces, or fewer than two
    /// vertices is an error (they come from an import; nothing past the mesh is ever named).
    pub fn with_edges(mut self, edges: Vec<PartEdge>, vertices: usize) -> Result<Faces, String> {
        for (i, e) in edges.iter().enumerate() {
            if e.vertices.len() < 2 {
                return Err(format!("edge {i} has fewer than two points"));
            }
            if let Some(v) = e.vertices.iter().find(|&&v| v as usize >= vertices) {
                return Err(format!(
                    "edge {i} names vertex {v}, the mesh has {vertices} vertices"
                ));
            }
            if let Some(f) = e.faces.iter().find(|&&f| f >= self.len()) {
                return Err(format!(
                    "edge {i} names face {f}, the part has {} faces",
                    self.len()
                ));
            }
        }
        self.edges = edges;
        Ok(self)
    }

    /// The part's B-rep edges (a STEP part's; none for a mesh), in the import's order.
    pub fn edges(&self) -> &[PartEdge] {
        &self.edges
    }

    /// Whether a selection names these faces by a triangle of each (a mesh's planar faces)
    /// rather than by their indices (a STEP part's faces).
    pub fn is_by_triangle(&self) -> bool {
        !self.sets.is_empty()
    }

    /// A mesh's faces as sets of triangles, in the order of their first triangles
    /// (`view.scene`'s `planar_faces`); empty for a STEP part's faces.
    pub fn sets(&self) -> &[Vec<usize>] {
        &self.sets
    }

    /// How many triangles the mesh these faces count in has; `None` without faces.
    pub fn mesh_triangles(&self) -> Option<usize> {
        if self.is_by_triangle() {
            return Some(self.of_set.len());
        }
        self.ends.last().copied()
    }

    /// How many faces the part has.
    pub fn len(&self) -> usize {
        self.ends.len().max(self.sets.len())
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The triangles of the face that the selection entry `entry` names: for a STEP part face
    /// `entry`, for a mesh the face that holds triangle `entry`; with the face's index. `None`
    /// when the part has no such face (an index past its faces, a triangle past its mesh or on a
    /// curved surface).
    pub fn named(&self, entry: usize) -> Option<(usize, Vec<usize>)> {
        if self.is_by_triangle() {
            let k = (*self.of_set.get(entry)?)?;
            return Some((k, self.sets.get(k)?.clone()));
        }
        Some((entry, self.triangles(entry)?.collect()))
    }

    /// The triangles of a STEP part's face `face` (indices into the part's mesh); `None` when
    /// the part has no such face, and for a mesh's faces (see [`Faces::named`]). A face may be
    /// empty (its triangles collapsed in the import).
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
        if self.is_by_triangle() {
            return *self.of_set.get(triangle)?;
        }
        let face = self.ends.partition_point(|&end| end <= triangle);
        (face < self.ends.len()).then_some(face)
    }

    /// How many triangles each face has, in face order (`view.scene`'s `face_triangles`);
    /// empty for a mesh's faces.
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

/// The faces of a mesh part (STL, 3MF): its planar faces (`pathcraft_mesh::planar`), without
/// the facets of curved surfaces. Which face holds a triangle depends on the mesh alone.
pub(crate) fn mesh_faces(mesh: &Mesh) -> Faces {
    let planar = pathcraft_mesh::planar::planar_faces(mesh);
    let sets = planar
        .faces
        .into_iter()
        .filter(|f| !f.curved)
        .map(|f| f.triangles)
        .collect();
    // The grouping gives every triangle one face at most, inside the mesh.
    Faces::from_sets(sets, mesh.triangle_count()).unwrap_or_default()
}

/// Why a part of `format` offers no faces to select, for a message; `None` for a format whose
/// parts have faces.
pub fn no_faces_reason(format: PartFormat) -> Option<&'static str> {
    match format {
        PartFormat::Step => None,
        PartFormat::Stl | PartFormat::ThreeMf => Some(
            "it is a mesh (STL or 3MF) without a planar face (the facets of curved surfaces \
             are not offered); a STEP file of the part has its faces",
        ),
        PartFormat::Dxf | PartFormat::Svg => {
            Some("it is a 2D drawing, which has curves and regions")
        }
    }
}

/// Why a selection's entry names no face ([`selected_triangles`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BadEntry {
    /// Entry `.0` (value `.1`) names no face of the part.
    NoFace(usize, u32),
    /// Entry `.0` (value `.1`) names the same face as entry `.2` (two triangles of one mesh
    /// face).
    SameFace(usize, u32, usize),
}

/// The triangles of the part that the selection entries `selected` name, as a mask over the
/// part's triangles (`true`: of a selected face), or the first entry that names no face of the
/// part or one an earlier entry names.
pub fn selected_triangles(
    faces: &Faces,
    selected: &[u32],
    triangles: usize,
) -> Result<Vec<bool>, BadEntry> {
    let mut mask = vec![false; triangles];
    let mut named: std::collections::BTreeMap<usize, usize> = std::collections::BTreeMap::new();
    for (i, &entry) in selected.iter().enumerate() {
        let (face, tris) = usize::try_from(entry)
            .ok()
            .and_then(|e| faces.named(e))
            .ok_or(BadEntry::NoFace(i, entry))?;
        // A face index twice is the job's to refuse (`Job::validate`, none twice); two
        // triangles of one mesh face are only seen here.
        if let Some(&before) = named.get(&face).filter(|_| faces.is_by_triangle()) {
            return Err(BadEntry::SameFace(i, entry, before));
        }
        named.insert(face, i);
        for t in tris {
            *mask.get_mut(t).ok_or(BadEntry::NoFace(i, entry))? = true;
        }
    }
    Ok(mask)
}

/// The selection entry whose face each of the part's `triangles` triangles belongs to (`None`:
/// none), for the entries `selected` (M2h.12, `Context::faces`): a STEP part's face index, or
/// for a mesh the triangle that names its face ([`Faces::named`]). The strategy knows the
/// selection by its entries, so a triangle carries its entry's value. Entries that name no
/// face are left out here: [`selected_triangles`] refuses them first.
pub fn selected_face_of(faces: &Faces, selected: &[u32], triangles: usize) -> Vec<Option<u32>> {
    let mut of = vec![None; triangles];
    for &entry in selected {
        let Some((_, tris)) = usize::try_from(entry).ok().and_then(|e| faces.named(e)) else {
            continue;
        };
        for t in tris {
            if let Some(slot) = of.get_mut(t) {
                *slot = Some(entry);
            }
        }
    }
    of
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
    let by_triangle = read.faces.is_by_triangle();
    selected_triangles(&read.faces, selected, triangles).map_err(|bad| {
        let (i, message) = match bad {
            BadEntry::NoFace(i, entry) if by_triangle => (
                i,
                format!(
                    "operation {} selects the face of triangle {entry}, but part `{}` \
                         (a mesh) has {triangles} triangles (0 to {}) and that one lies on no \
                         planar face: past the mesh or on a curved surface, whose facets are \
                         not offered",
                    op.id,
                    part.id,
                    triangles.saturating_sub(1)
                ),
            ),
            BadEntry::NoFace(i, face) => (
                i,
                format!(
                    "operation {} selects face {face}, but part `{}` has {} faces (0 to {})",
                    op.id,
                    part.id,
                    read.faces.len(),
                    read.faces.len().saturating_sub(1)
                ),
            ),
            BadEntry::SameFace(i, entry, before) => (
                i,
                format!(
                    "operation {} selects the face of triangle {entry}, which entry {before} \
                         already selects: a mesh's face is named once, by one of its triangles",
                    op.id
                ),
            ),
        };
        CommandError::new(code::INVALID_JOB, message).at(loaded.locate(&format!("{select}/{i}")))
    })?;
    Ok(Some(selected_face_of(&read.faces, selected, triangles)))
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
        assert_eq!(
            selected_triangles(&f, &[0, 3, 9], 6),
            Err(BadEntry::NoFace(1, 3))
        );
        assert_eq!(
            selected_triangles(&f, &[u32::MAX], 6),
            Err(BadEntry::NoFace(0, u32::MAX))
        );
        // Runs of another mesh than the one masked: an error, never an index out of range.
        assert_eq!(selected_triangles(&f, &[2], 4), Err(BadEntry::NoFace(0, 2)));
        assert_eq!(
            selected_triangles(&Faces::default(), &[0], 6),
            Err(BadEntry::NoFace(0, 0))
        );
    }

    /// A mesh's faces are sets of triangles; a selection names each by any one of its
    /// triangles, once.
    #[test]
    fn a_mesh_face_is_named_by_a_triangle_of_it() {
        // Triangles 0 and 3 one face, 1 and 4 another; 2 on a curved surface; 5 past them.
        let f = Faces::from_sets(vec![vec![4, 1], vec![], vec![3, 0]], 5).unwrap();
        assert!(f.is_by_triangle());
        assert_eq!(f.len(), 2);
        assert_eq!(f.sets(), &[vec![0, 3], vec![1, 4]]);
        assert_eq!(f.named(3), Some((0, vec![0, 3])));
        assert_eq!(f.named(1), Some((1, vec![1, 4])));
        assert_eq!(f.named(2), None);
        assert_eq!(f.named(5), None);
        assert_eq!(f.named(usize::MAX), None);
        assert_eq!(f.face_of(4), Some(1));
        assert_eq!(f.face_of(2), None);
        assert_eq!(f.triangles(0), None);
        assert!(f.runs().is_empty());
        assert_eq!(
            selected_triangles(&f, &[4], 5),
            Ok(vec![false, true, false, false, true])
        );
        assert_eq!(
            selected_triangles(&f, &[0, 1], 5).map(|m| m.iter().filter(|t| **t).count()),
            Ok(4)
        );
        assert_eq!(
            selected_triangles(&f, &[0, 2], 5),
            Err(BadEntry::NoFace(1, 2))
        );
        assert_eq!(
            selected_triangles(&f, &[1, 0, 4], 5),
            Err(BadEntry::SameFace(2, 4, 0))
        );
        assert_eq!(selected_triangles(&f, &[9], 5), Err(BadEntry::NoFace(0, 9)));
        // Sets that overlap or reach past the mesh are an error, never a face.
        assert!(Faces::from_sets(vec![vec![0, 1], vec![1]], 5).is_err());
        assert!(Faces::from_sets(vec![vec![5]], 5).is_err());
        assert!(Faces::from_sets(vec![vec![usize::MAX]], 5).is_err());
    }

    /// A mesh's faces are its planar faces: a cube's six sides, every triangle on one; the
    /// facets of a curved surface are none.
    #[test]
    fn mesh_faces_are_the_planar_faces_without_curved_ones() {
        use pathcraft_geom::Vec3;
        let v: Vec<Vec3> = (0..8)
            .map(|i| {
                Vec3::new(
                    f64::from(i & 1) * 10.0,
                    f64::from((i >> 1) & 1) * 10.0,
                    f64::from((i >> 2) & 1) * 10.0,
                )
            })
            .collect();
        let quads: [[u32; 4]; 6] = [
            [0, 2, 3, 1],
            [4, 5, 7, 6],
            [0, 1, 5, 4],
            [2, 6, 7, 3],
            [0, 4, 6, 2],
            [1, 3, 7, 5],
        ];
        let tris: Vec<[u32; 3]> = quads
            .iter()
            .flat_map(|q| [[q[0], q[1], q[2]], [q[0], q[2], q[3]]])
            .collect();
        let cube = Mesh::new(v, tris).unwrap();
        let f = mesh_faces(&cube);
        assert!(f.is_by_triangle());
        assert_eq!(f.len(), 6);
        for (k, set) in f.sets().iter().enumerate() {
            assert_eq!(set.len(), 2, "{set:?}");
            // Each side's two triangles, wherever in the file the side's triangles are.
            assert!(set.iter().all(|&t| f.face_of(t) == Some(k)));
        }
        assert_eq!(f.sets()[0], vec![0, 1]);
        // The same mesh, the same faces.
        assert_eq!(mesh_faces(&cube), f);
        // A single triangle is a planar face of its own.
        assert_eq!(mesh_faces(&unit_triangle()).len(), 1);
    }
}
