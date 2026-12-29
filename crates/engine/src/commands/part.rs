//! `part.import`.

use crate::Command;
use crate::CommandDocs;
use crate::CommandError;
use crate::Ctx;
use crate::Example;
use crate::Expect;
use crate::Output;
use crate::code;
use crate::load::PartGeom;
use crate::load::UnitsIn;
use crate::load::import_3mf;
use crate::load::import_drawing;
use crate::load::import_step;
use crate::load::import_stl;
use pathcraft_job::PartFormat;
use pathcraft_job::Units;
use schemars::JsonSchema;
use serde::Deserialize;
use serde::Serialize;

pub struct Import;

/// The part format `path`'s extension names, in any case (`.stp`, `.STEP` and `.Step` are all
/// STEP), or `None` for an extension `part.import` does not read. The one place an extension
/// becomes a format: `part.import` reads by it and reports it, and front ends that list the
/// part extensions check their list against it.
pub fn part_format(path: &str) -> Option<PartFormat> {
    let (_, ext) = path.rsplit_once('.')?;
    // A dot in a directory name is no extension.
    if ext.contains(['/', '\\']) {
        return None;
    }
    match ext.to_ascii_lowercase().as_str() {
        "stl" => Some(PartFormat::Stl),
        "step" | "stp" => Some(PartFormat::Step),
        "3mf" => Some(PartFormat::ThreeMf),
        "dxf" => Some(PartFormat::Dxf),
        "svg" => Some(PartFormat::Svg),
        _ => None,
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ImportParams {
    /// An STL (binary or ASCII), STEP (`.step`, `.stp`; native builds only), 3MF, DXF or SVG
    /// file; the extension names the format.
    pub path: String,
    /// The file's units. STL never states them: given, or `mm`. DXF `$INSUNITS`, SVG lengths
    /// with units, STEP's length unit and the 3MF model `unit` state them: given, a
    /// contradiction is an error (for STEP, 3MF and SVG the unit's family must agree: metric
    /// with `mm`, inch and foot with `inch`); not given, the file's own are used. Default: the
    /// file's own, `mm` for STL. The result names the units read in.
    #[serde(default)]
    pub units_in_file: Option<Units>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct Bbox {
    pub min: [f64; 3],
    pub max: [f64; 3],
    pub size: [f64; 3],
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct ImportSummary {
    pub path: String,
    /// Triangles of a 3D part.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub triangles: Option<usize>,
    /// Vertices of a 3D part.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vertices: Option<usize>,
    /// Curves of a 2D drawing, closed and open, in the order they start in the file (the
    /// indices a job's `geometry.select.curves` uses).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub curves: Option<usize>,
    /// In mm, after unit conversion; a drawing's is flat (z = 0).
    pub bbox: Bbox,
    pub sha256: String,
    /// The part's format, as a job's part `source.format` names it: `step` for a `.step` and
    /// a `.stp` file alike. Copy it into the part rather than the file's extension.
    pub format: PartFormat,
    /// The units the file was read in: those given, else the file's own (`mm` for STL). Copy
    /// them into the part's `units_in_file`.
    pub units_in_file: Units,
}

impl Command for Import {
    const ID: &'static str = "part.import";
    type Params = ImportParams;
    type Output = ImportSummary;

    fn docs() -> CommandDocs {
        CommandDocs {
            summary: "Import an STL, STEP or 3MF part or a DXF/SVG drawing and report its size; the bounding box is always reported.".into(),
            body: "STL has no units, so `units_in_file` must be right: an inch file read as mm is \
                   25.4 times too small, and the bounding box (an `info` diagnostic) is how you see \
                   it. A DXF, SVG, STEP or 3MF file states its units: without `units_in_file` \
                   it is read in them, and the result's `units_in_file` names them. A STEP file's solid is tessellated within 0.01 mm and validated (every face \
                   meshed, the mesh closed, the bounding boxes agreeing); any failure is an error \
                   that suggests exporting STL or 3MF, and builds without STEP (the browser) say \
                   so. A 3MF package states its unit; its build items become one closed mesh, \
                   materials and colours are ignored (`import_info`), support objects are left \
                   out (`import_warning`), and beam lattices, slices and objects in other model \
                   parts are errors. A drawing reports its curves; anything it skips or joins is a \
                   warning. The part stays in the session for later commands. Call it on a new \
                   part file before putting it in a job, to check its units and size, and to get \
                   the `sha256` the job's `/parts/<i>/source/sha256` needs.\n\n\
                   Errors: `io` when the file cannot be read (missing, or outside the MCP \
                   server's workspace roots); `unsupported` for an extension or a format feature \
                   this build does not read (the message says which; for STEP, export STL or \
                   3MF); `import_failed` when the file is damaged or not of its format."
                .into(),
            read_only: true,
            examples: vec![
                Example { before: vec![],
                    title: "A missing file".into(),
                    params: serde_json::json!({ "path": "no/such/part.stl" }),
                    expect: Expect::Error(code::IO.into()),
                },
                Example { before: vec![],
                    title: "A missing 3MF package, in inches".into(),
                    params: serde_json::json!({ "path": "no/such/part.3mf", "units_in_file": "inch" }),
                    expect: Expect::Error(code::IO.into()),
                },
                Example { before: vec![],
                    title: "An unknown extension".into(),
                    params: serde_json::json!({ "path": "part.obj" }),
                    expect: Expect::Error(code::UNSUPPORTED.into()),
                },
            ],
        }
    }

    fn run(ctx: &mut Ctx, p: ImportParams) -> Result<Output<ImportSummary>, CommandError> {
        let Some(format) = part_format(&p.path) else {
            return Err(CommandError::new(
                code::UNSUPPORTED,
                format!(
                    "{}: the extension names no format this command reads (stl, step, stp, 3mf, dxf, svg, in any case)",
                    p.path
                ),
            ));
        };
        let bytes = ctx.read(&p.path)?;
        let units = p.units_in_file.map_or(UnitsIn::File, UnitsIn::Given);
        let (part, diagnostics, units_in_file) = match format {
            PartFormat::Stl => {
                // STL states no units: mm unless given.
                let u = p.units_in_file.unwrap_or_default();
                let (mesh, d) = import_stl(&p.path, &bytes, u)?;
                (PartGeom::Solid(mesh.into()), d, u)
            }
            PartFormat::Step => {
                let (mesh, d, u) = import_step(&p.path, &bytes, units, &ctx.cancel)?;
                (PartGeom::Solid(mesh.into()), d, u)
            }
            PartFormat::ThreeMf => {
                let (mesh, d, u) = import_3mf(&p.path, &bytes, units)?;
                (PartGeom::Solid(mesh.into()), d, u)
            }
            _ => {
                let (curves, d, u, _) = import_drawing(&p.path, &bytes, format, units)?;
                (PartGeom::Drawing { curves, z: 0.0 }, d, u)
            }
        };
        // The last checkpoint: the session gains the part only when the command was not
        // cancelled.
        ctx.checkpoint()?;
        let b = part.bbox();
        let s = b.size();
        let (triangles, vertices, curves) = match &part {
            PartGeom::Solid(m) => (Some(m.triangle_count()), Some(m.vertices().len()), None),
            PartGeom::Drawing { curves, .. } => (None, None, Some(curves.len())),
        };
        let value = ImportSummary {
            path: p.path.clone(),
            triangles,
            vertices,
            curves,
            bbox: Bbox {
                min: [b.min.x, b.min.y, b.min.z],
                max: [b.max.x, b.max.y, b.max.z],
                size: [s.x, s.y, s.z],
            },
            sha256: crate::sha256::hex(&bytes),
            format,
            units_in_file,
        };
        ctx.session.parts.insert(p.path, part);
        Ok(Output { value, diagnostics })
    }
}

pub struct Transform;

/// A coordinate axis by name, or any direction.
#[derive(Debug, Clone, Copy, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum Axis {
    /// `x`, `y` or `z`.
    Named(AxisName),
    /// A direction `[x, y, z]`; its length does not matter, but it must not be zero.
    Vector([f64; 3]),
}

#[derive(Debug, Clone, Copy, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum AxisName {
    X,
    Y,
    Z,
}

impl Axis {
    fn vector(self) -> [f64; 3] {
        match self {
            Axis::Named(AxisName::X) => [1.0, 0.0, 0.0],
            Axis::Named(AxisName::Y) => [0.0, 1.0, 0.0],
            Axis::Named(AxisName::Z) => [0.0, 0.0, 1.0],
            Axis::Vector(v) => v,
        }
    }

    fn describe(self) -> String {
        match self {
            Axis::Named(AxisName::X) => "X".into(),
            Axis::Named(AxisName::Y) => "Y".into(),
            Axis::Named(AxisName::Z) => "Z".into(),
            Axis::Vector(v) => format!("[{}, {}, {}]", v[0], v[1], v[2]),
        }
    }
}

/// The point a turn, mirror or scale keeps where it is.
#[derive(Debug, Clone, Copy, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum Pivot {
    /// `centre`: the centre of the part's bounding box as it is before the step (rounded to
    /// 0.0001 mm); `origin`: the zero of the frame the steps are given in; `anchor`: the part's
    /// anchor (its `anchor`, D87) where it is before the step.
    Named(PivotName),
    /// A point `[x, y, z]` of that frame, mm.
    Point([f64; 3]),
}

impl Default for Pivot {
    fn default() -> Self {
        Pivot::Named(PivotName::Centre)
    }
}

#[derive(Debug, Clone, Copy, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PivotName {
    Centre,
    Origin,
    Anchor,
}

