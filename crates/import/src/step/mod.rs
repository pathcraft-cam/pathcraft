//! STEP import (the `step` feature): the B-rep solid of a STEP file, tessellated by
//! PathCraft and validated before it becomes a part (architecture §3, "STEP import").
//!
//! Source: ISO 10303-21:2016 (the exchange structure: entity instances, simple and complex
//! records, strings and comments); ISO 10303-42 (geometric and topological representation:
//! `manifold_solid_brep`, `closed_shell`, `advanced_face`, `face_bound`, `edge_loop`,
//! `oriented_edge`, `edge_curve`, `vertex_point`, the conic, B-spline and swept curves and
//! surfaces); ISO 10303-41 (`si_unit`, `conversion_based_unit`, `length_measure_with_unit`,
//! `global_unit_assigned_context`); the bound of a B-spline or NURBS curve or surface by its
//! control points is the convex-hull property (L. Piegl and W. Tiller, "The NURBS Book",
//! 2nd ed., 1997, §2.3 and §4.2, positive weights). PathCraft's own reader (`part21`) parses
//! the file into a tree of entity instances, records and parameters; PathCraft reads the
//! solid's topology from that tree (`model`, `brep`), evaluates the curves and surfaces
//! (`geometry`, `bspline`) and tessellates the faces (`mesher`, `face`, `refine`; D52).
//!
//! The tessellation: every edge is sampled once, within half of [`TOLERANCE_MM`], and both faces
//! that use it take exactly those samples, so every shell closes by construction; every face is
//! mapped into its surface's parameter domain (continuous across seams, poles stretched to
//! lines, a face that goes round a closed surface cut open into a strip), triangulated there by
//! a constrained Delaunay triangulation that keeps every boundary sample and segment, and
//! refined until a bound on the surface's second derivatives puts every triangle within
//! [`TOLERANCE_MM`] of the surface. Faces may ask for finer samples on their edges; both faces
//! then get them.
//!
//! A wrong mesh is as dangerous as a wrong unit, because the oracle verifies faithfully against
//! it. So nothing of the solid is skipped, every import is validated, and any failure is an
//! error that suggests exporting STL or 3MF:
//! * every face, bound, loop, edge and vertex of the solid's shell is read, with its curve or
//!   surface; one that PathCraft does not read (an `OFFSET_SURFACE`, an `OFFSET_CURVE_3D`) is
//!   an error naming the entity, and the edges of every loop connect head to tail;
//! * every face of the solid (`ADVANCED_FACE`) is meshed, with at least one triangle;
//! * the mesh of every shell is closed: after merging bit-equal vertices, every edge is used by
//!   exactly two triangles, once in each direction, and the enclosed volume is positive;
//! * the bounding boxes agree: the mesh holds every B-rep vertex, and lies within the bound of
//!   the solid's edges and of its curved surfaces (below), both within [`TOLERANCE_MM`];
//! * an entity instance that breaks the grammar of ISO 10303-21 is an error when the solid
//!   needs it or when it is one the import finds by keyword (a `MANIFOLD_SOLID_BREP`, a
//!   `BREP_WITH_VOIDS`, a `NEXT_ASSEMBLY_USAGE_OCCURRENCE`, a representation that refers to the
//!   solid), and a warning naming it otherwise; a string whose control directive does not
//!   decode is read with U+FFFD and a warning, so it never hides its instance; a number out of
//!   range is an error of the file.
//!
//! The upper bound of the mesh is the union of every edge curve's bound (a line: its vertices; a
//! circle or ellipse: the conic's box; a B-spline: its control points) and of every curved
//! surface's bound (sphere, torus, B-spline and NURBS surfaces, surfaces of revolution). Planes,
//! cylinders, cones and extrusions add nothing: they are ruled, so a linear function on a face of
//! them takes its extremes on the face's edges.
//!
//! Units come from the file: the length unit of the representation that holds the solid. It must
//! be metric (an SI metre with any prefix) or inch-based (inch or foot), and agree with the
//! part's `units_in_file`; anything else is an error, never a guess. A conical surface's
//! semi-angle is in the file's plane angle unit (radian or degree). Only single-part files are
//! read: one or more `MANIFOLD_SOLID_BREP`s in one representation. Assemblies, solids with voids,
//! faceted and tessellated models are errors; a tessellated model's error names its
//! `TESSELLATED_SOLID` or `TESSELLATED_SHELL`, which holds triangles of no stated accuracy.
//! `ADVANCED_FACE`s outside the solid (surface models for supplemental geometry or PMI) are not
//! part of the part and are named in a warning.
//!
//! Hostile input: the byte size, the number of entity instances and the nesting depth of
//! parentheses are capped by a linear scan before the recursive parser runs, and the parser
//! caps the length of lists and strings and the number of parameters (`part21`); the references
//! reachable from the solid are checked for cycles and depth before they are followed; the
//! number of faces, control points, samples and triangles is capped; and PathCraft's
//! tessellation counts its steps against [`Limits::max_work`] (a deterministic bound on its time;
//! architecture §11 forbids wall-clock time below L6). The parse is linear in the file's size,
//! stays bounded by the file caps, and checks the cancellation token as it goes.
//!
//! Determinism: every point of the mesh is PathCraft's own arithmetic (transcendentals through
//! `geom::m`), so the mesh is the same on every platform; solids in entity order, faces in shell
//! order, vertices merged in first-appearance order.

