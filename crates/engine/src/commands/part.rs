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
use crate::load::import_drawing;
use crate::load::import_step;
use crate::load::import_stl;
use pathcraft_job::PartFormat;
use pathcraft_job::Units;
use schemars::JsonSchema;
use serde::Deserialize;
use serde::Serialize;

pub struct Import;

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ImportParams {
    /// An STL (binary or ASCII), STEP (`.step`, `.stp`; native builds only), DXF or SVG file;
    /// the extension names the format.
    pub path: String,
    /// The file's units where it does not state them (STL never does; DXF `$INSUNITS`, SVG
    /// lengths with units and STEP's length unit win, a contradiction is an error). Default:
    /// `mm`.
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
}

impl Command for Import {
    const ID: &'static str = "part.import";
    type Params = ImportParams;
    type Output = ImportSummary;

    fn docs() -> CommandDocs {
        CommandDocs {
            summary: "Import an STL or STEP part or a DXF/SVG drawing and report its size; the bounding box is always reported.".into(),
            body: "STL has no units, so `units_in_file` must be right: an inch file read as mm is \
                   25.4 times too small, and the bounding box (an `info` diagnostic) is how you see \
                   it. A STEP file's solid is tessellated within 0.01 mm and validated (every face \
                   meshed, the mesh closed, the bounding boxes agreeing); any failure is an error \
                   that suggests exporting STL or 3MF, and builds without STEP (the browser) say \
                   so. A drawing reports its curves; anything it skips or joins is a warning. The \
                   part stays in the session for later commands."
                .into(),
            read_only: true,
            examples: vec![
                Example { before: vec![],
                    title: "A missing file".into(),
                    params: serde_json::json!({ "path": "no/such/part.stl" }),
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
        let ext = p
            .path
            .rsplit_once('.')
            .map(|(_, e)| e.to_ascii_lowercase())
            .unwrap_or_default();
        let format = match ext.as_str() {
            "stl" => PartFormat::Stl,
            "step" | "stp" => PartFormat::Step,
            "dxf" => PartFormat::Dxf,
            "svg" => PartFormat::Svg,
            _ => {
                return Err(CommandError::new(
                    code::UNSUPPORTED,
                    format!(
                        "{}: the extension names no format this command reads (stl, step, stp, dxf, svg)",
                        p.path
                    ),
                ));
            }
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
        };
        ctx.session.parts.insert(p.path, part);
        Ok(Output { value, diagnostics })
    }
}