impl Pivot {
    fn is_centre(self) -> bool {
        matches!(self, Pivot::Named(PivotName::Centre))
    }

    fn describe(self) -> String {
        match self {
            Pivot::Named(PivotName::Centre) => "its centre".into(),
            Pivot::Named(PivotName::Origin) => "the origin".into(),
            Pivot::Named(PivotName::Anchor) => "its anchor".into(),
            Pivot::Point(p) => format!("[{}, {}, {}]", p[0], p[1], p[2]),
        }
    }
}

/// One change of a part's place, in the frame the steps are given in.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Step {
    /// Move the part by `by` (mm).
    Move {
        /// The vector `[x, y, z]` to move by, mm.
        by: [f64; 3],
    },
    /// Turn the part by `degrees` about `axis` through `about` (default: its centre);
    /// counter-clockwise looking against the axis (the right-hand rule).
    Turn {
        /// The axis to turn about.
        axis: Axis,
        /// The angle, degrees; positive is counter-clockwise looking against `axis`.
        degrees: f64,
        /// The point that stays where it is. Default: `centre`.
        #[serde(default)]
        about: Pivot,
    },
    /// Mirror the part in the plane normal to `axis` through `about` (default: its centre).
    Mirror {
        /// The normal of the mirror plane.
        axis: Axis,
        /// A point of the mirror plane. Default: `centre`.
        #[serde(default)]
        about: Pivot,
    },
    /// Scale the part by `factor` (0.001 to 1000) in every direction, about `about` (default:
    /// its centre).
    Scale {
        /// The scale factor, 0.001 to 1000 (25.4 for a part drawn in inches but read as mm).
        factor: f64,
        /// The point that stays where it is. Default: `centre`.
        #[serde(default)]
        about: Pivot,
    },
    /// Turn the part about its centre so that the direction `face` (a face's outward normal)
    /// points down (−Z), the face then lying flat: by the shortest way, half a turn about X when
    /// `face` points up, nothing when it already points down.
    LayFlat {
        /// The outward normal `[x, y, z]` of the face to lay down; its length does not matter.
        face: [f64; 3],
    },
    /// Move the part so that its anchor (its `anchor`, D87) lands at `at`: its position set.
    Place {
        /// The point `[x, y, z]` of the steps' frame the anchor goes to, mm.
        at: [f64; 3],
    },
}

