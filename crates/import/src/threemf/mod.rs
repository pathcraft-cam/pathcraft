//! 3MF import: the build of a 3MF package as one closed triangle mesh in millimetres.
//!
//! Source: 3MF Consortium, "3MF Core Specification" version 1.4.0: §1.1 (the ZIP package,
//! stored and Deflate entries, Zip64), §2.1.1 (the StartPart relationship to the 3D Model part),
//! §2.3.1 (`requiredextensions`), §2.3.2 (UTF-8, no DTDs), §2.3.3.1 (content from unsupported
//! namespaces is ignored), §3.3 (row-vector 3D matrices; a negative determinant must not turn
//! the volume inside out), §3.4 (`model`, `unit`), §3.4.2 (resources, unique IDs), §3.4.3 (build
//! items), chapter 4 (objects and their types), §4.1 (mesh rules: manifold edges, consistent
//! orientation), §4.1.3–4.1.4 (vertices, triangles with distinct indices), §4.2 (components),
//! chapter 5 (base materials), Appendix C (content type, relationship type, namespaces).
//! ECMA-376 Part 2, Open Packaging Conventions (5th ed., 2021): §9.1.1 part names (compared
//! ignoring ASCII case), §9.1.2 content types (`[Content_Types].xml`: overrides before defaults
//! by extension), §9.3 relationships (`_rels/.rels`). Extension namespaces from the 3MF
//! Materials and Properties, Production, Beam Lattice and Slice extension specifications. The
//! ZIP container is read by [`zip`].
//!
//! What is read: the model part the package's StartPart relationship names; its `object`s of
//! type `model` with a `mesh` or `components`; every build `item`, each placed by its transform
//! (and its components' transforms), converted from the model's `unit` to mm. Each mesh must be
//! closed, edge-manifold and consistently oriented (§4.1), else the import fails. Placed meshes
//! keep their own vertices, so meshes that touch do not merge into non-manifold edges.
//!
//! What is not: materials and colours are ignored with an info (they do not change the shape);
//! support objects are left out with a warning; beam lattices, slice stacks, objects in other
//! model parts (production extension `path`), surface objects and any extension the file
//! requires but PathCraft does not read are errors. The unit's family must agree with the
//! part's `units_in_file` (metric with millimetres, inch and foot with inches), as for SVG.

mod model;
mod zip;

use crate::dxf::MAX_COORD;
use pathcraft_geom::Aabb3;
use pathcraft_geom::Vec3;
use pathcraft_mesh::Mesh;
use pathcraft_mesh::MeshError;
use pathcraft_mesh::stl::Units;
use std::fmt;

pub use zip::ZipError;

const CONTENT_TYPES_NS: &str = "http://schemas.openxmlformats.org/package/2006/content-types";
const RELATIONSHIPS_NS: &str = "http://schemas.openxmlformats.org/package/2006/relationships";
const START_PART: &str = "http://schemas.microsoft.com/3dmanufacturing/2013/01/3dmodel";
const MODEL_CONTENT_TYPE: &str = "application/vnd.ms-package.3dmanufacturing-3dmodel+xml";

/// Caps on input-sized work (AGENTS.md rule 3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// Entries in the ZIP directory.
    pub max_entries: usize,
    /// Uncompressed size of one entry read (the model part above all).
    pub max_entry_bytes: u64,
    /// Uncompressed size of all entries read.
    pub max_total_bytes: u64,
    /// Uncompressed over compressed size, for entries over 1 MiB (zip bombs).
    pub max_ratio: u64,
    /// XML nodes of one part (the parser builds a tree of them).
    pub max_nodes: u32,
    /// XML element nesting, checked before the parser runs (our own bound on hostile input; the
    /// parser itself no longer recurses per level since roxmltree 0.21.2).
    pub max_xml_depth: usize,
    /// Vertices read, and vertices of the result.
    pub max_vertices: usize,
    /// Triangles read, and triangles of the result.
    pub max_triangles: usize,
    /// Objects placed inside objects through components.
    pub max_component_depth: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Limits {
            max_entries: 10_000,
            max_entry_bytes: 512 << 20,
            max_total_bytes: 1 << 30,
            max_ratio: 256,
            max_nodes: 50_000_000,
            max_xml_depth: 32,
            max_vertices: 10_000_000,
            max_triangles: 10_000_000,
            max_component_depth: 32,
        }
    }
}