mod brep;
mod bspline;
mod face;
mod geometry;
mod mesher;
mod model;
mod part21;
mod predicates;
mod refine;
mod sample;
mod tessellate;
mod validate;
mod work;

pub use sample::StarPlate;
pub use sample::block_file;
pub use sample::box_file;
pub use sample::bspline_top_file;
pub use sample::cone_file;
pub use sample::cylinder_file;
pub use sample::sphere_file;
pub use sample::star_plate_file;
pub use sample::torus_file;

use crate::Warning;
use pathcraft_geom::Aabb3;
use pathcraft_geom::Cancel;
use pathcraft_geom::Vec3;
use pathcraft_mesh::Mesh;
use pathcraft_mesh::stl::Units;
use std::fmt;

/// The tessellation tolerance (mm): the largest distance between the mesh and the B-rep's edges
/// and faces that the tessellation allows. Equal to the oracle's gouge limit, so the mesh's
/// own error stays within what the verification judges anyway; the oracle report states it.
pub const TOLERANCE_MM: f64 = 0.01;

/// Caps on input-sized work (AGENTS.md rule 3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// File size in bytes.
    pub max_bytes: usize,
    /// Entity instances (statements) in the file.
    pub max_entities: usize,
    /// Nesting depth of parentheses (the parser recurses per level).
    pub max_nesting: usize,
    /// Parameters in one list (or records in one complex instance).
    pub max_list_len: usize,
    /// Characters in one string (hex digits in one binary).
    pub max_string_len: usize,
    /// Parameters in the whole file, nested ones included (each is a node of the parsed tree,
    /// 40 bytes plus its share of the lists that hold it). This bounds the memory of the parse:
    /// the other parts of it (the text, the statements, the strings) are bounded by
    /// [`Limits::max_bytes`].
    pub max_parameters: usize,
    /// Length of the longest chain of references from a solid (the readers follow them).
    pub max_reference_depth: usize,
    /// Faces over all solids.
    pub max_faces: usize,
    /// Triangles of the mesh.
    pub max_triangles: usize,
    /// Steps of PathCraft's tessellation (evaluations, Newton iterations, triangulation and
    /// refinement steps): a deterministic bound on the import's time.
    pub max_work: u64,
}

impl Default for Limits {
    fn default() -> Self {
        Limits {
            max_bytes: 256 << 20,
            max_entities: 5_000_000,
            max_nesting: 32,
            max_list_len: 1_000_000,
            max_string_len: 1 << 20,
            // Ten times the largest file of the STEP corpus (970 875 parameters in a 5.3 MB
            // file); about 0.45 GB of parsed tree at the cap.
            max_parameters: 10_000_000,
            max_reference_depth: 64,
            max_faces: 200_000,
            max_triangles: 20_000_000,
            max_work: 400_000_000,
        }
    }
}

