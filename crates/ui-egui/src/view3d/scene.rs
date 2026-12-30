//! The 3D view's data as the `view.scene` command returns it, decoded and checked: base64 that
//! does not decode, arrays of the wrong length, NaN or infinite coordinates, triangle indices
//! past the vertex list and unknown move classes are errors, never a panic or a partial scene.

use pathcraft_engine::base64;
use pathcraft_engine::preview::MAX_SEGMENTS;
use pathcraft_engine::preview::MoveClass;
use serde_json::Value;
use std::collections::BTreeMap;

/// Most triangles of all parts together (matches what the STL reader accepts, with room).
pub const MAX_TRIANGLES: usize = 50_000_000;
/// Most chords of all drawings together.
pub const MAX_LINES: usize = 16_000_000;
/// Most curves of a drawing.
pub const MAX_CURVES: usize = MAX_LINES;
/// Most faces of one solid (`face_triangles`); the STEP import reads no more.
pub const MAX_FACES: usize = 200_000;
/// Most instances of a part: the job format's cap on a setup's (`pathcraft_job::MAX_INSTANCES`,
/// M5.17; a test keeps them equal).
pub const MAX_INSTANCES: usize = 4096;

/// An axis-aligned box in mm.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Bounds {
    pub min: [f64; 3],
    pub max: [f64; 3],
}

impl Bounds {
    pub fn point(p: [f64; 3]) -> Bounds {
        Bounds { min: p, max: p }
    }

    pub fn include(&mut self, p: [f64; 3]) {
        for ((lo, hi), x) in self.min.iter_mut().zip(self.max.iter_mut()).zip(p) {
            *lo = lo.min(x);
            *hi = hi.max(x);
        }
    }

    pub fn union(mut self, o: Bounds) -> Bounds {
        self.include(o.min);
        self.include(o.max);
        self
    }

    pub fn center(&self) -> [f64; 3] {
        [0, 1, 2].map(|i| (self.min[i] + self.max[i]) / 2.0)
    }

    /// Half the diagonal.
    pub fn radius(&self) -> f64 {
        let d = [0, 1, 2].map(|i| self.max[i] - self.min[i]);
        (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt() / 2.0
    }

    /// The bounds of `points`, `None` when there are none.
    pub fn of(points: impl IntoIterator<Item = [f64; 3]>) -> Option<Bounds> {
        let mut it = points.into_iter();
        let mut b = Bounds::point(it.next()?);
        for p in it {
            b.include(p);
        }
        Some(b)
    }
}

/// Which frame the coordinates are in (`view.scene`'s `frame`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Frame {
    Workpiece,
    Job,
    /// The frame of an operation of a rotary setup at its index angle (`op`, M6.16): the
    /// workpiece frame turned as the part stands under the tool, the tool axis +Z.
    Operation,
}

/// Most operations a rotary setup's view lists (a setup's operations; more is a bad result).
pub const MAX_INDEX_POSITIONS: usize = 100_000;

/// A setup that turns the part on a rotary axis (`view.scene`'s `rotary`, M6.16): the axis
/// and its clearance cylinder in the scene's frame, and each operation's index angle.
#[derive(Debug, Clone, PartialEq)]
pub struct Rotary {
    /// The joint's letter.
    pub joint: String,
    /// A point of the axis and its direction (unit), in the scene's frame.
    pub axis_point: [f64; 3],
    pub axis_dir: [f64; 3],
    /// The clearance cylinder's radii about the axis, mm (D64).
    pub safe_r: f64,
    pub clearance_r: f64,
    /// Each operation's id and index angle (degrees), in the job's order.
    pub operations: Vec<(String, f64)>,
    /// Each wrapped operation's drawing laid on its cylinder (`wrapped[].lines_f32`, M7.17),
    /// as the engine lays it by the strategy's own map: the operation's id and its chords, in
    /// the scene's frame. Empty where the scene lays none.
    pub wrapped: Vec<(String, Vec<[[f32; 3]; 2]>)>,
}

/// A 3D part: an indexed triangle mesh.
#[derive(Debug, Clone, PartialEq)]
pub struct Solid {
    pub id: String,
    pub vertices: Vec<[f32; 3]>,
    pub triangles: Vec<[u32; 3]>,
    /// The triangles of each face of a STEP part, in face order (`face_triangles`, the
    /// indices of `geometry.select.faces`); they add up to `triangles.len()`. Empty for a mesh
    /// part, a part without faces and when the scene does not say.
    pub faces: Vec<usize>,
    /// The planar faces of a mesh part (`planar_faces`): each its triangles, ascending, the
    /// faces in the order of their first triangles. A selection names a face by one of its
    /// triangles; the view records the first. Empty for a STEP part and without faces.
    pub planar_faces: Vec<Vec<u32>>,
    /// The SHA-256 of the part file the faces count in (`faces_sha256`); empty without faces.
    pub faces_sha256: String,
    /// The B-rep edges of a STEP part (`edges`, M2j.13), in the import's order (the indices of
    /// `geometry.select.edges`, D137); they count in the file `faces_sha256` names. Empty for a
    /// mesh part and when the scene does not say.
    pub edges: Vec<Edge>,
    /// Why the part's edges are left out though the scene gives them: more chords than the
    /// scene's lines have left ([`MAX_LINES`], which drawings and edges share).
    pub edges_note: Option<String>,
    /// Each face read against the tool axis +Z (`face_kinds`, M2j.8), in face order; empty
    /// when the scene does not say (no setup, a rotary setup).
    pub face_kinds: Vec<FaceKind>,
}

/// One B-rep edge of a STEP part (`edges`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Edge {
    /// The part's vertices along it, in order (a closed edge ends where it starts).
    pub vertices: Vec<u32>,
    /// The faces whose bounds use it, ascending.
    pub faces: Vec<usize>,
}

/// What a face is against the tool axis +Z (`view.scene`'s `face_kinds`, from
/// `pathcraft_strategy::picked`): what a pocket or a chamfer can pick it for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FaceKindName {
    /// Flat across +Z, facing up.
    Floor,
    /// Parallel to +Z.
    Wall,
    /// Facing up at one angle to +Z.
    Slope,
    /// With a triangle facing down.
    TurnedAway,
    /// None of these.
    Curved,
    /// No triangle with an area.
    Empty,
}

