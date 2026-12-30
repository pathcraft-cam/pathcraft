//! `view.scene`: what the 3D view draws (architecture §9.1): the parts and the stock of a setup
//! in its workpiece frame, and the program of the last `toolpath.generate` or `job.run` on the
//! job as segments by move class. A setup that turns the part on a rotary axis (M6.14) also
//! gets the axis, its clearance cylinder and each operation's index position with the motion
//! into its operation frame, and with `op` the whole scene comes in that operation's frame: the
//! part, the stock's box and the toolpath's poses as they stand at its index angle. Bulk data is base64 of little-endian arrays, so a
//! million-segment toolpath stays a few tens of megabytes of JSON.

use crate::Call;
use crate::Command;
use crate::CommandDocs;
use crate::CommandError;
use crate::Ctx;
use crate::Diagnostic;
use crate::Example;
use crate::Expect;
use crate::Location;
use crate::Output;
use crate::Severity;
use crate::base64;
use crate::code;
use crate::load::JobSource;
use crate::load::PartGeom;
use crate::load::load_job;
use crate::pipeline;
use crate::preview;
use crate::preview::MoveClass;
use crate::preview::Span;
use pathcraft_geom::Aabb3;
use pathcraft_geom::Iso3;
use pathcraft_geom::Polyline;
use pathcraft_geom::Vec3;
use schemars::JsonSchema;
use serde::Deserialize;
use serde::Serialize;

pub struct Scene;

/// Default chord tolerance of arcs in the preview, mm.
pub const DEFAULT_TOLERANCE: f64 = 0.01;
/// Default segment limit of the preview.
pub const DEFAULT_MAX_SEGMENTS: usize = 4_000_000;
/// Most chords of a drawing's curves, together.
const MAX_DRAWING_POINTS: usize = 4_000_000;

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SceneParams {
    /// Path of the job file. Give this, `session` or `job`.
    #[serde(default)]
    pub path: Option<String>,
    /// True: the job open in the session, with its unsaved edits.
    #[serde(default)]
    pub session: bool,
    /// The job itself.
    #[serde(default)]
    pub job: Option<serde_json::Value>,
    /// The setup id. Default: the job's only setup.
    #[serde(default)]
    pub setup: Option<String>,
    /// Chord tolerance for arcs and curves, mm (0.0001 to 10). Default 0.01.
    #[serde(default)]
    pub tolerance: Option<f64>,
    /// Most toolpath segments to send (1 to 16 000 000); a longer preview is an error, never
    /// cut short. Default 4 000 000.
    #[serde(default)]
    pub max_segments: Option<usize>,
    /// An operation id of the setup: the scene in that operation's frame (its index position
    /// on a rotary setup, where the tool axis is +Z). Default: the workpiece frame.
    #[serde(default)]
    pub op: Option<String>,
}

/// Which frame the coordinates are in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Frame {
    /// The setup's workpiece frame (its WCS), as the toolpath.
    Workpiece,
    /// The job frame: the job has no setup yet.
    Job,
    /// The frame of operation `operation` (`op`): the workpiece frame turned to its index
    /// position, the tool axis +Z; the workpiece frame for an operation with a fixed axis.
    Operation,
}

/// A rotary setup's axis, clearance cylinder and index positions (architecture §12.1).
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct RotaryView {
    /// The rotary joint that turns the part (its G-code letter).
    pub joint: String,
    /// A point of the joint's axis, in the scene's frame: the WCS origin (D63).
    pub axis_point: [f64; 3],
    /// The joint's direction (unit; positive turns by the right-hand rule), in the scene's
    /// frame. The turn to an index position leaves the axis where it is.
    pub axis_dir: [f64; 3],
    /// The clearance cylinder's radius about the axis (`safe_r`, D64), mm.
    pub safe_r: f64,
    /// The radius links stay outside of (`clearance_r`, D64), mm.
    pub clearance_r: f64,
    /// Each operation of the setup, in the job's order, at its index position. An operation
    /// whose tool axis turns as it cuts (`wrapped`, `simultaneous`) stands at no one angle and
    /// is left out: unplaced, never shown at 0°.
    pub operations: Vec<IndexView>,
    /// Each operation of the setup whose drawing is wrapped onto a cylinder about the axis
    /// (`tool_axis.wrapped`), in the job's order, with that cylinder.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub wrapped: Vec<WrapView>,
}

/// The cylinder a wrapped operation's drawing lies on (architecture §12.1, D145), in the
/// workpiece frame: the drawing's point `(x, s)` at height `h` (radial, negative below the
/// surface) lies at `origin + x·axis + (radius + h)·R(−s/radius)·Ẑ`, `R(a)` the right-hand turn
/// about `axis` by `a` radians and `Ẑ` the workpiece frame's +Z. So `s = 0` is the top, and the
/// point at `s` is under the tool when the joint stands at `s/radius` radians.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct WrapView {
    pub op: String,
    /// The rotary joint the drawing is wrapped about.
    pub joint: String,
    /// A point of the joint's axis: the WCS origin (D63).
    pub origin: [f64; 3],
    /// The joint's direction (unit, with its sign), along which the drawing's first coordinate
    /// runs.
    pub axis: [f64; 3],
    /// The wrap radius, mm: the operation's `radius`, else the cylinder stock's.
    pub radius: f64,
    /// The curves laid on this cylinder at its surface, as chords in the scene's frame (the
    /// WCS origin at zero, as `axis_point`): base64 of little-endian `f32`, two points (x, y,
    /// z each) per chord, by the strategy's own map (`strategy::wrap::Wrap::pose_at`), each
    /// chord within the request's `tolerance` of the curve on the cylinder. In `view.scene` the
    /// operation's drawing; in `op.region` its area's rings (`areas`, then their `holes`). A
    /// front end draws these and never lays the plane on the cylinder itself. Absent where
    /// nothing is laid (`view.scene` says why in a `wrapped_drawing` info).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lines_f32: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lines: Option<usize>,
    /// The chords of each curve or ring laid, in order: curve 0 is the first `curve_lines[0]`
    /// chords of `lines_f32`, and so on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub curve_lines: Option<Vec<usize>>,
}

impl WrapView {
    pub(crate) fn of(op: &str, w: &pathcraft_strategy::wrap::Wrap) -> WrapView {
        let a = w.axis.get();
        WrapView {
            op: op.to_owned(),
            joint: w.joint.clone(),
            origin: [w.origin.x, w.origin.y, w.origin.z],
            axis: [a.x, a.y, a.z],
            radius: w.radius,
            lines_f32: None,
            lines: None,
            curve_lines: None,
        }
    }

