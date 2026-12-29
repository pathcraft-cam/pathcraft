//! ASCII DXF import: the 2D curve entities of the model space, in millimetres.
//!
//! Source: AutoCAD DXF Reference (Autodesk, public specification): the group-code/value pair
//! file structure, the HEADER variable `$INSUNITS` (group 70: 1 inches, 4 millimetres), and the
//! entities `LINE` (10/20 start, 11/21 end), `ARC` (10/20 centre, 40 radius, 50/51 start and end
//! angle in degrees, counter-clockwise), `CIRCLE` (10/20, 40), `LWPOLYLINE` (90 count, 70 flags
//! with bit 1 closed, 10/20 vertices, 42 bulge) and `POLYLINE`/`VERTEX`/`SEQEND`; group 67 = 1
//! marks paper space; extrusion 210/220/230 with the "arbitrary axis algorithm" for the object
//! coordinate system, of which the +Z and −Z cases are supported (−Z mirrors x).
//!
//! Units are never guessed (architecture §3): a file without `$INSUNITS`, or with a value other
//! than inches or millimetres, is an error, and so is one that disagrees with the part's
//! `units_in_file`.

use std::fmt;

use pathcraft_geom::Aabb2;
use pathcraft_geom::GeomError;
use pathcraft_geom::Vec2;
use pathcraft_geom::Vertex;
use pathcraft_geom::m;
use pathcraft_mesh::stl::Units;

use crate::drawing::ChainError;
use crate::drawing::Collector;
use crate::drawing::Drawing;
use crate::drawing::Warning;

/// Coordinates beyond this (mm, after unit conversion) are rejected: no machine is a kilometre
/// wide, and the bound keeps the arithmetic far from overflow.
pub const MAX_COORD: f64 = 1e6;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// Group-code/value pairs in the file.
    pub max_pairs: usize,
    /// Vertices over all curves.
    pub max_vertices: usize,
    /// Longest line, in bytes.
    pub max_line_len: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Limits {
            max_pairs: 20_000_000,
            max_vertices: 5_000_000,
            max_line_len: 4096,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum DxfError {
    /// Binary DXF (the "AutoCAD Binary DXF" sentinel) is not read; export ASCII DXF.
    Binary,
    /// The pair structure is broken at this line (1-based).
    Syntax {
        line: usize,
        message: String,
    },
    /// A number that does not parse, or is NaN or infinite.
    BadNumber {
        line: usize,
        text: String,
    },
    /// No `$INSUNITS` in the header, or `$INSUNITS` 0 (unitless).
    UnitsMissing,
    /// `$INSUNITS` names a unit other than inches (1) or millimetres (4).
    UnitsUnsupported {
        line: usize,
        value: i64,
    },
    /// The file's units disagree with the part's `units_in_file`.
    UnitsMismatch {
        line: usize,
        file: Units,
        part: Units,
    },
    /// An entity, flag or coordinate system this importer does not read.
    Unsupported {
        line: usize,
        what: String,
    },
    /// A coordinate beyond [`MAX_COORD`] mm.
    OutOfRange {
        line: usize,
    },
    /// A curve that cannot be represented (degenerate after chaining).
    Geometry {
        line: usize,
        error: GeomError,
    },
    TooLarge {
        what: &'static str,
        limit: usize,
    },
    /// The model space has no curves.
    Empty,
}

impl fmt::Display for DxfError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DxfError::Binary => write!(f, "binary DXF is not supported; export ASCII DXF"),
            DxfError::Syntax { line, message } => write!(f, "line {line}: {message}"),
            DxfError::BadNumber { line, text } => {
                write!(f, "line {line}: `{text}` is not a finite number")
            }
            DxfError::UnitsMissing => write!(
                f,
                "the file does not state its units ($INSUNITS missing or 0); set inches or millimetres in the CAD program and export again"
            ),
            DxfError::UnitsUnsupported { line, value } => write!(
                f,
                "line {line}: $INSUNITS {value} is not inches (1) or millimetres (4)"
            ),
            DxfError::UnitsMismatch { line, file, part } => write!(
                f,
                "line {line}: the file is in {} but the part's units_in_file is {}",
                file.name(),
                part.name()
            ),
            DxfError::Unsupported { line, what } => {
                write!(f, "line {line}: {what} is not supported")
            }
            DxfError::OutOfRange { line } => {
                write!(f, "line {line}: a coordinate beyond {MAX_COORD} mm")
            }
            DxfError::Geometry { line, error } => write!(f, "line {line}: {error}"),
            DxfError::TooLarge { what, limit } => write!(f, "more than {limit} {what}"),
            DxfError::Empty => write!(
                f,
                "the model space has no lines, arcs, circles or polylines"
            ),
        }
    }
}