/// One face as `view.scene` reads it (`face_kinds`): heights in the view frame (mm).
#[derive(Debug, Clone, PartialEq)]
pub struct FaceKind {
    pub kind: FaceKindName,
    /// A floor's height.
    pub height: Option<f64>,
    /// A slope's angle to +Z (degrees).
    pub angle_deg: Option<f64>,
    /// The face's lowest and highest points along +Z.
    pub low: Option<f64>,
    pub high: Option<f64>,
    /// The face's area-weighted mean unit normal, pointing out of the part.
    pub normal: Option<[f64; 3]>,
    /// The faces it shares an edge with, ascending.
    pub neighbours: Vec<usize>,
}

/// A 2D drawing's curves as chords.
#[derive(Debug, Clone, PartialEq)]
pub struct Drawing {
    pub id: String,
    pub lines: Vec<[[f32; 3]; 2]>,
    /// The chords of each curve, in curve order (`geometry.select.curves` indices); they add up
    /// to `lines.len()`. Empty when the scene does not say.
    pub curves: Vec<usize>,
    /// The curves that are full circles (`curve_circles`), ascending: the pick kind
    /// [`super::filter::PickKind::Circle`] while an operation that can use circles chooses
    /// its geometry (M2c.12). Empty when the scene does not say.
    pub circles: Vec<usize>,
    /// The diameter of each of [`Self::circles`] (`curve_circle_diameters`), mm, in the same
    /// order: every circle of a clicked one's diameter is picked together (M2l.15). Empty when
    /// the scene does not say.
    pub diameters: Vec<f64>,
}

impl Drawing {
    /// Whether curve `curve` is a full circle.
    pub fn is_circle(&self, curve: usize) -> bool {
        self.circles.binary_search(&curve).is_ok()
    }

    /// The diameter of curve `curve` when it is a full circle and the scene says it, mm.
    pub fn diameter(&self, curve: usize) -> Option<f64> {
        let i = self.circles.binary_search(&curve).ok()?;
        self.diameters.get(i).copied()
    }

    /// The circles whose diameter is `d`, ascending: within the engine's
    /// `CIRCLE_DIAMETER_TOL` of it, the import's measure of two values of a drawing being the
    /// same. An arc's own rounding is far too fine a measure: holes of one size written with a
    /// few digits, in inches or through a scaled block, would be left out of the pick while
    /// they read as the same diameter.
    pub fn circles_of_diameter(&self, d: f64) -> Vec<usize> {
        let tol = pathcraft_engine::commands::view::CIRCLE_DIAMETER_TOL;
        self.circles
            .iter()
            .zip(&self.diameters)
            .filter(|(_, e)| (*e - d).abs() <= tol)
            .map(|(c, _)| *c)
            .collect()
    }

    /// The curve chord `chord` belongs to, `None` when the scene does not say.
    pub fn curve_of(&self, chord: usize) -> Option<usize> {
        let mut end = 0usize;
        for (c, &n) in self.curves.iter().enumerate() {
            end = end.saturating_add(n);
            if chord < end {
                return Some(c);
            }
        }
        None
    }

    /// The chords of curve `curve`, as a range of `lines`.
    pub fn chords_of(&self, curve: usize) -> Option<std::ops::Range<usize>> {
        let n = *self.curves.get(curve)?;
        let first: usize = self.curves.get(..curve)?.iter().sum();
        Some(first..first.saturating_add(n))
    }
}

/// One placed instance of a part (`view.scene`'s `parts[].instances`, M5.20): instance `id` of
/// part `part` is the run `first .. first + count` of the part's triangles (a solid) or curves
/// (a drawing), and lies in `bounds`.
#[derive(Debug, Clone, PartialEq)]
pub struct Instance {
    pub part: String,
    pub id: String,
    pub bounds: Bounds,
    pub first: usize,
    pub count: usize,
}

impl Instance {
    /// Whether triangle or curve `index` of its part is this instance's.
    pub fn holds(&self, index: usize) -> bool {
        index >= self.first && index - self.first < self.count
    }
}

/// A point of the toolpath: the tool tip and the tool axis (golden rule 7: the axis is carried,
/// never assumed to be +Z).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PathPoint {
    pub tip: [f32; 3],
    pub axis: [f32; 3],
}

/// Segments and length of one move class.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ClassTotal {
    pub class: MoveClass,
    pub segments: usize,
    pub length: f64,
}

/// The segments of one operation.
#[derive(Debug, Clone, PartialEq)]
pub struct BlockSpan {
    pub op: String,
    pub first: usize,
    pub count: usize,
}

/// The toolpath as one chain: segment `i` runs from `points[i]` to `points[i + 1]` and has the
/// class byte `classes[i]` (class id, plus `ARC_FLAG` for arc chords).
#[derive(Debug, Clone, PartialEq)]
pub struct Toolpath {
    pub points: Vec<PathPoint>,
    pub classes: Vec<u8>,
    pub totals: Vec<ClassTotal>,
    pub blocks: Vec<BlockSpan>,
    /// The G-code line of each segment (1-based, 0 for none), when `job.run` posted the program;
    /// empty otherwise.
    pub lines: Vec<u32>,
    /// `(first segment, file)`: the file (an index into `job.run`'s files) of the segments from
    /// `first` on; in segment order.
    pub line_files: Vec<(usize, usize)>,
    /// The name of each of those files, as `job.run` names it (`T1`, or `3.T1` when a tool
    /// comes back), where `view.scene` gives it.
    pub file_names: BTreeMap<usize, String>,
}

impl Toolpath {
    pub fn segments(&self) -> usize {
        self.classes.len()
    }

    /// The operation segment `i` belongs to.
    pub fn op_of(&self, i: usize) -> Option<&str> {
        self.blocks
            .iter()
            .find(|b| i >= b.first && i - b.first < b.count)
            .map(|b| b.op.as_str())
    }

    /// The file and 1-based G-code line of segment `i`, when the program was posted.
    pub fn line_of(&self, i: usize) -> Option<(usize, usize)> {
        let line = *self.lines.get(i)?;
        if line == 0 {
            return None;
        }
        let file = self
            .line_files
            .iter()
            .take_while(|(first, _)| *first <= i)
            .last()
            .map(|&(_, f)| f)?;
        Some((file, line as usize))
    }

    /// The name of file `file` (an index into `job.run`'s files), where the scene gives it.
    pub fn file_name(&self, file: usize) -> Option<&str> {
        self.file_names.get(&file).map(String::as_str)
    }
}

