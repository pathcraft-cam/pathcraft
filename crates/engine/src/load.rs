//! Loading jobs and parts for commands, with every problem as a located diagnostic.

use crate::CommandError;
use crate::Ctx;
use crate::Diagnostic;
use crate::Location;
use crate::Severity;
use crate::code;
use crate::faces::Faces;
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
use std::sync::Arc;

/// A job given as a file, inline, or as the job open in the session. Exactly one of the three.
#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct JobSource {
    /// Path of a `*.pcjob.json` file; part paths are relative to its directory.
    #[serde(default)]
    pub path: Option<String>,
    /// The job itself; part paths are then as given.
    #[serde(default)]
    pub job: Option<Value>,
    /// True: the job open in the session (`job.open`, with its unsaved edits); part paths are
    /// relative to its file. Default: false.
    #[serde(default)]
    pub session: bool,
}

pub(crate) struct Loaded {
    pub job: Job,
    pub path: Option<String>,
    /// The job open in the session: locations point into it (`Location::Job`).
    pub session: bool,
    /// What resolving the job's links derived (`crate::inlay`), once they are resolved: the
    /// plugs' drawings, which [`load_part`] returns for their parts, and each plug's fit.
    pub inlays: Option<std::sync::Arc<crate::inlay::Inlays>>,
}

impl Loaded {
    /// A key for session storage.
    pub fn label(&self) -> String {
        match (&self.path, self.session) {
            (Some(p), _) => p.clone(),
            (None, true) => "<session>".to_owned(),
            (None, false) => "<inline>".to_owned(),
        }
    }

    /// A location in the job: in the session's job, in its file, or in the `job` param.
    /// [`Loaded::locate`] with the place in the workpiece frame a diagnostic is about: kept in
    /// the session's `Location::Job` (M2l.12); a file's or a parameter's location has no place.
    pub fn locate_at(&self, pointer: &str, at: Option<[f64; 3]>) -> Location {
        match self.locate(pointer) {
            Location::Job { pointer, .. } => Location::Job { pointer, at },
            other => other,
        }
    }