    /// This view with `rings` of the unrolled plane laid on the cylinder of `w` ([`lay`]).
    pub(crate) fn laid(
        mut self,
        w: &pathcraft_strategy::wrap::Wrap,
        rings: &[(Vec<pathcraft_geom::Vec2>, bool)],
        tol: f64,
    ) -> Result<WrapView, String> {
        let (values, curve_lines) = lay(w, rings, tol, MAX_DRAWING_POINTS)?;
        self.lines = Some(curve_lines.iter().sum());
        self.lines_f32 = Some(base64::encode(&f32_le(values.into_iter())));
        self.curve_lines = Some(curve_lines);
        Ok(self)
    }
}

/// `rings` of the unrolled plane (`(x, σ)`, each with whether it closes) laid on the wrap
/// cylinder of `w` at its surface: chord end points in the scene's frame (`w.origin` at zero),
/// two per chord, and the chords of each ring. A chord of the plane runs at one `x` rate
/// along the cylinder, so it is cut where it turns about the axis: into pieces of at most
/// the angle whose chord stays within `tol` of the arc at the wrap radius, `2·acos(1 −
/// tol/r)`. Each point is the strategy's (`Wrap::pose_at`). At most `budget` points; past it
/// an error.
pub(crate) fn lay(
    w: &pathcraft_strategy::wrap::Wrap,
    rings: &[(Vec<pathcraft_geom::Vec2>, bool)],
    tol: f64,
    budget: usize,
) -> Result<(Vec<f64>, Vec<usize>), String> {
    let r = w.radius;
    let step = if tol < r {
        r * 2.0 * pathcraft_geom::m::acos(1.0 - tol / r)
    } else {
        r
    };
    if !(step.is_finite() && step > 0.0) {
        return Err(format!("no chord fits the wrap radius {r} mm"));
    }
    let at = |x: f64, s: f64| -> Result<[f64; 3], String> {
        let p = w.pose_at(Vec3::new(x, s, 0.0))?.pose.p - w.origin;
        Ok([p.x, p.y, p.z])
    };
    let mut values = Vec::new();
    let mut curve_lines = Vec::with_capacity(rings.len());
    let mut used = 0usize;
    for (pts, closed) in rings {
        let closing = if *closed && pts.len() > 2 {
            pts.first()
        } else {
            None
        };
        let mut n_ring = 0usize;
        for (a, b) in pts.iter().zip(pts.iter().skip(1).chain(closing)) {
            let pieces = ((b.y - a.y).abs() / step).ceil();
            if !pieces.is_finite() {
                return Err(format!("the point ({}, {}) is not finite", b.x, b.y));
            }
            let n = (pieces as usize).max(1);
            used = used.saturating_add(n);
            if used > budget {
                return Err(format!("more than {budget} points laid on the cylinder"));
            }
            let mut prev = at(a.x, a.y)?;
            for k in 1..=n {
                let t = k as f64 / n as f64;
                let q = at(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t)?;
                values.extend(prev);
                values.extend(q);
                prev = q;
            }
            n_ring += n;
        }
        curve_lines.push(n_ring);
    }
    Ok((values, curve_lines))
}

/// An operation's index position on a rotary setup.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct IndexView {
    pub op: String,
    /// The joint's angle, degrees: the operation's `indexed` angle, 0 for a fixed axis.
    pub deg: f64,
    /// The motion from the workpiece frame into the operation's frame (`kin::part_motion`):
    /// three rows `[r0, r1, r2, t]`, a point `p` going to `R·p + t`. The part stands there as it
    /// stands under the tool at that angle.
    pub to_operation: [[f64; 4]; 3],
}

#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct Box3 {
    pub min: [f64; 3],
    pub max: [f64; 3],
}