/// Everything the 3D view draws, in mm.
#[derive(Debug, Clone, PartialEq)]
pub struct Scene {
    pub setup: String,
    pub frame: Frame,
    /// Where the workpiece frame's zero is in the job frame (`wcs_origin`; zero in the job
    /// frame). `None` when the result does not say.
    pub wcs_origin: Option<[f64; 3]>,
    pub stock: Option<Bounds>,
    pub solids: Vec<Solid>,
    pub drawings: Vec<Drawing>,
    pub toolpath: Option<Toolpath>,
    /// The parts' placed instances, part after part, each part's in order (M5.20); empty when no
    /// part has instances.
    pub instances: Vec<Instance>,
    /// With frame `operation`: the operation whose frame it is.
    pub operation: Option<String>,
    /// A setup held on a rotary axis: the axis, the clearance cylinder and the index angles.
    pub rotary: Option<Rotary>,
}

/// One part's bounding box in the scene's frame (M2b.16: placement and its notices).
#[derive(Debug, Clone, PartialEq)]
pub struct PartBox {
    pub id: String,
    pub bounds: Bounds,
    /// A 2D drawing: flat, its top and bottom are its plane.
    pub drawing: bool,
}

impl Scene {
    /// The bounds of the parts (solids and drawings), `None` without parts.
    pub fn part_bounds(&self) -> Option<Bounds> {
        self.part_boxes()
            .into_iter()
            .map(|p| p.bounds)
            .reduce(Bounds::union)
    }

    /// Each part's bounds, solids first; a part without a point has none.
    pub fn part_boxes(&self) -> Vec<PartBox> {
        let f = |p: &[f32; 3]| p.map(f64::from);
        let solids = self.solids.iter().filter_map(|s| {
            Some(PartBox {
                id: s.id.clone(),
                bounds: Bounds::of(s.vertices.iter().map(f))?,
                drawing: false,
            })
        });
        let drawings = self.drawings.iter().filter_map(|d| {
            Some(PartBox {
                id: d.id.clone(),
                bounds: Bounds::of(d.lines.iter().flatten().map(f))?,
                drawing: true,
            })
        });
        solids.chain(drawings).collect()
    }

    /// The bounds of everything in the scene, `None` for an empty one.
    pub fn bounds(&self) -> Option<Bounds> {
        let f = |p: &[f32; 3]| p.map(f64::from);
        let mut all: Vec<Bounds> = Vec::new();
        all.extend(self.stock);
        all.extend(
            self.solids
                .iter()
                .filter_map(|s| Bounds::of(s.vertices.iter().map(f))),
        );
        all.extend(
            self.drawings
                .iter()
                .filter_map(|d| Bounds::of(d.lines.iter().flatten().map(f))),
        );
        if let Some(t) = &self.toolpath {
            all.extend(Bounds::of(t.points.iter().map(|p| f(&p.tip))));
        }
        all.extend(Bounds::of(self.wrapped_lines().flatten().map(f)));
        let base = all.into_iter().reduce(Bounds::union)?;
        // The rotary axis and its clearance cylinder are part of what is shown (M6.16).
        let wire = Bounds::of(self.rotary_lines_in(base).into_iter().flatten());
        Some(wire.map_or(base, |w| base.union(w)))
    }

    /// The rotary axis and its clearance cylinder as lines (M6.16), in the scene's frame: the
    /// axis through the stock's length along it, and the cylinder of radius `safe_r` over the
    /// same length (its two end circles and [`CYLINDER_SIDES`] lines along it), with the end
    /// circles of `clearance_r` where it differs. Empty without `rotary`.
    pub fn rotary_lines(&self) -> Vec<[[f64; 3]; 2]> {
        let f = |p: &[f32; 3]| p.map(f64::from);
        let base = self.stock.or_else(|| {
            self.solids
                .iter()
                .filter_map(|s| Bounds::of(s.vertices.iter().map(f)))
                .reduce(Bounds::union)
        });
        match base {
            Some(b) => self.rotary_lines_in(b),
            None => Vec::new(),
        }
    }

    /// The wrapped operations' drawings laid on their cylinders (M7.17), every chord of them.
    pub fn wrapped_lines(&self) -> impl Iterator<Item = &[[f32; 3]; 2]> {
        self.rotary
            .iter()
            .flat_map(|r| r.wrapped.iter().flat_map(|(_, l)| l.iter()))
    }

    /// [`Scene::rotary_lines`] over the length of box `b` along the axis.
    fn rotary_lines_in(&self, b: Bounds) -> Vec<[[f64; 3]; 2]> {
        let Some(r) = &self.rotary else {
            return Vec::new();
        };
        let (p, d) = (r.axis_point, r.axis_dir);
        let dot = |a: [f64; 3], b: [f64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
        // The box's extent along the axis, from its corners, with a margin of a tenth of the
        // safe radius at each end.
        let along = (0..8).map(|k| {
            let c = [0, 1, 2].map(|i| if k >> i & 1 == 1 { b.max[i] } else { b.min[i] });
            dot([0, 1, 2].map(|i| c[i] - p[i]), d)
        });
        let (lo, hi) = along.fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), t| {
            (lo.min(t), hi.max(t))
        });
        if !(lo.is_finite() && hi.is_finite()) {
            return Vec::new();
        }
        let margin = r.safe_r * 0.1;
        let (lo, hi) = (lo - margin, hi + margin);
        // Two unit vectors across the axis.
        let helper = if d[0].abs() < 0.9 {
            [1.0, 0.0, 0.0]
        } else {
            [0.0, 1.0, 0.0]
        };
        let cross = |a: [f64; 3], b: [f64; 3]| {
            [
                a[1] * b[2] - a[2] * b[1],
                a[2] * b[0] - a[0] * b[2],
                a[0] * b[1] - a[1] * b[0],
            ]
        };
        let u = cross(d, helper);
        let ul = dot(u, u).sqrt();
        if ul <= 0.0 {
            return Vec::new();
        }
        let u = u.map(|x| x / ul);
        let v = cross(d, u);
        let at = |t: f64, radius: f64, a: f64| {
            [0, 1, 2].map(|i| {
                p[i] + d[i] * t
                    + radius * (u[i] * pathcraft_geom::m::cos(a) + v[i] * pathcraft_geom::m::sin(a))
            })
        };
        let step = std::f64::consts::TAU / CIRCLE_SEGMENTS as f64;
        let mut out = vec![[at(lo, 0.0, 0.0), at(hi, 0.0, 0.0)]];
        let mut radii = vec![r.safe_r];
        if r.clearance_r > r.safe_r {
            radii.push(r.clearance_r);
        }
        for &radius in &radii {
            for t in [lo, hi] {
                for k in 0..CIRCLE_SEGMENTS {
                    let a = k as f64 * step;
                    out.push([at(t, radius, a), at(t, radius, a + step)]);
                }
            }
        }
        for k in 0..CYLINDER_SIDES {
            let a = k as f64 * std::f64::consts::TAU / CYLINDER_SIDES as f64;
            out.push([at(lo, r.safe_r, a), at(hi, r.safe_r, a)]);
        }
        out
    }
}