impl Step {
    fn about(&self) -> Option<Pivot> {
        match self {
            Step::Move { .. } | Step::Place { .. } => None,
            Step::Turn { about, .. } | Step::Mirror { about, .. } | Step::Scale { about, .. } => {
                Some(*about)
            }
            Step::LayFlat { .. } => Some(Pivot::default()),
        }
    }

    fn describe(&self) -> String {
        match self {
            Step::Move { by } => format!("move by [{}, {}, {}]", by[0], by[1], by[2]),
            Step::Turn {
                axis,
                degrees,
                about,
            } => format!(
                "turn {degrees}° about {} through {}",
                axis.describe(),
                about.describe()
            ),
            Step::Mirror { axis, about } => {
                format!("mirror in {} through {}", axis.describe(), about.describe())
            }
            Step::Scale { factor, about } => {
                format!("scale by {factor} about {}", about.describe())
            }
            Step::LayFlat { face } => {
                format!("lay flat on [{}, {}, {}]", face[0], face[1], face[2])
            }
            Step::Place { at } => format!("anchor at [{}, {}, {}]", at[0], at[1], at[2]),
        }
    }
}

/// Most steps in one call.
pub const MAX_STEPS: usize = 64;
/// The least and largest scale factor.
pub const SCALE_RANGE: (f64, f64) = (1e-3, 1e3);

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TransformParams {
    /// The part's id. Default: the job's only part.
    #[serde(default)]
    pub part: Option<String>,
    /// The setup whose workpiece frame the steps are given in (its axes and, for `origin` and
    /// points, its zero, as they are before the steps). Default: the job frame.
    #[serde(default)]
    pub setup: Option<String>,
    /// The steps, applied in order (1 to 64).
    pub steps: Vec<Step>,
    /// What the change does, for the history. Default: the steps in words.
    #[serde(default)]
    pub summary: Option<String>,
}

/// The frame the steps are given in: its rotation from the job frame and, once needed, its
/// zero in the job frame.
struct StepFrame {
    rotation: crate::transform::Mat3,
    origin: Option<[f64; 3]>,
}

/// The part's geometry as the job places it, for its centre.
fn centre(geom: &PartGeom, delta: &crate::transform::Affine) -> Result<[f64; 3], String> {
    let b = match geom {
        PartGeom::Solid(mesh) => {
            let map = |p: &pathcraft_geom::Vec3| {
                let q = [p.x, p.y, p.z];
                [0, 1, 2].map(|i| (0..3).map(|k| delta[i][k] * q[k]).sum::<f64>() + delta[i][3])
            };
            let mut it = mesh.vertices().iter().map(map);
            let first = it.next().ok_or("the part has no vertices")?;
            let (min, max) = it.fold((first, first), |(lo, hi), p| {
                (
                    [0, 1, 2].map(|i| lo[i].min(p[i])),
                    [0, 1, 2].map(|i| hi[i].max(p[i])),
                )
            });
            (min, max)
        }
        PartGeom::Drawing { curves, z } => {
            let (curves, _) = crate::load::transform_drawing(curves.clone(), delta)?;
            let zz = delta[2][2] * z + delta[2][3];
            let b = PartGeom::Drawing { curves, z: zz }.bbox();
            ([b.min.x, b.min.y, b.min.z], [b.max.x, b.max.y, b.max.z])
        }
    };
    let c = [0, 1, 2].map(|i| crate::transform::on_grid((b.0[i] + b.1[i]) / 2.0));
    if c.iter().all(|v| v.is_finite()) {
        Ok(c)
    } else {
        Err("the part's centre is not a finite point".into())
    }
}

