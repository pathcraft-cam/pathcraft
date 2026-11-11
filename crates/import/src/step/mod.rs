//! STEP import (native only, the `step` feature): the B-rep solid of a STEP file, tessellated by
//! PathCraft and validated before it becomes a part (architecture §3, "STEP import").
//!
//! Source: ISO 10303-21:2016 (the exchange structure: entity instances, simple and complex
//! records, strings and comments); ISO 10303-42 (geometric and topological representation:
//! `manifold_solid_brep`, `closed_shell`, `advanced_face`, `face_bound`, `edge_loop`,
//! `oriented_edge`, `edge_curve`, `vertex_point`, the conic, B-spline and swept curves and
//! surfaces); ISO 10303-41 (`si_unit`, `conversion_based_unit`, `length_measure_with_unit`,
//! `global_unit_assigned_context`); the bound of a B-spline or NURBS curve or surface by its
//! control points is the convex-hull property (L. Piegl and W. Tiller, "The NURBS Book",
//! 2nd ed., 1997, §2.3 and §4.2, positive weights). truck (`truck-stepio`, pinned in
//! `Cargo.toml`) parses the file and builds the solid's B-rep; PathCraft checks that B-rep
//! against its own reading of the file (`brep`), evaluates the curves and surfaces itself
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
//! it, and truck has been seen to drop faces and edges while still returning success. So every
//! import is validated, and any failure is an error that suggests exporting STL or 3MF:
//! * truck converted every face, edge and vertex of the solid, with the same loops as the file
//!   (a dropped edge renumbers truck's later edges, so the check is edge for edge);
//! * every face of the solid (`ADVANCED_FACE`) is meshed, with at least one triangle;
//! * the mesh of every shell is closed: after merging bit-equal vertices, every edge is used by
//!   exactly two triangles, once in each direction, and the enclosed volume is positive;
//! * the bounding boxes agree: the mesh holds every B-rep vertex, and lies within the bound of
//!   the solid's edges and of its curved surfaces (below), both within [`TOLERANCE_MM`];
//! * a panic inside truck or its parser is caught with `catch_unwind` (the one place PathCraft
//!   catches a dependency's panic; it cannot be caught on wasm, hence native only).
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
//! faceted and tessellated models are errors. `ADVANCED_FACE`s outside the solid (surface models
//! for supplemental geometry or PMI) are not part of the part and are named in a warning.
//!
//! Hostile input: the byte size, the number of entity instances and the nesting depth of
//! parentheses are capped by a linear scan before truck's recursive parser runs; the references
//! reachable from the solid are checked for cycles and depth before truck follows them; the
//! number of faces, control points, samples and triangles is capped; and PathCraft's
//! tessellation counts its steps against [`Limits::max_work`] (a deterministic bound on its time;
//! architecture §11 forbids wall-clock time below L6). truck's parse and conversion stay bounded
//! by the file caps.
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
mod predicates;
mod refine;
mod sample;
mod scan;
mod tessellate;
mod validate;
mod work;

pub use sample::block_file;
pub use sample::box_file;
pub use sample::bspline_top_file;
pub use sample::cone_file;
pub use sample::cylinder_file;
pub use sample::sphere_file;
pub use sample::torus_file;

use crate::Warning;
use pathcraft_geom::Aabb3;
use pathcraft_geom::Cancel;
use pathcraft_geom::Vec3;
use pathcraft_mesh::Mesh;
use pathcraft_mesh::stl::Units;
use std::collections::BTreeMap;
use std::fmt;
use std::str::FromStr;
use truck_stepio::r#in::ruststep::ast::DataSection;
use truck_stepio::r#in::ruststep::ast::EntityInstance;

/// The tessellation tolerance (mm): the largest distance between the mesh and the B-rep's edges
/// and faces that truck's tessellation allows. Equal to the oracle's gouge limit, so the mesh's
/// own error stays within what the verification judges anyway; the oracle report states it.
pub const TOLERANCE_MM: f64 = 0.01;