/// The `unit` of a 3MF model (§3.4).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unit {
    Micron,
    Millimeter,
    Centimeter,
    Inch,
    Foot,
    Meter,
}

impl Unit {
    pub fn parse(s: &str) -> Option<Unit> {
        Some(match s {
            "micron" => Unit::Micron,
            "millimeter" => Unit::Millimeter,
            "centimeter" => Unit::Centimeter,
            "inch" => Unit::Inch,
            "foot" => Unit::Foot,
            "meter" => Unit::Meter,
            _ => return None,
        })
    }

    pub fn name(self) -> &'static str {
        match self {
            Unit::Micron => "micron",
            Unit::Millimeter => "millimeter",
            Unit::Centimeter => "centimeter",
            Unit::Inch => "inch",
            Unit::Foot => "foot",
            Unit::Meter => "meter",
        }
    }

    pub fn to_mm(self) -> f64 {
        match self {
            Unit::Micron => 0.001,
            Unit::Millimeter => 1.0,
            Unit::Centimeter => 10.0,
            Unit::Inch => 25.4,
            Unit::Foot => 304.8,
            Unit::Meter => 1000.0,
        }
    }

    /// The `units_in_file` this unit agrees with: metric units with millimetres, inch and foot
    /// with inches.
    pub fn family(self) -> Units {
        match self {
            Unit::Micron | Unit::Millimeter | Unit::Centimeter | Unit::Meter => Units::Millimetres,
            Unit::Inch | Unit::Foot => Units::Inches,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    /// Content that does not change the shape, ignored.
    Info,
    /// Something the user should look at: content left out of the part, a doubtful shape.
    Warning,
}

/// Something the import ignored or noticed; the engine turns it into a diagnostic.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Note {
    pub level: Level,
    /// The line in the model part, where there is one.
    pub line: Option<usize>,
    pub message: String,
}

/// What an import found; the engine turns it into diagnostics, including the bounding box.
#[derive(Debug, Clone, PartialEq)]
pub struct ImportReport {
    pub unit: Unit,
    /// The model part read (its ZIP entry name).
    pub model_part: String,
    pub build_items: usize,
    /// Meshes placed in the result (an object used twice counts twice).
    pub meshes: usize,
    pub triangles: usize,
    pub vertices: usize,
    /// In millimetres, after unit conversion and every transform.
    pub bbox: Aabb3,
    pub notes: Vec<Note>,
}

