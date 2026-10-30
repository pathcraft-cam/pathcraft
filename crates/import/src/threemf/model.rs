//! The 3D model part: objects, components and build items (3MF Core Specification chapters 3
//! and 4), and the build as one mesh. Sources: see the parent module.

use super::Level;
use super::Limits;
use super::Note;
use super::ThreeMfError;
use super::Unit;
use crate::dxf::MAX_COORD;
use pathcraft_geom::Aabb3;
use pathcraft_geom::Vec3;
use pathcraft_mesh::Mesh;
use roxmltree::Node;
use std::collections::BTreeMap;
use std::collections::BTreeSet;

const CORE_NS: &str = "http://schemas.microsoft.com/3dmanufacturing/core/2015/02";
const MATERIAL_NS: &str = "http://schemas.microsoft.com/3dmanufacturing/material/2015/02";
const PRODUCTION_NS: &str = "http://schemas.microsoft.com/3dmanufacturing/production/2015/06";
const TRIANGLE_SETS_NS: &str = "http://schemas.microsoft.com/3dmanufacturing/trianglesets/2021/07";
const BEAM_NS: &str = "http://schemas.microsoft.com/3dmanufacturing/beamlattice/2017/02";
const BEAM_BALLS_NS: &str =
    "http://schemas.microsoft.com/3dmanufacturing/beamlattice/balls/2020/07";
const SLICE_NS: &str = "http://schemas.microsoft.com/3dmanufacturing/slice/2015/07";

/// Extensions a model may require: what they add does not change the shape PathCraft reads
/// (materials and colours, production UUIDs, triangle sets), or is refused where it would
/// (production `path`).
const READABLE_EXTENSIONS: [&str; 4] = [CORE_NS, MATERIAL_NS, PRODUCTION_NS, TRIANGLE_SETS_NS];

/// Placed meshes up to this count are checked pairwise for overlapping bounding boxes.
const OVERLAP_CHECK_MAX: usize = 4096;

/// An affine map on column vectors: x' = r[0]·(x, y, z, 1), and so on.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Affine([[f64; 4]; 3]);

impl Affine {
    const ID: Affine = Affine([
        [1.0, 0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
    ]);

    fn apply(&self, p: Vec3) -> Vec3 {
        let r = |r: &[f64; 4]| r[0] * p.x + r[1] * p.y + r[2] * p.z + r[3];
        let [r0, r1, r2] = &self.0;
        Vec3::new(r(r0), r(r1), r(r2))
    }

    /// `self` after `inner`: first `inner`, then `self`.
    fn then(&self, inner: &Affine) -> Affine {
        let mut out = [[0.0; 4]; 3];
        for (o, a) in out.iter_mut().zip(&self.0) {
            for (k, slot) in o.iter_mut().enumerate() {
                let col = |r: &[f64; 4]| r.get(k).copied().unwrap_or(0.0);
                let [b0, b1, b2] = &inner.0;
                *slot = a[0] * col(b0) + a[1] * col(b1) + a[2] * col(b2);
            }
            o[3] += a[3];
        }
        Affine(out)
    }

    fn det(&self) -> f64 {
        let [a, b, c] = &self.0;
        a[0] * (b[1] * c[2] - b[2] * c[1]) - a[1] * (b[0] * c[2] - b[2] * c[0])
            + a[2] * (b[0] * c[1] - b[1] * c[0])
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Model,
    Support,
    SolidSupport,
    Surface,
    Other,
}

#[derive(Debug, Clone, PartialEq)]
enum Shape {
    Mesh {
        vertices: Vec<Vec3>,
        triangles: Vec<[u32; 3]>,
    },
    Components(Vec<Ref>),
    /// Neither: the shape would come from an extension.
    Missing,
}

#[derive(Debug, Clone, PartialEq)]
struct Object {
    kind: Kind,
    shape: Shape,
    line: usize,
}

/// A component or build item: an object placed by a transform.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Ref {
    object: u32,
    transform: Affine,
    line: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Parsed {
    pub unit: Unit,
    objects: BTreeMap<u32, Object>,
    pub build: Vec<Ref>,
    pub notes: Vec<Note>,
}

/// Line numbers for byte positions met in document order, in one pass over the text.
struct Lines<'a> {
    text: &'a [u8],
    pos: usize,
    line: usize,
}

impl Lines<'_> {
    fn at(&mut self, pos: usize) -> usize {
        if pos < self.pos {
            self.pos = 0;
            self.line = 1;
        }
        let end = pos.min(self.text.len());
        let seg = self.text.get(self.pos..end).unwrap_or_default();
        self.line += seg.iter().filter(|&&b| b == b'\n').count();
        self.pos = end;
        self.line
    }
}

