//! `part.import`.

use crate::Command;
use crate::CommandDocs;
use crate::CommandError;
use crate::Ctx;
use crate::Example;
use crate::Expect;
use crate::Output;
use crate::code;
use crate::load::import_stl;
use pathcraft_job::Units;
use schemars::JsonSchema;
use serde::Deserialize;
use serde::Serialize;

pub struct Import;

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ImportParams {
    /// An STL file (binary or ASCII).
    pub path: String,
    /// STL carries no units; state them. Default: `mm`.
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
    pub triangles: usize,
    pub vertices: usize,
    /// In mm, after unit conversion.
    pub bbox: Bbox,
    pub sha256: String,
}

impl Command for Import {
    const ID: &'static str = "part.import";
    type Params = ImportParams;
    type Output = ImportSummary;

    fn docs() -> CommandDocs {
        CommandDocs {
            summary: "Import an STL part and report its size; the bounding box is always reported.".into(),
            body: "STL has no units, so `units_in_file` must be right: an inch file read as mm is \
                   25.4 times too small, and the bounding box (an `info` diagnostic) is how you see \
                   it. The part stays in the session for later commands."
                .into(),
            read_only: true,
            examples: vec![Example {
                title: "A missing file".into(),
                params: serde_json::json!({ "path": "no/such/part.stl" }),
                expect: Expect::Error(code::IO.into()),
            }],
        }
    }

    fn run(ctx: &mut Ctx, p: ImportParams) -> Result<Output<ImportSummary>, CommandError> {
        let bytes = ctx.read(&p.path)?;
        let (mesh, diagnostics) = import_stl(&p.path, &bytes, p.units_in_file)?;
        let b = mesh.bbox();
        let s = b.size();
        let value = ImportSummary {
            path: p.path.clone(),
            triangles: mesh.triangle_count(),
            vertices: mesh.vertices().len(),
            bbox: Bbox {
                min: [b.min.x, b.min.y, b.min.z],
                max: [b.max.x, b.max.y, b.max.z],
                size: [s.x, s.y, s.z],
            },
            sha256: crate::sha256::hex(&bytes),
        };
        ctx.session.parts.insert(p.path, mesh);
        Ok(Output { value, diagnostics })
    }
}
