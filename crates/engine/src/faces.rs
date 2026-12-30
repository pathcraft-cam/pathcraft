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
//! **A thread's faces** (D139, architecture §3 "A thread's faces"). A `thread` on a 3D part
//! takes a `faces` selection as its target: on a mesh an entry on a curved facet names the
//! whole smooth surface it lies on (`pathcraft_mesh::planar`'s surfaces, [`Faces::named_for_thread`]),
//! and the faces must be one cylinder about +Z, all the way round it, on the `side` the job
//! says, the heights within their extent ([`thread_target`]; the cylinder from
//! `pathcraft_mesh::cylinder::fit`). The pipeline checks it before anything is planned
//! ([`check_thread_faces`]).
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
use pathcraft_geom::m;
use pathcraft_job::OpKind;
use pathcraft_job::Operation;
use pathcraft_job::PartFormat;
use pathcraft_job::Selection;
use pathcraft_job::Thread;
use pathcraft_job::ThreadSide;
use pathcraft_mesh::Mesh;
use pathcraft_mesh::cylinder::ANGLE_TOL;
use pathcraft_mesh::cylinder::Cylinder;
use pathcraft_mesh::cylinder::CylinderError;
use pathcraft_mesh::cylinder::CylinderSide;
use pathcraft_mesh::cylinder::RADIAL_TOL;
use pathcraft_mesh::cylinder::fit;
use std::ops::Range;
use std::sync::Arc;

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
    /// A mesh's smooth surfaces (`pathcraft_mesh::planar`, D139): each its triangles, which a
    /// thread's entry on a curved facet names. Empty for a STEP part's faces.
    surfaces: Vec<Vec<usize>>,
    /// With `surfaces`: for each triangle, its surface, `None` off every curved facet.
    of_surface: Vec<Option<usize>>,
}