impl std::error::Error for DxfError {}

/// What an import found; the engine turns it into diagnostics, including the bounding box.
#[derive(Debug, Clone, PartialEq)]
pub struct DxfReport {
    pub units_in_file: Units,
    /// Curve entities read from the model space.
    pub entities: usize,
    pub warnings: Vec<Warning>,
}

impl fmt::Display for DxfReport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "DXF (units in file: {}): {} curve entities",
            self.units_in_file.name(),
            self.entities
        )
    }
}

/// A group code, its value and the line of the value (1-based).
#[derive(Debug, Clone, Copy)]
struct Pair<'a> {
    code: i32,
    value: &'a str,
    line: usize,
}

fn pairs<'a>(text: &'a str, limits: &Limits) -> Result<Vec<Pair<'a>>, DxfError> {
    let mut lines = text.split('\n').map(|l| l.strip_suffix('\r').unwrap_or(l));
    let mut out = Vec::new();
    let mut n = 0usize;
    while let Some(code_text) = lines.next() {
        n = n.saturating_add(1);
        let code_line = n;
        if code_text.len() > limits.max_line_len {
            return Err(DxfError::TooLarge {
                what: "bytes in a line",
                limit: limits.max_line_len,
            });
        }
        if code_text.trim().is_empty() && lines.clone().all(|l| l.trim().is_empty()) {
            break; // trailing blank lines
        }
        let code: i32 = code_text.trim().parse().map_err(|_| DxfError::Syntax {
            line: code_line,
            message: format!("expected a group code, found `{}`", truncate(code_text)),
        })?;
        let Some(value) = lines.next() else {
            return Err(DxfError::Syntax {
                line: code_line,
                message: format!("group code {code} has no value"),
            });
        };
        n = n.saturating_add(1);
        if value.len() > limits.max_line_len {
            return Err(DxfError::TooLarge {
                what: "bytes in a line",
                limit: limits.max_line_len,
            });
        }
        if out.len() >= limits.max_pairs {
            return Err(DxfError::TooLarge {
                what: "group code pairs",
                limit: limits.max_pairs,
            });
        }
        out.push(Pair {
            code,
            value,
            line: n,
        });
        if code == 0 && value.trim() == "EOF" {
            break;
        }
    }
    Ok(out)
}

fn truncate(s: &str) -> String {
    s.chars().take(40).collect()
}

fn num(p: &Pair) -> Result<f64, DxfError> {
    let t = p.value.trim();
    match t.parse::<f64>() {
        Ok(x) if x.is_finite() => Ok(x),
        _ => Err(DxfError::BadNumber {
            line: p.line,
            text: truncate(t),
        }),
    }
}

fn int(p: &Pair) -> Result<i64, DxfError> {
    let t = p.value.trim();
    t.parse::<i64>().map_err(|_| DxfError::BadNumber {
        line: p.line,
        text: truncate(t),
    })
}

/// One entity: its type, the line of the type name, and its group pairs.
struct Entity<'a> {
    kind: &'a str,
    line: usize,
    groups: &'a [Pair<'a>],
}