/// What the parse ignored, gathered into notes at the end.
#[derive(Default)]
struct Ignored {
    materials: Option<usize>,
    triangle_sets: Option<usize>,
    namespaces: BTreeSet<String>,
}

struct Parser<'a, 'l> {
    lines: Lines<'a>,
    limits: &'l Limits,
    ignored: Ignored,
    resource_ids: BTreeSet<u32>,
    vertices_read: usize,
    triangles_read: usize,
}

fn model_err(line: usize, message: impl Into<String>) -> ThreeMfError {
    ThreeMfError::Model {
        line,
        message: message.into(),
    }
}

fn unsupported(line: usize, what: impl Into<String>) -> ThreeMfError {
    ThreeMfError::Unsupported {
        line,
        what: what.into(),
    }
}

/// An `ST_Number`: a decimal number, never NaN or infinite.
fn number(s: &str) -> Option<f64> {
    let t = s.trim();
    let allowed = |b: u8| b.is_ascii_digit() || matches!(b, b'+' | b'-' | b'.' | b'e' | b'E');
    if t.is_empty() || !t.bytes().all(allowed) {
        return None;
    }
    t.parse::<f64>().ok().filter(|x| x.is_finite())
}

/// An `ST_ResourceIndex`: 0 to 2^31 - 1.
fn index(s: &str) -> Option<u32> {
    let t = s.trim();
    if t.is_empty() || !t.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    t.parse::<u32>().ok().filter(|&i| i < 1 << 31)
}

/// An `ST_ResourceID`: 1 to 2^31 - 1.
fn resource_id(s: &str) -> Option<u32> {
    index(s).filter(|&i| i >= 1)
}

/// An `ST_Matrix3D` (§3.3): twelve numbers m00 m01 m02 m10 … m32, for row vectors; that is
/// x' = m00·x + m10·y + m20·z + m30. Singular matrices flatten the part and are refused.
fn matrix(s: &str) -> Result<Affine, String> {
    let mut v = [0.0f64; 12];
    let mut words = s.split_ascii_whitespace();
    for slot in &mut v {
        let w = words
            .next()
            .ok_or_else(|| format!("transform `{s}` is not twelve numbers"))?;
        *slot = number(w).ok_or_else(|| format!("transform `{s}`: `{w}` is not a number"))?;
    }
    if words.next().is_some() {
        return Err(format!("transform `{s}` is not twelve numbers"));
    }
    let [m00, m01, m02, m10, m11, m12, m20, m21, m22, m30, m31, m32] = v;
    let a = Affine([
        [m00, m10, m20, m30],
        [m01, m11, m21, m31],
        [m02, m12, m22, m32],
    ]);
    let scale = [m00, m01, m02, m10, m11, m12, m20, m21, m22]
        .iter()
        .fold(0.0f64, |m, x| m.max(x.abs()));
    let det = a.det();
    if !det.is_finite() || det.abs() <= 1e-12 * scale * scale * scale {
        return Err(format!(
            "transform `{s}` is singular: it would flatten the object"
        ));
    }
    Ok(a)
}

fn is(n: &Node, ns: &str, name: &str) -> bool {
    n.tag_name().namespace() == Some(ns) && n.tag_name().name() == name
}

impl Parser<'_, '_> {
    fn line(&mut self, n: &Node) -> usize {
        self.lines.at(n.range().start)
    }

    /// Handles an element outside the core namespace: an error where it would change the
    /// shape (beam lattices, slices), noted and ignored otherwise (§2.3.3.1).
    fn foreign(&mut self, n: &Node) -> Result<(), ThreeMfError> {
        let ns = n.tag_name().namespace().unwrap_or_default();
        match ns {
            BEAM_NS | BEAM_BALLS_NS => {
                let line = self.line(n);
                Err(unsupported(
                    line,
                    "a beam lattice (3MF beam lattice extension)",
                ))
            }
            SLICE_NS => {
                let line = self.line(n);
                Err(unsupported(
                    line,
                    "slice data (3MF slice extension); export the part as a mesh",
                ))
            }
            MATERIAL_NS => {
                self.material(n);
                Ok(())
            }
            TRIANGLE_SETS_NS => {
                if self.ignored.triangle_sets.is_none() {
                    self.ignored.triangle_sets = Some(self.line(n));
                }
                Ok(())
            }
            _ => {
                self.ignored.namespaces.insert(ns.to_owned());
                Ok(())
            }
        }
    }

