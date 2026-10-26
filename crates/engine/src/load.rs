//! Loading jobs and parts for commands, with every problem as a located diagnostic.

use crate::CommandError;
use crate::Ctx;
use crate::Diagnostic;
use crate::Location;
use crate::Severity;
use crate::code;
use crate::sha256;
use pathcraft_geom::Aabb3;
use pathcraft_geom::Polyline;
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
) -> Result<(PartGeom, Vec<Diagnostic>), CommandError> {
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
        PartFormat::Stl => {
            let (mesh, d) = import_stl(&path, &bytes, part.units_in_file)?;
            diags.extend(d);
            Ok((PartGeom::Solid(transform(&mesh, &part.transform)?), diags))
        }
        PartFormat::Dxf | PartFormat::Svg => {
            let (curves, d) =
                import_drawing(&path, &bytes, part.source.format, part.units_in_file)?;
            diags.extend(d);
            let (curves, z) = transform_drawing(curves, &part.transform).map_err(|m| {
                CommandError::new(code::UNSUPPORTED, format!("{path}: {m}"))
                    .at(loaded.locate(&format!("/parts/{index}/transform")))
            })?;
            Ok((PartGeom::Drawing { curves, z }, diags))
        }
        PartFormat::Step | PartFormat::ThreeMf => Err(CommandError::new(
            code::UNSUPPORTED,
            format!("{path}: STEP and 3MF are not imported yet (roadmap M3)"),
        )
        .at(loaded.locate(&format!("{at}/format")))),
    }
}

/// A part as imported, in the job frame: a solid, or the curves of a 2D drawing lying in the
/// plane at height `z` (2D operations take their depths from the job, not from the drawing).
#[derive(Debug, Clone, PartialEq)]
pub enum PartGeom {
    Solid(Mesh),
    Drawing { curves: Vec<Polyline>, z: f64 },
}

impl PartGeom {
    /// The bounding box; a drawing's is flat, at its plane.
    pub fn bbox(&self) -> Aabb3 {
        match self {
            PartGeom::Solid(m) => m.bbox(),
            PartGeom::Drawing { curves, z } => {
                let b = curves
                    .iter()
                    .map(Polyline::bbox)
                    .reduce(pathcraft_geom::Aabb2::union);
                match b {
                    Some(b) => Aabb3 {
                        min: Vec3::new(b.min.x, b.min.y, *z),
                        max: Vec3::new(b.max.x, b.max.y, *z),
                    },
                    None => Aabb3 {
                        min: Vec3::new(0.0, 0.0, *z),
                        max: Vec3::new(0.0, 0.0, *z),
                    },
                }
            }
        }
    }
}