/// What a step does to a part's directions: its linear map in the job frame, for a step given
/// in the frame whose rotation from the job frame is `frame` (`rᵀ m r`); the identity for a
/// move. `Err` says what makes the step invalid (an angle or a move that is not finite, a zero
/// axis or face direction, a scale factor out of range).
fn step_linear(
    step: &Step,
    frame: &crate::transform::Mat3,
) -> Result<crate::transform::Mat3, String> {
    use crate::transform as tf;
    let axis = |a: Axis| tf::unit(a.vector()).ok_or("the axis must be a non-zero direction");
    let m = match step {
        Step::Move { by: v } | Step::Place { at: v } => {
            if !v.iter().all(|x| x.is_finite()) {
                return Err("the move is not finite".into());
            }
            return Ok(tf::MAT_IDENTITY);
        }
        Step::Turn {
            axis: a, degrees, ..
        } => {
            if !degrees.is_finite() {
                return Err("the angle is not finite".into());
            }
            tf::turn(axis(*a)?, *degrees)
        }
        Step::Mirror { axis: a, .. } => tf::mirror(axis(*a)?),
        Step::Scale { factor, .. } => {
            if !(SCALE_RANGE.0..=SCALE_RANGE.1).contains(factor) {
                return Err(format!(
                    "the scale factor {factor} is outside {} to {}",
                    SCALE_RANGE.0, SCALE_RANGE.1
                ));
            }
            tf::scale(*factor)
        }
        Step::LayFlat { face } => {
            tf::lay_flat(tf::unit(*face).ok_or("the face direction must be non-zero")?)
        }
    };
    Ok(tf::in_job_frame(frame, &m))
}

/// Why the 2D drawing `part`, placed by `transform`, cannot take `step` given in the frame
/// whose rotation from the job frame is `frame` (the identity for the job frame): the reason
/// `part.transform` gives in its `unsupported` error at that step; `None` when the drawing
/// takes it, and for an invalid step (the command says what is wrong with it). A step's pivot
/// only moves the part, which a drawing always takes, so this reads no geometry. The one rule
/// for drawings (architecture §3): `part.transform` checks each step with it, and the shell
/// asks it before it offers a step (M2e.6), so a button and the command agree.
pub fn drawing_refusal(
    part: &str,
    transform: &crate::transform::Affine,
    frame: &crate::transform::Mat3,
    step: &Step,
) -> Option<String> {
    use crate::transform as tf;
    let l = step_linear(step, frame).ok()?;
    let t = tf::tidy(&tf::compose(&tf::about(&l, [0.0; 3]), transform));
    (!tf::keeps_drawing_level(&t)).then(|| {
        format!(
            "part `{part}` is a 2D drawing, which can only turn about Z, mirror in its plane, \
             scale uniformly and move"
        )
    })
}

/// The anchor's point of part `index` in its own frame (D87), and what reading its file said:
/// file zero without reading it, a point of its box from the part read in its own frame.
pub(crate) fn anchor_of(
    ctx: &Ctx,
    loaded: &crate::load::Loaded,
    index: usize,
    part: &pathcraft_job::Part,
) -> Result<([f64; 3], Vec<crate::Diagnostic>), CommandError> {
    if part.anchor.is_file_zero() {
        return Ok(([0.0; 3], Vec::new()));
    }
    let (own, d) = own_box(ctx, loaded, index, part)?;
    Ok((
        crate::pose::anchor_point(&part.anchor, own, &part.transform),
        d,
    ))
}

/// The box of part `index` its anchor is a point of, in its own frame (file coordinates after
/// unit conversion): the part read with the identity for its transform; for a `page` anchor
/// the drawing's page (M2m.13), flat at the drawing's plane. A drawing whose file names no page
/// is an error at the anchor, never its bounding box instead.
pub(crate) fn own_box(
    ctx: &Ctx,
    loaded: &crate::load::Loaded,
    index: usize,
    part: &pathcraft_job::Part,
) -> Result<(crate::pose::Box3, Vec<crate::Diagnostic>), CommandError> {
    let mut own = part.clone();
    own.transform = pathcraft_job::IDENTITY;
    // The strict load first, for a page too: a changed file is `part_changed` at its hash, as
    // for a box anchor, never a page moved silently (the lead's review of M2m.13).
    let (g, d) = crate::load::load_part(ctx, loaded, index, &own, true)?;
    if part.anchor.is_page() {
        let at = || loaded.locate(&format!("/parts/{index}/anchor"));
        if crate::load::is_derived(loaded, part) {
            return Err(CommandError::new(
                code::INVALID_PARAMS,
                format!(
                    "part `{}` is an inlay plug's drawing, derived from its pocket's design \
                     and read from no file, so it has no page; anchor it at a point of its box",
                    part.id
                ),
            )
            .at(at()));
        }
        let page = crate::load::drawing_page(ctx, loaded, part)?.ok_or_else(|| {
            CommandError::new(
                code::INVALID_PARAMS,
                format!(
                    "part `{}`: {} names no page ({}), so its anchor cannot be a point of it; \
                     anchor it at a point of its box",
                    part.id,
                    part.source.path,
                    match part.source.format {
                        pathcraft_job::PartFormat::Svg => "no root width, height and viewBox",
                        pathcraft_job::PartFormat::Dxf => {
                            "no $EXTMIN and $EXTMAX in its header that form a box with area"
                        }
                        _ => "it is no drawing",
                    }
                ),
            )
            .at(at())
        })?;
        let (lo, hi) = (page.min, page.max);
        return Ok((([lo.x, lo.y, 0.0], [hi.x, hi.y, 0.0]), d));
    }
    if let PartGeom::Solid(m) = &g
        && m.vertices().is_empty()
    {
        return Err(CommandError::new(
            code::INVALID_PARAMS,
            format!(
                "part `{}` has no geometry, so it has no box for its anchor",
                part.id
            ),
        ));
    }
    let b = g.bbox();
    let pts = ([b.min.x, b.min.y, b.min.z], [b.max.x, b.max.y, b.max.z]);
    if !pts.0.iter().chain(&pts.1).all(|v| v.is_finite()) {
        return Err(CommandError::new(
            code::INVALID_PARAMS,
            format!("part `{}` has a box that is not finite", part.id),
        ));
    }
    Ok((pts, d))
}