impl Box3 {
    fn of(b: Aabb3) -> Box3 {
        Box3 {
            min: [b.min.x, b.min.y, b.min.z],
            max: [b.max.x, b.max.y, b.max.z],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PartKind {
    /// A 3D part (STL, STEP or 3MF): `vertices_f32` and `triangles_u32`.
    Solid,
    /// A 2D drawing: `lines_f32`.
    Drawing,
}

#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct PartView {
    pub id: String,
    pub kind: PartKind,
    pub bbox: Box3,
    /// Vertices of a solid: base64 of little-endian `f32` x, y, z per vertex.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vertices_f32: Option<String>,
    /// Triangles of a solid: base64 of little-endian `u32` vertex indices, three per triangle.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub triangles_u32: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub triangles: Option<usize>,
    /// The curves of a drawing as chords: base64 of little-endian `f32`, two points (x, y, z
    /// each) per chord.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lines_f32: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lines: Option<usize>,
    /// The chords of each curve of a drawing, in curve order (the indices of
    /// `geometry.select.curves`): curve 0 is the first `curve_lines[0]` chords of `lines_f32`,
    /// and so on.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub curve_lines: Option<Vec<usize>>,
    /// The curves of a drawing that are full circles, ascending (indices as `curve_lines`):
    /// closed, every segment an arc on one centre and radius, one full turn. Drill drills
    /// these (`pathcraft_strategy::planar::circle`); the 3D view picks them as their own kind
    /// while an operation that can use them chooses its geometry (M2c.12).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub curve_circles: Option<Vec<usize>>,
    /// The diameter of each circle of `curve_circles`, in the same order, mm: the 3D view picks
    /// every circle of a clicked one's diameter (M2l.15).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub curve_circle_diameters: Option<Vec<f64>>,
    /// The triangles of each face of a STEP part (its B-rep faces), in face order (the indices
    /// of `geometry.select.faces`): face 0 is the first `face_triangles[0]` triangles of
    /// `triangles_u32`, and so on; a face may have none. Absent for a mesh part (see
    /// `planar_faces`), a part without faces and a part shown as several instances, whose faces
    /// no index selects.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub face_triangles: Option<Vec<usize>>,
    /// The planar faces of a mesh part (STL, 3MF; `pathcraft_mesh::planar`, without the facets
    /// of curved surfaces): each the indices of its triangles in `triangles_u32`, ascending, the
    /// faces in the order of their first triangles. A selection names a face by any one of its
    /// triangles (`geometry.select.faces` holds triangle indices for a mesh part); a front end
    /// records the first. Absent for a STEP part, a mesh without planar faces and a part shown
    /// as several instances.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub planar_faces: Option<Vec<Vec<usize>>>,
    /// With `face_triangles` or `planar_faces`: the SHA-256 of the part file the faces count
    /// in, which a selection of them records (`geometry.faces_sha256`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub faces_sha256: Option<String>,
    /// With `face_triangles`: the B-rep edges of a STEP part (M2j.13), in the import's order,
    /// which is the file's and never the tessellation's (the indices a `geometry.select.edges`
    /// will name, D137): each its chain of the part's vertices (indices into `vertices_f32`,
    /// from its start to its end; a closed edge ends where it starts) and the faces whose bounds
    /// use it (indices as `face_triangles` counts them). They count in the file
    /// `faces_sha256` names.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub edges: Option<Vec<EdgeView>>,
    /// With `face_triangles` or `planar_faces`: each face, in the same order, read against the
    /// tool axis `face_axis` (`pathcraft_strategy::picked`, M2j.8): its kind, normal, extent
    /// along the axis and the faces it shares an edge with. A front end picks a pocket's floor,
    /// a whole loop of walls or a chamfer's band from it, and says why a face is not offered,
    /// never guessing a kind of its own. Given for a setup on the table, whose operations
    /// machine along the workpiece frame's +Z; absent without a setup and for a rotary setup,
    /// whose operations each have their own axis (a `face_kinds` info says so), unless `op`
    /// names an operation of it at an index angle: then they are read against that
    /// operation's tool axis, +Z of its frame (`face_frame: operation`). An operation whose
    /// tool axis turns while it cuts (wrapped, simultaneous) or points another way has none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub face_kinds: Option<Vec<FaceKindView>>,
    /// With `face_kinds`: the tool axis they are read against, in the view frame.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub face_axis: Option<[f64; 3]>,
    /// With `face_kinds`: the frame they are read in, the scene's `frame` (`workpiece` on a
    /// table setup, `operation` at an index position).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub face_frame: Option<Frame>,
    /// The part's instances in the setup (`setups[].nesting.instances`, M5.20), in the order
    /// their triangles or curves follow each other in this part: instance `k` is the run of
    /// `triangles` (a solid) or `curves` (a drawing, counted as `curve_lines` counts them)
    /// after those of the instances before it. Absent for a part without instances, which is
    /// shown where it lies.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub instances: Option<Vec<InstanceView>>,
}

/// One B-rep edge of a STEP part (`PartView::edges`).
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct EdgeView {
    /// The part's vertices along it, in order (indices into `vertices_f32`).
    pub vertices: Vec<u32>,
    /// The faces whose bounds use it, ascending (indices as `face_triangles` counts them).
    pub faces: Vec<usize>,
}

/// What a face is against the tool axis `face_axis`, here +Z
/// (`pathcraft_strategy::picked::FaceKind`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum FaceKindName {
    /// Flat across +Z, facing up (`height`).
    Floor,
    /// Parallel to +Z.
    Wall,
    /// Facing up at one angle to +Z (`angle_deg`): a chamfer.
    Slope,
    /// With a triangle facing down: a tool along +Z cannot reach it.
    TurnedAway,
    /// None of these (a fillet, a freeform surface).
    Curved,
    /// No triangle with an area.
    Empty,
}

/// One face of a part as `view.scene` reads it (`PartView::face_kinds`).
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct FaceKindView {
    pub kind: FaceKindName,
    /// A floor's height in the view frame (mm).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub height: Option<f64>,
    /// A slope's angle to +Z (degrees; 45 for a 45° chamfer).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub angle_deg: Option<f64>,
    /// The face's lowest point along +Z in the view frame (mm).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub low: Option<f64>,
    /// The face's highest point along +Z in the view frame (mm).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub high: Option<f64>,
    /// The face's area-weighted mean unit normal in the view frame, pointing out of the part.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub normal: Option<[f64; 3]>,
    /// The faces (indices in this list) that share an edge with it, ascending.
    pub neighbours: Vec<usize>,
}

/// The faces of `mesh` (`faces` its faces) read against +Z, heights in a frame whose origin
/// lies `origin_z` above the mesh's.
fn face_kinds(
    mesh: &pathcraft_mesh::Mesh,
    faces: &crate::faces::Faces,
    origin_z: f64,
) -> Vec<FaceKindView> {
    use pathcraft_strategy::picked::FaceKind;
    let of: Vec<Option<usize>> = (0..mesh.triangle_count())
        .map(|t| faces.face_of(t))
        .collect();
    pathcraft_strategy::picked::survey(mesh, &of, faces.len(), pathcraft_geom::UnitVec3::Z)
        .into_iter()
        .map(|s| {
            let (kind, height, angle_deg) = match s.kind {
                Some(FaceKind::Floor { height }) => {
                    (FaceKindName::Floor, Some(height - origin_z), None)
                }
                Some(FaceKind::Wall) => (FaceKindName::Wall, None, None),
                Some(FaceKind::Slope { angle_deg }) => (FaceKindName::Slope, None, Some(angle_deg)),
                Some(FaceKind::TurnedAway) => (FaceKindName::TurnedAway, None, None),
                Some(FaceKind::Curved) => (FaceKindName::Curved, None, None),
                None => (FaceKindName::Empty, None, None),
            };
            FaceKindView {
                kind,
                height,
                angle_deg,
                low: s.low.map(|z| z - origin_z),
                high: s.high.map(|z| z - origin_z),
                normal: s.normal.map(|n| [n.x, n.y, n.z]),
                neighbours: s.neighbours,
            }
        })
        .collect()
}

/// One placed instance of a part (`PartView::instances`).
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct InstanceView {
    /// The instance's id (`nesting.instances[].id`).
    pub id: String,
    /// Its bounding box, in the scene's frame.
    pub bbox: Box3,
    /// A solid's: how many of the part's triangles are this instance's.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub triangles: Option<usize>,
    /// A drawing's: how many of the part's curves are this instance's.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub curves: Option<usize>,
}

#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct ClassTotal {
    pub class: MoveClass,
    /// The class's id in `classes_u8`.
    pub id: u8,
    pub segments: usize,
    /// Total length, mm (arcs as their chords).
    pub length: f64,
}

#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct ToolpathView {
    pub setup: String,
    pub segments: usize,
    /// Base64 of little-endian `f32`, six per point: the tip x, y, z and the tool axis x, y, z.
    /// One more point than segments; segment `i` runs from point `i` to point `i + 1`.
    pub points_f32: String,
    /// Base64, one byte per segment: the class id (`classes[].id`) in the low four bits, plus
    /// 16 when the segment is a chord of an arc or helix.
    pub classes_u8: String,
    /// Every class in id order, with its totals.
    pub classes: Vec<ClassTotal>,
    /// The segments of each block (operation), in program order.
    pub blocks: Vec<Span>,
    pub bbox: Box3,
    /// The chord tolerance used, mm.
    pub tolerance: f64,
    /// The G-code line of each segment, when `job.run` posted this program (absent after
    /// `toolpath.generate`, which posts nothing).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gcode: Option<GcodeLines>,
}

