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
    /// The file's units where it does not state them (STL never does; DXF `$INSUNITS`, SVG
    /// lengths with units, STEP's length unit and the 3MF model `unit` win, a contradiction is an
    /// error; for STEP, 3MF and SVG the unit's family must agree: metric with `mm`, inch and foot
    /// with `inch`). Default: `mm`.
    #[serde(default)]
    pub units_in_file: Units,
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
                   it. A STEP file's solid is tessellated within 0.01 mm and validated (every face \
                   meshed, the mesh closed, the bounding boxes agreeing); any failure is an error \
                   that suggests exporting STL or 3MF, and builds without STEP (the browser) say \
                   so. A 3MF package states its unit; its build items become one closed mesh, \
                   materials and colours are ignored (`import_info`), support objects are left \
                   out (`import_warning`), and beam lattices, slices and objects in other model \
                   parts are errors. A drawing reports its curves; anything it skips or joins is a \
                   warning. The part stays in the session for later commands."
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
        let (part, diagnostics) = match format {
            PartFormat::Stl => {
                let (mesh, d) = import_stl(&p.path, &bytes, p.units_in_file)?;
                (PartGeom::Solid(mesh), d)
            }
            PartFormat::Step => {
                let (mesh, d) = import_step(&p.path, &bytes, p.units_in_file)?;
                (PartGeom::Solid(mesh), d)
            }
            PartFormat::ThreeMf => {
                let (mesh, d) = import_3mf(&p.path, &bytes, p.units_in_file)?;
                (PartGeom::Solid(mesh), d)
            }
            _ => {
                let (curves, d) = import_drawing(&p.path, &bytes, format, p.units_in_file)?;
                (PartGeom::Drawing { curves, z: 0.0 }, d)
            }
        };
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
        };
        ctx.session.parts.insert(p.path, part);
        Ok(Output { value, diagnostics })
    }
}