impl Command for Transform {
    const ID: &'static str = "part.transform";
    type Params = TransformParams;
    type Output = crate::commands::edit::EditResult;

    fn docs() -> CommandDocs {
        let open = crate::commands::edit::open_example;
        let open_drawing = || {
            vec![crate::Call {
                command: "job.open".into(),
                params: serde_json::json!({ "job": crate::commands::job::example_job_with(|v| {
                    v["parts"][0]["source"]["path"] = serde_json::json!("plate.dxf");
                    v["parts"][0]["source"]["format"] = serde_json::json!("dxf");
                }) }),
            }]
        };
        CommandDocs {
            summary: "Move, turn, mirror, scale or lay flat a part of the open job by steps; one undo step.".into(),
            body: "Each step is composed onto the part's `transform` in order: `move` by a \
                   vector, `turn` by degrees about an axis (`x`, `y`, `z` or a direction, \
                   counter-clockwise looking against it), `mirror` in the plane normal to an \
                   axis, `scale` uniformly, `lay_flat`, which turns a face's outward normal \
                   to point down, and `place`, which moves the part so that its anchor (its \
                   `anchor`, D87; `part.pose` shows it) lands at a point. A turn, mirror or scale \
                   keeps its `about` point where it is: `centre` (the default: the centre of the \
                   part's bounding box before the step, which reads the part's file), `origin`, \
                   `anchor` (the part's anchor, which reads the file unless it is `file_zero`), \
                   or a point. With `setup`, the \
                   steps' axes, vectors and points are in that setup's workpiece frame (as it is \
                   before the steps), otherwise in the job frame. The transform belongs to the \
                   job, so the part moves in every setup. A turn by a multiple of 90° about an \
                   axis and a mirror in an axis plane give exact matrices; linear entries \
                   within 1e-12 of an integer become it and the moved column is rounded to \
                   0.0001 mm, so a step and its opposite return the transform as it was. A \
                   drawing only turns about Z, mirrors in its plane, scales and moves: any other \
                   step is `unsupported`, located at it. The job is validated as a whole; an \
                   error changes nothing. Call it to place a part on the stock, or to turn a \
                   model so the face to machine points up; `view.scene` shows the result. \
                   Distances are in mm, angles in degrees.\n\n\
                   Errors: `unsupported` for a step a drawing cannot take (at the step); \
                   `invalid_params` for a step out of range (a zero direction, a scale outside \
                   0.001 to 1000), or no `part` when the job has several; `unknown_reference` when `part` or `setup` is not in the job \
                   (`job.get` lists them); `no_open_job`: call `job.open` or `job.new` first."
                .into(),
            read_only: true,
            examples: vec![
                Example {
                    title: "Move the part 10 mm along X".into(),
                    before: open(),
                    params: serde_json::json!({ "steps": [{ "move": { "by": [10, 0, 0] } }] }),
                    expect: Expect::Ok(Some(serde_json::json!({
                        "changed": ["/parts/0/transform"],
                        "modified": true, "undo": 1, "redo": 0
                    }))),
                },
                Example {
                    title: "A quarter turn about Z through the job frame's zero".into(),
                    before: open(),
                    params: serde_json::json!({ "part": "block", "steps": [
                        { "turn": { "axis": "z", "degrees": 90, "about": "origin" } }
                    ] }),
                    expect: Expect::Ok(Some(serde_json::json!({
                        "changed": ["/parts/0/transform"],
                        "modified": true, "undo": 1, "redo": 0
                    }))),
                },
                Example {
                    title: "Put the part's anchor (here its file zero) at a point of the job frame"
                        .into(),
                    before: open(),
                    params: serde_json::json!({ "steps": [
                        { "place": { "at": [10, 10, 0] } }
                    ] }),
                    expect: Expect::Ok(Some(serde_json::json!({
                        "changed": ["/parts/0/transform"],
                        "modified": true, "undo": 1, "redo": 0
                    }))),
                },
                Example {
                    title: "A quarter turn about the part's anchor".into(),
                    before: open(),
                    params: serde_json::json!({ "steps": [
                        { "turn": { "axis": "z", "degrees": 90, "about": "anchor" } }
                    ] }),
                    expect: Expect::Ok(Some(serde_json::json!({
                        "changed": ["/parts/0/transform"],
                        "modified": true, "undo": 1, "redo": 0
                    }))),
                },
                Example {
                    title: "A drawing cannot be tilted".into(),
                    before: open_drawing(),
                    params: serde_json::json!({ "steps": [
                        { "turn": { "axis": "x", "degrees": 90, "about": "origin" } }
                    ] }),
                    expect: Expect::Error(code::UNSUPPORTED.into()),
                },
                Example {
                    title: "A scale of 0 is rejected".into(),
                    before: open(),
                    params: serde_json::json!({ "steps": [
                        { "scale": { "factor": 0, "about": "origin" } }
                    ] }),
                    expect: Expect::Error(code::INVALID_PARAMS.into()),
                },
                Example {
                    title: "An unknown part".into(),
                    before: open(),
                    params: serde_json::json!({ "part": "lid", "steps": [{ "move": { "by": [1, 0, 0] } }] }),
                    expect: Expect::Error(code::UNKNOWN_REFERENCE.into()),
                },
            ],
        }
    }