/// Where each toolpath segment is in the posted program: the files of `job.run`'s result.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct GcodeLines {
    /// Base64 of little-endian `u32`, one per segment: the 1-based line that wrote it (an arc
    /// split into several G2/G3 lines: the first), 0 for none.
    pub lines_u32: String,
    /// The file of the segments from `first` on, until the next entry; in segment order.
    pub files: Vec<FileRun>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct FileRun {
    pub first: usize,
    /// An index into the files of `job.run`'s result.
    pub file: usize,
    /// That file's name, as `job.run`'s result names it (`files[].name`).
    pub name: String,
}

/// The G-code line of every segment from the post's line map (`posted.lines`, in program
/// order), and the file of each run of segments with its name.
fn gcode_lines(s: &preview::Segments, posted: &crate::PostedLines) -> GcodeLines {
    let lines = posted.lines.as_slice();
    let mut per_segment = vec![0u32; s.len()];
    let mut files: Vec<FileRun> = Vec::new();
    for span in &s.items {
        let Ok(k) = lines.binary_search_by(|l| (l.block, l.item).cmp(&(span.block, span.item)))
        else {
            continue;
        };
        let Some(l) = lines.get(k) else { continue };
        let line = u32::try_from(l.first).unwrap_or(0);
        let end = span.first.saturating_add(span.count).min(per_segment.len());
        if let Some(slots) = per_segment.get_mut(span.first..end) {
            slots.fill(line);
        }
        if files.last().is_none_or(|r| r.file != l.file) {
            files.push(FileRun {
                first: span.first,
                file: l.file,
                name: posted.names.get(l.file).cloned().unwrap_or_default(),
            });
        }
    }
    let mut bytes = Vec::with_capacity(per_segment.len().saturating_mul(4));
    for l in per_segment {
        bytes.extend_from_slice(&l.to_le_bytes());
    }
    GcodeLines {
        lines_u32: base64::encode(&bytes),
        files,
    }
}

#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct SceneView {
    /// The setup shown; empty when the job has no setup (its parts alone, in the job frame).
    pub setup: String,
    /// Coordinates are in mm, in this frame.
    pub frame: Frame,
    /// The WCS origin in the job frame (zero in the job frame). In the workpiece frame the
    /// origin is the point (0, 0, 0) and its axes are the frame's own.
    pub wcs_origin: [f64; 3],
    /// The setup's stock box, as soon as the setup has one: in the workpiece frame, with or
    /// without operations. Absent in the job frame.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stock: Option<Box3>,
    pub parts: Vec<PartView>,
    /// The last program generated for this job and setup; absent until one is.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub toolpath: Option<ToolpathView>,
    /// With frame `operation`: the operation whose frame it is.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub operation: Option<String>,
    /// A setup that turns the part on a rotary axis: the axis, the clearance cylinder and the
    /// index position of each operation.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rotary: Option<RotaryView>,
}

/// Why a rotary setup's faces' kinds are left out of `view.scene` (the `face_kinds` info) for
/// operation `op` (the one `op` names, `None` without it); `None` when they are read, in its
/// frame along its tool axis.
pub(crate) fn face_kinds_left_out(op: Option<&pathcraft_job::Operation>) -> Option<String> {
    match op {
        None => Some(
            "the faces' kinds are left out on a rotary setup without `op`: its operations \
             machine along axes of their own, not along one axis of the view"
                .to_owned(),
        ),
        Some(o) if machines_along_frame_z(&o.tool_axis) => None,
        Some(o) => Some(format!(
            "the faces' kinds are left out: operation `{}` has no one tool axis along +Z of its \
             frame (its tool axis turns while it cuts, or points another way)",
            o.id
        )),
    }
}

/// Whether an operation with tool axis `axis` machines along +Z of its operation frame, where
/// `view.scene` reads the faces' kinds: at an index angle, or with the fixed axis +Z. A tool
/// axis that turns while it cuts (wrapped, simultaneous) or points another way does not (rule
/// 7: never read as +Z).
pub(crate) fn machines_along_frame_z(axis: &pathcraft_job::ToolAxis) -> bool {
    match axis {
        pathcraft_job::ToolAxis::Indexed { .. } => true,
        pathcraft_job::ToolAxis::Fixed(v) => *v == [0.0, 0.0, 1.0],
        pathcraft_job::ToolAxis::Wrapped { .. } | pathcraft_job::ToolAxis::Simultaneous { .. } => {
            false
        }
    }
}

/// An `Iso3` as `IndexView::to_operation` writes it.
fn rows(m: &Iso3) -> [[f64; 4]; 3] {
    let r = m.rot.0;
    let t = [m.trans.x, m.trans.y, m.trans.z];
    [0, 1, 2].map(|i| [r[i][0], r[i][1], r[i][2], t[i]])
}

/// The box `b` (workpiece frame) holds, turned by `m`: the box of its turned corners.
fn turned_box(b: Aabb3, m: &Iso3) -> Aabb3 {
    let mut out: Option<Aabb3> = None;
    for k in 0..8 {
        let c = Vec3::new(
            if k & 1 == 0 { b.min.x } else { b.max.x },
            if k & 2 == 0 { b.min.y } else { b.max.y },
            if k & 4 == 0 { b.min.z } else { b.max.z },
        );
        let q = m.point(c);
        out = Some(match out {
            None => Aabb3 { min: q, max: q },
            Some(a) => Aabb3 {
                min: a.min.min(q),
                max: a.max.max(q),
            },
        });
    }
    out.unwrap_or(b)
}

/// An operation's id and the motion from the workpiece frame into its frame.
type OpFrame = (String, Iso3);