/// Chords of each end circle of the clearance cylinder in the 3D view.
pub const CIRCLE_SEGMENTS: usize = 48;
/// Lines along the clearance cylinder in the 3D view.
pub const CYLINDER_SIDES: usize = 8;

pub(super) fn field<'a>(v: &'a Value, path: &str, key: &str) -> Result<&'a Value, String> {
    v.get(key).ok_or_else(|| format!("{path}/{key} is missing"))
}

pub(super) fn text<'a>(v: &'a Value, path: &str, key: &str) -> Result<&'a str, String> {
    field(v, path, key)?
        .as_str()
        .ok_or_else(|| format!("{path}/{key} is not a string"))
}

pub(super) fn count(v: &Value, path: &str, key: &str) -> Result<usize, String> {
    field(v, path, key)?
        .as_u64()
        .and_then(|n| usize::try_from(n).ok())
        .ok_or_else(|| format!("{path}/{key} is not a count"))
}

fn finite(x: f32, path: &str) -> Result<f32, String> {
    if x.is_finite() {
        Ok(x)
    } else {
        Err(format!("{path} holds a non-finite number"))
    }
}

/// Little-endian `f32`s, each finite.
pub(super) fn floats(bytes: &[u8], at: &str) -> Result<Vec<f32>, String> {
    let (words, rest) = bytes.as_chunks::<4>();
    if !rest.is_empty() {
        return Err(format!("{at}: a number is cut short"));
    }
    words
        .iter()
        .map(|w| finite(f32::from_le_bytes(*w), at))
        .collect()
}

/// Little-endian `f32` triples from base64, each finite; at most `max` triples.
fn triples(v: &Value, path: &str, key: &str, max: usize) -> Result<Vec<[f32; 3]>, String> {
    let at = format!("{path}/{key}");
    let bytes = base64::decode(text(v, path, key)?).map_err(|e| format!("{at}: {e}"))?;
    if bytes.len() % 12 != 0 {
        return Err(format!(
            "{at}: {} bytes is not a whole number of points",
            bytes.len()
        ));
    }
    if bytes.len() / 12 > max {
        return Err(format!("{at}: more than {max} points"));
    }
    Ok(floats(&bytes, &at)?.as_chunks::<3>().0.to_vec())
}

/// The point `v[key]`: three finite numbers.
fn point(v: &Value, path: &str, key: &str) -> Result<[f64; 3], String> {
    let a = field(v, path, key)?
        .as_array()
        .filter(|a| a.len() == 3)
        .ok_or_else(|| format!("{path}/{key} is not a point"))?;
    let mut p = [0.0; 3];
    for (x, q) in a.iter().zip(p.iter_mut()) {
        *q = x
            .as_f64()
            .filter(|x| x.is_finite())
            .ok_or_else(|| format!("{path}/{key} holds a non-finite number"))?;
    }
    Ok(p)
}

/// A rotary setup's view (`rotary`): finite numbers, a unit axis direction, radii above 0 with
/// the clearance radius not inside the safe one, at most [`MAX_INDEX_POSITIONS`] operations.
fn rotary(v: &Value, path: &str) -> Result<Rotary, String> {
    let axis_point = point(v, path, "axis_point")?;
    let axis_dir = point(v, path, "axis_dir")?;
    let len = axis_dir.iter().map(|x| x * x).sum::<f64>().sqrt();
    if (len - 1.0).abs() > 1e-6 {
        return Err(format!("{path}/axis_dir is not a unit vector"));
    }
    let radius = |key: &str| {
        field(v, path, key)?
            .as_f64()
            .filter(|r| r.is_finite() && *r > 0.0)
            .ok_or_else(|| format!("{path}/{key} is not a radius above 0"))
    };
    let (safe_r, clearance_r) = (radius("safe_r")?, radius("clearance_r")?);
    if clearance_r < safe_r {
        return Err(format!("{path}/clearance_r lies inside safe_r"));
    }
    let list = field(v, path, "operations")?
        .as_array()
        .ok_or_else(|| format!("{path}/operations is not a list"))?;
    if list.len() > MAX_INDEX_POSITIONS {
        return Err(format!(
            "{path}/operations: more than {MAX_INDEX_POSITIONS}"
        ));
    }
    let operations = list
        .iter()
        .enumerate()
        .map(|(i, o)| {
            let at = format!("{path}/operations/{i}");
            let deg = field(o, &at, "deg")?
                .as_f64()
                .filter(|d| d.is_finite())
                .ok_or_else(|| format!("{at}/deg is not an angle"))?;
            Ok((text(o, &at, "op")?.to_owned(), deg))
        })
        .collect::<Result<Vec<_>, String>>()?;
    // The wrapped drawings, at most [`MAX_LINES`] chords together; a cylinder without laid
    // lines (the engine says why in an info) has none.
    let mut budget = MAX_LINES;
    let mut wrapped = Vec::new();
    if let Some(list) = v.get("wrapped") {
        let list = list
            .as_array()
            .ok_or_else(|| format!("{path}/wrapped is not a list"))?;
        if list.len() > MAX_INDEX_POSITIONS {
            return Err(format!("{path}/wrapped: more than {MAX_INDEX_POSITIONS}"));
        }
        for (i, w) in list.iter().enumerate() {
            let at = format!("{path}/wrapped/{i}");
            if w.get("lines_f32").is_none() {
                continue;
            }
            let pts = triples(w, &at, "lines_f32", budget.saturating_mul(2))?;
            if pts.len() % 2 != 0 {
                return Err(format!("{at}/lines_f32: an odd number of points"));
            }
            budget = budget.saturating_sub(pts.len() / 2);
            wrapped.push((
                text(w, &at, "op")?.to_owned(),
                pts.as_chunks::<2>().0.to_vec(),
            ));
        }
    }
    Ok(Rotary {
        joint: text(v, path, "joint")?.to_owned(),
        axis_point,
        axis_dir,
        safe_r,
        clearance_r,
        operations,
        wrapped,
    })
}