/// Why a STEP file was not imported. Every message ends by suggesting STL or 3MF.
#[derive(Debug, Clone, PartialEq)]
pub enum StepError {
    /// More than a limit of [`Limits`].
    TooLarge { what: &'static str, limit: usize },
    /// Parentheses nested deeper than [`Limits::max_nesting`], at a 1-based line.
    TooDeep { line: usize, limit: usize },
    /// The exchange structure could not be parsed.
    Syntax { message: String },
    /// An entity is malformed or refers to something that is not there.
    Malformed { id: Option<u64>, message: String },
    /// Something PathCraft does not import (yet).
    Unsupported { id: Option<u64>, what: String },
    /// The references from a solid form a cycle through this entity.
    Cyclic { id: u64 },
    /// The file has no `MANIFOLD_SOLID_BREP`.
    NoSolid,
    /// The solid's representation states no length unit.
    UnitsMissing,
    /// A length unit that is neither metric nor inch-based.
    UnitsUnsupported { id: u64, what: String },
    /// The representations of the solid disagree on the length unit.
    UnitsAmbiguous,
    /// The file's unit family disagrees with the part's `units_in_file`.
    UnitsMismatch { file: Units, part: Units },
    /// Faces of the solid that are missing from the mesh.
    FacesMissing {
        declared: usize,
        meshed: usize,
        /// The first face known to be missing.
        first: Option<u64>,
    },
    /// The mesh of a shell is open, non-manifold or inconsistently oriented at this edge (mm).
    NotClosed {
        shell: u64,
        at: Vec3,
        problem: &'static str,
        /// Edges that are not used exactly once in each direction.
        edges: usize,
    },
    /// The mesh of a shell encloses no positive volume (its faces point inwards).
    Inverted { shell: u64 },
    /// The mesh misses a B-rep vertex, or reaches beyond the bound of the B-rep (mm).
    BoundingBox { message: String },
    /// PathCraft cannot tessellate this face (or edge, by its id).
    Tessellation { face: u64, message: String },
    /// The import was stopped by its cancellation token ([`read_cancellable`]).
    Cancelled,
}

const HINT: &str = "export the part as STL or 3MF instead";

impl fmt::Display for StepError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let at = |id: &Option<u64>| id.map(|i| format!("#{i}: ")).unwrap_or_default();
        match self {
            StepError::TooLarge { what, limit } => write!(f, "more than {limit} {what}"),
            StepError::TooDeep { line, limit } => write!(
                f,
                "line {line}: parentheses nested deeper than {limit} levels"
            ),
            StepError::Syntax { message } => {
                write!(f, "not a readable STEP file (ISO 10303-21): {message}")
            }
            StepError::Malformed { id, message } => write!(f, "{}{message}", at(id)),
            StepError::Unsupported { id, what } => {
                write!(f, "{}{what} is not supported", at(id))
            }
            StepError::Cyclic { id } => write!(f, "#{id}: the solid's references form a cycle"),
            StepError::NoSolid => write!(
                f,
                "the file has no B-rep solid (MANIFOLD_SOLID_BREP); surface, faceted and tessellated models are not read"
            ),
            StepError::UnitsMissing => {
                write!(f, "the file does not state the length unit of the solid")
            }
            StepError::UnitsUnsupported { id, what } => write!(
                f,
                "#{id}: the length unit {what} is neither metric nor inch-based"
            ),
            StepError::UnitsAmbiguous => write!(
                f,
                "the representations of the solid state different length units"
            ),
            StepError::UnitsMismatch { file, part } => write!(
                f,
                "the file is in {} but the part's units_in_file is {} (set units_in_file to {})",
                file.name(),
                part.name(),
                file.name()
            ),
            StepError::FacesMissing {
                declared,
                meshed,
                first,
            } => {
                write!(
                    f,
                    "the solid declares {declared} faces, but only {meshed} were tessellated"
                )?;
                if let Some(id) = first {
                    write!(f, " (#{id} is missing)")?;
                }
                Ok(())
            }
            StepError::NotClosed {
                shell,
                at,
                problem,
                edges,
            } => write!(
                f,
                "#{shell}: the tessellated shell is not closed: {problem} at {at} mm ({edges} bad edges)"
            ),
            StepError::Inverted { shell } => write!(
                f,
                "#{shell}: the tessellated shell encloses no positive volume (its faces point inwards)"
            ),
            StepError::BoundingBox { message } => write!(
                f,
                "the bounding boxes of the STEP geometry and of its mesh disagree: {message}"
            ),
            StepError::Tessellation { face, message } => {
                write!(f, "#{face}: cannot be tessellated: {message}")
            }
            // Nothing is wrong with the file.
            StepError::Cancelled => return write!(f, "the import was cancelled"),
        }?;
        write!(f, "; {HINT}")
    }
}