impl fmt::Display for ImportReport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let s = self.bbox.size();
        let plural =
            |n: usize, one: &str, many: &str| format!("{n} {}", if n == 1 { one } else { many });
        write!(
            f,
            "3MF (units in file: {}): {}, {} placed, {} triangles, {} vertices; bounding box {} to {} mm, size {} x {} x {} mm",
            self.unit.name(),
            plural(self.build_items, "build item", "build items"),
            plural(self.meshes, "mesh", "meshes"),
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

#[derive(Debug, Clone, PartialEq)]
pub enum ThreeMfError {
    Zip(ZipError),
    /// A part the package must hold is not in it.
    MissingPart {
        name: String,
    },
    /// The package structure (content types, relationships) is wrong.
    Package {
        message: String,
    },
    /// A part is not UTF-8, not well-formed XML, or has a DTD.
    Xml {
        part: String,
        line: usize,
        message: String,
    },
    /// XML elements nested deeper than the limit.
    TooDeep {
        part: String,
        line: usize,
        limit: usize,
    },
    /// The model breaks a rule of the 3MF core specification.
    Model {
        line: usize,
        message: String,
    },
    /// Something PathCraft does not read (an extension, an object type).
    Unsupported {
        line: usize,
        what: String,
    },
    UnitsMismatch {
        file: Unit,
        part: Units,
    },
    TooLarge {
        what: &'static str,
        limit: usize,
    },
    /// An object that contains itself through its components.
    Cycle {
        object: u32,
        line: usize,
    },
    ComponentsTooDeep {
        object: u32,
        line: usize,
        limit: usize,
    },
    /// An edge of a mesh object not shared by exactly two of its triangles (§4.1).
    NotClosed {
        object: u32,
        line: usize,
        triangle: usize,
        a: Vec3,
        b: Vec3,
        uses: usize,
    },
    /// Two triangles share an edge in the same direction: their normals disagree (§4.1).
    Orientation {
        object: u32,
        line: usize,
        triangle: usize,
        a: Vec3,
        b: Vec3,
    },
    /// A placed vertex beyond [`MAX_COORD`] mm.
    OutOfRange {
        object: u32,
    },
    /// The build places no mesh of type `model`.
    NoPart,
    Mesh(MeshError),
}

impl fmt::Display for ThreeMfError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ThreeMfError::Zip(e) => write!(f, "{e}"),
            ThreeMfError::MissingPart { name } => {
                write!(f, "the 3MF package has no `{name}`")
            }
            ThreeMfError::Package { message } => write!(f, "{message}"),
            ThreeMfError::Xml {
                part,
                line,
                message,
            } => write!(f, "{part}, line {line}: {message}"),
            ThreeMfError::TooDeep { part, line, limit } => {
                write!(
                    f,
                    "{part}, line {line}: elements nested deeper than {limit}"
                )
            }
            ThreeMfError::Model { line, message } => write!(f, "line {line}: {message}"),
            ThreeMfError::Unsupported { line, what } => {
                write!(f, "line {line}: {what} is not supported")
            }
            ThreeMfError::UnitsMismatch { file, part } => write!(
                f,
                "the model's unit is {} but the part's units_in_file is {}",
                file.name(),
                part.name()
            ),
            ThreeMfError::TooLarge { what, limit } => {
                write!(f, "more than {limit} {what}; the import limit is {limit}")
            }
            ThreeMfError::Cycle { object, line } => write!(
                f,
                "line {line}: object {object} contains itself through its components"
            ),
            ThreeMfError::ComponentsTooDeep {
                object,
                line,
                limit,
            } => write!(
                f,
                "line {line}: object {object} nests components deeper than {limit} levels"
            ),
            ThreeMfError::NotClosed {
                object,
                line,
                triangle,
                a,
                b,
                uses,
            } => write!(
                f,
                "line {line}: the mesh of object {object} is not closed: edge {a} to {b} of triangle {triangle} is used by {uses} triangle(s), not 2"
            ),
            ThreeMfError::Orientation {
                object,
                line,
                triangle,
                a,
                b,
            } => write!(
                f,
                "line {line}: the mesh of object {object} is not consistently oriented: triangle {triangle} and another run along edge {a} to {b} in the same direction"
            ),
            ThreeMfError::OutOfRange { object } => write!(
                f,
                "a placed vertex of object {object} lies beyond {MAX_COORD} mm"
            ),
            ThreeMfError::NoPart => write!(
                f,
                "the build places no object of type `model`, so there is no part"
            ),
            ThreeMfError::Mesh(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for ThreeMfError {}

impl From<ZipError> for ThreeMfError {
    fn from(e: ZipError) -> Self {
        ThreeMfError::Zip(e)
    }
}

/// Reads a 3MF package. `units_in_file` is what the job states; the model's unit must be of
/// the same family (see the module notes).
pub fn read(
    bytes: &[u8],
    units_in_file: Units,
    limits: Limits,
) -> Result<(Mesh, ImportReport), ThreeMfError> {
    let mut zip = zip::Archive::open(
        bytes,
        zip::ZipLimits {
            max_entries: limits.max_entries,
            max_entry_bytes: limits.max_entry_bytes,
            max_total_bytes: limits.max_total_bytes,
            max_ratio: limits.max_ratio,
        },
    )?;
    let types = read_part(&mut zip, "[Content_Types].xml")?;
    let types = ContentTypes::parse(&types, &limits)?;
    let rels = read_part(&mut zip, "_rels/.rels")?;
    let model_part = start_part(&rels, &limits)?;
    let content_type = types.of(&model_part);
    if !content_type.is_some_and(|t| t.eq_ignore_ascii_case(MODEL_CONTENT_TYPE)) {
        return Err(ThreeMfError::Package {
            message: format!(
                "the 3D model part `/{model_part}` has content type `{}`, not `{MODEL_CONTENT_TYPE}`",
                content_type.unwrap_or("(none)")
            ),
        });
    }
    // The entry's own spelling, for messages.
    let model_part = zip.find(&model_part).map_or(model_part, |e| e.name.clone());
    let xml = read_part(&mut zip, &model_part)?;
    let doc_text = utf8(&xml, &model_part)?;
    let doc = parse_xml(doc_text, &model_part, &limits)?;
    let parsed = model::parse(&doc, &limits)?;
    if parsed.unit.family() != units_in_file {
        return Err(ThreeMfError::UnitsMismatch {
            file: parsed.unit,
            part: units_in_file,
        });
    }
    // Other model parts are only reachable through the production extension's `path`, which
    // `model::parse` refuses; say so if the package has some, so nothing is dropped unseen.
    let mut notes = parsed.notes.clone();
    let others = zip
        .entries()
        .iter()
        .filter(|e| {
            e.name.to_ascii_lowercase().ends_with(".model")
                && !e.name.eq_ignore_ascii_case(&model_part)
        })
        .count();
    if others > 0 {
        notes.push(Note {
            level: Level::Info,
            line: None,
            message: format!(
                "{others} other model part(s) in the package are not referenced by the build and were not read"
            ),
        });
    }
    let built = model::build(&parsed, &limits)?;
    notes.extend(built.notes);
    let mesh = built.mesh;
    let report = ImportReport {
        unit: parsed.unit,
        model_part,
        build_items: parsed.build.len(),
        meshes: built.meshes,
        triangles: mesh.triangle_count(),
        vertices: mesh.vertices().len(),
        bbox: mesh.bbox(),
        notes,
    };
    Ok((mesh, report))
}

fn read_part(zip: &mut zip::Archive<'_>, name: &str) -> Result<Vec<u8>, ThreeMfError> {
    let entry = zip
        .find(name)
        .cloned()
        .ok_or_else(|| ThreeMfError::MissingPart {
            name: name.to_owned(),
        })?;
    Ok(zip.read(&entry)?)
}

fn utf8<'a>(bytes: &'a [u8], part: &str) -> Result<&'a str, ThreeMfError> {
    let text = std::str::from_utf8(bytes).map_err(|e| ThreeMfError::Xml {
        part: part.to_owned(),
        line: bytes
            .get(..e.valid_up_to())
            .map_or(1, |b| b.iter().filter(|&&c| c == b'\n').count() + 1),
        message: "the part is not UTF-8".to_owned(),
    })?;
    // A byte-order mark is allowed before the XML declaration.
    Ok(text.strip_prefix('\u{feff}').unwrap_or(text))
}