impl Entity<'_> {
    fn get(&self, code: i32) -> Option<&Pair<'_>> {
        self.groups.iter().find(|p| p.code == code)
    }

    fn num(&self, code: i32) -> Result<Option<f64>, DxfError> {
        self.get(code).map(num).transpose()
    }

    fn req(&self, code: i32) -> Result<f64, DxfError> {
        self.num(code)?.ok_or_else(|| DxfError::Syntax {
            line: self.line,
            message: format!("{} without group code {code}", self.kind),
        })
    }

    fn flags(&self) -> Result<i64, DxfError> {
        Ok(self.get(70).map(int).transpose()?.unwrap_or(0))
    }

    fn paper_space(&self) -> Result<bool, DxfError> {
        Ok(self.get(67).map(int).transpose()? == Some(1))
    }

    /// Whether the object coordinate system mirrors x (extrusion −Z); errors for tilted ones.
    fn mirrored(&self) -> Result<bool, DxfError> {
        let x = self.num(210)?.unwrap_or(0.0);
        let y = self.num(220)?.unwrap_or(0.0);
        let z = self.num(230)?.unwrap_or(1.0);
        let len = (x * x + y * y + z * z).sqrt();
        // Components are finite, so len is not NaN; huge ones overflow to infinity.
        if len <= 0.0 || !len.is_finite() {
            return Err(DxfError::Syntax {
                line: self.line,
                message: "zero extrusion direction".to_owned(),
            });
        }
        let (x, y, z) = (x / len, y / len, z / len);
        if x.abs() < 1e-9 && y.abs() < 1e-9 {
            Ok(z < 0.0)
        } else {
            Err(DxfError::Unsupported {
                line: self.line,
                what: format!("{} in a tilted plane (extrusion {x}, {y}, {z})", self.kind),
            })
        }
    }

    /// Z values (elevation, 30/31) other than 0; they are ignored with a warning.
    fn has_z(&self) -> Result<bool, DxfError> {
        for code in [30, 31, 38] {
            if self.num(code)?.is_some_and(|z| z != 0.0) {
                return Ok(true);
            }
        }
        Ok(false)
    }
}

/// Entities that carry no machinable geometry; they are skipped with a warning.
const ANNOTATIONS: &[&str] = &[
    "TEXT",
    "MTEXT",
    "DIMENSION",
    "LEADER",
    "MLEADER",
    "MULTILEADER",
    "HATCH",
    "POINT",
    "VIEWPORT",
    "ATTDEF",
    "ATTRIB",
    "TOLERANCE",
    "IMAGE",
    "WIPEOUT",
    "XLINE",
    "RAY",
];

struct Reader {
    scale: f64,
    c: Collector,
    z_ignored: usize,
    paper: usize,
    skipped: std::collections::BTreeMap<String, (usize, usize)>,
}

impl Reader {
    fn point(&self, x: f64, y: f64, line: usize, mirror: bool) -> Result<Vec2, DxfError> {
        let p = Vec2::new(if mirror { -x } else { x }, y) * self.scale;
        if !(p.x.abs() <= MAX_COORD && p.y.abs() <= MAX_COORD) {
            return Err(DxfError::OutOfRange { line });
        }
        Ok(p)
    }

    fn count(&mut self, n: usize) -> Result<(), DxfError> {
        self.c.count(n).map_err(|limit| DxfError::TooLarge {
            what: "vertices",
            limit,
        })
    }

    /// A mirrored object plane reverses the turning direction of every arc.
    fn push(&mut self, mut vertices: Vec<Vertex>, closed: bool, line: usize, mirror: bool) {
        if mirror {
            for v in &mut vertices {
                v.bulge = -v.bulge;
            }
        }
        self.c.push(vertices, closed, line);
    }