impl std::error::Error for StepError {}

/// One edge of the B-rep as the mesh has it (`StepReport::edges`).
#[derive(Debug, Clone, PartialEq)]
pub struct StepEdge {
    /// Its tessellation from its start to its end vertex, as indices into the mesh's vertices:
    /// the very points the meshes of both its faces take along it, so the edge is a chain of
    /// the mesh's edges. A closed edge (a circle) ends where it starts.
    pub vertices: Vec<u32>,
    /// The faces whose bounds use it (indices as `StepReport::face_triangles` counts them),
    /// ascending: two on a closed shell, one where a face meets itself along a seam.
    pub faces: Vec<usize>,
}

/// What an import found; the engine turns it into diagnostics, including the bounding box.
#[derive(Debug, Clone, PartialEq)]
pub struct StepReport {
    /// The file's unit family (it agrees with the part's `units_in_file`).
    pub units_in_file: Units,
    /// Millimetres per unit of the file's coordinates.
    pub scale: f64,
    pub solids: usize,
    pub faces: usize,
    /// How many of the mesh's triangles each face of the B-rep gave, one entry per face
    /// (`faces` of them), in the faces' order: solids in entity order, a solid's faces in the
    /// order of its shell. The faces' triangles follow each other in the mesh in that order,
    /// so face `k` is the run of `face_triangles[k]` triangles after the runs before it. The
    /// order comes from the file alone, never from the tessellation: the index of a face is
    /// the same wherever and whenever the same file is read (a job's `geometry.select.faces`
    /// counts in it). A face whose triangles all collapsed when the vertices were merged has
    /// a run of 0.
    pub face_triangles: Vec<usize>,
    /// The B-rep's edges (M2j.13), one entry per edge: the solids in entity order, a solid's
    /// edges in the order its faces first use them (faces in shell order, each face's bounds
    /// and their edges in order). Like the faces', the order comes from the file alone, never
    /// from the tessellation: an edge's index is the same wherever and whenever the same file
    /// is read (a job's `geometry.select.edges` counts in it).
    pub edges: Vec<StepEdge>,
    pub triangles: usize,
    pub vertices: usize,
    /// In millimetres.
    pub bbox: Aabb3,
    /// The tessellation tolerance in millimetres ([`TOLERANCE_MM`]).
    pub tolerance: f64,
    /// Steps of tessellation work the import took (of [`Limits::max_work`]).
    pub work: u64,
    pub warnings: Vec<Warning>,
}

impl fmt::Display for StepReport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let s = self.bbox.size();
        write!(
            f,
            "STEP (units in file: {}): {} solid(s), {} faces tessellated within {} mm to {} triangles, {} vertices; bounding box {} to {} mm, size {} x {} x {} mm",
            self.units_in_file.name(),
            self.solids,
            self.faces,
            self.tolerance,
            self.triangles,
            self.vertices,
            self.bbox.min,
            self.bbox.max,
            s.x,
            s.y,
            s.z
        )
    }
}