/// The rotary view of setup `index` of `loaded` (`None` for a table setup), and the motion into
/// the frame of operation `op` when one is asked for.
fn rotary_and_motion(
    ctx: &Ctx,
    loaded: &crate::load::Loaded,
    index: usize,
    op: Option<&str>,
    stock: Option<Aabb3>,
    origin: Vec3,
) -> Result<(Option<RotaryView>, Option<OpFrame>), CommandError> {
    let job = &loaded.job;
    let s = job
        .setups
        .get(index)
        .ok_or_else(|| CommandError::new(code::INVALID_PARAMS, "no setup"))?;
    let machine = job.resolve_machine(&ctx.machines);
    let motion = |j: usize| {
        pathcraft_strategy::operation_motion(job, machine, index, j)
            .map_err(|e| pipeline::strategy_error(loaded, e))
    };
    let frame = match op {
        None => None,
        Some(id) => {
            let j = s
                .operations
                .iter()
                .position(|o| o.id == id)
                .ok_or_else(|| {
                    CommandError::new(
                        code::UNKNOWN_REFERENCE,
                        format!("setup `{}` has no operation `{id}`", s.id),
                    )
                    .at(Location::Param {
                        pointer: "/op".into(),
                    })
                })?;
            Some((id.to_owned(), motion(j)?))
        }
    };
    let pathcraft_job::Workholding::Rotary { joint, .. } = &s.workholding else {
        return Ok((None, frame));
    };
    let Some(machine) = machine else {
        return Ok((None, frame));
    };
    let Some((dir, _)) = pathcraft_job::rotary::setup_axis(s, machine) else {
        return Ok((None, frame));
    };
    // The cylinder's radii (D64) from the stock as the job gives it, else its resolved box.
    let solid = pathcraft_job::rotary::StockSolid::of(&s.stock.shape).or_else(|| {
        stock.map(|b| {
            let (lo, hi) = (b.min + origin, b.max + origin);
            pathcraft_job::rotary::StockSolid::Box {
                min: [lo.x, lo.y, lo.z],
                max: [hi.x, hi.y, hi.z],
            }
        })
    });
    let radii = match solid.and_then(|st| job.cylinder_radii(index, machine, &st)) {
        Some(Ok(r)) => r,
        Some(Err(e)) => {
            return Err(CommandError::new(code::INVALID_JOB, e.message)
                .at(loaded.locate(&format!("/setups/{index}/clearance"))));
        }
        None => return Ok((None, frame)),
    };
    let operations = s
        .operations
        .iter()
        .enumerate()
        .filter_map(|(j, o)| {
            let deg = match &o.tool_axis {
                pathcraft_job::ToolAxis::Fixed(_) => 0.0,
                pathcraft_job::ToolAxis::Indexed { joints } => {
                    joints.get(joint).copied().unwrap_or(0.0)
                }
                // Turning as it cuts, the operation stands at no one angle: left unplaced,
                // never shown at 0° along +Z (rule 7).
                pathcraft_job::ToolAxis::Wrapped { .. }
                | pathcraft_job::ToolAxis::Simultaneous { .. } => return None,
            };
            Some(motion(j).map(|m| IndexView {
                op: o.id.clone(),
                deg,
                to_operation: rows(&m),
            }))
        })
        .collect::<Result<Vec<_>, CommandError>>()?;
    let wrapped = s
        .operations
        .iter()
        .enumerate()
        .filter_map(|(j, o)| {
            pathcraft_strategy::wrap::wrap_of(job, machine, index, j).map(|w| {
                w.map(|w| WrapView::of(&o.id, &w))
                    .map_err(|e| pipeline::strategy_error(loaded, e))
            })
        })
        .collect::<Result<Vec<_>, CommandError>>()?;
    Ok((
        Some(RotaryView {
            joint: joint.clone(),
            axis_point: [0.0; 3],
            axis_dir: dir,
            safe_r: radii.safe_r,
            clearance_r: radii.clearance_r,
            operations,
            wrapped,
        }),
        frame,
    ))
}

fn f32_le(values: impl Iterator<Item = f64>) -> Vec<u8> {
    let mut out = Vec::new();
    for v in values {
        out.extend_from_slice(&(v as f32).to_le_bytes());
    }
    out
}

fn part_view(id: &str, part: &PartGeom, origin: Vec3, tol: f64) -> Result<PartView, String> {
    let b = part.bbox();
    let bbox = Box3::of(Aabb3 {
        min: b.min - origin,
        max: b.max - origin,
    });
    match part {
        PartGeom::Solid(mesh) => {
            let v = f32_le(mesh.vertices().iter().flat_map(|&p| {
                let q = p - origin;
                [q.x, q.y, q.z]
            }));
            let mut t = Vec::with_capacity(mesh.triangle_count().saturating_mul(12));
            for tri in mesh.triangles() {
                for i in tri {
                    t.extend_from_slice(&i.to_le_bytes());
                }
            }
            Ok(PartView {
                id: id.to_owned(),
                kind: PartKind::Solid,
                bbox,
                vertices_f32: Some(base64::encode(&v)),
                triangles_u32: Some(base64::encode(&t)),
                triangles: Some(mesh.triangle_count()),
                lines_f32: None,
                lines: None,
                curve_lines: None,
                curve_circles: None,
                curve_circle_diameters: None,
                face_triangles: None,
                planar_faces: None,
                faces_sha256: None,
                edges: None,
                face_kinds: None,
                face_axis: None,
                face_frame: None,
                instances: None,
            })
        }
        PartGeom::Drawing { curves, z } => {
            let mut values = Vec::new();
            let mut lines = 0usize;
            let mut curve_lines = Vec::with_capacity(curves.len());
            let mut budget = MAX_DRAWING_POINTS;
            for c in curves {
                let pts = c.linearize(tol, budget).map_err(|e| e.to_string())?;
                budget = budget.saturating_sub(pts.len());
                let closing = if c.is_closed() { pts.first() } else { None };
                let next = pts.iter().skip(1).chain(closing);
                let before = lines;
                for (a, b) in pts.iter().zip(next) {
                    for p in [a, b] {
                        values.extend([p.x - origin.x, p.y - origin.y, z - origin.z]);
                    }
                    lines += 1;
                }
                curve_lines.push(lines - before);
            }
            Ok(PartView {
                id: id.to_owned(),
                kind: PartKind::Drawing,
                bbox,
                vertices_f32: None,
                triangles_u32: None,
                triangles: None,
                lines_f32: Some(base64::encode(&f32_le(values.into_iter()))),
                lines: Some(lines),
                curve_lines: Some(curve_lines),
                curve_circles: Some(circles_of(curves)),
                curve_circle_diameters: Some(circle_diameters(curves)),
                face_triangles: None,
                planar_faces: None,
                faces_sha256: None,
                edges: None,
                face_kinds: None,
                face_axis: None,
                face_frame: None,
                instances: None,
            })
        }
    }
}

/// The indices of the full circles among `curves` (`PartView::curve_circles`).
pub(crate) fn circles_of(curves: &[Polyline]) -> Vec<usize> {
    curves
        .iter()
        .enumerate()
        .filter(|(_, c)| pathcraft_strategy::planar::circle(c).is_some())
        .map(|(i, _)| i)
        .collect()
}