pub use pathcraft_strategy::PartEdge;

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
            ..Faces::default()
        })
    }

    /// These faces with the smooth surfaces `surfaces` of their mesh (each its triangles), which
    /// a thread's selection names by a triangle of a curved facet (D139). A triangle past the
    /// mesh or in two surfaces is an error.
    pub fn with_surfaces(mut self, surfaces: Vec<Vec<usize>>) -> Result<Faces, String> {
        let triangles = self.of_set.len();
        let mut of_surface = vec![None; triangles];
        for (k, set) in surfaces.iter().enumerate() {
            for &t in set {
                match of_surface.get_mut(t) {
                    Some(slot @ None) => *slot = Some(k),
                    Some(Some(_)) => return Err(format!("triangle {t} is in two surfaces")),
                    None => {
                        return Err(format!(
                            "triangle {t} of a surface is past the mesh's {triangles} triangles"
                        ));
                    }
                }
            }
        }
        self.surfaces = surfaces;
        self.of_surface = of_surface;
        Ok(self)
    }

    /// The triangles that a thread's selection entry `entry` names (D139), with a key that is
    /// the same for two entries naming the same faces: a STEP part's face `entry`; for a mesh,
    /// the smooth surface that triangle `entry` lies on, or else its planar face (which the
    /// cylinder fit then refuses as planar). `None` when the part has no such face.
    pub fn named_for_thread(&self, entry: usize) -> Option<(usize, Vec<usize>)> {
        if let Some(s) = self.of_surface.get(entry).copied().flatten() {
            let key = self.sets.len().checked_add(s)?;
            return Some((key, self.surfaces.get(s)?.clone()));
        }
        self.named(entry)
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
        !self.sets.is_empty() || !self.surfaces.is_empty()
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

    /// Every face a selection can name, each with the entry that names it and its triangles: a
    /// STEP part's faces by their indices; a mesh's planar faces by their first triangles and,
    /// with `thread` (D139, [`Faces::named_for_thread`]), its smooth surfaces by theirs.
    pub(crate) fn nameable(&self, thread: bool) -> Vec<(usize, Vec<usize>)> {
        if !self.is_by_triangle() {
            return (0..self.ends.len())
                .filter_map(|k| Some((k, self.triangles(k)?.collect())))
                .collect();
        }
        let surfaces = self.surfaces.iter().filter(|_| thread);
        self.sets
            .iter()
            .chain(surfaces)
            .filter_map(|t| Some((*t.first()?, t.clone())))
            .collect()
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

/// A warning for every switched-off operation of the job that keeps a `faces` or `edges`
/// selection chosen in another file than its part reads (D171, `pathcraft_job::stale_selection`):
/// the validator lets it be while the operation is off, and whoever reads the job is told.
pub(crate) fn stale_warnings(loaded: &Loaded) -> Vec<crate::Diagnostic> {
    let job = &loaded.job;
    let mut out = Vec::new();
    for (s, setup) in job.setups.iter().enumerate() {
        for (o, op) in setup.operations.iter().enumerate() {
            let part = match &op.geometry.part {
                Some(id) => job.part(id),
                None => match job.parts.as_slice() {
                    [only] => Some(only),
                    _ => None,
                },
            };
            let Some(part) = part.filter(|p| pathcraft_job::stale_selection(op, p)) else {
                continue;
            };
            out.push(crate::Diagnostic::new(
                crate::Severity::Warning,
                code::SELECTION_STALE,
                format!(
                    "operation {} is switched off and its selection was chosen in another \
                     file than part `{}` reads now; choose its faces again in the part as it \
                     is before switching it on (it cannot be switched on until then)",
                    op.id, part.id
                ),
                Some(loaded.locate(&format!("/setups/{s}/operations/{o}/geometry/select"))),
            ));
        }
    }
    out
}

/// The faces of a mesh part (STL, 3MF): its planar faces (`pathcraft_mesh::planar`), without
/// the facets of curved surfaces. Which face holds a triangle depends on the mesh alone.
pub fn mesh_faces(mesh: &Mesh) -> Faces {
    let planar = pathcraft_mesh::planar::planar_faces(mesh);
    let sets = planar
        .faces
        .into_iter()
        .filter(|f| !f.curved)
        .map(|f| f.triangles)
        .collect();
    let surfaces = planar.surfaces;
    // The grouping gives every triangle one face and one surface at most, inside the mesh.
    Faces::from_sets(sets, mesh.triangle_count())
        .and_then(|f| f.with_surfaces(surfaces))
        .unwrap_or_default()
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

/// The part whose faces operation `op` selects, read with its faces (from the session's kept
/// import when it has one); `select` locates the selection for an error.
fn selected_part<'a>(
    ctx: &Ctx,
    loaded: &'a Loaded,
    op: &Operation,
    select: &str,
) -> Result<(&'a pathcraft_job::Part, crate::load::LoadedPart), CommandError> {
    let job = &loaded.job;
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
        .at(loaded.locate(select)));
    };
    let read = crate::load::load_part_with_faces(ctx, loaded, index, part, true)?;
    Ok((part, read))
}