    fn material(&mut self, n: &Node) {
        if self.ignored.materials.is_none() {
            self.ignored.materials = Some(self.line(n));
        }
    }

    fn elements<'a, 'i>(n: &Node<'a, 'i>) -> impl Iterator<Item = Node<'a, 'i>> {
        n.children().filter(Node::is_element)
    }

    fn unexpected(&mut self, n: &Node, parent: &str) -> ThreeMfError {
        let line = self.line(n);
        model_err(
            line,
            format!("<{}> is not allowed in <{parent}>", n.tag_name().name()),
        )
    }

    fn new_resource(&mut self, n: &Node, what: &str) -> Result<u32, ThreeMfError> {
        let line = self.line(n);
        let raw = n
            .attribute("id")
            .ok_or_else(|| model_err(line, format!("<{what}> has no id")))?;
        let id = resource_id(raw)
            .ok_or_else(|| model_err(line, format!("<{what}> id `{raw}` is not 1 to 2^31 - 1")))?;
        if !self.resource_ids.insert(id) {
            return Err(model_err(line, format!("resource id {id} is used twice")));
        }
        Ok(id)
    }

    fn reference(&mut self, n: &Node, what: &str) -> Result<Ref, ThreeMfError> {
        let line = self.line(n);
        if n.attribute((PRODUCTION_NS, "path")).is_some() {
            return Err(unsupported(
                line,
                format!(
                    "a {what} in another model part (3MF production extension `path`); save the 3MF with all objects in one model part"
                ),
            ));
        }
        let raw = n
            .attribute("objectid")
            .ok_or_else(|| model_err(line, format!("<{what}> has no objectid")))?;
        let object = resource_id(raw).ok_or_else(|| {
            model_err(
                line,
                format!("<{what}> objectid `{raw}` is not 1 to 2^31 - 1"),
            )
        })?;
        let transform = match n.attribute("transform") {
            Some(t) => matrix(t).map_err(|m| model_err(line, m))?,
            None => Affine::ID,
        };
        Ok(Ref {
            object,
            transform,
            line,
        })
    }

    fn object(&mut self, n: &Node) -> Result<(u32, Object), ThreeMfError> {
        let id = self.new_resource(n, "object")?;
        let line = self.line(n);
        if n.attribute((SLICE_NS, "slicestackid")).is_some() {
            return Err(unsupported(
                line,
                "an object made of slices (3MF slice extension); export the part as a mesh",
            ));
        }
        let kind = match n.attribute("type").map(str::trim) {
            None | Some("model") => Kind::Model,
            Some("support") => Kind::Support,
            Some("solidsupport") => Kind::SolidSupport,
            Some("surface") => Kind::Surface,
            Some("other") => Kind::Other,
            Some(t) => return Err(model_err(line, format!("object type `{t}` is unknown"))),
        };
        if n.attribute("pid").is_some() || n.attribute("pindex").is_some() {
            self.material(n);
        }
        let mut shape = Shape::Missing;
        for c in Self::elements(n) {
            let ns = c.tag_name().namespace();
            if ns != Some(CORE_NS) {
                self.foreign(&c)?;
                continue;
            }
            let next = match c.tag_name().name() {
                "metadatagroup" => continue,
                "mesh" => self.mesh(&c)?,
                "components" => self.components(&c)?,
                _ => return Err(self.unexpected(&c, "object")),
            };
            if shape != Shape::Missing {
                let l = self.line(&c);
                return Err(model_err(
                    l,
                    format!("object {id} has more than one <mesh> or <components>"),
                ));
            }
            shape = next;
        }
        Ok((id, Object { kind, shape, line }))
    }