/// Parses XML without DTDs, after a linear scan rejects deep nesting.
fn parse_xml<'a>(
    text: &'a str,
    part: &str,
    limits: &Limits,
) -> Result<roxmltree::Document<'a>, ThreeMfError> {
    if let Some(line) = crate::svg::too_deep(text.as_bytes(), limits.max_xml_depth) {
        return Err(ThreeMfError::TooDeep {
            part: part.to_owned(),
            line,
            limit: limits.max_xml_depth,
        });
    }
    let opts = roxmltree::ParsingOptions {
        allow_dtd: false,
        nodes_limit: limits.max_nodes,
        ..roxmltree::ParsingOptions::default()
    };
    roxmltree::Document::parse_with_options(text, opts).map_err(|e| ThreeMfError::Xml {
        part: part.to_owned(),
        line: e.pos().row as usize,
        message: e.to_string(),
    })
}

/// `[Content_Types].xml`: content types by part name, then by extension.
struct ContentTypes {
    defaults: Vec<(String, String)>,
    overrides: Vec<(String, String)>,
}

impl ContentTypes {
    fn parse(bytes: &[u8], limits: &Limits) -> Result<Self, ThreeMfError> {
        const PART: &str = "[Content_Types].xml";
        let doc = parse_xml(utf8(bytes, PART)?, PART, limits)?;
        let root = doc.root_element();
        if root.tag_name().name() != "Types"
            || root.tag_name().namespace() != Some(CONTENT_TYPES_NS)
        {
            return Err(ThreeMfError::Package {
                message: format!("{PART} is not an OPC content types part (root <Types>)"),
            });
        }
        let mut ct = ContentTypes {
            defaults: Vec::new(),
            overrides: Vec::new(),
        };
        for n in root.children().filter(|n| n.is_element()) {
            let content = n.attribute("ContentType").unwrap_or_default().trim();
            match n.tag_name().name() {
                "Default" => {
                    if let Some(ext) = n.attribute("Extension") {
                        ct.defaults
                            .push((ext.trim().to_ascii_lowercase(), content.to_owned()));
                    }
                }
                "Override" => {
                    if let Some(name) = n.attribute("PartName") {
                        ct.overrides
                            .push((part_name(name.trim()), content.to_owned()));
                    }
                }
                _ => {}
            }
        }
        Ok(ct)
    }

