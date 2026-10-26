//! Loading jobs and parts for commands, with every problem as a located diagnostic.

use crate::CommandError;
use crate::Ctx;
use crate::Diagnostic;
use crate::Location;
use crate::Severity;
use crate::code;
use crate::sha256;
use pathcraft_geom::Vec3;
use pathcraft_job::DataError;
use pathcraft_job::Job;
use pathcraft_job::Part;
use pathcraft_job::PartFormat;
use pathcraft_mesh::Mesh;
use pathcraft_mesh::stl;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::Value;

/// A job given as a file or inline. Exactly one of the two.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct JobSource {
    /// Path of a `*.pcjob.json` file; part paths are relative to its directory.
    #[serde(default)]
    pub path: Option<String>,
    /// The job itself; part paths are then as given.
    #[serde(default)]
    pub job: Option<Value>,
}

pub(crate) struct Loaded {
    pub job: Job,
    pub path: Option<String>,
}

impl Loaded {
    /// A key for session storage.
    pub fn label(&self) -> String {
        self.path.clone().unwrap_or_else(|| "<inline>".to_owned())
    }

    /// A location in the job: in its file, or in the `job` param.
    pub fn locate(&self, pointer: &str) -> Location {
        locate(self.path.as_deref(), pointer)
    }
}

fn locate(path: Option<&str>, pointer: &str) -> Location {
    match path {
        Some(p) => Location::File {
            path: p.to_owned(),
            pointer: Some(pointer.to_owned()),
            line: None,
            column: None,
        },
        None => Location::Param {
            pointer: format!("/job{pointer}"),
        },
    }
}

pub(crate) fn data_diagnostic(path: Option<&str>, e: &DataError) -> Diagnostic {
    let location = match (&e.location, path) {
        (pathcraft_job::Location::Pointer(p), _) => locate(path, p),
        (pathcraft_job::Location::Line { line, column }, Some(p)) => Location::File {
            path: p.to_owned(),
            pointer: None,
            line: Some(*line),
            column: Some(*column),
        },
        (pathcraft_job::Location::Line { .. }, None) => Location::Param {
            pointer: "/job".to_owned(),
        },
    };
    Diagnostic::new(Severity::Error, e.code, e.message.clone(), Some(location))
}

pub(crate) fn load_job(ctx: &Ctx, src: &JobSource) -> Result<Loaded, CommandError> {
    let (text, path) = match (&src.path, &src.job) {
        (Some(p), None) => {
            let bytes = ctx.read(p)?;
            let text = String::from_utf8(bytes).map_err(|_| {
                CommandError::new(code::INVALID_JOB, format!("{p} is not UTF-8 text"))
            })?;
            (text, Some(p.clone()))
        }
        (None, Some(v)) => (v.to_string(), None),
        _ => {
            return Err(CommandError::new(
                code::INVALID_PARAMS,
                "give exactly one of `path` and `job`",
            )
            .at(Location::Param {
                pointer: String::new(),
            }));
        }
    };
    let job = Job::from_json(&text, &ctx.machines).map_err(|errs| {
        let mut e = CommandError::new(
            code::INVALID_JOB,
            format!("the job has {} problem(s)", errs.len()),
        );
        e.diagnostics = errs
            .iter()
            .map(|d| data_diagnostic(path.as_deref(), d))
            .collect();
        e.location = e.diagnostics.first().and_then(|d| d.location.clone());
        e
    })?;
    Ok(Loaded { job, path })
}

/// `rel` resolved against the directory of `base` (a file path); absolute paths stay.
pub(crate) fn sibling(base: Option<&str>, rel: &str) -> String {
    let absolute = rel.starts_with('/') || rel.starts_with('\\') || rel.get(1..2) == Some(":");
    match base.and_then(|b| {
        b.rfind(['/', '\\'])
            .map(|i| b.get(..=i).unwrap_or_default())
    }) {
        Some(dir) if !absolute => format!("{dir}{rel}"),
        _ => rel.to_owned(),
    }
}