fn bounds(v: &Value, path: &str) -> Result<Bounds, String> {
    let b = Bounds {
        min: point(v, path, "min")?,
        max: point(v, path, "max")?,
    };
    if (0..3).any(|i| b.min[i] > b.max[i]) {
        return Err(format!("{path}: min is above max"));
    }
    Ok(b)
}

fn solid(
    v: &Value,
    path: &str,
    id: String,
    budget: &mut usize,
    line_budget: &mut usize,
) -> Result<Solid, String> {
    let vertices = triples(v, path, "vertices_f32", u32::MAX as usize)?;
    let at = format!("{path}/triangles_u32");
    let bytes =
        base64::decode(text(v, path, "triangles_u32")?).map_err(|e| format!("{at}: {e}"))?;
    if bytes.len() % 12 != 0 {
        return Err(format!(
            "{at}: {} bytes is not a whole number of triangles",
            bytes.len()
        ));
    }
    let n = bytes.len() / 12;
    *budget = budget
        .checked_sub(n)
        .ok_or_else(|| format!("{at}: more than {MAX_TRIANGLES} triangles in the scene"))?;
    let nv = vertices.len();
    let indices = bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|w| {
            let i = u32::from_le_bytes(*w);
            if i as usize >= nv {
                return Err(format!("{at}: index {i} past the {nv} vertices"));
            }
            Ok(i)
        })
        .collect::<Result<Vec<u32>, String>>()?;
    let triangles: Vec<[u32; 3]> = indices.as_chunks::<3>().0.to_vec();
    let faces = face_triangles(v, path, triangles.len())?;
    let planar_faces = planar_faces(v, path, triangles.len())?;
    if !faces.is_empty() && !planar_faces.is_empty() {
        return Err(format!(
            "{path}: both face_triangles and planar_faces; a part has one kind of faces"
        ));
    }
    let none = faces.is_empty() && planar_faces.is_empty();
    let faces_sha256 = match v.get("faces_sha256") {
        Some(_) if none => {
            return Err(format!(
                "{path}/faces_sha256: a file of faces, but no face_triangles or planar_faces"
            ));
        }
        Some(_) => text(v, path, "faces_sha256")?.to_owned(),
        None if none => String::new(),
        None => {
            return Err(format!(
                "{path}: faces, but no faces_sha256 says which file they count in"
            ));
        }
    };
    let (edges, edges_note) = edges(v, path, vertices.len(), faces.len(), line_budget)?;
    let count = faces.len().max(planar_faces.len());
    let face_kinds = face_kinds(v, path, count)?;
    Ok(Solid {
        id,
        vertices,
        triangles,
        faces,
        planar_faces,
        faces_sha256,
        edges,
        edges_note,
        face_kinds,
    })
}

/// A STEP solid's `edges` (absent: empty): each its vertices (at least two, below `vertices`)
/// and its faces (below `faces`); only beside `face_triangles`. Their chords count against
/// `line_budget`, the lines the scene has left ([`MAX_LINES`], AGENTS.md rule 3): past it the
/// part's edges are left out, with the note why, and the rest of the scene stays.
pub(super) fn edges(
    p: &Value,
    path: &str,
    vertices: usize,
    faces: usize,
    line_budget: &mut usize,
) -> Result<(Vec<Edge>, Option<String>), String> {
    let Some(list) = p.get("edges") else {
        return Ok((Vec::new(), None));
    };
    let at = format!("{path}/edges");
    if faces == 0 {
        return Err(format!("{at}: edges, but no face_triangles they bound"));
    }
    let list = list
        .as_array()
        .ok_or_else(|| format!("{at} is not a list"))?;
    let mut points = 0usize;
    let mut out = Vec::with_capacity(list.len().min(MAX_FACES));
    for (k, e) in list.iter().enumerate() {
        let ea = format!("{at}/{k}");
        let index_list = |key: &str, below: usize, what: &str| -> Result<Vec<u64>, String> {
            let l = e
                .get(key)
                .and_then(Value::as_array)
                .ok_or_else(|| format!("{ea}/{key} is not a list"))?;
            l.iter()
                .enumerate()
                .map(|(i, x)| {
                    x.as_u64()
                        .filter(|&x| usize::try_from(x).is_ok_and(|x| x < below))
                        .ok_or_else(|| format!("{ea}/{key}/{i} is no {what} of the {below}"))
                })
                .collect()
        };
        let vs = index_list("vertices", vertices, "vertex")?;
        if vs.len() < 2 {
            return Err(format!("{ea}/vertices: fewer than two points"));
        }
        // Chords: one fewer than the points.
        points = points.saturating_add(vs.len() - 1);
        if points > *line_budget {
            return Ok((
                Vec::new(),
                Some(format!(
                    "The part's edges have more than the {} lines the 3D view has left \
                     ({MAX_LINES} in all, drawings included), so they are not shown or picked",
                    *line_budget
                )),
            ));
        }
        let fs = index_list("faces", faces, "face")?;
        let vertices = vs
            .into_iter()
            .enumerate()
            .map(|(i, v)| {
                u32::try_from(v).map_err(|_| format!("{ea}/vertices/{i}: past the 32-bit range"))
            })
            .collect::<Result<_, _>>()?;
        out.push(Edge {
            vertices,
            faces: fs
                .into_iter()
                .filter_map(|f| usize::try_from(f).ok())
                .collect(),
        });
    }
    *line_budget = line_budget.saturating_sub(points);
    Ok((out, None))
}