    fn entity(&mut self, e: &Entity, polyline_vertices: &[Entity]) -> Result<(), DxfError> {
        if e.paper_space()? {
            self.paper += 1;
            return Ok(());
        }
        let kind = e.kind;
        if matches!(kind, "LINE" | "ARC" | "CIRCLE" | "LWPOLYLINE" | "POLYLINE") && e.has_z()? {
            self.z_ignored += 1;
        }
        match kind {
            "LINE" => {
                self.count(2)?;
                // LINE coordinates are in the world system, not an object system.
                let a = self.point(e.req(10)?, e.req(20)?, e.line, false)?;
                let b = self.point(e.req(11)?, e.req(21)?, e.line, false)?;
                self.push(vec![Vertex::line(a), Vertex::line(b)], false, e.line, false);
            }
            "CIRCLE" => {
                self.count(2)?;
                let mirror = e.mirrored()?;
                let (cx, cy, r) = (e.req(10)?, e.req(20)?, e.req(40)?);
                if r <= 0.0 {
                    return Err(bad_radius(e));
                }
                let a = self.point(cx + r, cy, e.line, mirror)?;
                let b = self.point(cx - r, cy, e.line, mirror)?;
                self.push(
                    vec![Vertex::arc(a, 1.0), Vertex::arc(b, 1.0)],
                    true,
                    e.line,
                    mirror,
                );
            }
            "ARC" => {
                let mirror = e.mirrored()?;
                let (cx, cy, r) = (e.req(10)?, e.req(20)?, e.req(40)?);
                let (s, t) = (e.req(50)?, e.req(51)?);
                if r <= 0.0 {
                    return Err(bad_radius(e));
                }
                let sweep = (t - s).rem_euclid(360.0);
                // One segment per at most half a turn keeps the bulge at or below 1.
                let n = if sweep > 180.0 { 2 } else { 1 };
                self.count(n + 1)?;
                let step = sweep / n as f64;
                let (bs, bc) = m::sin_cos_deg(step / 4.0);
                let bulge = bs / bc;
                let mut vs = Vec::with_capacity(n + 1);
                for k in 0..=n {
                    let (sn, cs) = m::sin_cos_deg(s + step * k as f64);
                    let p = self.point(cx + r * cs, cy + r * sn, e.line, mirror)?;
                    vs.push(Vertex::arc(p, if k < n { bulge } else { 0.0 }));
                }
                self.push(vs, false, e.line, mirror);
            }
            "LWPOLYLINE" => {
                let mirror = e.mirrored()?;
                let flags = e.flags()?;
                self.width_warning(e, &[40, 41, 43])?;
                let mut vs: Vec<Vertex> = Vec::new();
                let mut pending_x: Option<f64> = None;
                for p in e.groups {
                    match p.code {
                        10 => pending_x = Some(num(p)?),
                        20 => {
                            let Some(x) = pending_x.take() else {
                                return Err(DxfError::Syntax {
                                    line: p.line,
                                    message: "LWPOLYLINE y without x".to_owned(),
                                });
                            };
                            self.count(1)?;
                            vs.push(Vertex::line(self.point(x, num(p)?, p.line, mirror)?));
                        }
                        42 => {
                            let Some(last) = vs.last_mut() else {
                                return Err(DxfError::Syntax {
                                    line: p.line,
                                    message: "LWPOLYLINE bulge before a vertex".to_owned(),
                                });
                            };
                            last.bulge = num(p)?;
                        }
                        _ => {}
                    }
                }
                self.push(vs, flags & 1 != 0, e.line, mirror);
            }
            "POLYLINE" => {
                let flags = e.flags()?;
                if flags & (2 | 4 | 8 | 16 | 64) != 0 {
                    return Err(DxfError::Unsupported {
                        line: e.line,
                        what: format!(
                            "POLYLINE with flags {flags} (curve-fit, spline-fit, 3D, mesh or polyface)"
                        ),
                    });
                }
                let mirror = e.mirrored()?;
                self.width_warning(e, &[40, 41])?;
                let mut vs = Vec::with_capacity(polyline_vertices.len());
                for v in polyline_vertices {
                    if v.flags()? & (1 | 8 | 16 | 32 | 64 | 128) != 0 {
                        return Err(DxfError::Unsupported {
                            line: v.line,
                            what: "VERTEX of a fitted, 3D or mesh polyline".to_owned(),
                        });
                    }
                    self.count(1)?;
                    let p = self.point(v.req(10)?, v.req(20)?, v.line, mirror)?;
                    vs.push(Vertex::arc(p, v.num(42)?.unwrap_or(0.0)));
                }
                self.push(vs, flags & 1 != 0, e.line, mirror);
            }
            _ if ANNOTATIONS.contains(&kind) => {
                let entry = self.skipped.entry(kind.to_owned()).or_insert((0, e.line));
                entry.0 += 1;
            }
            _ => {
                return Err(DxfError::Unsupported {
                    line: e.line,
                    what: format!("the entity {kind}"),
                });
            }
        }
        Ok(())
    }