/// Imports a part of a loaded job and moves it into the job frame. `strict` makes a changed file
/// an error (running a job) instead of a warning (reading one), as architecture §3 requires.
pub(crate) fn load_part(
    ctx: &Ctx,
    loaded: &Loaded,
    index: usize,
    part: &Part,
    strict: bool,
) -> Result<(Mesh, Vec<Diagnostic>), CommandError> {
    let path = sibling(loaded.path.as_deref(), &part.source.path);
    let at = format!("/parts/{index}/source");
    let bytes = ctx.read(&path)?;
    let mut diags = Vec::new();
    let hash = sha256::hex(&bytes);
    if hash != part.source.sha256 {
        let msg = format!(
            "{path} has sha256 {hash}, the job expects {}",
            part.source.sha256
        );
        if strict {
            return Err(CommandError::new(code::PART_CHANGED, msg)
                .at(loaded.locate(&format!("{at}/sha256"))));
        }
        diags.push(Diagnostic::new(
            Severity::Warning,
            code::PART_CHANGED,
            msg,
            Some(loaded.locate(&format!("{at}/sha256"))),
        ));
    }
    match part.source.format {
        PartFormat::Stl => {}
        PartFormat::Dxf | PartFormat::Svg => {
            return Err(CommandError::new(
                code::UNSUPPORTED,
                format!("{path}: 2D drawings are not read by this command yet (roadmap M1.6)"),
            )
            .at(loaded.locate(&format!("{at}/format"))));
        }
        PartFormat::Step | PartFormat::ThreeMf => {
            return Err(CommandError::new(
                code::UNSUPPORTED,
                format!("{path}: STEP and 3MF are not imported yet (roadmap M3)"),
            )
            .at(loaded.locate(&format!("{at}/format"))));
        }
    }
    let (mesh, d) = import_stl(&path, &bytes, part.units_in_file)?;
    diags.extend(d);
    Ok((transform(&mesh, &part.transform)?, diags))
}

/// Reads STL bytes; the report becomes the bounding-box diagnostic plus import warnings.
pub(crate) fn import_stl(
    path: &str,
    bytes: &[u8],
    units: pathcraft_job::Units,
) -> Result<(Mesh, Vec<Diagnostic>), CommandError> {
    let file = || Location::File {
        path: path.to_owned(),
        pointer: None,
        line: None,
        column: None,
    };
    let units = match units {
        pathcraft_job::Units::Mm => stl::Units::Millimetres,
        pathcraft_job::Units::Inch => stl::Units::Inches,
    };
    let (mesh, report) = stl::read(bytes, units, stl::Limits::default())
        .map_err(|e| CommandError::new(code::IMPORT_FAILED, format!("{path}: {e}")).at(file()))?;
    let mut diags = vec![Diagnostic::new(
        Severity::Info,
        code::BOUNDING_BOX,
        format!("{path}: {report}"),
        Some(file()),
    )];
    for w in &report.warnings {
        diags.push(Diagnostic::new(
            Severity::Warning,
            code::IMPORT_WARNING,
            format!("{path}: {w}"),
            Some(file()),
        ));
    }
    Ok((mesh, diags))
}

/// Applies a row-major 3×4 affine transform to every vertex.
pub(crate) fn transform(mesh: &Mesh, t: &[[f64; 4]; 3]) -> Result<Mesh, CommandError> {
    if *t == pathcraft_job::IDENTITY {
        return Ok(mesh.clone());
    }
    let row = |r: &[f64; 4], p: Vec3| r[0] * p.x + r[1] * p.y + r[2] * p.z + r[3];
    let vertices = mesh
        .vertices()
        .iter()
        .map(|&p| Vec3::new(row(&t[0], p), row(&t[1], p), row(&t[2], p)))
        .collect();
    Mesh::new(vertices, mesh.triangles().to_vec()).map_err(|e| {
        CommandError::new(
            code::IMPORT_FAILED,
            format!("the transformed part is invalid: {e}"),
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sibling_paths() {
        assert_eq!(
            sibling(Some("corpus/01/job.json"), "part.stl"),
            "corpus/01/part.stl"
        );
        assert_eq!(sibling(Some("job.json"), "part.stl"), "part.stl");
        assert_eq!(sibling(Some("a\\job.json"), "p.stl"), "a\\p.stl");
        assert_eq!(sibling(Some("a/job.json"), "/abs/p.stl"), "/abs/p.stl");
        assert_eq!(sibling(Some("a/job.json"), "C:\\p.stl"), "C:\\p.stl");
        assert_eq!(sibling(None, "p.stl"), "p.stl");
    }
}