    fn run(
        ctx: &mut Ctx,
        p: TransformParams,
    ) -> Result<Output<crate::commands::edit::EditResult>, CommandError> {
        use crate::transform as tf;
        let param = |pointer: &str| crate::Location::Param {
            pointer: pointer.to_owned(),
        };
        if p.steps.is_empty() || p.steps.len() > MAX_STEPS {
            return Err(CommandError::new(
                code::INVALID_PARAMS,
                format!("give 1 to {MAX_STEPS} steps, not {}", p.steps.len()),
            )
            .at(param("/steps")));
        }
        let loaded = crate::load::load_job(
            ctx,
            &crate::load::JobSource {
                session: true,
                ..Default::default()
            },
        )?;
        let job = &loaded.job;
        let index = match &p.part {
            Some(id) => job.parts.iter().position(|q| &q.id == id).ok_or_else(|| {
                CommandError::new(
                    code::UNKNOWN_REFERENCE,
                    format!("no part `{id}` in the job"),
                )
                .at(param("/part"))
            })?,
            None if job.parts.len() == 1 => 0,
            None => {
                return Err(CommandError::new(
                    code::INVALID_PARAMS,
                    format!(
                        "the job has {} parts; name one with `part`",
                        job.parts.len()
                    ),
                )
                .at(param("/part")));
            }
        };
        let part = job
            .parts
            .get(index)
            .ok_or_else(|| CommandError::new(code::INVALID_PARAMS, "no part"))?;
        let drawing = matches!(part.source.format, PartFormat::Dxf | PartFormat::Svg);

        // The frame of the steps: the job frame, or a setup's workpiece frame.
        let setup = match &p.setup {
            Some(id) => Some(crate::pipeline::setup_index(&loaded, Some(id))?),
            None => None,
        };
        let mut frame = StepFrame {
            rotation: setup
                .and_then(|s| job.setups.get(s))
                .map_or(tf::MAT_IDENTITY, |s| s.wcs.orientation),
            origin: setup.is_none().then_some([0.0; 3]),
        };
        let needs_origin = p.steps.iter().any(|s| {
            matches!(s, Step::Place { .. })
                || s.about()
                    .is_some_and(|a| matches!(a, Pivot::Named(PivotName::Origin) | Pivot::Point(_)))
        });
        let needs_anchor = p.steps.iter().any(|s| {
            matches!(s, Step::Place { .. })
                || s.about()
                    .is_some_and(|a| matches!(a, Pivot::Named(PivotName::Anchor)))
        });
        let needs_geometry = p
            .steps
            .iter()
            .any(|s| s.about().is_some_and(Pivot::is_centre));
        let mut diagnostics = Vec::new();
        if needs_origin && frame.origin.is_none() {
            let parts = crate::pipeline::load_parts(ctx, &loaded, &mut diagnostics)?;
            let s = setup.unwrap_or_default();
            let f = crate::pipeline::setup_frame(&loaded, s, &parts)?;
            frame.origin = Some([f.wcs_origin.x, f.wcs_origin.y, f.wcs_origin.z]);
        }
        let geom = if needs_geometry {
            let (g, d) = crate::load::load_part(ctx, &loaded, index, part, true)?;
            diagnostics.extend(d);
            Some(g)
        } else {
            None
        };
        // The anchor's point in the part's own frame: it stays the same point of the part
        // whatever the steps do (D87).
        let anchor = if needs_anchor {
            let (a, d) = anchor_of(ctx, &loaded, index, part)?;
            diagnostics.extend(d);
            a
        } else {
            [0.0; 3]
        };

        let mut t = part.transform;
        // The steps so far in the job frame, before tidying: where the placed part has gone.
        let mut delta = tf::about(&tf::MAT_IDENTITY, [0.0; 3]);
        for (i, step) in p.steps.iter().enumerate() {
            let at = format!("/steps/{i}");
            let bad = |what: &str| {
                CommandError::new(code::INVALID_PARAMS, format!("step {i}: {what}")).at(param(&at))
            };
            let finite = |v: &[f64]| v.iter().all(|x| x.is_finite());
            let pivot = |about: Pivot| -> Result<[f64; 3], CommandError> {
                match about {
                    Pivot::Named(PivotName::Centre) => {
                        let g = geom.as_ref().ok_or_else(|| bad("the part was not read"))?;
                        centre(g, &delta).map_err(|e| bad(&e))
                    }
                    Pivot::Named(PivotName::Anchor) => Ok(crate::pose::position(&t, anchor)),
                    Pivot::Named(PivotName::Origin) | Pivot::Point(_) => {
                        let local = match about {
                            Pivot::Point(q) if finite(&q) => q,
                            Pivot::Point(_) => return Err(bad("the point is not finite")),
                            _ => [0.0; 3],
                        };
                        let o = frame
                            .origin
                            .ok_or_else(|| bad("the frame's zero is unknown"))?;
                        let v = tf::vector_in_job_frame(&frame.rotation, local);
                        Ok([0, 1, 2].map(|k| o[k] + v[k]))
                    }
                }
            };
            let l = step_linear(step, &frame.rotation).map_err(|e| bad(&e))?;
            let s = match step {
                Step::Move { by } => tf::translation(tf::vector_in_job_frame(&frame.rotation, *by)),
                Step::Turn { about, .. }
                | Step::Mirror { about, .. }
                | Step::Scale { about, .. } => tf::about(&l, pivot(*about)?),
                Step::LayFlat { .. } => tf::about(&l, pivot(Pivot::default())?),
                Step::Place { at } => {
                    let to = pivot(Pivot::Point(*at))?;
                    let from = crate::pose::position(&t, anchor);
                    tf::translation([0, 1, 2].map(|k| to[k] - from[k]))
                }
            };
            let before = t;
            delta = tf::compose(&s, &delta);
            t = tf::tidy(&tf::compose(&s, &t));
            if !t.iter().all(|r| finite(r)) {
                return Err(bad(
                    "the part would be placed at a point that is not finite",
                ));
            }
            if drawing && let Some(why) = drawing_refusal(&part.id, &before, &frame.rotation, step)
            {
                return Err(CommandError::new(
                    code::UNSUPPORTED,
                    format!("step {i} ({}): {why}", step.describe()),
                )
                .at(param(&at)));
            }
        }
        let pointer = format!("/parts/{index}/transform");
        let new = crate::commands::edit::apply_and_validate(
            ctx,
            &[crate::edit::PatchOp::Add {
                path: pointer,
                value: serde_json::to_value(t).map_err(|e| {
                    CommandError::new(code::INVALID_PARAMS, format!("the transform: {e}"))
                })?,
            }],
            "/steps",
        )?;
        let summary = p.summary.unwrap_or_else(|| {
            let steps: Vec<String> = p.steps.iter().map(Step::describe).collect();
            format!("part {}: {}", part.id, steps.join(", then "))
        });
        let mut out = crate::commands::edit::commit(ctx, new, Self::ID, summary, None)?;
        diagnostics.retain(|d| d.severity != crate::Severity::Info);
        out.diagnostics.extend(diagnostics);
        Ok(out)
    }
}