    fn mesh(&mut self, n: &Node) -> Result<Shape, ThreeMfError> {
        let mut vertices: Option<Vec<Vec3>> = None;
        let mut triangles: Option<Vec<[u32; 3]>> = None;
        for c in Self::elements(n) {
            if c.tag_name().namespace() != Some(CORE_NS) {
                self.foreign(&c)?;
                continue;
            }
            match c.tag_name().name() {
                "vertices" if vertices.is_none() && triangles.is_none() => {
                    vertices = Some(self.vertices(&c)?);
                }
                "triangles" if triangles.is_none() => {
                    let Some(vs) = &vertices else {
                        let l = self.line(&c);
                        return Err(model_err(l, "<triangles> comes before <vertices>"));
                    };
                    let count = vs.len();
                    triangles = Some(self.triangles(&c, count)?);
                }
                _ => return Err(self.unexpected(&c, "mesh")),
            }
        }
        Ok(Shape::Mesh {
            vertices: vertices.unwrap_or_default(),
            triangles: triangles.unwrap_or_default(),
        })
    }

    fn vertices(&mut self, n: &Node) -> Result<Vec<Vec3>, ThreeMfError> {
        let mut out = Vec::new();
        for c in Self::elements(n) {
            if !is(&c, CORE_NS, "vertex") {
                if c.tag_name().namespace() == Some(CORE_NS) {
                    return Err(self.unexpected(&c, "vertices"));
                }
                self.foreign(&c)?;
                continue;
            }
            if self.vertices_read >= self.limits.max_vertices {
                return Err(ThreeMfError::TooLarge {
                    what: "vertices",
                    limit: self.limits.max_vertices,
                });
            }
            self.vertices_read += 1;
            let mut xyz = [0.0; 3];
            for (slot, name) in xyz.iter_mut().zip(["x", "y", "z"]) {
                *slot = match c.attribute(name).and_then(number) {
                    Some(v) => v,
                    None => {
                        let l = self.line(&c);
                        let got = c.attribute(name).unwrap_or("(missing)");
                        return Err(model_err(
                            l,
                            format!("vertex {name} `{got}` is not a finite number"),
                        ));
                    }
                };
            }
            out.push(Vec3::new(xyz[0], xyz[1], xyz[2]));
        }
        Ok(out)
    }

    fn triangles(&mut self, n: &Node, vertex_count: usize) -> Result<Vec<[u32; 3]>, ThreeMfError> {
        let mut out = Vec::new();
        for c in Self::elements(n) {
            if !is(&c, CORE_NS, "triangle") {
                if c.tag_name().namespace() == Some(CORE_NS) {
                    return Err(self.unexpected(&c, "triangles"));
                }
                self.foreign(&c)?;
                continue;
            }
            if self.triangles_read >= self.limits.max_triangles {
                return Err(ThreeMfError::TooLarge {
                    what: "triangles",
                    limit: self.limits.max_triangles,
                });
            }
            self.triangles_read += 1;
            let mut t = [0u32; 3];
            for (slot, name) in t.iter_mut().zip(["v1", "v2", "v3"]) {
                *slot = match c.attribute(name).and_then(index) {
                    Some(i) if (i as usize) < vertex_count => i,
                    _ => {
                        let l = self.line(&c);
                        let got = c.attribute(name).unwrap_or("(missing)");
                        return Err(model_err(
                            l,
                            format!(
                                "triangle {}: {name} `{got}` is not the index of one of the mesh's {vertex_count} vertices",
                                out.len()
                            ),
                        ));
                    }
                };
            }
            if t[0] == t[1] || t[1] == t[2] || t[2] == t[0] {
                let l = self.line(&c);
                return Err(model_err(
                    l,
                    format!("triangle {} uses a vertex twice", out.len()),
                ));
            }
            if ["p1", "p2", "p3", "pid"]
                .iter()
                .any(|a| c.attribute(*a).is_some())
            {
                self.material(&c);
            }
            out.push(t);
        }
        Ok(out)
    }

    fn components(&mut self, n: &Node) -> Result<Shape, ThreeMfError> {
        let mut out = Vec::new();
        for c in Self::elements(n) {
            if is(&c, CORE_NS, "component") {
                out.push(self.reference(&c, "component")?);
            } else if c.tag_name().namespace() == Some(CORE_NS) {
                return Err(self.unexpected(&c, "components"));
            } else {
                self.foreign(&c)?;
            }
        }
        Ok(Shape::Components(out))
    }
}