    pub fn locate(&self, pointer: &str) -> Location {
        if self.session {
            return Location::Job {
                pointer: pointer.to_owned(),
                at: None,
            };
        }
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
    let (text, path) = match (&src.path, &src.job, src.session) {
        (None, None, true) => {
            let doc = ctx.session.job.as_ref().ok_or_else(no_open_job)?;
            return Ok(Loaded {
                job: doc.job().clone(),
                path: doc.path.clone(),
                session: true,
                inlays: None,
            });
        }
        (Some(p), None, false) => {
            let bytes = ctx.read(p)?;
            let text = String::from_utf8(bytes).map_err(|_| {
                CommandError::new(code::INVALID_JOB, format!("{p} is not UTF-8 text"))
            })?;
            (text, Some(p.clone()))
        }
        (None, Some(v), false) => (v.to_string(), None),
        _ => {
            return Err(CommandError::new(
                code::INVALID_PARAMS,
                "give exactly one of `path`, `job` and `session: true`",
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
    Ok(Loaded {
        job,
        path,
        session: false,
        inlays: None,
    })
}

/// The error of a session command without an open job.
pub(crate) fn no_open_job() -> CommandError {
    CommandError::new(
        code::NO_OPEN_JOB,
        "no job is open in the session; use job.new or job.open first",
    )
}

/// A path from the root (`/…`, `\\…`), with a drive letter (`C:…`), or with one of the front
/// ends' own [`SCHEMES`] (`builtin:examples/…`, the built-in examples, M2m.15): none is read
/// beside the job file.
pub(crate) fn is_absolute(path: &str) -> bool {
    path.starts_with('/')
        || path.starts_with('\\')
        || path.get(1..2) == Some(":")
        || has_scheme(path)
}

/// The schemes of the paths PathCraft's front ends serve themselves: `builtin:`, the built-in
/// examples and machines (`pathcraft-mcp`'s `library::BUILTIN`).
const SCHEMES: [&str; 1] = ["builtin:"];

/// The scheme `path` starts with, one of [`SCHEMES`]; any other `name:` (a relative path such
/// as `ab:c/part.stl`) is no scheme.
fn scheme(path: &str) -> Option<&'static str> {
    SCHEMES.into_iter().find(|s| path.starts_with(s))
}

/// Whether `path` starts with one of the [`SCHEMES`].
fn has_scheme(path: &str) -> bool {
    scheme(path).is_some()
}

/// `rel` resolved against the directory of `base` (a file path); absolute paths stay. Under a
/// Windows verbatim directory (`\\?\…`, what `canonicalize` returns there) the separators of
/// `rel` become `\`, because Windows takes a verbatim path literally and refuses a `/` in it.
pub(crate) fn sibling(base: Option<&str>, rel: &str) -> String {
    let absolute = is_absolute(rel);
    match base.and_then(|b| {
        b.rfind(['/', '\\'])
            .map(|i| b.get(..=i).unwrap_or_default())
    }) {
        Some(dir) if !absolute && dir.starts_with(VERBATIM) => {
            format!("{dir}{}", rel.replace('/', "\\"))
        }
        Some(dir) if !absolute => format!("{dir}{rel}"),
        _ => rel.to_owned(),
    }
}

/// The prefix of a Windows verbatim path.
const VERBATIM: &str = r"\\?\";

/// Whether `part` is an inlay plug's drawing, derived from its pocket's design and read from no
/// file (`crate::inlay`).
pub(crate) fn is_derived(loaded: &Loaded, part: &Part) -> bool {
    loaded
        .inlays
        .as_ref()
        .is_some_and(|i| i.drawings.contains_key(&part.id))
}

/// The page of drawing part `part` in its own frame (M2m.13), from its file as the job reads
/// it (the caller has made the strict load, which checks the file's hash): `None` for a
/// drawing whose file names none, or a plug's drawing (derived, never read).
pub(crate) fn drawing_page(
    ctx: &Ctx,
    loaded: &Loaded,
    part: &Part,
) -> Result<Option<pathcraft_geom::Aabb2>, CommandError> {
    if !matches!(part.source.format, PartFormat::Dxf | PartFormat::Svg) || is_derived(loaded, part)
    {
        return Ok(None);
    }
    let path = sibling(loaded.path.as_deref(), &part.source.path);
    let bytes = ctx.read(&path)?;
    let units = UnitsIn::Given(part.units_in_file);
    let (_, _, _, page) = import_drawing(&path, &bytes, part.source.format, units)?;
    Ok(page)
}

/// A path's root and its components, `.` and `..` resolved: the root is the drive (`c:`, in
/// lower case), a UNC share (`//server/share`), a front end's own scheme (`builtin:`, the
/// built-in examples), `/` for any other absolute path, or empty for a relative one. `None`
/// when `..` climbs above an absolute root.
fn components(path: &str) -> Option<(String, Vec<String>)> {
    // A front end's own scheme (`builtin:`) is a root of its own.
    if let Some(s) = scheme(path) {
        let rest = path.get(s.len()..).unwrap_or_default();
        let (_, parts) = components(&format!("/{rest}"))?;
        return Some((s.to_owned(), parts));
    }
    let (p, unc) = match path.strip_prefix(VERBATIM) {
        Some(rest) => match rest.strip_prefix(r"UNC\") {
            Some(share) => (share, true),
            None => (rest, false),
        },
        None => (path, path.starts_with(r"\\") || path.starts_with("//")),
    };
    let mut parts = p.split(['/', '\\']).filter(|c| !c.is_empty() && *c != ".");
    let root = if unc {
        let server = parts.next()?;
        let share = parts.next()?;
        format!("//{}/{}", server.to_lowercase(), share.to_lowercase())
    } else if p.get(1..2) == Some(":") {
        let drive = parts.next()?;
        drive.to_lowercase()
    } else if is_absolute(p) {
        "/".to_owned()
    } else {
        String::new()
    };
    let mut out: Vec<String> = Vec::new();
    for c in parts {
        if c == ".." {
            match out.last() {
                Some(last) if last != ".." => {
                    out.pop();
                }
                _ if root.is_empty() => out.push(c.to_owned()),
                _ => return None,
            }
        } else {
            out.push(c.to_owned());
        }
    }
    Some((root, out))
}

/// The path of the file `target` relative to the directory of the file `base`, with `/`
/// between its parts (M2m.15: part paths relative to the job file, architecture §3); `None`
/// when no relative path leads there: another drive or share, or one path absolute and the
/// other not.
pub(crate) fn relative_path(base: &str, target: &str) -> Option<String> {
    let (base_root, mut dir) = components(base)?;
    let (target_root, to) = components(target)?;
    if base_root != target_root || to.is_empty() {
        return None;
    }
    dir.pop();
    // A relative base that climbs (`../job.json`) cannot be followed back down.
    if dir.iter().any(|c| c == "..") {
        return None;
    }
    let common = dir.iter().zip(&to).take_while(|(a, b)| a == b).count();
    let up = dir.len().saturating_sub(common);
    let mut out: Vec<&str> = std::iter::repeat_n("..", up).collect();
    out.extend(to.iter().skip(common).map(String::as_str));
    Some(out.join("/"))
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
    load_part_with_faces(ctx, loaded, index, part, strict).map(|p| (p.geom, p.diagnostics))
}

/// A part as [`load_part_with_faces`] read it.
pub(crate) struct LoadedPart {
    pub geom: PartGeom,
    /// The faces of a solid (`crate::faces`): a STEP part's B-rep faces; none for a mesh or a
    /// drawing.
    pub faces: Arc<Faces>,
    /// The SHA-256 of the file as just read: the file the faces' indices count in.
    pub sha256: String,
    pub diagnostics: Vec<Diagnostic>,
}

/// [`load_part`], with the part's faces and the hash of the file read.
pub(crate) fn load_part_with_faces(
    ctx: &Ctx,
    loaded: &Loaded,
    index: usize,
    part: &Part,
    strict: bool,
) -> Result<LoadedPart, CommandError> {
    // A plug's drawing is derived from its pocket's design (`crate::inlay`), never read.
    if let Some(g) = loaded
        .inlays
        .as_ref()
        .and_then(|i| i.drawings.get(&part.id))
    {
        return Ok(LoadedPart {
            geom: g.clone(),
            faces: Arc::new(Faces::default()),
            sha256: part.source.sha256.clone(),
            diagnostics: Vec::new(),
        });
    }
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
    // A part already imported from the same bytes the same way is not imported again (M2e.11).
    let key = crate::parts_cache::Key::of(&path, &hash, part);
    if let Some((geom, faces, d)) = ctx.session.part_cache.get(&key) {
        diags.extend(d);
        return Ok(LoadedPart {
            geom,
            faces,
            sha256: hash,
            diagnostics: diags,
        });
    }
    let own = diags.len();
    let mut faces = Faces::default();
    let imported: Result<(PartGeom, Vec<Diagnostic>), CommandError> = match part.source.format {
        PartFormat::Stl => {
            let (mesh, d) = import_stl(&path, &bytes, part.units_in_file)?;
            diags.extend(d);
            faces = crate::faces::mesh_faces(&mesh);
            Ok((PartGeom::Solid(transform(&mesh, &part.transform)?), diags))
        }
        PartFormat::Dxf | PartFormat::Svg => {
            let units = UnitsIn::Given(part.units_in_file);
            let (curves, d, _, _) = import_drawing(&path, &bytes, part.source.format, units)?;
            diags.extend(d);
            let (curves, z) = transform_drawing(curves, &part.transform).map_err(|m| {
                CommandError::new(code::UNSUPPORTED, format!("{path}: {m}"))
                    .at(loaded.locate(&format!("/parts/{index}/transform")))
            })?;
            Ok((PartGeom::Drawing { curves, z }, diags))
        }
        PartFormat::Step => {
            let units = UnitsIn::Given(part.units_in_file);
            let (mesh, d, _, runs, edges) =
                import_step_with_faces(&path, &bytes, units, &ctx.cancel)
                    .map_err(|e| unsupported_here(e, loaded.locate(&format!("{at}/format"))))?;
            diags.extend(d);
            faces = Faces::from_runs(&runs, mesh.triangle_count())
                .and_then(|f| f.with_edges(edges, mesh.vertices().len()))
                .map_err(|m| {
                    CommandError::new(code::IMPORT_FAILED, format!("{path}: {m}"))
                        .at(loaded.locate(&format!("{at}/path")))
                })?;
            Ok((PartGeom::Solid(transform(&mesh, &part.transform)?), diags))
        }
        PartFormat::ThreeMf => {
            let (mesh, d, _) = import_3mf(&path, &bytes, UnitsIn::Given(part.units_in_file))?;
            diags.extend(d);
            faces = crate::faces::mesh_faces(&mesh);
            Ok((PartGeom::Solid(transform(&mesh, &part.transform)?), diags))
        }
    };
    let (geom, diagnostics) = imported?;
    let faces = Arc::new(faces);
    let kept = diagnostics.get(own..).unwrap_or_default();
    ctx.session.part_cache.insert(key, &geom, &faces, kept);
    Ok(LoadedPart {
        geom,
        faces,
        sha256: hash,
        diagnostics,
    })
}

/// A part as imported, in the job frame: a solid, or the curves of a 2D drawing lying in the
/// plane at height `z` (2D operations take their depths from the job, not from the drawing).
/// A solid is shared: the session keeps imported parts for reuse (`engine::parts_cache`).
#[derive(Debug, Clone, PartialEq)]
pub enum PartGeom {
    Solid(Arc<Mesh>),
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

/// The units a part file is read in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum UnitsIn {
    /// The job's `units_in_file`: a file that states other units is an error.
    Given(pathcraft_job::Units),
    /// The file's own where it states them (DXF `$INSUNITS`, the SVG root size, STEP's length
    /// unit, the 3MF model `unit`), mm where it does not (STL): `part.import` without
    /// `units_in_file`.
    File,
}

fn mesh_units(u: pathcraft_job::Units) -> stl::Units {
    match u {
        pathcraft_job::Units::Mm => stl::Units::Millimetres,
        pathcraft_job::Units::Inch => stl::Units::Inches,
    }
}

fn job_units(u: stl::Units) -> pathcraft_job::Units {
    match u {
        stl::Units::Millimetres => pathcraft_job::Units::Mm,
        stl::Units::Inches => pathcraft_job::Units::Inch,
    }
}

/// `read` in the units `units` names: the given ones, or mm and, when the file states other
/// units (`stated` finds them in the reader's mismatch error), once more in those. Also the
/// units it read in.
fn read_in<T, E>(
    units: UnitsIn,
    read: impl Fn(stl::Units) -> Result<T, E>,
    stated: impl Fn(&E) -> Option<stl::Units>,
) -> Result<(T, pathcraft_job::Units), E> {
    let first = match units {
        UnitsIn::Given(u) => mesh_units(u),
        UnitsIn::File => stl::Units::Millimetres,
    };
    match read(first) {
        Err(e) if units == UnitsIn::File => match stated(&e) {
            Some(file) if file != first => read(file).map(|t| (t, job_units(file))),
            _ => Err(e),
        },
        r => r.map(|t| (t, job_units(first))),
    }
}

/// A drawing as [`import_drawing`] read it: every curve in the order it starts in the file (the
/// job's curve indices), the bounding-box diagnostic and import warnings, the units it was read
/// in, and the page the file names (M2m.13).
pub(crate) type ImportedDrawing = (
    Vec<Polyline>,
    Vec<Diagnostic>,
    pathcraft_job::Units,
    Option<pathcraft_geom::Aabb2>,
);

/// Reads a DXF or SVG drawing ([`ImportedDrawing`]).
pub(crate) fn import_drawing(
    path: &str,
    bytes: &[u8],
    format: PartFormat,
    units: UnitsIn,
) -> Result<ImportedDrawing, CommandError> {
    let at_line = |line: Option<usize>| Location::File {
        path: path.to_owned(),
        pointer: None,
        line,
        column: None,
    };
    let (drawing, summary, warnings, read) = match format {
        PartFormat::Dxf => {
            use pathcraft_import::dxf;
            let read = |u| dxf::read(bytes, u, dxf::Limits::default());
            let stated = |e: &dxf::DxfError| match e {
                dxf::DxfError::UnitsMismatch { file, .. } => Some(*file),
                _ => None,
            };
            let ((d, r), read) = read_in(units, read, stated).map_err(|e| {
                let line = match &e {
                    dxf::DxfError::Syntax { line, .. }
                    | dxf::DxfError::BadNumber { line, .. }
                    | dxf::DxfError::UnitsUnsupported { line, .. }
                    | dxf::DxfError::UnitsMismatch { line, .. }
                    | dxf::DxfError::Unsupported { line, .. }
                    | dxf::DxfError::OutOfRange { line }
                    | dxf::DxfError::Geometry { line, .. } => Some(*line),
                    _ => None,
                };
                CommandError::new(code::IMPORT_FAILED, format!("{path}: {e}")).at(at_line(line))
            })?;
            (d, r.to_string(), r.warnings, read)
        }
        _ => {
            use pathcraft_import::svg;
            let read = |u| svg::read(bytes, u, svg::Limits::default());
            let stated = |e: &svg::SvgError| match e {
                svg::SvgError::UnitsMismatch { file, .. } => Some(*file),
                _ => None,
            };
            let ((d, r), read) = read_in(units, read, stated).map_err(|e| {
                let line = match &e {
                    svg::SvgError::Xml { line, .. }
                    | svg::SvgError::Syntax { line, .. }
                    | svg::SvgError::Unsupported { line, .. }
                    | svg::SvgError::OutOfRange { line }
                    | svg::SvgError::Geometry { line, .. }
                    | svg::SvgError::TooDeep { line, .. } => Some(*line),
                    _ => None,
                };
                CommandError::new(code::IMPORT_FAILED, format!("{path}: {e}")).at(at_line(line))
            })?;
            (d, r.to_string(), r.warnings, read)
        }
    };
    let page = drawing.page;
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
    Ok((curves, diags, read, page))
}

/// Places a drawing in the job frame. Only a rotation about Z, a uniform scale and a
/// translation keep its arcs circular and its plane level; anything else is an error, and so is
/// a drawing turned face down, which the tool axis would read mirrored.
pub(crate) fn transform_drawing(
    curves: Vec<Polyline>,
    t: &[[f64; 4]; 3],
) -> Result<(Vec<Polyline>, f64), String> {
    let level = |r: &[f64; 4], c: usize| r.get(c).is_some_and(|v| *v == 0.0);
    if level(&t[0], 2)
        && level(&t[1], 2)
        && level(&t[2], 0)
        && level(&t[2], 1)
        && crate::transform::faces_down(t)
    {
        // Read along +Z, a face-down drawing is mirrored only when its plane's own map (the
        // upper-left 2×2) mirrors: half a turn about X or Y does, a mirror in Z does not.
        let mirrored = t[0][0] * t[1][1] - t[0][1] * t[1][0] < 0.0;
        return Err(if mirrored {
            "the transform turns the 2D drawing face down (its normal points along −Z); a drawing is read along the tool axis, so it would be cut mirrored without saying so: to mirror it, mirror it in its plane (negate one of the first two rows) and keep it face up"
                .to_owned()
        } else {
            "the transform makes the 2D drawing face down (its normal points along −Z); a drawing must face up, along the tool axis: drop the Z mirror (the negative third diagonal entry)"
                .to_owned()
        });
    }
    if !crate::transform::keeps_drawing_level(t) {
        return Err(
            "a 2D drawing's transform must turn it about Z, mirror it in its plane, scale it uniformly and move it; it cannot tilt or stretch it"
                .to_owned(),
        );
    }
    let [r0, r1, r2] = t;
    let (a, b, c, d) = (r0[0], r0[1], r1[0], r1[1]);
    let det = a * d - b * c;
    // A mirror reverses the turning direction of every arc (D43), as the DXF reader does for a
    // mirrored object plane.
    let flip = if det < 0.0 { -1.0 } else { 1.0 };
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
                .map(|v| pathcraft_geom::Vertex::arc(map(v.p), flip * v.bulge))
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

/// Locates an `unsupported` error (a build without STEP) at the part's format field; import
/// errors keep their file location.
fn unsupported_here(e: CommandError, at: Location) -> CommandError {
    if e.code == code::UNSUPPORTED && e.location.is_none() {
        e.at(at)
    } else {
        e
    }
}

/// Reads a STEP file's solid as a validated mesh (architecture §3, "STEP import"); the report
/// becomes the bounding-box diagnostic plus import warnings.
pub(crate) fn import_step(
    path: &str,
    bytes: &[u8],
    units: UnitsIn,
    cancel: &crate::Cancel,
) -> Result<(Mesh, Vec<Diagnostic>, pathcraft_job::Units), CommandError> {
    import_step_with_faces(path, bytes, units, cancel).map(|(m, d, u, _, _)| (m, d, u))
}

/// A STEP import with the runs of its faces and its edges.
type StepImport = (
    Mesh,
    Vec<Diagnostic>,
    pathcraft_job::Units,
    Vec<usize>,
    Vec<crate::faces::PartEdge>,
);

/// [`import_step`], with how many of the mesh's triangles each B-rep face gave, in the faces'
/// order (`pathcraft_import::step::StepReport::face_triangles`).
#[cfg(feature = "step")]
pub(crate) fn import_step_with_faces(
    path: &str,
    bytes: &[u8],
    units: UnitsIn,
    cancel: &crate::Cancel,
) -> Result<StepImport, CommandError> {
    use pathcraft_import::step;
    let at_line = |line: Option<usize>| Location::File {
        path: path.to_owned(),
        pointer: None,
        line,
        column: None,
    };
    let line = |e: &step::StepError| match e {
        step::StepError::TooDeep { line, .. } => Some(*line),
        _ => None,
    };
    let stated = |e: &step::StepError| match e {
        step::StepError::UnitsMismatch { file, .. } => Some(*file),
        _ => None,
    };
    let read = |u| step::read_cancellable(bytes, u, step::Limits::default(), cancel);
    let ((mesh, report), read) = read_in(units, read, stated).map_err(|e| {
        if e == step::StepError::Cancelled {
            return crate::cancelled();
        }
        CommandError::new(code::IMPORT_FAILED, format!("{path}: {e}")).at(at_line(line(&e)))
    })?;
    let mut diags = vec![Diagnostic::new(
        Severity::Info,
        code::BOUNDING_BOX,
        format!("{path}: {report}"),
        Some(at_line(None)),
    )];
    for w in &report.warnings {
        diags.push(Diagnostic::new(
            Severity::Warning,
            code::IMPORT_WARNING,
            format!("{path}: {w}"),
            Some(at_line(w.line)),
        ));
    }
    let edges = report
        .edges
        .into_iter()
        .map(|e| crate::faces::PartEdge {
            vertices: e.vertices,
            faces: e.faces,
        })
        .collect();
    Ok((mesh, diags, read, report.face_triangles, edges))
}

/// The tessellation tolerance (mm) of a part read from `format`, when it is a tessellation of a
/// CAD model (STEP); STL and drawings are taken as they are.
pub(crate) fn tessellation_tolerance(format: PartFormat) -> Option<f64> {
    #[cfg(feature = "step")]
    if format == PartFormat::Step {
        return Some(pathcraft_import::step::TOLERANCE_MM);
    }
    let _ = format;
    None
}

/// This build reads no STEP (`pathcraft-engine` built without its default `step` feature).
#[cfg(not(feature = "step"))]
pub(crate) fn import_step_with_faces(
    path: &str,
    _bytes: &[u8],
    _units: UnitsIn,
    _cancel: &crate::Cancel,
) -> Result<StepImport, CommandError> {
    Err(CommandError::new(
        code::UNSUPPORTED,
        format!(
            "{path}: this build of PathCraft does not read STEP (built without the `step` feature); export the part as STL or 3MF"
        ),
    ))
}

/// Reads a 3MF package; the report becomes the bounding-box diagnostic, then a diagnostic for
/// each thing the import ignored (info) or left out or doubts (warning).
pub(crate) fn import_3mf(
    path: &str,
    bytes: &[u8],
    units: UnitsIn,
) -> Result<(Mesh, Vec<Diagnostic>, pathcraft_job::Units), CommandError> {
    use pathcraft_import::threemf;
    let at = |line: Option<usize>| Location::File {
        path: path.to_owned(),
        pointer: None,
        line,
        column: None,
    };
    let stated = |e: &threemf::ThreeMfError| match e {
        threemf::ThreeMfError::UnitsMismatch { file, .. } => Some(file.family()),
        _ => None,
    };
    let read = |u| threemf::read(bytes, u, threemf::Limits::default());
    let ((mesh, report), read) = read_in(units, read, stated).map_err(|e| {
        // These messages give lines of the model part inside the package, not of the file.
        let in_model = matches!(
            e,
            threemf::ThreeMfError::Model { .. }
                | threemf::ThreeMfError::Unsupported { .. }
                | threemf::ThreeMfError::Cycle { .. }
                | threemf::ThreeMfError::ComponentsTooDeep { .. }
                | threemf::ThreeMfError::NotClosed { .. }
                | threemf::ThreeMfError::Orientation { .. }
        );
        let part = if in_model { " (model part)" } else { "" };
        CommandError::new(code::IMPORT_FAILED, format!("{path}{part}: {e}")).at(at(None))
    })?;
    let mut diags = vec![Diagnostic::new(
        Severity::Info,
        code::BOUNDING_BOX,
        format!("{path}: {report}"),
        Some(at(None)),
    )];
    for n in &report.notes {
        let (severity, code) = match n.level {
            threemf::Level::Info => (Severity::Info, code::IMPORT_INFO),
            threemf::Level::Warning => (Severity::Warning, code::IMPORT_WARNING),
        };
        let line = n
            .line
            .map(|l| format!(" ({}, line {l})", report.model_part))
            .unwrap_or_default();
        diags.push(Diagnostic::new(
            severity,
            code,
            format!("{path}{line}: {}", n.message),
            Some(at(None)),
        ));
    }
    Ok((mesh, diags, read))
}

/// Applies a row-major 3×4 affine transform to every vertex. A mirror (negative determinant)
/// also reverses every triangle, so the normals keep pointing out of the solid (D43).
pub(crate) fn transform(mesh: &Mesh, t: &[[f64; 4]; 3]) -> Result<Arc<Mesh>, CommandError> {
    if *t == pathcraft_job::IDENTITY {
        return Ok(Arc::new(mesh.clone()));
    }
    let row = |r: &[f64; 4], p: Vec3| r[0] * p.x + r[1] * p.y + r[2] * p.z + r[3];
    let vertices = mesh
        .vertices()
        .iter()
        .map(|&p| Vec3::new(row(&t[0], p), row(&t[1], p), row(&t[2], p)))
        .collect();
    let [r0, r1, r2] = t;
    let det = r0[0] * (r1[1] * r2[2] - r1[2] * r2[1]) - r0[1] * (r1[0] * r2[2] - r1[2] * r2[0])
        + r0[2] * (r1[0] * r2[1] - r1[1] * r2[0]);
    let triangles = if det < 0.0 {
        mesh.triangles()
            .iter()
            .map(|&[a, b, c]| [a, c, b])
            .collect()
    } else {
        mesh.triangles().to_vec()
    };
    Mesh::new(vertices, triangles).map(Arc::new).map_err(|e| {
        CommandError::new(
            code::IMPORT_FAILED,
            format!("the transformed part is invalid: {e}"),
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use pathcraft_geom::Vec2;
    use pathcraft_geom::Vertex;

    /// The signed volume of a closed mesh: positive when every triangle faces outwards.
    fn signed_volume(m: &Mesh) -> f64 {
        let v = m.vertices();
        m.triangles()
            .iter()
            .map(|&[a, b, c]| {
                let (p, q, r) = (v[a as usize], v[b as usize], v[c as usize]);
                p.dot(q.cross(r)) / 6.0
            })
            .sum()
    }

    /// D43: a mirrored solid keeps its volume and its outward winding.
    #[test]
    fn a_mirrored_mesh_keeps_its_triangles_facing_out() {
        let p = |x: f64, y: f64, z: f64| Vec3::new(x, y, z);
        // A tetrahedron with outward winding, deliberately not symmetric.
        let m = Mesh::new(
            vec![
                p(0.0, 0.0, 0.0),
                p(4.0, 0.0, 0.0),
                p(0.0, 3.0, 0.0),
                p(1.0, 1.0, 2.0),
            ],
            vec![[0, 2, 1], [0, 1, 3], [1, 2, 3], [0, 3, 2]],
        )
        .unwrap();
        let before = signed_volume(&m);
        assert!(before > 0.0);
        let mirror = [
            [-1.0, 0.0, 0.0, 10.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
        ];
        let out = transform(&m, &mirror).unwrap();
        assert!(
            (signed_volume(&out) - before).abs() < 1e-12,
            "{}",
            signed_volume(&out)
        );
        assert_eq!(out.vertices()[1], p(6.0, 0.0, 0.0));
        // A turn keeps the triangles as they are.
        let turn = [
            [0.0, -1.0, 0.0, 0.0],
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
        ];
        let out = transform(&m, &turn).unwrap();
        assert_eq!(out.triangles(), m.triangles());
        assert!((signed_volume(&out) - before).abs() < 1e-12);
    }

    /// D43: a mirrored drawing's arcs are the mirror images of the original arcs, so every
    /// point along them is mirrored too, and a closed loop keeps its area.
    #[test]
    fn a_mirrored_drawing_keeps_its_arcs() {
        // A D shape: a straight edge from (0, 0) to (0, 10), then a counter-clockwise half
        // circle (bulge 1) back to the start, through (-5, 5): the arc bulges towards -x.
        let d = Polyline::new(
            vec![
                Vertex::line(Vec2::new(0.0, 0.0)),
                Vertex::arc(Vec2::new(0.0, 10.0), 1.0),
            ],
            true,
        )
        .unwrap();
        let area = d.signed_area().unwrap().abs();
        let mirror = [
            [-1.0, 0.0, 0.0, 20.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 3.0],
        ];
        let (out, z) = transform_drawing(vec![d.clone()], &mirror).unwrap();
        assert_eq!(z, 3.0);
        let m = &out[0];
        assert!((m.signed_area().unwrap().abs() - area).abs() < 1e-9);
        let pts = m.linearize(1e-4, 100_000).unwrap();
        let orig = d.linearize(1e-4, 100_000).unwrap();
        // Mirrored by x -> 20 - x the arc bulges towards +x: its far point is (25, 5). Without
        // the bulge flip it would bulge back over the straight edge, to (15, 5).
        let min_x = pts.iter().map(|p| p.x).fold(f64::INFINITY, f64::min);
        let max_x = pts.iter().map(|p| p.x).fold(f64::NEG_INFINITY, f64::max);
        assert!(
            (min_x - 20.0).abs() < 1e-9 && (max_x - 25.0).abs() < 1e-3,
            "{min_x} {max_x}"
        );
        // Every point of the mirrored outline is the mirror of a point of the original.
        for q in &pts {
            let back = Vec2::new(20.0 - q.x, q.y);
            let near = orig
                .iter()
                .map(|o| (*o - back).length())
                .fold(f64::INFINITY, f64::min);
            assert!(near < 1e-3, "{q:?} has no original near {back:?}");
        }
        // A stretch stays refused.
        let stretch = [
            [-2.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
        ];
        assert!(transform_drawing(vec![d.clone()], &stretch).is_err());
        // Face down (half a turn about X) is refused by name: read along +Z it is a mirror.
        let face_down = [
            [1.0, 0.0, 0.0, 0.0],
            [0.0, -1.0, 0.0, 10.0],
            [0.0, 0.0, -1.0, 3.0],
        ];
        let e = transform_drawing(vec![d.clone()], &face_down).unwrap_err();
        assert!(e.contains("face down") && e.contains("cut mirrored"), "{e}");
        // A mirror in Z, and a scale of −1, face down without mirroring the drawing in its
        // plane: refused too, but not called a mirror.
        for lin in [[1.0, 1.0, -1.0], [-1.0, -1.0, -1.0]] {
            let t = [
                [lin[0], 0.0, 0.0, 0.0],
                [0.0, lin[1], 0.0, 0.0],
                [0.0, 0.0, lin[2], 3.0],
            ];
            let e = transform_drawing(vec![d.clone()], &t).unwrap_err();
            assert!(
                e.contains("must face up") && e.contains("drop the Z mirror"),
                "{e}"
            );
            assert!(!e.contains("cut mirrored"), "{e}");
        }
        // Tilted: refused as before.
        let tilt = [
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 0.0, -1.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
        ];
        let e = transform_drawing(vec![d], &tilt).unwrap_err();
        assert!(e.contains("cannot tilt"), "{e}");
    }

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

    /// A job under a Windows verbatim path (`\\?\D:\…`, from `canonicalize`) with a part in a
    /// subdirectory: a `/` in a verbatim path is an invalid file name there (os error 123).
    #[test]
    fn a_sibling_of_a_verbatim_path_has_no_forward_slash() {
        assert_eq!(
            sibling(Some(r"\\?\D:\w\job.json"), "parts/p.dxf"),
            r"\\?\D:\w\parts\p.dxf"
        );
        assert_eq!(
            sibling(Some(r"\\?\D:\w\job.json"), "p.dxf"),
            r"\\?\D:\w\p.dxf"
        );
        // Elsewhere the part's path is kept as written.
        assert_eq!(
            sibling(Some(r"D:\w\job.json"), "parts/p.dxf"),
            r"D:\w\parts/p.dxf"
        );
    }
}