/// A solid's `face_kinds` (absent: empty): one per face of its `count`, each a known kind, its
/// numbers finite, its neighbours faces of the solid other than itself, ascending.
fn face_kinds(p: &Value, path: &str, count: usize) -> Result<Vec<FaceKind>, String> {
    let Some(list) = p.get("face_kinds") else {
        return Ok(Vec::new());
    };
    let at = format!("{path}/face_kinds");
    let list = list
        .as_array()
        .ok_or_else(|| format!("{at} is not a list"))?;
    if list.len() != count {
        return Err(format!(
            "{at}: {} faces read, but the part has {count}",
            list.len()
        ));
    }
    list.iter()
        .enumerate()
        .map(|(k, f)| {
            let at = format!("{at}/{k}");
            let kind = match f.get("kind").and_then(Value::as_str) {
                Some("floor") => FaceKindName::Floor,
                Some("wall") => FaceKindName::Wall,
                Some("slope") => FaceKindName::Slope,
                Some("turned_away") => FaceKindName::TurnedAway,
                Some("curved") => FaceKindName::Curved,
                Some("empty") => FaceKindName::Empty,
                _ => return Err(format!("{at}/kind is no kind of face")),
            };
            let number = |key: &str| -> Result<Option<f64>, String> {
                match f.get(key) {
                    None | Some(Value::Null) => Ok(None),
                    Some(v) => v
                        .as_f64()
                        .filter(|x| x.is_finite())
                        .map(Some)
                        .ok_or_else(|| format!("{at}/{key} is not a finite number")),
                }
            };
            let near = f
                .get("neighbours")
                .and_then(Value::as_array)
                .ok_or_else(|| format!("{at}/neighbours is not a list"))?;
            let mut neighbours: Vec<usize> = Vec::with_capacity(near.len().min(count));
            for (i, n) in near.iter().enumerate() {
                let n = n
                    .as_u64()
                    .and_then(|n| usize::try_from(n).ok())
                    .filter(|&n| n < count && n != k && neighbours.last().is_none_or(|&l| l < n))
                    .ok_or_else(|| {
                        format!("{at}/neighbours/{i} is no other face of the {count}, ascending")
                    })?;
                neighbours.push(n);
            }
            Ok(FaceKind {
                kind,
                height: number("height")?,
                angle_deg: number("angle_deg")?,
                low: number("low")?,
                high: number("high")?,
                normal: match f.get("normal") {
                    None | Some(Value::Null) => None,
                    Some(n) => {
                        let xyz: Option<Vec<f64>> =
                            n.as_array().filter(|a| a.len() == 3).and_then(|a| {
                                a.iter()
                                    .map(|c| c.as_f64().filter(|x| x.is_finite()))
                                    .collect()
                            });
                        match xyz.as_deref() {
                            Some(&[x, y, z]) => Some([x, y, z]),
                            _ => return Err(format!("{at}/normal is not three finite numbers")),
                        }
                    }
                },
                neighbours,
            })
        })
        .collect()
}

/// A solid's `face_triangles` (absent: empty, a part without faces); they must add up to its
/// triangles.
fn face_triangles(p: &Value, path: &str, triangles: usize) -> Result<Vec<usize>, String> {
    let Some(list) = p.get("face_triangles") else {
        return Ok(Vec::new());
    };
    let at = format!("{path}/face_triangles");
    let list = list
        .as_array()
        .ok_or_else(|| format!("{at} is not a list"))?;
    if list.len() > MAX_FACES {
        return Err(format!("{at}: more than {MAX_FACES} faces"));
    }
    let mut total = 0usize;
    let mut out = Vec::with_capacity(list.len());
    for (i, n) in list.iter().enumerate() {
        let n = n
            .as_u64()
            .and_then(|n| usize::try_from(n).ok())
            .ok_or_else(|| format!("{at}/{i} is not a count"))?;
        total = total.saturating_add(n);
        out.push(n);
    }
    if total != triangles {
        return Err(format!(
            "{at}: {total} triangles, but the part has {triangles}"
        ));
    }
    Ok(out)
}

/// A mesh solid's `planar_faces` (absent: empty): lists of triangle indices, each ascending and
/// below `triangles`, no triangle in two faces, the faces ordered by their first triangles.
fn planar_faces(p: &Value, path: &str, triangles: usize) -> Result<Vec<Vec<u32>>, String> {
    let Some(list) = p.get("planar_faces") else {
        return Ok(Vec::new());
    };
    let at = format!("{path}/planar_faces");
    let list = list
        .as_array()
        .ok_or_else(|| format!("{at} is not a list"))?;
    if list.len() > MAX_FACES {
        return Err(format!("{at}: more than {MAX_FACES} faces"));
    }
    let mut seen = vec![false; triangles];
    let mut out: Vec<Vec<u32>> = Vec::with_capacity(list.len());
    for (k, face) in list.iter().enumerate() {
        let face = face
            .as_array()
            .ok_or_else(|| format!("{at}/{k} is not a list"))?;
        let mut tris = Vec::with_capacity(face.len().min(triangles));
        for (i, t) in face.iter().enumerate() {
            let t = t
                .as_u64()
                .and_then(|t| u32::try_from(t).ok())
                .filter(|&t| (t as usize) < triangles)
                .ok_or_else(|| format!("{at}/{k}/{i} is no triangle of the {triangles}"))?;
            let slot = seen
                .get_mut(t as usize)
                .ok_or_else(|| format!("{at}/{k}/{i} is no triangle of the {triangles}"))?;
            if std::mem::replace(slot, true) || tris.last().is_some_and(|&l| l >= t) {
                return Err(format!(
                    "{at}/{k}/{i}: triangle {t} out of order or in two faces"
                ));
            }
            tris.push(t);
        }
        match (tris.first(), out.last().and_then(|f| f.first())) {
            (None, _) => return Err(format!("{at}/{k}: a face without triangles")),
            (Some(a), Some(b)) if a <= b => {
                return Err(format!(
                    "{at}/{k}: the faces out of the order of their first triangles"
                ));
            }
            _ => {}
        }
        out.push(tris);
    }
    Ok(out)
}