/// Reads the model part's structure. The unit is returned for the caller to check.
pub(crate) fn parse(doc: &roxmltree::Document, limits: &Limits) -> Result<Parsed, ThreeMfError> {
    let mut p = Parser {
        lines: Lines {
            text: doc.input_text().as_bytes(),
            pos: 0,
            line: 1,
        },
        limits,
        ignored: Ignored::default(),
        resource_ids: BTreeSet::new(),
        vertices_read: 0,
        triangles_read: 0,
    };
    let root = doc.root_element();
    let root_line = p.line(&root);
    if root.tag_name().name() != "model" {
        return Err(model_err(root_line, "the root element is not <model>"));
    }
    if root.tag_name().namespace() != Some(CORE_NS) {
        return Err(unsupported(
            root_line,
            format!(
                "a model in the namespace `{}` (PathCraft reads 3MF core `{CORE_NS}`)",
                root.tag_name().namespace().unwrap_or("(none)")
            ),
        ));
    }
    let unit = match root.attribute("unit").map(str::trim) {
        None => Unit::Millimeter,
        Some(u) => Unit::parse(u).ok_or_else(|| {
            model_err(
                root_line,
                format!("unit `{u}` is not micron, millimeter, centimeter, inch, foot or meter"),
            )
        })?,
    };
    let mut notes = Vec::new();
    for (attr, required) in [
        ("requiredextensions", true),
        ("recommendedextensions", false),
    ] {
        for prefix in root
            .attribute(attr)
            .unwrap_or_default()
            .split_ascii_whitespace()
        {
            let ns = root.lookup_namespace_uri(Some(prefix)).ok_or_else(|| {
                model_err(
                    root_line,
                    format!("{attr} names the prefix `{prefix}`, which the model does not declare"),
                )
            })?;
            if READABLE_EXTENSIONS.contains(&ns) {
                continue;
            }
            if required {
                return Err(unsupported(
                    root_line,
                    format!("the 3MF extension `{ns}`, which this model requires,"),
                ));
            }
            notes.push(Note {
                level: Level::Warning,
                line: Some(root_line),
                message: format!(
                    "the model recommends the 3MF extension `{ns}`, which PathCraft does not read; its content is ignored"
                ),
            });
        }
    }

    let mut objects = BTreeMap::new();
    let mut build = None;
    let mut resources_seen = false;
    for c in Parser::elements(&root) {
        if c.tag_name().namespace() != Some(CORE_NS) {
            p.foreign(&c)?;
            continue;
        }
        match c.tag_name().name() {
            "metadata" => {}
            "resources" if !resources_seen => {
                resources_seen = true;
                for r in Parser::elements(&c) {
                    if r.tag_name().namespace() != Some(CORE_NS) {
                        if r.tag_name().namespace() == Some(MATERIAL_NS)
                            && r.attribute("id").is_some()
                        {
                            p.new_resource(&r, r.tag_name().name())?;
                        }
                        p.foreign(&r)?;
                        continue;
                    }
                    match r.tag_name().name() {
                        "object" => {
                            let (id, o) = p.object(&r)?;
                            objects.insert(id, o);
                        }
                        "basematerials" => {
                            p.new_resource(&r, "basematerials")?;
                            p.material(&r);
                        }
                        _ => return Err(p.unexpected(&r, "resources")),
                    }
                }
            }
            "build" if build.is_none() => {
                let mut items = Vec::new();
                for i in Parser::elements(&c) {
                    if is(&i, CORE_NS, "item") {
                        items.push(p.reference(&i, "item")?);
                    } else if i.tag_name().namespace() == Some(CORE_NS) {
                        return Err(p.unexpected(&i, "build"));
                    } else {
                        p.foreign(&i)?;
                    }
                }
                build = Some(items);
            }
            _ => return Err(p.unexpected(&c, "model")),
        }
    }
    if !resources_seen {
        return Err(model_err(root_line, "the model has no <resources>"));
    }
    let build = build.ok_or_else(|| model_err(root_line, "the model has no <build>"))?;
    if let Some(line) = p.ignored.materials {
        notes.push(Note {
            level: Level::Info,
            line: Some(line),
            message: "materials and colours ignored: they do not change the shape".to_owned(),
        });
    }
    if let Some(line) = p.ignored.triangle_sets {
        notes.push(Note {
            level: Level::Info,
            line: Some(line),
            message: "triangle sets ignored: they group triangles, they do not change the shape"
                .to_owned(),
        });
    }
    if !p.ignored.namespaces.is_empty() {
        let list: Vec<&str> = p
            .ignored
            .namespaces
            .iter()
            .map(String::as_str)
            .take(8)
            .collect();
        let more = p.ignored.namespaces.len().saturating_sub(list.len());
        notes.push(Note {
            level: Level::Info,
            line: None,
            message: format!(
                "elements from XML namespaces PathCraft does not read were ignored: {}{}",
                list.join(", "),
                if more > 0 {
                    format!(" and {more} more")
                } else {
                    String::new()
                }
            ),
        });
    }
    Ok(Parsed {
        unit,
        objects,
        build,
        notes,
    })
}