/// Reads a DXF or SVG drawing: every curve in the order it starts in the file (the job's curve
/// indices), plus the bounding-box diagnostic and import warnings.
pub(crate) fn import_drawing(
    path: &str,
    bytes: &[u8],
    format: PartFormat,
    units: pathcraft_job::Units,
) -> Result<(Vec<Polyline>, Vec<Diagnostic>), CommandError> {
    let at_line = |line: Option<usize>| Location::File {
        path: path.to_owned(),
        pointer: None,
        line,
        column: None,
    };
    let units = match units {
        pathcraft_job::Units::Mm => stl::Units::Millimetres,
        pathcraft_job::Units::Inch => stl::Units::Inches,
    };
    let (drawing, summary, warnings) = match format {
        PartFormat::Dxf => {
            let (d, r) =
                pathcraft_import::dxf::read(bytes, units, pathcraft_import::dxf::Limits::default())
                    .map_err(|e| {
                        let line = match &e {
                            pathcraft_import::dxf::DxfError::Syntax { line, .. }
                            | pathcraft_import::dxf::DxfError::BadNumber { line, .. }
                            | pathcraft_import::dxf::DxfError::UnitsUnsupported { line, .. }
                            | pathcraft_import::dxf::DxfError::UnitsMismatch { line, .. }
                            | pathcraft_import::dxf::DxfError::Unsupported { line, .. }
                            | pathcraft_import::dxf::DxfError::OutOfRange { line }
                            | pathcraft_import::dxf::DxfError::Geometry { line, .. } => Some(*line),
                            _ => None,
                        };
                        CommandError::new(code::IMPORT_FAILED, format!("{path}: {e}"))
                            .at(at_line(line))
                    })?;
            (d, r.to_string(), r.warnings)
        }
        _ => {
            let (d, r) =
                pathcraft_import::svg::read(bytes, units, pathcraft_import::svg::Limits::default())
                    .map_err(|e| {
                        let line = match &e {
                            pathcraft_import::svg::SvgError::Xml { line, .. }
                            | pathcraft_import::svg::SvgError::Syntax { line, .. }
                            | pathcraft_import::svg::SvgError::Unsupported { line, .. }
                            | pathcraft_import::svg::SvgError::OutOfRange { line }
                            | pathcraft_import::svg::SvgError::Geometry { line, .. }
                            | pathcraft_import::svg::SvgError::TooDeep { line, .. } => Some(*line),
                            _ => None,
                        };
                        CommandError::new(code::IMPORT_FAILED, format!("{path}: {e}"))
                            .at(at_line(line))
                    })?;
            (d, r.to_string(), r.warnings)
        }
    };
    let mut all: Vec<(usize, bool, Polyline)> = drawing
        .loops
        .into_iter()
        .map(|c| (c.line, false, c.polyline))
        .chain(
            drawing
                .curves
                .into_iter()
                .map(|c| (c.line, true, c.polyline)),
        )
        .collect();
    // File order; at one line, closed before open (a stable, documented tie-break).
    all.sort_by_key(|c| (c.0, c.1));
    let curves: Vec<Polyline> = all.into_iter().map(|c| c.2).collect();
    let bbox = curves
        .iter()
        .map(Polyline::bbox)
        .reduce(pathcraft_geom::Aabb2::union);
    let size = bbox.map(|b| b.size()).unwrap_or_default();
    let mut diags = vec![Diagnostic::new(
        Severity::Info,
        code::BOUNDING_BOX,
        match bbox {
            Some(b) => format!(
                "{path}: {summary}; {} curves, bounding box {} to {} mm, size {} x {} mm",
                curves.len(),
                b.min,
                b.max,
                size.x,
                size.y
            ),
            None => format!("{path}: {summary}; no curves"),
        },
        Some(at_line(None)),
    )];
    for w in &warnings {
        diags.push(Diagnostic::new(
            Severity::Warning,
            code::IMPORT_WARNING,
            format!("{path}: {w}"),
            Some(at_line(w.line)),
        ));
    }
    Ok((curves, diags))
}

/// Places a drawing in the job frame. Only a rotation about Z, a uniform scale and a
/// translation keep its arcs circular and its plane level; anything else is an error.
pub(crate) fn transform_drawing(
    curves: Vec<Polyline>,
    t: &[[f64; 4]; 3],
) -> Result<(Vec<Polyline>, f64), String> {
    let [r0, r1, r2] = t;
    let (a, b, c, d) = (r0[0], r0[1], r1[0], r1[1]);
    let flat = r0[2] == 0.0 && r1[2] == 0.0 && r2[0] == 0.0 && r2[1] == 0.0;
    let s1 = (a * a + c * c).sqrt();
    let s2 = (b * b + d * d).sqrt();
    let similar = (s1 - s2).abs() <= 1e-9 * s1.max(s2) && (a * b + c * d).abs() <= 1e-9 * s1 * s2;
    if !flat || !similar || a * d - b * c <= 0.0 {
        return Err(
            "a 2D drawing's transform must turn it about Z, scale it uniformly and move it; it cannot tilt, stretch or mirror it"
                .to_owned(),
        );
    }
    let z = r2[3];
    if *t == pathcraft_job::IDENTITY {
        return Ok((curves, z));
    }
    let map = |p: pathcraft_geom::Vec2| {
        pathcraft_geom::Vec2::new(a * p.x + b * p.y + r0[3], c * p.x + d * p.y + r1[3])
    };
    let out = curves
        .into_iter()
        .map(|pl| {
            let vs = pl
                .vertices()
                .iter()
                .map(|v| pathcraft_geom::Vertex::arc(map(v.p), v.bulge))
                .collect();
            Polyline::new(vs, pl.is_closed())
                .map_err(|e| format!("the transformed drawing is invalid: {e}"))
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok((out, z))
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