/// Circles whose diameters (`PartView::curve_circle_diameters`) agree this closely (mm) are of
/// one diameter to a front end that picks "every circle of this diameter" (M2l.15): the
/// import's own measure of two values of a drawing being the same, the distance within which
/// it joins endpoints ([`pathcraft_import::CHAIN_TOL`]). A file writes one hole size with a
/// few digits, in inches or through a block's scale, so circles of one size differ by far
/// more than an arc's own rounding and far less than this.
pub const CIRCLE_DIAMETER_TOL: f64 = pathcraft_import::CHAIN_TOL;

/// The diameters of the full circles among `curves`, in the order of [`circles_of`]
/// (`PartView::curve_circle_diameters`).
pub(crate) fn circle_diameters(curves: &[Polyline]) -> Vec<f64> {
    curves
        .iter()
        .filter_map(|c| pathcraft_strategy::planar::circle(c).map(|(_, d)| d))
        .collect()
}

impl Command for Scene {
    const ID: &'static str = "view.scene";
    type Params = SceneParams;
    type Output = SceneView;

    fn docs() -> CommandDocs {
        CommandDocs {
            summary: "What the 3D view draws: a setup's parts and stock in its workpiece frame, and its last generated toolpath by move class.".into(),
            body: "Imports the job's parts (a changed file is an error) and resolves the setup's \
                   stock and WCS. The toolpath is the program the last `toolpath.generate` or \
                   `job.run` left in the session for the same job source (`path`, `session` or \
                   inline) and setup; it is not regenerated, so it is absent until one of them \
                   ran, and it is what that run produced even if the job changed since. Arcs \
                   become chords within `tolerance`, drill cycles their G81 path. Bulk arrays \
                   are base64 of little-endian numbers (see the output schema). A setup \
                   without operations has its stock and coordinate origin all the same: they \
                   come in its workpiece frame, without a toolpath. A job without a setup has \
                   its parts in the job frame, without stock (`setup` empty, the info \
                   `job_frame`). A part with instances in the setup (`nesting`) is drawn at \
                   every placement, its instances' triangles or curves one after another, and \
                   `instances` says which run is which instance's, with its box. The preview \
                   is for looking at; only the oracle's verdict on the posted program counts \
                   (architecture §9.1). A setup that turns the part on a rotary axis also gets \
                   `rotary`: the axis through the WCS origin, the clearance cylinder's radii \
                   and each operation's index angle with the motion into its frame, and under \
                   `wrapped` each operation whose drawing is wrapped onto a cylinder, with that \
                   cylinder and the drawing laid on it as chords (`lines_f32`, by the \
                   strategy's own map; a `wrapped_drawing` info where it cannot be laid) \
                   (a wrapped or simultaneous operation stands at no one angle and \
                   has no frame of its own); `op` gives \
                   the whole scene in that operation's frame (`frame: operation`), the 3D part, \
                   the stock's box and the toolpath's tips and tool axes turned as they stand \
                   at its angle, a drawing as it is (D65). Call it to check where parts, stock and toolpath are before running; distances are in \
                   mm.\n\n\
                   Errors: `no_open_job` with `session: true` and no open job; `io` when a part \
                   file cannot be read (missing, or outside the MCP server's workspace roots); \
                   `invalid_params` for a parameter out of range (`tolerance`), or `op` on a job \
                   without a setup; `unknown_reference` when `op` names no operation of the \
                   setup."
                .into(),
            read_only: true,
            examples: vec![
                Example {
                    before: vec![],
                    title: "No job open in the session".into(),
                    params: serde_json::json!({ "session": true }),
                    expect: Expect::Error(code::NO_OPEN_JOB.into()),
                },
                Example {
                    before: vec![],
                    title: "A job whose part file is missing".into(),
                    params: serde_json::json!({ "job": crate::commands::job::example_job() }),
                    expect: Expect::Error(code::IO.into()),
                },
                Example {
                    before: vec![Call {
                        command: "job.new".into(),
                        params: serde_json::json!({ "machine": "generic-grbl-300x300" }),
                    }],
                    title: "A job without a setup: its parts in the job frame, no stock".into(),
                    params: serde_json::json!({ "session": true }),
                    expect: Expect::Ok(Some(serde_json::json!({
                        "setup": "",
                        "frame": "job",
                        "wcs_origin": [0.0, 0.0, 0.0],
                        "parts": [],
                    }))),
                },
                Example {
                    before: vec![
                        Call {
                            command: "job.new".into(),
                            params: serde_json::json!({ "machine": "generic-grbl-300x300" }),
                        },
                        Call {
                            command: "job.edit".into(),
                            params: serde_json::json!({ "patch": [{
                                "op": "add",
                                "path": "/setups/-",
                                "value": {
                                    "id": "top",
                                    "stock": {
                                        "material": "aluminium",
                                        "shape": { "box": { "min": [0, 0, 0], "max": [100, 60, 21] } },
                                    },
                                    "wcs": {
                                        "register": "G54",
                                        "origin": { "stock_corner": { "x": "min", "y": "min", "z": "top" } },
                                    },
                                    "operations": [],
                                },
                            }] }),
                        },
                    ],
                    title: "A setup without operations: its stock in the workpiece frame, the origin at the stock's top front left corner".into(),
                    params: serde_json::json!({ "session": true }),
                    expect: Expect::Ok(Some(serde_json::json!({
                        "setup": "top",
                        "frame": "workpiece",
                        "wcs_origin": [0.0, 0.0, 21.0],
                        "stock": { "min": [0.0, 0.0, -21.0], "max": [100.0, 60.0, 0.0] },
                        "parts": [],
                    }))),
                },
                Example {
                    before: vec![Call {
                        command: "job.new".into(),
                        params: serde_json::json!({ "machine": "generic-grbl-300x300" }),
                    }],
                    title: "An operation's frame asked of a job without a setup".into(),
                    params: serde_json::json!({ "session": true, "op": "op-1" }),
                    expect: Expect::Error(code::INVALID_PARAMS.into()),
                },
                Example {
                    before: vec![],
                    title: "A tolerance out of range".into(),
                    params: serde_json::json!({ "session": true, "tolerance": 0 }),
                    expect: Expect::Error(code::INVALID_PARAMS.into()),
                },
            ],
        }
    }