/// What an object adds to the build wherever it is placed once.
#[derive(Debug, Clone, Copy, Default)]
struct Totals {
    triangles: u64,
    vertices: u64,
    meshes: u64,
    supports: u64,
}

impl Totals {
    fn add(&mut self, o: Totals) {
        self.triangles = self.triangles.saturating_add(o.triangles);
        self.vertices = self.vertices.saturating_add(o.vertices);
        self.meshes = self.meshes.saturating_add(o.meshes);
        self.supports = self.supports.saturating_add(o.supports);
    }
}

pub(crate) struct Built {
    pub mesh: Mesh,
    pub meshes: usize,
    pub notes: Vec<Note>,
}

struct Builder<'p> {
    parsed: &'p Parsed,
    limits: &'p Limits,
    memo: BTreeMap<u32, Totals>,
}

impl<'p> Builder<'p> {
    fn object(&self, r: &Ref) -> Result<&'p Object, ThreeMfError> {
        self.parsed
            .objects
            .get(&r.object)
            .ok_or_else(|| model_err(r.line, format!("object {} does not exist", r.object)))
    }

    /// The totals of the object `r` places; checks references, cycles, depth and types.
    fn totals(&mut self, r: &Ref, stack: &mut Vec<u32>) -> Result<Totals, ThreeMfError> {
        if let Some(t) = self.memo.get(&r.object) {
            return Ok(*t);
        }
        if stack.contains(&r.object) {
            return Err(ThreeMfError::Cycle {
                object: r.object,
                line: r.line,
            });
        }
        if stack.len() > self.limits.max_component_depth {
            return Err(ThreeMfError::ComponentsTooDeep {
                object: r.object,
                line: r.line,
                limit: self.limits.max_component_depth,
            });
        }
        let o = self.object(r)?;
        let id = r.object;
        let mut t = Totals::default();
        match &o.shape {
            Shape::Missing => {
                return Err(unsupported(
                    o.line,
                    format!(
                        "object {id} has no <mesh> or <components>; a shape from an extension PathCraft does not read"
                    ),
                ));
            }
            Shape::Mesh {
                vertices,
                triangles,
            } => match o.kind {
                Kind::Model => {
                    if triangles.is_empty() {
                        return Err(model_err(
                            o.line,
                            format!("the mesh of object {id} has no triangles"),
                        ));
                    }
                    t.triangles = triangles.len() as u64;
                    t.vertices = vertices.len() as u64;
                    t.meshes = 1;
                }
                Kind::Support | Kind::SolidSupport => t.supports = 1,
                Kind::Surface => {
                    return Err(unsupported(
                        o.line,
                        format!("object {id} of type `surface` (an open surface, not a solid)"),
                    ));
                }
                Kind::Other => {
                    return Err(model_err(
                        r.line,
                        format!("the build uses object {id} of type `other`, which 3MF forbids"),
                    ));
                }
            },
            Shape::Components(children) => {
                stack.push(id);
                for c in children {
                    let ct = self.totals(c, stack)?;
                    t.add(ct);
                }
                stack.pop();
            }
        }
        self.memo.insert(id, t);
        Ok(t)
    }

    /// Appends the meshes of the object `r` places, under `outer`.
    fn emit(
        &self,
        r: &Ref,
        outer: &Affine,
        scale: f64,
        out: &mut Output,
    ) -> Result<(), ThreeMfError> {
        if self.memo.get(&r.object).is_none_or(|t| t.triangles == 0) {
            return Ok(());
        }
        let o = self.object(r)?;
        let t = outer.then(&r.transform);
        match &o.shape {
            Shape::Mesh {
                vertices,
                triangles,
            } => {
                let base = out.vertices.len();
                let base32 = u32::try_from(base).map_err(|_| ThreeMfError::TooLarge {
                    what: "vertices",
                    limit: self.limits.max_vertices,
                })?;
                for &v in vertices {
                    let p = t.apply(v) * scale;
                    if !p.is_finite() || p.x.abs().max(p.y.abs()).max(p.z.abs()) > MAX_COORD {
                        return Err(ThreeMfError::OutOfRange { object: r.object });
                    }
                    out.vertices.push(p);
                }
                // A mirror would turn the solid inside out; reversing every triangle keeps it
                // the right way out (§3.3, D43).
                let flip = t.det() < 0.0;
                for &[a, b, c] in triangles {
                    let tri = if flip { [a, c, b] } else { [a, b, c] };
                    out.triangles.push(tri.map(|i| i.saturating_add(base32)));
                }
                let placed = out.vertices.get(base..).unwrap_or_default();
                if let Some(b) = Aabb3::from_points(placed.iter().copied()) {
                    out.boxes.push((r.object, b));
                }
            }
            Shape::Components(children) => {
                for c in children {
                    self.emit(c, &t, scale, out)?;
                }
            }
            Shape::Missing => {}
        }
        Ok(())
    }
}