fn toolpath(v: &Value) -> Result<Toolpath, String> {
    let path = "/toolpath";
    let n = count(v, path, "segments")?;
    if n > MAX_SEGMENTS {
        return Err(format!("{path}: {n} segments, more than {MAX_SEGMENTS}"));
    }
    let at = format!("{path}/points_f32");
    let bytes = base64::decode(text(v, path, "points_f32")?).map_err(|e| format!("{at}: {e}"))?;
    if bytes.len() != (n + 1) * 24 {
        return Err(format!(
            "{at}: {} bytes, but {n} segments need {}",
            bytes.len(),
            (n + 1) * 24
        ));
    }
    let points = floats(&bytes, &at)?
        .as_chunks::<6>()
        .0
        .iter()
        .map(|&[x, y, z, i, j, k]| PathPoint {
            tip: [x, y, z],
            axis: [i, j, k],
        })
        .collect();
    let at = format!("{path}/classes_u8");
    let classes = base64::decode(text(v, path, "classes_u8")?).map_err(|e| format!("{at}: {e}"))?;
    if classes.len() != n {
        return Err(format!("{at}: {} classes for {n} segments", classes.len()));
    }
    if let Some((i, b)) = classes
        .iter()
        .enumerate()
        .find(|(_, b)| MoveClass::from_byte(**b).is_none())
    {
        return Err(format!("{at}: segment {i} has the unknown class {b}"));
    }
    let mut totals = Vec::new();
    for (i, c) in field(v, path, "classes")?
        .as_array()
        .ok_or_else(|| format!("{path}/classes is not a list"))?
        .iter()
        .enumerate()
    {
        let p = format!("{path}/classes/{i}");
        let id = count(c, &p, "id")?;
        let class = u8::try_from(id)
            .ok()
            .and_then(MoveClass::from_byte)
            .ok_or_else(|| format!("{p}/id: unknown class {id}"))?;
        totals.push(ClassTotal {
            class,
            segments: count(c, &p, "segments")?,
            length: field(c, &p, "length")?.as_f64().unwrap_or(0.0),
        });
    }
    let mut blocks = Vec::new();
    for (i, b) in field(v, path, "blocks")?
        .as_array()
        .ok_or_else(|| format!("{path}/blocks is not a list"))?
        .iter()
        .enumerate()
    {
        let p = format!("{path}/blocks/{i}");
        let first = count(b, &p, "first")?;
        let cnt = count(b, &p, "count")?;
        if first.checked_add(cnt).is_none_or(|end| end > n) {
            return Err(format!("{p}: past the last segment"));
        }
        blocks.push(BlockSpan {
            op: text(b, &p, "op")?.to_owned(),
            first,
            count: cnt,
        });
    }
    let (lines, line_files, file_names) = match v.get("gcode") {
        Some(g) => gcode_lines(g, n)?,
        None => (Vec::new(), Vec::new(), BTreeMap::new()),
    };
    Ok(Toolpath {
        points,
        classes,
        totals,
        blocks,
        lines,
        line_files,
        file_names,
    })
}

/// A drawing's `curve_lines` (absent: empty); they must add up to its `lines` chords.
fn curve_lines(p: &Value, path: &str, lines: usize) -> Result<Vec<usize>, String> {
    let Some(list) = p.get("curve_lines") else {
        return Ok(Vec::new());
    };
    let at = format!("{path}/curve_lines");
    let list = list
        .as_array()
        .ok_or_else(|| format!("{at} is not a list"))?;
    if list.len() > MAX_CURVES {
        return Err(format!("{at}: more than {MAX_CURVES} curves"));
    }
    let mut total = 0usize;
    let mut out = Vec::with_capacity(list.len());
    for (i, n) in list.iter().enumerate() {
        let n = n
            .as_u64()
            .and_then(|n| usize::try_from(n).ok())
            .ok_or_else(|| format!("{at}/{i} is not a count"))?;
        total = total.saturating_add(n);
        out.push(n);
    }
    if total != lines {
        return Err(format!("{at}: {total} chords, but the drawing has {lines}"));
    }
    Ok(out)
}

/// A drawing's `curve_circle_diameters` (absent: empty): one finite, positive diameter for each
/// of its `circles` circles.
fn circle_diameters(p: &Value, path: &str, circles: usize) -> Result<Vec<f64>, String> {
    let Some(list) = p.get("curve_circle_diameters") else {
        return Ok(Vec::new());
    };
    let at = format!("{path}/curve_circle_diameters");
    let list = list
        .as_array()
        .ok_or_else(|| format!("{at} is not a list"))?;
    if list.len() != circles {
        return Err(format!(
            "{at}: {} diameters for the drawing's {circles} circles",
            list.len()
        ));
    }
    list.iter()
        .enumerate()
        .map(|(i, d)| {
            d.as_f64()
                .filter(|d| d.is_finite() && *d > 0.0)
                .ok_or_else(|| format!("{at}/{i} is not a positive number"))
        })
        .collect()
}

/// A drawing's `curve_circles` (absent: empty): strictly ascending indices of its `curves`
/// curves.
fn curve_circles(p: &Value, path: &str, curves: usize) -> Result<Vec<usize>, String> {
    let Some(list) = p.get("curve_circles") else {
        return Ok(Vec::new());
    };
    let at = format!("{path}/curve_circles");
    let list = list
        .as_array()
        .ok_or_else(|| format!("{at} is not a list"))?;
    if list.len() > curves {
        return Err(format!(
            "{at}: more circles than the drawing's {curves} curves"
        ));
    }
    let mut out: Vec<usize> = Vec::with_capacity(list.len());
    for (i, n) in list.iter().enumerate() {
        let n = n
            .as_u64()
            .and_then(|n| usize::try_from(n).ok())
            .filter(|&n| n < curves)
            .ok_or_else(|| format!("{at}/{i} is not one of the drawing's {curves} curves"))?;
        if out.last().is_some_and(|&last| last >= n) {
            return Err(format!("{at}/{i}: the list is not ascending"));
        }
        out.push(n);
    }
    Ok(out)
}

/// `toolpath.gcode`: one `u32` line per segment, the file runs in segment order, and each
/// file's name where a run gives it.
#[allow(clippy::type_complexity)]
fn gcode_lines(
    g: &Value,
    n: usize,
) -> Result<(Vec<u32>, Vec<(usize, usize)>, BTreeMap<usize, String>), String> {
    let path = "/toolpath/gcode";
    let at = format!("{path}/lines_u32");
    let bytes = base64::decode(text(g, path, "lines_u32")?).map_err(|e| format!("{at}: {e}"))?;
    if bytes.len() != n.saturating_mul(4) {
        return Err(format!("{at}: {} bytes for {n} segments", bytes.len()));
    }
    let lines = bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|w| u32::from_le_bytes(*w))
        .collect();
    let mut files = Vec::new();
    let mut names = BTreeMap::new();
    for (i, r) in field(g, path, "files")?
        .as_array()
        .ok_or_else(|| format!("{path}/files is not a list"))?
        .iter()
        .enumerate()
    {
        let p = format!("{path}/files/{i}");
        let first = count(r, &p, "first")?;
        let file = count(r, &p, "file")?;
        if first >= n.max(1) || files.last().is_some_and(|&(f, _)| first <= f) {
            return Err(format!(
                "{p}: segment {first} is out of order or past the last"
            ));
        }
        files.push((first, file));
        if let Some(name) = r
            .get("name")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
        {
            names.insert(file, name.to_owned());
        }
    }
    Ok((lines, files, names))
}