    fn width_warning(&mut self, e: &Entity, codes: &[i32]) -> Result<(), DxfError> {
        for &c in codes {
            if e.num(c)?.is_some_and(|w| w != 0.0) {
                self.c.warnings.push(Warning {
                    line: Some(e.line),
                    message: format!("{} width ignored; its centre line is used", e.kind),
                });
                break;
            }
        }
        Ok(())
    }
}

fn bad_radius(e: &Entity) -> DxfError {
    DxfError::Syntax {
        line: e.line,
        message: format!("{} with a radius that is not positive", e.kind),
    }
}

/// Splits the pairs of the ENTITIES section into entities.
fn entities<'a>(pairs: &'a [Pair<'a>]) -> Vec<Entity<'a>> {
    let mut out = Vec::new();
    let mut i = 0;
    while let Some(p) = pairs.get(i) {
        if p.code != 0 {
            i += 1;
            continue;
        }
        let start = i + 1;
        let mut end = start;
        while pairs.get(end).is_some_and(|q| q.code != 0) {
            end += 1;
        }
        out.push(Entity {
            kind: p.value.trim(),
            line: p.line,
            groups: pairs.get(start..end).unwrap_or(&[]),
        });
        i = end;
    }
    out
}

/// Reads an ASCII DXF file. `units_in_file` is what the job states; the file must agree.
pub fn read(
    bytes: &[u8],
    units_in_file: Units,
    limits: Limits,
) -> Result<(Drawing, DxfReport), DxfError> {
    if bytes.starts_with(b"AutoCAD Binary DXF") {
        return Err(DxfError::Binary);
    }
    // Old files use code pages; only ASCII matters for the groups read here.
    let text = String::from_utf8_lossy(bytes);
    let pairs = pairs(&text, &limits)?;

    // Sections: (name, pairs inside).
    let mut sections: Vec<(&str, &[Pair])> = Vec::new();
    let mut i = 0;
    while let Some(p) = pairs.get(i) {
        if p.code == 0 && p.value.trim() == "SECTION" {
            let name = pairs
                .get(i + 1)
                .filter(|q| q.code == 2)
                .map(|q| q.value.trim())
                .ok_or_else(|| DxfError::Syntax {
                    line: p.line,
                    message: "SECTION without a name (group 2)".to_owned(),
                })?;
            let start = i + 2;
            let mut end = start;
            while pairs
                .get(end)
                .is_some_and(|q| !(q.code == 0 && q.value.trim() == "ENDSEC"))
            {
                end += 1;
            }
            if pairs.get(end).is_none() {
                return Err(DxfError::Syntax {
                    line: p.line,
                    message: format!("section {name} has no ENDSEC"),
                });
            }
            sections.push((name, pairs.get(start..end).unwrap_or(&[])));
            i = end + 1;
        } else {
            i += 1;
        }
    }

    let mut units: Option<(Units, usize)> = None;
    // The drawing extents (M2m.13), in the file's units: `$EXTMIN` and `$EXTMAX`, each a
    // point of groups 10, 20 (and 30).
    let (mut ext_min, mut ext_max): (Option<Vec2>, Option<Vec2>) = (None, None);
    for (name, body) in &sections {
        if *name != "HEADER" {
            continue;
        }
        let mut j = 0;
        while let Some(p) = body.get(j) {
            if p.code == 9 && matches!(p.value.trim(), "$EXTMIN" | "$EXTMAX") {
                let (mut x, mut y) = (None, None);
                for q in body.iter().skip(j + 1).take_while(|q| q.code != 9) {
                    match q.code {
                        // A value that is no number names no page; the curves never
                        // depend on it.
                        10 => x = num(q).ok(),
                        20 => y = num(q).ok(),
                        _ => {}
                    }
                }
                let at = x.zip(y).map(|(x, y)| Vec2::new(x, y));
                if p.value.trim() == "$EXTMIN" {
                    ext_min = at;
                } else {
                    ext_max = at;
                }
            }
            if p.code == 9 && p.value.trim() == "$INSUNITS" {
                let v =
                    body.get(j + 1)
                        .filter(|q| q.code == 70)
                        .ok_or_else(|| DxfError::Syntax {
                            line: p.line,
                            message: "$INSUNITS without a value (group 70)".to_owned(),
                        })?;
                units = match int(v)? {
                    0 => None,
                    1 => Some((Units::Inches, v.line)),
                    4 => Some((Units::Millimetres, v.line)),
                    value => {
                        return Err(DxfError::UnitsUnsupported {
                            line: v.line,
                            value,
                        });
                    }
                };
            }
            j += 1;
        }
    }
    let Some((file_units, units_line)) = units else {
        return Err(DxfError::UnitsMissing);
    };
    if file_units != units_in_file {
        return Err(DxfError::UnitsMismatch {
            line: units_line,
            file: file_units,
            part: units_in_file,
        });
    }

    let mut r = Reader {
        scale: file_units.to_mm(),
        c: Collector::new(limits.max_vertices),
        z_ignored: 0,
        paper: 0,
        skipped: std::collections::BTreeMap::new(),
    };
    for (name, body) in &sections {
        if *name != "ENTITIES" {
            continue;
        }
        let ents = entities(body);
        let mut k = 0;
        while let Some(e) = ents.get(k) {
            k += 1;
            if e.kind == "POLYLINE" {
                let first = k;
                while ents.get(k).is_some_and(|v| v.kind == "VERTEX") {
                    k += 1;
                }
                if ents.get(k).is_some_and(|v| v.kind == "SEQEND") {
                    k += 1;
                } else {
                    return Err(DxfError::Syntax {
                        line: e.line,
                        message: "POLYLINE without SEQEND".to_owned(),
                    });
                }
                r.entity(e, ents.get(first..k.saturating_sub(1)).unwrap_or(&[]))?;
            } else if e.kind == "VERTEX" || e.kind == "SEQEND" {
                return Err(DxfError::Syntax {
                    line: e.line,
                    message: format!("{} outside a POLYLINE", e.kind),
                });
            } else {
                r.entity(e, &[])?;
            }
        }
    }

    let mut extra = Vec::new();
    for (kind, (count, line)) in &r.skipped {
        extra.push(Warning {
            line: Some(*line),
            message: format!(
                "{count} {kind} entities carry no machinable geometry and are ignored"
            ),
        });
    }
    if r.paper > 0 {
        extra.push(Warning {
            line: None,
            message: format!("{} paper-space entities are ignored", r.paper),
        });
    }
    if r.z_ignored > 0 {
        extra.push(Warning {
            line: None,
            message: format!(
                "{} entities have a Z coordinate or elevation other than 0; it is ignored (depths come from the operation)",
                r.z_ignored
            ),
        });
    }
    if r.c.curves == 0 {
        return Err(DxfError::Empty);
    }
    let entities = r.c.curves;
    r.c.warnings.extend(extra);
    let (mut drawing, warnings) =
        r.c.finish()
            .map_err(|ChainError { line, error }| DxfError::Geometry { line, error })?;
    // Extents that are not a box with area (a program writes ±1e20 for an empty drawing) name
    // no page.
    drawing.page = ext_min.zip(ext_max).and_then(|(lo, hi)| {
        let k = file_units.to_mm();
        let (lo, hi) = (lo * k, hi * k);
        let ok = |v: f64| v.is_finite() && v.abs() <= MAX_COORD;
        (ok(lo.x) && ok(lo.y) && ok(hi.x) && ok(hi.y) && hi.x > lo.x && hi.y > lo.y)
            .then_some(Aabb2 { min: lo, max: hi })
    });
    Ok((
        drawing,
        DxfReport {
            units_in_file: file_units,
            entities,
            warnings,
        },
    ))
}