#[derive(Default)]
struct Output {
    vertices: Vec<Vec3>,
    triangles: Vec<[u32; 3]>,
    /// Each placed mesh's object and bounding box.
    boxes: Vec<(u32, Aabb3)>,
}

/// Places every build item and returns the result as one mesh in mm.
pub(crate) fn build(parsed: &Parsed, limits: &Limits) -> Result<Built, ThreeMfError> {
    let mut b = Builder {
        parsed,
        limits,
        memo: BTreeMap::new(),
    };
    let mut total = Totals::default();
    for item in &parsed.build {
        let t = b.totals(item, &mut Vec::new())?;
        total.add(t);
    }
    if total.triangles > limits.max_triangles as u64 {
        return Err(ThreeMfError::TooLarge {
            what: "triangles in the build",
            limit: limits.max_triangles,
        });
    }
    if total.vertices > limits.max_vertices as u64 || total.vertices > u64::from(u32::MAX) {
        return Err(ThreeMfError::TooLarge {
            what: "vertices in the build",
            limit: limits.max_vertices,
        });
    }
    if total.triangles == 0 {
        return Err(ThreeMfError::NoPart);
    }
    // Every model mesh the build uses must be a closed, consistently oriented solid (§4.1).
    for (&id, o) in &parsed.objects {
        if let (
            Some(t),
            Kind::Model,
            Shape::Mesh {
                vertices,
                triangles,
            },
        ) = (b.memo.get(&id), o.kind, &o.shape)
            && t.meshes > 0
        {
            check_closed(id, o.line, vertices, triangles)?;
        }
    }
    let mut out = Output {
        vertices: Vec::with_capacity(total.vertices as usize),
        triangles: Vec::with_capacity(total.triangles as usize),
        boxes: Vec::new(),
    };
    let scale = parsed.unit.to_mm();
    for item in &parsed.build {
        b.emit(item, &Affine::ID, scale, &mut out)?;
    }
    let mut notes = Vec::new();
    if total.supports > 0 {
        notes.push(Note {
            level: Level::Warning,
            line: None,
            message: format!(
                "{} support object(s) left out: supports are not part of the part",
                total.supports
            ),
        });
    }
    notes.extend(overlap_note(&out.boxes));
    let meshes = out.boxes.len();
    let mesh = Mesh::new(out.vertices, out.triangles).map_err(ThreeMfError::Mesh)?;
    let degenerate = mesh.degenerate_count();
    if degenerate > 0 {
        notes.push(Note {
            level: Level::Warning,
            line: None,
            message: format!("{degenerate} triangles have zero area"),
        });
    }
    Ok(Built {
        mesh,
        meshes,
        notes,
    })
}

/// Placed meshes are kept side by side, not united: say so where two of them may overlap.
fn overlap_note(boxes: &[(u32, Aabb3)]) -> Option<Note> {
    if boxes.len() > OVERLAP_CHECK_MAX {
        return Some(Note {
            level: Level::Info,
            line: None,
            message: format!(
                "{} meshes placed; they were not checked for overlap (more than {OVERLAP_CHECK_MAX})",
                boxes.len()
            ),
        });
    }
    // Boxes that only touch (within 1e-6 mm) do not count.
    const TOUCH: f64 = 1e-6;
    for (i, (oa, a)) in boxes.iter().enumerate() {
        for (j, (ob, bb)) in boxes.iter().enumerate().skip(i + 1) {
            let overlap = a.min.x < bb.max.x - TOUCH
                && bb.min.x < a.max.x - TOUCH
                && a.min.y < bb.max.y - TOUCH
                && bb.min.y < a.max.y - TOUCH
                && a.min.z < bb.max.z - TOUCH
                && bb.min.z < a.max.z - TOUCH;
            if overlap {
                return Some(Note {
                    level: Level::Warning,
                    line: None,
                    message: format!(
                        "placed meshes {i} (object {oa}) and {j} (object {ob}) overlap in their bounding boxes; the part keeps them side by side, not united, so if they intersect, export the part as one solid"
                    ),
                });
            }
        }
    }
    None
}