/// Each part's box as `view.scene` worked it out, in `f64` (`parts[].bbox`), in the scene's
/// frame: exact where the parts' `f32` points are only good to about 1e-7 of their size (the
/// stock placed around the part by its size, M2c.3). A box that is missing or does not read is
/// an error.
pub fn part_bboxes(v: &Value) -> Result<Vec<(String, Bounds)>, String> {
    field(v, "", "parts")?
        .as_array()
        .ok_or_else(|| "/parts is not a list".to_owned())?
        .iter()
        .enumerate()
        .map(|(i, p)| {
            let path = format!("/parts/{i}");
            let id = text(p, &path, "id")?.to_owned();
            let b = bounds(field(p, &path, "bbox")?, &format!("{path}/bbox"))?;
            Ok((id, b))
        })
        .collect()
}

impl Scene {
    /// The scene from the `value` of a `view.scene` result.
    pub fn from_value(v: &Value) -> Result<Scene, String> {
        let frame = match text(v, "", "frame")? {
            "workpiece" => Frame::Workpiece,
            "job" => Frame::Job,
            "operation" => Frame::Operation,
            other => return Err(format!("/frame: unknown frame `{other}`")),
        };
        let operation = match v.get("operation") {
            Some(_) => Some(text(v, "", "operation")?.to_owned()),
            None => None,
        };
        if (frame == Frame::Operation) != operation.is_some() {
            return Err("/operation: given with the operation frame alone".to_owned());
        }
        let rotary = match v.get("rotary") {
            Some(r) => Some(rotary(r, "/rotary")?),
            None => None,
        };
        let stock = match v.get("stock") {
            Some(s) => Some(bounds(s, "/stock")?),
            None => None,
        };
        let wcs_origin = match v.get("wcs_origin") {
            Some(_) => Some(point(v, "", "wcs_origin")?),
            None => None,
        };
        let mut solids = Vec::new();
        let mut drawings = Vec::new();
        let mut instances = Vec::new();
        let mut triangle_budget = MAX_TRIANGLES;
        let mut line_budget = MAX_LINES;
        for (i, p) in field(v, "", "parts")?
            .as_array()
            .ok_or_else(|| "/parts is not a list".to_owned())?
            .iter()
            .enumerate()
        {
            let path = format!("/parts/{i}");
            let id = text(p, &path, "id")?.to_owned();
            match text(p, &path, "kind")? {
                "solid" => {
                    let s = solid(p, &path, id.clone(), &mut triangle_budget, &mut line_budget)?;
                    instances.extend(part_instances(
                        p,
                        &path,
                        &id,
                        "triangles",
                        s.triangles.len(),
                    )?);
                    solids.push(s);
                }
                "drawing" => {
                    let pts = triples(p, &path, "lines_f32", line_budget.saturating_mul(2))?;
                    if pts.len() % 2 != 0 {
                        return Err(format!("{path}/lines_f32: an odd number of points"));
                    }
                    line_budget = line_budget.saturating_sub(pts.len() / 2);
                    let lines = pts.as_chunks::<2>().0.to_vec();
                    let curves = curve_lines(p, &path, lines.len())?;
                    if p.get("instances").is_some() && curves.is_empty() {
                        return Err(format!(
                            "{path}/instances: a drawing's instances need its curve_lines"
                        ));
                    }
                    instances.extend(part_instances(p, &path, &id, "curves", curves.len())?);
                    let circles = curve_circles(p, &path, curves.len())?;
                    let diameters = circle_diameters(p, &path, circles.len())?;
                    drawings.push(Drawing {
                        id,
                        lines,
                        curves,
                        circles,
                        diameters,
                    });
                }
                other => return Err(format!("{path}/kind: unknown part kind `{other}`")),
            }
        }
        let toolpath = match v.get("toolpath") {
            Some(t) => Some(toolpath(t)?),
            None => None,
        };
        Ok(Scene {
            setup: text(v, "", "setup")?.to_owned(),
            frame,
            wcs_origin,
            stock,
            solids,
            drawings,
            toolpath,
            instances,
            operation,
            rotary,
        })
    }

    /// The instance of part `part` whose run holds its triangle or curve `index`.
    pub fn instance_of(&self, part: &str, index: usize) -> Option<&Instance> {
        self.instances
            .iter()
            .find(|i| i.part == part && i.holds(index))
    }
}

/// The instances of part `id` (`p`, at `path`) whose runs of `key` (`triangles` or `curves`)
/// must add up to `total`; none when the part has none. Every count, id and box is checked.
fn part_instances(
    p: &Value,
    path: &str,
    id: &str,
    key: &str,
    total: usize,
) -> Result<Vec<Instance>, String> {
    let Some(list) = p.get("instances") else {
        return Ok(Vec::new());
    };
    let at = format!("{path}/instances");
    let list = list
        .as_array()
        .ok_or_else(|| format!("{at} is not a list"))?;
    if list.len() > MAX_INSTANCES {
        return Err(format!("{at}: more than {MAX_INSTANCES} instances"));
    }
    let mut out = Vec::with_capacity(list.len());
    let mut first = 0usize;
    for (k, inst) in list.iter().enumerate() {
        let here = format!("{at}/{k}");
        let count = count(inst, &here, key)?;
        out.push(Instance {
            part: id.to_owned(),
            id: text(inst, &here, "id")?.to_owned(),
            bounds: bounds(field(inst, &here, "bbox")?, &format!("{here}/bbox"))?,
            first,
            count,
        });
        first = first
            .checked_add(count)
            .ok_or_else(|| format!("{here}/{key}: too many"))?;
    }
    if first != total {
        return Err(format!(
            "{at}: the instances hold {first} {key}, but the part has {total}"
        ));
    }
    Ok(out)
}