/// Reads the B-rep solid of a STEP file as a closed mesh in millimetres. `units_in_file` is what
/// the job states; the file's own length unit must agree with it.
pub fn read(
    bytes: &[u8],
    units_in_file: Units,
    limits: Limits,
) -> Result<(Mesh, StepReport), StepError> {
    read_cancellable(bytes, units_in_file, limits, &Cancel::never())
}

/// [`read`], checking `cancel` between its stages, while it parses and while it tessellates
/// (M2e.9): a set token stops it with [`StepError::Cancelled`].
pub fn read_cancellable(
    bytes: &[u8],
    units_in_file: Units,
    limits: Limits,
    cancel: &Cancel,
) -> Result<(Mesh, StepReport), StepError> {
    stop(cancel)?;
    if bytes.len() > limits.max_bytes {
        return Err(StepError::TooLarge {
            what: "bytes",
            limit: limits.max_bytes,
        });
    }
    let exchange = part21::read(bytes, &limits, cancel)?;
    stop(cancel)?;
    import(&exchange, units_in_file, &limits, cancel)
}

/// The import of the parsed file: its solid read, tessellated and validated.
fn import(
    exchange: &part21::Exchange,
    units_in_file: Units,
    limits: &Limits,
    cancel: &Cancel,
) -> Result<(Mesh, StepReport), StepError> {
    let limits = *limits;
    let unread = &exchange.unread;
    let index = model::Index::new(&exchange.instances, unread)?;
    let part = model::Part::read(&index, &limits)?;
    let unit = part.unit;
    if unit.family != units_in_file {
        return Err(StepError::UnitsMismatch {
            file: unit.family,
            part: units_in_file,
        });
    }

    let tolerance_file = TOLERANCE_MM / unit.scale;
    let (solids, work) =
        tessellate::solids(&index, &part, tolerance_file, unit.scale, &limits, cancel)?;
    stop(cancel)?;
    let (mesh, face_triangles, edges) =
        validate::build(&part, &solids, unit.scale, &limits, cancel)?;
    stop(cancel)?;
    validate::bounding_boxes(&index, &part, &mesh, unit.scale)?;

    let mut warnings = Vec::new();
    if !unread.is_empty() {
        let names: Vec<String> = unread.values().take(3).map(|u| u.name.clone()).collect();
        warnings.push(Warning {
            line: unread.values().next().map(|u| u.line),
            message: format!(
                "{} entity instances that break the grammar of ISO 10303-21 (such as {}) are not part of the solid and were skipped",
                unread.len(),
                names.join(", ")
            ),
        });
    }
    if let Some(first) = exchange.header_unread.first() {
        warnings.push(Warning {
            line: Some(first.line),
            message: format!(
                "{} entities of the file's header cannot be read (such as {}: {}) and were skipped; the header holds no geometry",
                exchange.header_unread.len(),
                first.name,
                first.reason
            ),
        });
    }
    warnings.extend(exchange.warnings.iter().cloned());
    if part.other_faces > 0 {
        warnings.push(Warning {
            line: None,
            message: format!(
                "{} faces outside the solid (surface models, such as supplemental or PMI geometry) are not part of the imported part",
                part.other_faces
            ),
        });
    }
    let report = StepReport {
        units_in_file: unit.family,
        scale: unit.scale,
        solids: part.solids.len(),
        faces: part.face_count(),
        face_triangles,
        edges,
        triangles: mesh.triangle_count(),
        vertices: mesh.vertices().len(),
        bbox: mesh.bbox(),
        tolerance: TOLERANCE_MM,
        work,
        warnings,
    };
    Ok((mesh, report))
}

/// A checkpoint of the import: [`StepError::Cancelled`] once `cancel` is set.
#[track_caller]
fn stop(cancel: &Cancel) -> Result<(), StepError> {
    cancel.check().map_err(|_| StepError::Cancelled)
}