/// Every edge used by exactly two triangles, once in each direction (§4.1: manifold edges and
/// consistent orientation).
fn check_closed(
    object: u32,
    line: usize,
    vertices: &[Vec3],
    triangles: &[[u32; 3]],
) -> Result<(), ThreeMfError> {
    let point = |i: u32| vertices.get(i as usize).copied().unwrap_or(Vec3::ZERO);
    // (low, high, forward, triangle)
    let mut edges: Vec<(u32, u32, bool, usize)> = Vec::with_capacity(triangles.len() * 3);
    for (t, &[a, b, c]) in triangles.iter().enumerate() {
        for (p, q) in [(a, b), (b, c), (c, a)] {
            edges.push((p.min(q), p.max(q), p < q, t));
        }
    }
    edges.sort_unstable();
    // The first offending edge in triangle order, so the message is stable.
    let mut worst: Option<ThreeMfError> = None;
    let mut worst_t = usize::MAX;
    let mut i = 0;
    while let Some(&(p, q, _, _)) = edges.get(i) {
        let mut j = i;
        while edges.get(j).is_some_and(|e| e.0 == p && e.1 == q) {
            j += 1;
        }
        let group = edges.get(i..j).unwrap_or_default();
        let first_t = group.iter().map(|e| e.3).min().unwrap_or(0);
        if first_t < worst_t {
            if group.len() != 2 {
                worst = Some(ThreeMfError::NotClosed {
                    object,
                    line,
                    triangle: first_t,
                    a: point(p),
                    b: point(q),
                    uses: group.len(),
                });
                worst_t = first_t;
            } else if let [e0, e1] = group
                && e0.2 == e1.2
            {
                worst = Some(ThreeMfError::Orientation {
                    object,
                    line,
                    triangle: first_t,
                    a: point(p),
                    b: point(q),
                });
                worst_t = first_t;
            }
        }
        i = j;
    }
    worst.map_or(Ok(()), Err)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matrices_are_row_vector_form() {
        // A translation by (1, 2, 3) after a quarter turn about z: x' = -y, y' = x.
        let m = matrix("0 1 0  -1 0 0  0 0 1  1 2 3").unwrap();
        assert_eq!(m.apply(Vec3::new(1.0, 0.0, 0.0)), Vec3::new(1.0, 3.0, 3.0));
        assert_eq!(m.apply(Vec3::new(0.0, 1.0, 0.0)), Vec3::new(0.0, 2.0, 3.0));
        assert!(matrix("1 0 0 0 1 0 0 0 0 0 0 0").is_err());
        assert!(matrix("1 0 0 0 1 0 0 0 1 0 0").is_err());
        assert!(matrix("1 0 0 0 1 0 0 0 1 0 0 0 0").is_err());
        assert!(matrix("1 0 0 0 1 0 0 0 1 NaN 0 0").is_err());
        assert!(matrix("1e308 0 0 0 1e308 0 0 0 1e308 0 0 0").is_err());
    }

    #[test]
    fn composition_applies_the_inner_map_first() {
        let shift = matrix("1 0 0 0 1 0 0 0 1 5 0 0").unwrap();
        let double = matrix("2 0 0 0 2 0 0 0 2 0 0 0").unwrap();
        let p = Vec3::new(1.0, 1.0, 1.0);
        assert_eq!(double.then(&shift).apply(p), Vec3::new(12.0, 2.0, 2.0));
        assert_eq!(shift.then(&double).apply(p), Vec3::new(7.0, 2.0, 2.0));
    }

    #[test]
    fn numbers_follow_st_number() {
        assert_eq!(number(" 1.5e2 "), Some(150.0));
        assert_eq!(number("-.5"), Some(-0.5));
        for bad in ["", "NaN", "inf", "-infinity", "1,5", "0x10", "1e999"] {
            assert_eq!(number(bad), None, "{bad}");
        }
        assert_eq!(index("2147483647"), Some(2_147_483_647));
        assert_eq!(index("2147483648"), None);
        assert_eq!(index("-1"), None);
        assert_eq!(resource_id("0"), None);
    }
}