    fn run(ctx: &mut Ctx, p: SceneParams) -> Result<Output<SceneView>, CommandError> {
        let tol = p.tolerance.unwrap_or(DEFAULT_TOLERANCE);
        if !(1e-4..=10.0).contains(&tol) {
            return Err(CommandError::new(
                code::INVALID_PARAMS,
                format!("tolerance {tol} mm is outside 0.0001 to 10"),
            )
            .at(Location::Param {
                pointer: "/tolerance".into(),
            }));
        }
        let limit = p.max_segments.unwrap_or(DEFAULT_MAX_SEGMENTS);
        if !(1..=preview::MAX_SEGMENTS).contains(&limit) {
            return Err(CommandError::new(
                code::INVALID_PARAMS,
                format!(
                    "max_segments {limit} is outside 1 to {}",
                    preview::MAX_SEGMENTS
                ),
            )
            .at(Location::Param {
                pointer: "/max_segments".into(),
            }));
        }
        let loaded = load_job(
            ctx,
            &JobSource {
                path: p.path,
                job: p.job,
                session: p.session,
            },
        )?;
        let mut diagnostics = Vec::new();
        // A job without a setup still shows its parts, where the job places them.
        let setup = if loaded.job.setups.is_empty() && p.setup.is_none() {
            None
        } else {
            let index = pipeline::setup_index(&loaded, p.setup.as_deref())?;
            let setup = loaded
                .job
                .setups
                .get(index)
                .ok_or_else(|| CommandError::new(code::INVALID_PARAMS, "no setup"))?;
            Some((index, setup))
        };
        let (parts, faces) = pipeline::load_parts_with_faces(ctx, &loaded, &mut diagnostics)?;
        // A setup shows its instances where they are placed, on the stock or not, and says
        // which triangles or curves are which instance's.
        let (parts, spans) = match setup {
            Some((index, _)) => crate::nesting::placed_parts_with_spans(
                &loaded,
                index,
                parts,
                crate::nesting::Stock::Any,
            )?,
            None => (parts, Default::default()),
        };
        let setup_id = setup.map(|(_, s)| s.id.clone()).unwrap_or_default();
        let (frame, origin, stock, start) = match setup {
            None => {
                diagnostics.push(Diagnostic::new(
                    Severity::Info,
                    "job_frame",
                    "the job has no setup, so there is no stock or workpiece frame; the parts are shown in the job frame",
                    Some(loaded.locate("/setups")),
                ));
                (Frame::Job, Vec3::new(0.0, 0.0, 0.0), None, None)
            }
            Some((index, s)) if !s.operations.is_empty() => {
                let c = pipeline::setup_context(
                    &loaded,
                    loaded.job.resolve_machine(&ctx.machines),
                    index,
                    &parts,
                )?;
                (
                    Frame::Workpiece,
                    c.wcs_origin,
                    Some(c.stock),
                    Some(pipeline::start_pose(&c)),
                )
            }
            // A setup without operations: its stock and origin need none, so they are shown;
            // there is no program and no start pose yet.
            Some((index, _)) => {
                let f = pipeline::setup_frame(&loaded, index, &parts)?;
                (Frame::Workpiece, f.wcs_origin, Some(f.stock), None)
            }
        };
        // A rotary setup's axis and index positions, and the frame of the operation asked for.
        let (mut rotary, turn) = match setup {
            Some((index, _)) => {
                rotary_and_motion(ctx, &loaded, index, p.op.as_deref(), stock, origin)?
            }
            None if p.op.is_some() => {
                return Err(CommandError::new(
                    code::INVALID_PARAMS,
                    "`op` names an operation of a setup, and the job has none",
                )
                .at(Location::Param {
                    pointer: "/op".into(),
                }));
            }
            None => (None, None),
        };
        // A wrapped operation's drawing laid on its cylinder, by the strategy's own map: the
        // plane the strategy reads (`strategy::wrap::unrolled_context`), never the drawing
        // read along +Z (rule 7).
        if let (Some(r), Some((index, _))) = (rotary.as_mut(), setup) {
            let bbox = |id: &str| -> Option<Aabb3> { parts.get(id).map(PartGeom::bbox) };
            let job = &loaded.job;
            let machine = job.resolve_machine(&ctx.machines);
            for view in &mut r.wrapped {
                let laid = machine
                    .ok_or_else(|| "the job names no machine of the library".to_owned())
                    .and_then(|m| {
                        let j = job
                            .setups
                            .get(index)
                            .and_then(|s| s.operations.iter().position(|o| o.id == view.op))
                            .ok_or_else(|| format!("no operation `{}`", view.op))?;
                        let (c, w) =
                            pathcraft_strategy::wrap::unrolled_context(job, m, index, j, &bbox)
                                .map_err(|e| e.message)?;
                        // The drawing as the pipeline gives it to the strategy (`turning`).
                        let o = job
                            .setups
                            .get(index)
                            .and_then(|s| s.operations.get(j))
                            .ok_or_else(|| format!("no operation `{}`", view.op))?;
                        let geom = job
                            .operation_part(o)
                            .and_then(|id| parts.get(id))
                            .ok_or_else(|| "the operation has no drawing".to_owned())?;
                        let planar = pipeline::planar_in_workpiece(geom, c.wcs_origin)
                            .map_err(|e| e.to_string())?;
                        let rings: Vec<(Vec<pathcraft_geom::Vec2>, bool)> = planar
                            .iter()
                            .flatten()
                            .map(|curve| {
                                curve
                                    .linearize(tol / 2.0, MAX_DRAWING_POINTS)
                                    .map(|pts| (pts, curve.is_closed()))
                                    .map_err(|e| e.to_string())
                            })
                            .collect::<Result<_, String>>()?;
                        // Half the tolerance on the plane, half for the turn.
                        view.clone().laid(&w, &rings, tol / 2.0)
                    });
                match laid {
                    Ok(v) => *view = v,
                    Err(why) => diagnostics.push(Diagnostic::new(
                        Severity::Info,
                        "wrapped_drawing",
                        format!(
                            "the drawing of operation `{}` is not laid on its cylinder: {why}",
                            view.op
                        ),
                        Some(loaded.locate(&format!("/setups/{index}"))),
                    )),
                }
            }
        }
        let motion = turn.as_ref().map(|t| t.1);
        let frame = if turn.is_some() {
            Frame::Operation
        } else {
            frame
        };
        let stock = stock.map(|b| Box3::of(motion.map_or(b, |m| turned_box(b, &m))));
        // In an operation frame a 3D part stands as it stands under the tool; a drawing stays
        // where it is, since a 2D operation at an index reads it in its operation frame (D65).
        let parts = match motion {
            Some(m) if m != Iso3::IDENTITY => parts
                .into_iter()
                .map(|(id, part)| {
                    let part = match part {
                        PartGeom::Solid(mesh) => {
                            let moved = pathcraft_mesh::Mesh::new(
                                mesh.vertices()
                                    .iter()
                                    .map(|&v| origin + m.point(v - origin))
                                    .collect(),
                                mesh.triangles().to_vec(),
                            )
                            .map_err(|e| {
                                CommandError::new(
                                    code::IMPORT_FAILED,
                                    format!("part `{id}` in the operation frame: {e}"),
                                )
                            })?;
                            PartGeom::Solid(std::sync::Arc::new(moved))
                        }
                        drawing @ PartGeom::Drawing { .. } => drawing,
                    };
                    Ok((id, part))
                })
                .collect::<Result<_, CommandError>>()?,
            _ => parts,
        };
        // Face kinds are read against the tool axis (rule 7): +Z of the workpiece frame for a
        // setup on the table; on a rotary setup +Z of an operation's frame, where an operation
        // at an index angle (or with the fixed axis +Z) machines along it; the job frame has
        // none.
        let kinds_frame = match setup {
            Some((i, s)) => match &s.workholding {
                pathcraft_job::Workholding::Table => Some(frame),
                pathcraft_job::Workholding::Rotary { .. } => {
                    let op = turn
                        .as_ref()
                        .and_then(|(id, _)| s.operations.iter().find(|o| &o.id == id));
                    match face_kinds_left_out(op) {
                        None => Some(Frame::Operation),
                        Some(why) => {
                            if !faces.is_empty() {
                                diagnostics.push(Diagnostic::new(
                                    Severity::Info,
                                    "face_kinds",
                                    why,
                                    Some(loaded.locate(&format!("/setups/{i}"))),
                                ));
                            }
                            None
                        }
                    }
                }
            },
            None => None,
        };
        let part_views = parts
            .iter()
            .map(|(id, part)| {
                let mut view = part_view(id, part, origin, tol).map_err(|e| {
                    CommandError::new(code::IMPORT_FAILED, format!("part `{id}`: {e}"))
                })?;
                // The faces are runs or sets of the part's own triangles: they hold while the
                // part is shown once (no instance, or one, which keeps the triangles' order).
                if let Some((f, sha256)) = faces.get(id)
                    && !f.is_empty()
                    && view.triangles == f.mesh_triangles()
                {
                    if f.is_by_triangle() {
                        view.planar_faces = Some(f.sets().to_vec());
                    } else {
                        view.face_triangles = Some(f.runs());
                        if !f.edges().is_empty() {
                            view.edges = Some(
                                f.edges()
                                    .iter()
                                    .map(|e| EdgeView {
                                        vertices: e.vertices.clone(),
                                        faces: e.faces.clone(),
                                    })
                                    .collect(),
                            );
                        }
                    }
                    view.faces_sha256 = Some(sha256.clone());
                    if let PartGeom::Solid(mesh) = part
                        && let Some(kf) = kinds_frame
                    {
                        view.face_kinds = Some(face_kinds(mesh, f, origin.z));
                        view.face_axis = Some([0.0, 0.0, 1.0]);
                        view.face_frame = Some(kf);
                    }
                }
                if let Some(list) = spans.get(id) {
                    let solid = view.kind == PartKind::Solid;
                    view.instances = Some(
                        list.iter()
                            .map(|s| InstanceView {
                                id: s.id.clone(),
                                bbox: Box3::of({
                                    let b = Aabb3 {
                                        min: s.bbox.min - origin,
                                        max: s.bbox.max - origin,
                                    };
                                    motion.map_or(b, |m| turned_box(b, &m))
                                }),
                                triangles: solid.then_some(s.count),
                                curves: (!solid).then_some(s.count),
                            })
                            .collect(),
                    );
                }
                Ok(view)
            })
            .collect::<Result<Vec<_>, _>>()?;

        let label = loaded.label();
        let program = ctx.session.programs.get(&label).filter(|_| setup.is_some());
        let toolpath = match (program, start) {
            (Some(program), Some(start)) if program.setup == setup_id => {
                let mut s = preview::segments(program, start, tol, limit).map_err(|e| {
                    CommandError::new(
                        code::INVALID_TOOLPATH,
                        format!(
                            "cannot preview block {} item {}: {}",
                            e.block, e.item, e.message
                        ),
                    )
                    .at(Location::Op { op_id: e.op_id })
                })?;
                // The poses in the operation frame: the tip moved, the axis turned with it.
                if let Some(m) = motion {
                    for q in &mut s.points {
                        let axis =
                            pathcraft_geom::UnitVec3::new(m.vector(q.axis.get())).unwrap_or(q.axis);
                        *q = pathcraft_geom::Pose::new(m.point(q.p), axis);
                    }
                }
                let bbox = s
                    .points
                    .iter()
                    .map(|q| Aabb3 { min: q.p, max: q.p })
                    .reduce(|a, b| Aabb3 {
                        min: a.min.min(b.min),
                        max: a.max.max(b.max),
                    })
                    .unwrap_or_else(|| {
                        let p = motion.map_or(start.p, |m| m.point(start.p));
                        Aabb3 { min: p, max: p }
                    });
                let gcode = ctx
                    .session
                    .program_lines
                    .get(&label)
                    .map(|posted| gcode_lines(&s, posted));
                Some(ToolpathView {
                    gcode,
                    setup: program.setup.clone(),
                    segments: s.len(),
                    points_f32: base64::encode(&s.points_f32_le()),
                    classes_u8: base64::encode(&s.classes),
                    classes: s
                        .totals()
                        .into_iter()
                        .map(|(class, segments, length)| ClassTotal {
                            class,
                            id: class.id(),
                            segments,
                            length,
                        })
                        .collect(),
                    blocks: s.blocks,
                    bbox: Box3::of(bbox),
                    tolerance: tol,
                })
            }
            (Some(program), _) => {
                let message = if program.setup == setup_id {
                    format!(
                        "setup `{setup_id}` has no operations now; its last program is not shown"
                    )
                } else {
                    format!(
                        "the last program of this job is for setup `{}`, not `{setup_id}`",
                        program.setup
                    )
                };
                diagnostics.push(Diagnostic::new(
                    Severity::Info,
                    "no_toolpath",
                    message,
                    None,
                ));
                None
            }
            (None, _) if setup.is_none() => None,
            (None, _) => {
                diagnostics.push(Diagnostic::new(
                    Severity::Info,
                    "no_toolpath",
                    "no toolpath yet: `toolpath.generate` or `job.run` makes one",
                    None,
                ));
                None
            }
        };
        Ok(Output {
            value: SceneView {
                setup: setup_id,
                frame,
                wcs_origin: [origin.x, origin.y, origin.z],
                stock,
                parts: part_views,
                toolpath,
                operation: turn.map(|t| t.0),
                rotary,
            },
            diagnostics,
        })
    }
}

#[cfg(test)]
#[path = "view_tests.rs"]
mod tests;