/// Caps on input-sized work (AGENTS.md rule 3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// File size in bytes.
    pub max_bytes: usize,
    /// Entity instances (statements) in the file.
    pub max_entities: usize,
    /// Nesting depth of parentheses (truck's parser recurses per level).
    pub max_nesting: usize,
    /// Length of the longest chain of references from a solid (truck recurses along them).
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
    /// truck (or its parser) panicked; the message is the panic's.
    Panicked { message: String },
    /// truck could not convert a solid.
    Conversion { id: u64, message: String },
    /// Faces of the solid that are missing from the mesh (truck dropped them).
    FacesMissing {
        declared: usize,
        meshed: usize,
        /// The first face known to be missing, when truck kept the others in order.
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
            StepError::Panicked { message } => {
                write!(f, "the STEP reader (truck) failed: {message}")
            }
            StepError::Conversion { id, message } => {
                write!(
                    f,
                    "#{id}: the STEP reader (truck) cannot convert the solid: {message}"
                )
            }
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

/// What an import found; the engine turns it into diagnostics, including the bounding box.
#[derive(Debug, Clone, PartialEq)]
pub struct StepReport {
    /// The file's unit family (it agrees with the part's `units_in_file`).
    pub units_in_file: Units,
    /// Millimetres per unit of the file's coordinates.
    pub scale: f64,
    pub solids: usize,
    pub faces: usize,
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

/// [`read`], checking `cancel` between its stages and while it tessellates (M2e.9): a set token
/// stops it with [`StepError::Cancelled`]. truck's parse and conversion run to their end.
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
    let text = scan::decode(bytes);
    let statements = scan::statements(&text, &limits)?;
    stop(cancel)?;
    let (data, unread) = tessellate::guarded(|| parse_data(scan::data_section(&statements)?))??;
    drop(statements);
    stop(cancel)?;

    let index = model::Index::new(&data.entities, &unread)?;
    let part = model::Part::read(&index, &limits)?;
    let unit = part.unit;
    if unit.family != units_in_file {
        return Err(StepError::UnitsMismatch {
            file: unit.family,
            part: units_in_file,
        });
    }

    let tolerance_file = TOLERANCE_MM / unit.scale;
    let (solids, work) = tessellate::solids(
        &index,
        &data,
        &part,
        tolerance_file,
        unit.scale,
        &limits,
        cancel,
    )?;
    stop(cancel)?;
    let mesh = validate::build(&part, &solids, unit.scale, &limits, cancel)?;
    stop(cancel)?;
    validate::bounding_boxes(&index, &part, &mesh, unit.scale)?;

    let mut warnings = Vec::new();
    if !unread.is_empty() {
        let names: Vec<String> = unread.values().take(3).map(|u| u.name.clone()).collect();
        warnings.push(Warning {
            line: unread.values().next().map(|u| u.line),
            message: format!(
                "{} entity instances the STEP parser cannot read (such as {}) are not part of the solid and were skipped",
                unread.len(),
                names.join(", ")
            ),
        });
    }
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

/// An entity instance the parser could not read: its line and entity name.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Unread {
    pub line: usize,
    pub name: String,
}

/// Parses the DATA section one instance at a time (see `scan`).
fn parse_data(
    stmts: &[scan::Statement],
) -> Result<(DataSection, BTreeMap<u64, Unread>), StepError> {
    let mut entities = Vec::with_capacity(stmts.len());
    let mut unread = BTreeMap::new();
    for s in stmts {
        let id = scan::instance_id(s).ok_or_else(|| StepError::Syntax {
            message: format!("line {}: not an entity instance", s.line),
        })?;
        match EntityInstance::from_str(&format!("{};", s.text)) {
            Ok(e) => entities.push(e),
            Err(_) => {
                let name = s
                    .text
                    .split_once('=')
                    .map(|(_, r)| r.trim_start())
                    .unwrap_or_default()
                    .chars()
                    .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
                    .collect::<String>();
                let name = if name.is_empty() {
                    "a complex instance".to_owned()
                } else {
                    name
                };
                unread.insert(id, Unread { line: s.line, name });
            }
        }
    }
    Ok((
        DataSection {
            meta: Vec::new(),
            entities,
        },
        unread,
    ))
}

/// The first 300 characters of a message (parser errors can quote much of the file).
fn shorten(s: &str) -> String {
    let mut out: String = s.chars().take(300).collect();
    if out.len() < s.len() {
        out.push('…');
    }
    out.replace('\n', " ")
}