pub struct Pose;

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PoseParams {
    /// The part's id. Default: the job's only part.
    #[serde(default)]
    pub part: Option<String>,
    /// The setup whose workpiece frame the position is given in. Default: the job frame.
    #[serde(default)]
    pub setup: Option<String>,
}

/// A part's pose expressed by its anchor (D87).
#[derive(Debug, Serialize, JsonSchema)]
pub struct PoseResult {
    pub part: String,
    /// The part's `anchor`, as the job states it.
    pub anchor: pathcraft_job::Anchor,
    /// The anchor's point in the part's own frame (file coordinates after unit conversion), mm.
    pub point: [f64; 3],
    /// Where the part's transform puts the anchor: in the job frame, or in `setup`'s workpiece
    /// frame, mm.
    pub position: [f64; 3],
    /// The linear part of the transform (rotation, with any scale and mirror), row-major, in
    /// the job frame.
    pub linear: [[f64; 3]; 3],
    /// The box in the part's own frame the anchor is a point of, `[min, max]`, mm: the part's
    /// box for an anchor on its box, a drawing's page for one on its page (its file is read);
    /// `null` for `file_zero`, which reads no file.
    #[serde(rename = "box")]
    pub own_box: Option<[[f64; 3]; 2]>,
    /// The frame `position` is in: `job`, or the setup's id.
    pub frame: String,
}

impl Command for Pose {
    const ID: &'static str = "part.pose";
    type Params = PoseParams;
    type Output = PoseResult;