/// Checks the `edges` selection of operation `op` (operation `j` of setup `setup`, D137,
/// M2j.14) against its part's B-rep edges, read again here: every index names an edge of the
/// part (M2j.13's order). An index past them, and a part without edges, are `invalid_job` at the
/// index or the selection; nothing is clamped or dropped (rule 2). Gives the part's edges and
/// face runs for the strategy (M2j.16); `None` for another selection.
pub(crate) fn check_edges(
    ctx: &Ctx,
    loaded: &Loaded,
    setup: usize,
    j: usize,
    op: &Operation,
) -> Result<Option<Arc<pathcraft_strategy::PartEdges>>, CommandError> {
    let Selection::Edges(selected) = &op.geometry.select else {
        return Ok(None);
    };
    let select = format!("/setups/{setup}/operations/{j}/geometry/select/edges");
    let (part, read) = selected_part(ctx, loaded, op, &select)?;
    let n = read.faces.edges().len();
    if n == 0 {
        return Err(CommandError::new(
            code::INVALID_JOB,
            format!(
                "operation {} selects edges of part `{}`, which has none: only a STEP part's \
                 B-rep edges can be picked",
                op.id, part.id
            ),
        )
        .at(loaded.locate(&select)));
    }
    for (i, &edge) in selected.iter().enumerate() {
        if usize::try_from(edge).map_or(true, |e| e >= n) {
            return Err(CommandError::new(
                code::INVALID_JOB,
                format!(
                    "operation {} selects edge {edge}, but part `{}` has {n} edges (0 to {})",
                    op.id,
                    part.id,
                    n - 1
                ),
            )
            .at(loaded.locate(&format!("{select}/{i}"))));
        }
    }
    Ok(Some(Arc::new(pathcraft_strategy::PartEdges {
        edges: read.faces.edges().to_vec(),
        face_runs: read.faces.runs(),
    })))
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
    // A thread's faces are checked as its target (D139, [`check_thread_faces`]).
    if matches!(op.kind, OpKind::Thread(_)) {
        return Ok(None);
    }
    let select = format!("/setups/{setup}/operations/{j}/geometry/select/faces");
    let (part, read) = selected_part(ctx, loaded, op, &select)?;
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

pub use pathcraft_strategy::thread::ThreadOnFaces;

/// Why a thread's faces are no target ([`thread_target`]): the code, the pointer under the
/// operation's, and the message.
#[derive(Debug, Clone, PartialEq)]
pub struct ThreadFacesError {
    pub code: &'static str,
    /// Relative to the operation: `/geometry/select/faces/2`, `/kind/thread/side`, ...
    pub at: String,
    pub message: String,
}

/// The target of a thread `t` on the faces `selected` (the job's entries) of a part whose faces
/// are `faces` and whose mesh in the workpiece frame is `mesh`, with the job's `heights` (in the
/// workpiece frame). In order: every entry names a face or a mesh's smooth surface, no two the
/// same; the faces are one cylinder (`pathcraft_mesh::cylinder::fit`, within the owner's
/// tolerances); its axis is +Z within [`ANGLE_TOL`] (`unsupported_axis_mode` otherwise, rule
/// 7); the faces close the circle about it ([`open_arc`]: a thread is cut all the way round);
/// `side` agrees with the faces (a hole is `internal`, a boss `external`); the given heights
/// lie within the faces' extent along the axis (by [`RADIAL_TOL`]), the bottom below the top.
pub fn thread_target(
    t: &Thread,
    faces: &Faces,
    mesh: &Mesh,
    selected: &[u32],
    heights: &pathcraft_job::Heights,
) -> Result<ThreadOnFaces, ThreadFacesError> {
    let by_triangle = faces.is_by_triangle();
    let name = |entry: u32| {
        if by_triangle {
            format!("the face of triangle {entry}")
        } else {
            format!("face {entry}")
        }
    };
    let names = selected
        .iter()
        .map(|&e| name(e))
        .collect::<Vec<_>>()
        .join(", ");
    let at_entry = |i: usize| format!("/geometry/select/faces/{i}");
    let mut lists: Vec<Vec<usize>> = Vec::with_capacity(selected.len());
    let mut keys: std::collections::BTreeMap<usize, usize> = std::collections::BTreeMap::new();
    for (i, &entry) in selected.iter().enumerate() {
        let Some((key, tris)) = usize::try_from(entry)
            .ok()
            .and_then(|e| faces.named_for_thread(e))
        else {
            let what = if by_triangle {
                format!(
                    "triangle {entry}, which is past the mesh's {} triangles or on no face",
                    faces.mesh_triangles().unwrap_or(0)
                )
            } else {
                format!("face {entry}, but the part has {} faces", faces.len())
            };
            return Err(ThreadFacesError {
                code: code::INVALID_JOB,
                at: at_entry(i),
                message: format!("the thread selects {what}"),
            });
        };
        if let Some(&before) = keys.get(&key) {
            return Err(ThreadFacesError {
                code: code::INVALID_JOB,
                at: at_entry(i),
                message: format!(
                    "{} is the face entry {before} already names: a smooth surface is named \
                     once, by one of its triangles",
                    name(entry)
                ),
            });
        }
        keys.insert(key, i);
        lists.push(tris);
    }
    let refs: Vec<&[usize]> = lists.iter().map(Vec::as_slice).collect();
    let cylinder = match fit(mesh, &refs) {
        Ok(c) => c,
        Err(whole) => {
            // The entry to blame is the first whose faces break the ones before it: the first
            // prefix of the selection that is no cylinder for another reason than being too
            // little of one (planar, no circle). Only on this error path, at most one fit per
            // entry (the job bounds the entries).
            let blamed = (2..=refs.len()).find_map(|k| {
                let prefix = refs.get(..k)?;
                match fit(mesh, prefix) {
                    Err(
                        e @ (CylinderError::NotAcrossAxis { .. }
                        | CylinderError::OffRadius { .. }
                        | CylinderError::MixedSides { .. }
                        | CylinderError::UnknownTriangle { .. }),
                    ) => Some((k - 1, e)),
                    _ => None,
                }
            });
            let why = |e: &CylinderError| match e {
                CylinderError::Empty => "they hold no triangle of any area".to_string(),
                CylinderError::NoCircle => "their section is no circle".to_string(),
                CylinderError::Planar => "they are planar".to_string(),
                CylinderError::UnknownTriangle { .. } => e.to_string(),
                CylinderError::NotAcrossAxis { .. } => {
                    "it does not face across the axis of the faces before it".to_string()
                }
                CylinderError::OffRadius { off, .. } => format!(
                    "it lies {off:.4} mm off the cylinder of the faces before it (more than \
                     {RADIAL_TOL} mm)"
                ),
                CylinderError::MixedSides { .. } => {
                    "it faces the other way: the faces are not one hole or one boss".to_string()
                }
            };
            let (at, message) = match blamed.and_then(|(i, e)| Some((i, *selected.get(i)?, e))) {
                Some((i, entry, e)) => (
                    at_entry(i),
                    format!(
                        "{names} are not one cylinder, which a thread is cut on: {}: {}",
                        name(entry),
                        why(&e)
                    ),
                ),
                None => (
                    "/geometry/select/faces".to_string(),
                    format!(
                        "{names} are not one cylinder, which a thread is cut on: {}",
                        why(&whole)
                    ),
                ),
            };
            return Err(ThreadFacesError {
                code: code::INVALID_JOB,
                at,
                message,
            });
        }
    };
    let axis = cylinder.axis.get();
    if axis.z < m::cos(ANGLE_TOL) {
        return Err(ThreadFacesError {
            code: code::UNSUPPORTED_AXIS_MODE,
            at: "/geometry/select/faces".to_string(),
            message: format!(
                "{names} lie on a cylinder about the axis ({:.6}, {:.6}, {:.6}); this build \
                 cuts threads about +Z only",
                axis.x, axis.y, axis.z
            ),
        });
    }
    if let Some(covered) = open_arc(mesh, &lists, &cylinder) {
        return Err(ThreadFacesError {
            code: code::INVALID_JOB,
            at: "/geometry/select/faces".to_string(),
            message: format!(
                "{names} {} only {covered:.1}° of their cylinder, of diameter {:.4}; \
                 a thread is cut all the way round, so select faces that close the circle",
                if selected.len() == 1 {
                    "covers"
                } else {
                    "cover"
                },
                cylinder.diameter
            ),
        });
    }
    let (faces_side, wrong) = match (cylinder.side, t.side) {
        (CylinderSide::Hole, ThreadSide::External) => ("a hole", "external"),
        (CylinderSide::Boss, ThreadSide::Internal) => ("a boss", "internal"),
        _ => ("", ""),
    };
    if !wrong.is_empty() {
        return Err(ThreadFacesError {
            code: code::INVALID_JOB,
            at: "/kind/thread/side".to_string(),
            message: format!(
                "{names} are {faces_side} of diameter {:.4}, which takes no {wrong} thread; \
                 set `side` to `{}` or select other faces",
                cylinder.diameter,
                if wrong == "external" {
                    "internal"
                } else {
                    "external"
                }
            ),
        });
    }
    let lo = cylinder.base.z;
    let hi = lo + cylinder.length * axis.z;
    let within = |z: f64| z >= lo - RADIAL_TOL && z <= hi + RADIAL_TOL;
    for (field, value) in [("bottom", heights.bottom), ("top", heights.top)] {
        if let Some(z) = value
            && !within(z)
        {
            return Err(ThreadFacesError {
                code: code::INVALID_JOB,
                at: format!("/heights/{field}"),
                message: format!(
                    "{z} is outside the selected faces, which run from {lo:.4} to {hi:.4} \
                     along the thread's axis; leave it out to take the faces' {}",
                    if field == "bottom" { "bottom" } else { "top" }
                ),
            });
        }
    }
    let (bottom, top) = (heights.bottom.unwrap_or(lo), heights.top.unwrap_or(hi));
    if bottom >= top {
        return Err(ThreadFacesError {
            code: code::INVALID_JOB,
            at: "/heights/bottom".to_string(),
            message: format!("the thread's bottom {bottom} is not below its top {top}"),
        });
    }
    Ok(ThreadOnFaces {
        cylinder,
        bottom,
        top,
    })
}

/// How much of the circle about `cylinder`'s axis the triangles `lists` cover, when they leave
/// part of it open: `None` when they close it. A thread is a full helix about the axis, so
/// faces that are only part of a cylinder (a rounded corner, a pocket's corner radius) are no
/// target: the helix would cut through the material where the faces are missing, and only the
/// verifier would say so, as gouges.
///
/// The test reads the vertices' angles about the axis and the largest gap between neighbours
/// round the circle. A closed ring of facets leaves no gap wider than one facet spans, however
/// fine or coarse the tessellation is, so the bound comes from the mesh itself: twice the
/// widest angle any one selected triangle spans. A fixed angle would refuse a coarse but closed
/// ring or accept a missing sliver of a fine one.
fn open_arc(mesh: &Mesh, lists: &[Vec<usize>], cylinder: &Cylinder) -> Option<f64> {
    let axis = cylinder.axis.get();
    let helper = if axis.x.abs() < 0.9 {
        pathcraft_geom::Vec3::new(1.0, 0.0, 0.0)
    } else {
        pathcraft_geom::Vec3::new(0.0, 1.0, 0.0)
    };
    let u = axis.cross(helper);
    let u = u * (1.0 / u.length());
    let v = axis.cross(u);
    let angle = |i: u32| -> Option<f64> {
        let d = *mesh.vertices().get(usize::try_from(i).ok()?)? - cylinder.base;
        Some(m::atan2(d.dot(v), d.dot(u)))
    };
    // The largest gap between neighbours of `angles` round the circle (sorted ascending).
    let widest_gap = |angles: &[f64]| -> f64 {
        let (Some(&first), Some(&last)) = (angles.first(), angles.last()) else {
            return std::f64::consts::TAU;
        };
        angles
            .windows(2)
            .filter_map(|w| Some(w.get(1)? - w.first()?))
            .fold(first + std::f64::consts::TAU - last, f64::max)
    };
    let mut all = Vec::new();
    let mut step = 0.0_f64;
    for &t in lists.iter().flatten() {
        let Some(tri) = mesh.triangles().get(t) else {
            continue;
        };
        let mut own = Vec::with_capacity(3);
        for &i in tri {
            if let Some(a) = angle(i) {
                own.push(a);
            }
        }
        own.sort_by(f64::total_cmp);
        // What the triangle spans round the circle: all of it but its own widest gap.
        step = step.max(std::f64::consts::TAU - widest_gap(&own));
        all.extend(own);
    }
    all.sort_by(f64::total_cmp);
    let gap = widest_gap(&all);
    (gap > 2.0 * step).then(|| (std::f64::consts::TAU - gap).to_degrees())
}

/// Checks a thread's `faces` selection (operation `j` of setup `setup`, D139) against its part,
/// read again here: [`thread_target`] on the part in the workpiece frame (`wcs_origin`), every
/// error located in the job. `None` for any other operation or selection.
pub(crate) fn check_thread_faces(
    ctx: &Ctx,
    loaded: &Loaded,
    setup: usize,
    j: usize,
    op: &Operation,
    wcs_origin: pathcraft_geom::Vec3,
) -> Result<Option<ThreadOnFaces>, CommandError> {
    let (OpKind::Thread(t), Selection::Faces(selected)) = (&op.kind, &op.geometry.select) else {
        return Ok(None);
    };
    let at_op = format!("/setups/{setup}/operations/{j}");
    let select = format!("{at_op}/geometry/select/faces");
    let (part, read) = selected_part(ctx, loaded, op, &select)?;
    let crate::PartGeom::Solid(m) = &read.geom else {
        return Err(CommandError::new(
            code::INVALID_JOB,
            format!(
                "part `{}` is a drawing; a thread's faces are a 3D part's",
                part.id
            ),
        )
        .at(loaded.locate(&select)));
    };
    if read.faces.is_empty() && !read.faces.is_by_triangle() {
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
    let mesh = crate::pipeline::solid_in_workpiece(m, wcs_origin)?;
    thread_target(t, &read.faces, &mesh, selected, &op.heights)
        .map(Some)
        .map_err(|e| {
            CommandError::new(e.code, format!("operation {}: {}", op.id, e.message))
                .at(loaded.locate(&format!("{at_op}{}", e.at)))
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