    /// The content type of a part (a ZIP entry name, without the leading `/`).
    fn of(&self, part: &str) -> Option<&str> {
        let lower = part.to_ascii_lowercase();
        if let Some((_, t)) = self.overrides.iter().find(|(p, _)| *p == lower) {
            return Some(t);
        }
        let ext = lower.rsplit_once('.').map(|(_, e)| e)?;
        self.defaults
            .iter()
            .find(|(e, _)| e == ext)
            .map(|(_, t)| t.as_str())
    }
}

/// An OPC part name as a lower-case ZIP entry name: percent escapes decoded, leading `/` off.
fn part_name(uri: &str) -> String {
    let decoded = percent_decode(uri);
    decoded.trim_start_matches('/').to_ascii_lowercase()
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while let Some(&c) = b.get(i) {
        let hex = |k: usize| {
            b.get(k)
                .and_then(|&h| char::from(h).to_digit(16))
                .map(|d| d as u8)
        };
        match (c, hex(i + 1), hex(i + 2)) {
            (b'%', Some(h), Some(l)) => {
                out.push(h * 16 + l);
                i += 3;
            }
            _ => {
                out.push(c);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The ZIP entry name of the 3D model part, from the package's StartPart relationship.
fn start_part(bytes: &[u8], limits: &Limits) -> Result<String, ThreeMfError> {
    const PART: &str = "_rels/.rels";
    let doc = parse_xml(utf8(bytes, PART)?, PART, limits)?;
    let root = doc.root_element();
    if root.tag_name().name() != "Relationships"
        || root.tag_name().namespace() != Some(RELATIONSHIPS_NS)
    {
        return Err(ThreeMfError::Package {
            message: format!("{PART} is not an OPC relationships part (root <Relationships>)"),
        });
    }
    let starts: Vec<roxmltree::Node> = root
        .children()
        .filter(|n| {
            n.is_element()
                && n.tag_name().name() == "Relationship"
                && n.attribute("Type").map(str::trim) == Some(START_PART)
        })
        .collect();
    let rel = match starts.as_slice() {
        [one] => one,
        [] => {
            return Err(ThreeMfError::Package {
                message: format!(
                    "{PART} has no 3D model (StartPart) relationship; is this a 3MF file?"
                ),
            });
        }
        _ => {
            return Err(ThreeMfError::Package {
                message: format!(
                    "{PART} has {} 3D model (StartPart) relationships; a 3MF package has one",
                    starts.len()
                ),
            });
        }
    };
    if rel.attribute("TargetMode") == Some("External") {
        return Err(ThreeMfError::Package {
            message: "the 3D model part lies outside the package".to_owned(),
        });
    }
    let target = rel.attribute("Target").unwrap_or_default().trim();
    // The source of `_rels/.rels` is the package root, so relative targets resolve against `/`.
    let name = part_name(target);
    if name.is_empty() || name.split('/').any(|seg| seg == ".." || seg == ".") {
        return Err(ThreeMfError::Package {
            message: format!("the 3D model relationship has the target `{target}`, not a part"),
        });
    }
    Ok(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn part_names_decode_and_fold_case() {
        assert_eq!(part_name("/3D/3dModel.model"), "3d/3dmodel.model");
        assert_eq!(part_name("3D/my%20part.model"), "3d/my part.model");
        assert_eq!(percent_decode("a%2"), "a%2");
        assert_eq!(percent_decode("%zz%41"), "%zzA");
    }

    #[test]
    fn units_convert_and_have_families() {
        assert_eq!(Unit::parse("foot").map(Unit::to_mm), Some(304.8));
        assert_eq!(Unit::parse("Millimeter"), None);
        assert_eq!(Unit::Micron.family(), Units::Millimetres);
        assert_eq!(Unit::Foot.family(), Units::Inches);
    }
}