    fn docs() -> CommandDocs {
        let open = crate::commands::edit::open_example;
        let open_with = |anchor: serde_json::Value| {
            vec![crate::Call {
                command: "job.open".into(),
                params: serde_json::json!({ "job": crate::commands::job::example_job_with(|v| {
                    v["parts"][0]["transform"] = serde_json::json!(
                        [[0, -1, 0, 50], [1, 0, 0, 10], [0, 0, 1, 1]]
                    );
                    v["parts"][0]["anchor"] = anchor.clone();
                }) }),
            }]
        };
        CommandDocs {
            summary: "Show a part's pose: where its anchor is, and its linear map.".into(),
            body: "A part's `anchor` (D87) is a point of the part in its own frame: \
                   `file_zero` (the default) or a point of its bounding box there, \
                   `{\"box\": {\"x\": \"min\" | \"mid\" | \"max\", \"y\": …, \"z\": …}}`. Its \
                   position is where the part's `transform` puts that point, `M a + t`, in the \
                   job frame or, with `setup`, in that setup's workpiece frame. The anchor only \
                   says how the pose is expressed: `transform` alone places the part, so \
                   changing the anchor (`job.edit` of `/parts/<i>/anchor`) never moves it and \
                   no program depends on it. `part.transform`'s `place` step sets the position \
                   and its pivot `anchor` turns about it. A box anchor reads the part's file; \
                   `file_zero` reads none. Read-only. Distances are in mm.\n\n\
                   Errors: `invalid_params` for no `part` when the job has several, or a part \
                   without geometry; `unknown_reference` when `part` or `setup` is not in the \
                   job (`job.get` lists them); `no_open_job`: call `job.open` or `job.new` first."
                .into(),
            read_only: true,
            examples: vec![
                Example {
                    title: "The pose of a part anchored at its file zero".into(),
                    before: open_with(serde_json::json!("file_zero")),
                    params: serde_json::json!({}),
                    expect: Expect::Ok(Some(serde_json::json!({
                        "part": "block", "anchor": "file_zero", "point": [0.0, 0.0, 0.0],
                        "position": [50.0, 10.0, 1.0],
                        "linear": [[0.0, -1.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]],
                        "box": null, "frame": "job"
                    }))),
                },
                Example {
                    title: "An unknown part".into(),
                    before: open(),
                    params: serde_json::json!({ "part": "nope" }),
                    expect: Expect::Error(code::UNKNOWN_REFERENCE.into()),
                },
            ],
        }
    }

    fn run(ctx: &mut Ctx, p: PoseParams) -> Result<Output<PoseResult>, CommandError> {
        let param = |pointer: &str| crate::Location::Param {
            pointer: pointer.to_owned(),
        };
        let loaded = crate::load::load_job(
            ctx,
            &crate::load::JobSource {
                session: true,
                ..Default::default()
            },
        )?;
        let job = &loaded.job;
        let index = match &p.part {
            Some(id) => job.parts.iter().position(|q| &q.id == id).ok_or_else(|| {
                CommandError::new(
                    code::UNKNOWN_REFERENCE,
                    format!("no part `{id}` in the job"),
                )
                .at(param("/part"))
            })?,
            None if job.parts.len() == 1 => 0,
            None => {
                return Err(CommandError::new(
                    code::INVALID_PARAMS,
                    format!(
                        "the job has {} parts; name one with `part`",
                        job.parts.len()
                    ),
                )
                .at(param("/part")));
            }
        };
        let part = job
            .parts
            .get(index)
            .ok_or_else(|| CommandError::new(code::INVALID_PARAMS, "no part"))?;
        let mut diagnostics = Vec::new();
        let own_box = if part.anchor.is_file_zero() {
            None
        } else {
            let (b, d) = own_box(ctx, &loaded, index, part)?;
            diagnostics.extend(d);
            Some(b)
        };
        let point = match own_box {
            Some(b) => crate::pose::anchor_point(&part.anchor, b, &part.transform),
            None => [0.0; 3],
        };
        let at_job = crate::pose::position(&part.transform, point);
        let (position, frame) = match &p.setup {
            None => (at_job, "job".to_owned()),
            Some(id) => {
                let s = crate::pipeline::setup_index(&loaded, Some(id))?;
                let parts = crate::pipeline::load_parts(ctx, &loaded, &mut diagnostics)?;
                let f = crate::pipeline::setup_frame(&loaded, s, &parts)?;
                let o = [f.wcs_origin.x, f.wcs_origin.y, f.wcs_origin.z];
                let r = job
                    .setups
                    .get(s)
                    .map_or(crate::transform::MAT_IDENTITY, |s| s.wcs.orientation);
                let d = [0, 1, 2].map(|k| at_job[k] - o[k]);
                let w = [0, 1, 2].map(|i| (0..3).map(|k| r[i][k] * d[k]).sum::<f64>());
                (w, id.clone())
            }
        };
        let tidy = |v: [f64; 3]| v.map(|x| if x == 0.0 { 0.0 } else { x });
        diagnostics.retain(|d| d.severity != crate::Severity::Info);
        Ok(Output {
            value: PoseResult {
                part: part.id.clone(),
                anchor: part.anchor,
                point: tidy(point),
                position: tidy(position),
                linear: crate::pose::linear(&part.transform),
                own_box: own_box.map(|(a, b)| [a, b]),
                frame,
            },
            diagnostics,
        })
    }
}
