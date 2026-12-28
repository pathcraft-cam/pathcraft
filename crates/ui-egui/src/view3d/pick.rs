//! Picking in the 3D view (M2b.6): what lies under the pointer, a part, a contour of a drawing
//! or a toolpath segment. Pure geometry on the scene `view.scene` returned and on the playback
//! path `sim.stock` returned; no renderer and no CAM logic. What a pick is used for (the
//! inspector, an operation's geometry selection, the G-code line) is the shell's
//! (`crate::selection`).
//!
//! Source: the view is orthographic, so the ray through a pixel runs along the view direction
//! ([`super::camera::Camera::ray`], the inverse of its projection; Shirley and Marschner,
//! *Fundamentals of Computer Graphics*, 3rd ed., §7.1). Parts: the nearest hit of that ray on
//! their triangles, through the part's bounding volume hierarchy (`pathcraft_mesh::Bvh::ray_hit`:
//! slab test and Möller–Trumbore). Lines (drawing chords, toolpath segments): the distance from
//! the pointer to the segment projected onto the view plane, the point–segment distance of
//! C. Ericson, "Real-Time Collision Detection" (2005), ch. 5.1.2, within a radius in pixels.
//!
//! The rules, so a pick is the same on every run (no hash order, no threads):
//!
//! * a line within the radius beats a part; among lines the nearest to the pointer on screen
//!   wins; lines within half a pixel of each other there are a tie, which goes to the one
//!   nearer to the eye, then to drawings before the toolpath, then to the lower index;
//! * a line behind a part's surface (by more than the radius) is hidden by it and not picked;
//! * only what is drawn is picked: solids while *Part* is on, toolpath classes the legend shows
//!   (of the operation shown alone, when one is, M2b.21), during playback the path run so far
//!   (instead of the preview);
//! * only the kinds [`PickFilter::kinds`] lets through are picked (every kind in the view; the
//!   geometry mode picks with its own rules, [`super::Choosing`] and M2c.12's chips); the rules
//!   above apply among them, and a part left out still hides what lies behind it while it is
//!   drawn.

use super::camera::Camera;
use super::filter::PickKind;
use super::filter::PickKinds;
use super::playback::SimData;
use super::scene::Bounds;
use super::scene::Drawing;
use super::scene::Scene;
use super::scene::Toolpath;
use pathcraft_engine::preview::MoveClass;
use pathcraft_engine::sim::ARC_FLAG;
use pathcraft_engine::sim::seg;
use pathcraft_geom::Vec3;
use pathcraft_mesh::Bvh;
use pathcraft_mesh::Mesh;
use std::sync::OnceLock;

/// The pick radius around the pointer, in points.
pub const PICK_RADIUS: f64 = 6.0;

/// Most chords an outline of a picked item draws; a longer item is drawn with every k-th one
/// (it is a highlight, the item itself is unchanged).
pub const MAX_OUTLINE: usize = 20_000;

type V3 = [f64; 3];

fn dot(a: V3, b: V3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn f(p: &[f32; 3]) -> V3 {
    p.map(f64::from)
}

/// A picked toolpath segment.
#[derive(Debug, Clone, PartialEq)]
pub struct SegmentPick {
    /// The segment's index: in the preview, or in the playback path when `step` is set.
    pub index: usize,
    /// Its move class (the preview's; `None` for the playback path).
    pub class: Option<MoveClass>,
    /// Rapid (G0) or not, for the playback path.
    pub rapid: bool,
    /// The operation it belongs to (the preview's blocks).
    pub op: Option<String>,
    /// The file (an index into `job.run`'s files) and 1-based line that wrote it, when known.
    pub line: Option<(usize, usize)>,
    /// That file's name, as `job.run` names it (`T1`, or `3.T1` when a tool comes back), when
    /// known.
    pub file: Option<String>,
    /// During playback: the steps run once this segment has run (the position to move to).
    pub step: Option<usize>,
    /// Its end points, for the highlight.
    pub from: V3,
    pub to: V3,
}

/// What is under the pointer.
#[derive(Debug, Clone, PartialEq)]
pub enum Picked {
    /// A 3D part (a solid of the scene).
    Part {
        id: String,
    },
    /// Curve `curve` (a `geometry.select.curves` index) of drawing `part`.
    Contour {
        part: String,
        curve: usize,
    },
    Segment(SegmentPick),
    /// Face `face` (a `geometry.select.faces` index) of the solid `part` (M2h.11): picked only
    /// while an operation that reads faces chooses its geometry ([`super::Choosing`]); the
    /// view's own pick takes the part.
    Face {
        part: String,
        face: usize,
    },
    /// B-rep edge `edge` (a `geometry.select.edges` index) of the STEP solid `part` (M2j.17):
    /// picked only while a chamfer chooses its edges ([`super::Choosing`]).
    Edge {
        part: String,
        edge: usize,
    },
    /// Instance `instance` of part `part` (M5.20, `view.scene`'s `instances`): a solid's or a
    /// drawing's copy placed on the stock by nesting.
    Instance {
        part: String,
        instance: String,
    },
}

impl Picked {
    /// One line for the hover tooltip and the inspector.
    pub fn describe(&self) -> String {
        match self {
            Picked::Part { id } => format!("Part {id}"),
            Picked::Instance { part, instance } => format!("Instance {instance} of {part}"),
            // Numbered from 1, as the editors number them (M2b.15).
            Picked::Contour { part, curve } => format!(
                "Contour {} of {part}",
                crate::labels::contour_number(*curve)
            ),
            // Numbered from 1 as contours are; the job file counts from 0.
            Picked::Face { part, face } => {
                format!("Face {} of {part}", crate::labels::contour_number(*face))
            }
            Picked::Edge { part, edge } => {
                format!("Edge {} of {part}", crate::labels::contour_number(*edge))
            }
            Picked::Segment(s) => {
                let mut t = format!("Segment {}", s.index);
                match (s.class, s.step) {
                    (Some(c), _) => t.push_str(&format!(" · {}", super::class_label(c))),
                    (None, _) if s.rapid => t.push_str(" · rapid"),
                    (None, _) => t.push_str(" · feed"),
                }
                if let Some(op) = &s.op {
                    t.push_str(&format!(" · {op}"));
                }
                if let Some(k) = s.step {
                    t.push_str(&format!(" · step {k}"));
                }
                match (s.line, &s.file) {
                    (Some((_, l)), Some(name)) => t.push_str(&format!(" · G-code {name} line {l}")),
                    (Some((0, l)), None) => t.push_str(&format!(" · G-code line {l}")),
                    (Some((file, l)), None) => t.push_str(&format!(
                        " · G-code file {} line {l}",
                        file.saturating_add(1)
                    )),
                    (None, _) => t.push_str(" · no G-code line (calculate the program)"),
                }
                t
            }
        }
    }
}

/// Where the ray through the pointer meets the nearest solid ([`PickScene::solid_at`]).
#[derive(Debug, Clone, PartialEq)]
pub struct SolidHit {
    /// The solid's (the part's) id.
    pub part: String,
    /// The triangle's index in the solid's mesh, and its corners (scene frame, mm).
    pub triangle: usize,
    pub corners: [V3; 3],
    /// The point hit.
    pub point: V3,
}

/// A solid of the scene with its mesh, and its BVH once a pick needed it.
#[derive(Debug, Clone)]
struct Solid {
    id: String,
    bounds: Option<Bounds>,
    mesh: Option<Mesh>,
    /// Built on the first pick; `Err` when the mesh does not index (it is then not picked).
    bvh: Option<Result<Bvh, String>>,
    /// Built when the part is first outlined (M2g.6).
    edges: Option<super::outline::Edges>,
    /// The index after each face's last triangle (`scene::Solid::faces` summed up): face `k`
    /// is the triangles `face_ends[k-1]..face_ends[k]`. Empty for a mesh part and a part
    /// without faces.
    face_ends: Vec<usize>,
    /// A mesh part's planar faces (`scene::Solid::planar_faces`): face `k` is the triangles
    /// `face_sets[k]`, and a selection names it by its first triangle. Empty for a STEP part.
    face_sets: Vec<Vec<u32>>,
    /// With `face_sets`: each triangle's face, `None` for a triangle on no planar face.
    face_of_set: Vec<Option<u32>>,
    /// The file the faces count in (`scene::Solid::faces_sha256`).
    faces_sha256: String,
    /// Each face read against +Z (`scene::Solid::face_kinds`); empty when the scene does not
    /// say.
    face_kinds: Vec<super::scene::FaceKind>,
    /// Each face's boundary, worked out when it is first outlined.
    face_edges: Vec<OnceLock<Vec<[V3; 2]>>>,
    /// A STEP part's B-rep edges (`scene::Solid::edges`, M2j.13); empty for a mesh part.
    brep_edges: Vec<super::scene::Edge>,
    /// Why the scene's edges of the part are left out (too many, a mesh that does not index).
    edges_why: Option<String>,
}

/// What can be picked in a loaded scene: its solids (with their BVHs, built when first
/// needed), drawings and toolpath, kept from the decoded scene, and the bounds of every
/// [`CHUNK`] lines of each, so a pick looks only at the runs of lines near the pointer.
#[derive(Debug, Clone)]
pub struct PickScene {
    solids: Vec<Solid>,
    pub drawings: Vec<Drawing>,
    pub toolpath: Option<Toolpath>,
    drawing_boxes: Vec<Vec<Bounds>>,
    path_boxes: Vec<Bounds>,
    /// The parts' placed instances (M5.20).
    instances: Vec<super::scene::Instance>,
    /// The playback path's, for the path of this many segments ([`PickScene::set_playback`]).
    playback_boxes: Option<(usize, Vec<Bounds>)>,
}

/// Lines per culling box.
pub const CHUNK: usize = 256;

/// The bounds of each run of [`CHUNK`] lines; `line(i)` gives line `i`'s ends.
fn chunk_boxes(n: usize, line: impl Fn(usize) -> Option<(V3, V3)>) -> Vec<Bounds> {
    (0..n.div_ceil(CHUNK))
        .map(|k| {
            let ends = (k * CHUNK..((k + 1) * CHUNK).min(n))
                .filter_map(&line)
                .flat_map(|(a, b)| [a, b]);
            // A run without lines (cannot happen for k < n / CHUNK) is a point at the origin,
            // which only costs a look.
            Bounds::of(ends).unwrap_or(Bounds::point([0.0; 3]))
        })
        .collect()
}

/// The indices of the lines in the runs whose box comes within `tol` of `p` on the view plane:
/// an orthographic projection of a box is a rectangle about its centre's, as wide as the
/// box's half extents along the screen axes. Without boxes (or with too few), every line.
fn near_lines<'a>(
    boxes: &'a [Bounds],
    plane: &'a Plane,
    p: [f64; 2],
    tol: f64,
    n: usize,
) -> Box<dyn Iterator<Item = usize> + 'a> {
    if boxes.len() != n.div_ceil(CHUNK) {
        return Box::new(0..n);
    }
    Box::new(
        boxes
            .iter()
            .enumerate()
            .filter(move |(_, b)| {
                let c = plane.map(b.center());
                let e = [0, 1, 2].map(|k| (b.max[k] - b.min[k]) / 2.0);
                let reach = |v: V3| v[0].abs() * e[0] + v[1].abs() * e[1] + v[2].abs() * e[2];
                (c[0] - p[0]).abs() <= reach(plane.r) + tol
                    && (c[1] - p[1]).abs() <= reach(plane.u) + tol
            })
            .flat_map(move |(k, _)| k * CHUNK..((k + 1) * CHUNK).min(n)),
    )
}

/// What a pick looks at: whether solids are drawn, which toolpath classes are hidden, the
/// playback path when one is open (it replaces the preview), and the kinds the selection
/// filter lets through.
#[derive(Debug, Clone, Copy)]
pub struct PickFilter<'a> {
    /// Solids are drawn (*Part* is on): they are picked, and hide what lies behind them.
    pub solids: bool,
    /// The kinds picked: a kind left out is not picked, whatever is drawn (the view passes
    /// every kind: outside the geometry mode there is no filter, M2c.12).
    pub kinds: PickKinds,
    pub hidden: &'a [MoveClass],
    /// Only this operation's preview segments are drawn (M2b.21: the others hidden), and only
    /// they are picked.
    pub only_op: Option<&'a str>,
    /// The operations hidden (M2d.4, M2g.2): their preview segments are not drawn, and not
    /// picked.
    pub off_ops: &'a [String],
    /// The parts hidden with the eye on their row (M2g.2): not drawn, so not picked, and they
    /// hide nothing behind them.
    pub hidden_parts: &'a [String],
    /// The playback path and the segments run so far.
    pub playback: Option<(&'a SimData, usize)>,
}

/// The best line under the pointer so far.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Near {
    dist: f64,
    depth: f64,
    /// 0 drawing, 1 toolpath.
    kind: u8,
    owner: usize,
    index: usize,
}

impl Near {
    /// Nearer on screen; distances within `tie` of each other (rounding, a line crossing
    /// another under the pointer) count as equal and go to the one nearer to the eye.
    fn better_than(&self, o: &Near, tie: f64) -> bool {
        if (self.dist - o.dist).abs() > tie {
            return self.dist < o.dist;
        }
        if self.depth != o.depth {
            return self.depth > o.depth;
        }
        (self.kind, self.owner, self.index) < (o.kind, o.owner, o.index)
    }
}

/// The camera's view plane: screen right, up, and towards the eye, about the target.
struct Plane {
    r: V3,
    u: V3,
    d: V3,
    target: V3,
}

impl Plane {
    fn of(c: &Camera) -> Plane {
        let (r, u, d) = c.basis();
        Plane {
            r,
            u,
            d,
            target: c.target,
        }
    }

    /// Screen x, y (mm on the view plane) and depth (larger is nearer the eye).
    fn map(&self, p: V3) -> [f64; 3] {
        let q = sub(p, self.target);
        [dot(self.r, q), dot(self.u, q), dot(self.d, q)]
    }
}

/// Distance from `p` to the segment `a`–`b` on the view plane, and the depth there.
fn line_distance(p: [f64; 2], a: [f64; 3], b: [f64; 3]) -> (f64, f64) {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let len2 = dx * dx + dy * dy;
    let t = if len2 > 0.0 {
        (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / len2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let (x, y) = (a[0] + dx * t, a[1] + dy * t);
    let dist = ((p[0] - x) * (p[0] - x) + (p[1] - y) * (p[1] - y)).sqrt();
    (dist, a[2] + (b[2] - a[2]) * t)
}

/// Visits the lines `a`–`b` within `tol` of `p` on the view plane, keeping the best.
fn scan(
    plane: &Plane,
    p: [f64; 2],
    tol: f64,
    lines: impl Iterator<Item = (usize, V3, V3)>,
    kind: u8,
    owner: usize,
    best: &mut Option<Near>,
) {
    for (index, a, b) in lines {
        let (a, b) = (plane.map(a), plane.map(b));
        // Cheap reject on the screen box first.
        if a[0].min(b[0]) > p[0] + tol
            || a[0].max(b[0]) < p[0] - tol
            || a[1].min(b[1]) > p[1] + tol
            || a[1].max(b[1]) < p[1] - tol
        {
            continue;
        }
        let (dist, depth) = line_distance(p, a, b);
        if !(dist <= tol && depth.is_finite()) {
            continue;
        }
        let n = Near {
            dist,
            depth,
            kind,
            owner,
            index,
        };
        // Half a pixel (the radius is PICK_RADIUS pixels).
        let tie = 0.5 * tol / PICK_RADIUS;
        if best.is_none_or(|o| n.better_than(&o, tie)) {
            *best = Some(n);
        }
    }
}

impl PickScene {
    /// Keeps what can be picked of a decoded scene.
    pub fn new(scene: Scene) -> PickScene {
        let solids = scene
            .solids
            .into_iter()
            .map(|s| {
                let bounds = Bounds::of(s.vertices.iter().map(f));
                let vertices = s
                    .vertices
                    .iter()
                    .map(|v| Vec3::new(f64::from(v[0]), f64::from(v[1]), f64::from(v[2])))
                    .collect();
                let mesh = Mesh::new(vertices, s.triangles).ok();
                // The decoded scene's runs add up to the triangles; a mesh that does not
                // index has no faces to pick either.
                let face_ends: Vec<usize> = match &mesh {
                    Some(_) => s
                        .faces
                        .iter()
                        .scan(0usize, |end, &n| {
                            *end = end.saturating_add(n);
                            Some(*end)
                        })
                        .collect(),
                    None => Vec::new(),
                };
                let face_sets = if mesh.is_some() {
                    s.planar_faces
                } else {
                    Vec::new()
                };
                let mut face_of_set = vec![
                    None;
                    if face_sets.is_empty() {
                        0
                    } else {
                        mesh.as_ref().map_or(0, Mesh::triangle_count)
                    }
                ];
                for (k, set) in face_sets.iter().enumerate() {
                    for &t in set {
                        if let (Some(slot), Ok(k)) =
                            (face_of_set.get_mut(t as usize), u32::try_from(k))
                        {
                            *slot = Some(k);
                        }
                    }
                }
                let count = face_ends.len().max(face_sets.len());
                let mesh_ok = mesh.is_some();
                Solid {
                    id: s.id,
                    bounds,
                    mesh,
                    bvh: None,
                    edges: None,
                    face_edges: (0..count).map(|_| OnceLock::new()).collect(),
                    face_ends,
                    face_sets,
                    face_of_set,
                    faces_sha256: s.faces_sha256,
                    face_kinds: s.face_kinds,
                    edges_why: match s.edges_note {
                        Some(n) => Some(n),
                        None if !mesh_ok && !s.edges.is_empty() => Some(
                            "The 3D view could not index the part's mesh for picking, so its \
                             edges cannot be picked"
                                .to_owned(),
                        ),
                        None => None,
                    },
                    brep_edges: if mesh_ok { s.edges } else { Vec::new() },
                }
            })
            .collect();
        let drawing_boxes = scene
            .drawings
            .iter()
            .map(|d| chunk_boxes(d.lines.len(), |i| d.lines.get(i).map(|[a, b]| (f(a), f(b)))))
            .collect();
        let path_boxes = scene.toolpath.as_ref().map_or_else(Vec::new, |t| {
            chunk_boxes(t.segments(), |i| {
                Some((f(&t.points.get(i)?.tip), f(&t.points.get(i + 1)?.tip)))
            })
        });
        PickScene {
            solids,
            drawings: scene.drawings,
            toolpath: scene.toolpath,
            drawing_boxes,
            path_boxes,
            playback_boxes: None,
            instances: scene.instances,
        }
    }

    /// The instance of part `part` whose run holds its triangle or curve `index`.
    pub fn instance_of(&self, part: &str, index: usize) -> Option<&super::scene::Instance> {
        self.instances
            .iter()
            .find(|i| i.part == part && i.holds(index))
    }

    /// The parts' placed instances (M5.20), part after part.
    pub fn instances(&self) -> &[super::scene::Instance] {
        &self.instances
    }

    /// The same scene without its culling boxes: every line is looked at (the tests' reference).
    #[cfg(test)]
    pub(crate) fn without_culling(mut self) -> PickScene {
        self.drawing_boxes.clear();
        self.path_boxes.clear();
        self.playback_boxes = None;
        self
    }

    /// Indexes the playback path (`None`: no playback), so picks during playback look only
    /// near the pointer.
    pub fn set_playback(&mut self, sim: Option<&SimData>) {
        self.playback_boxes = sim.map(|s| {
            let n = s.classes.len();
            let boxes = chunk_boxes(n, |i| {
                Some((f(&s.points.get(i)?.tip), f(&s.points.get(i + 1)?.tip)))
            });
            (n, boxes)
        });
    }

    /// Whether a solid or drawing with this id is in the scene.
    pub fn has_part(&self, id: &str) -> bool {
        self.solids.iter().any(|s| s.id == id) || self.drawings.iter().any(|d| d.id == id)
    }

    /// The silhouette of the solid `id` seen along `eye` (towards the eye), the outline of a
    /// selected part (M2g.6, [`super::outline`]); empty for no such solid. Its edges are built
    /// on the first call.
    pub fn silhouette(&mut self, id: &str, eye: V3) -> Vec<[V3; 2]> {
        let Some(s) = self.solids.iter_mut().find(|s| s.id == id) else {
            return Vec::new();
        };
        let mesh = &s.mesh;
        let edges = s.edges.get_or_insert_with(|| {
            mesh.as_ref()
                .map_or_else(super::outline::Edges::default, |m| {
                    let v: Vec<V3> = m.vertices().iter().map(|p| [p.x, p.y, p.z]).collect();
                    super::outline::Edges::new(&v, m.triangles())
                })
        });
        edges.silhouette(eye)
    }

    /// The drawing with this id.
    pub fn drawing(&self, id: &str) -> Option<&Drawing> {
        self.drawings.iter().find(|d| d.id == id)
    }

    /// The scene's drawing, when it has exactly one.
    pub fn only_drawing(&self) -> Option<&Drawing> {
        match self.drawings.as_slice() {
            [only] => Some(only),
            _ => None,
        }
    }

    /// The nearest solid hit of the ray through `ndc`: (solid index, depth towards the eye, the
    /// hit's triangle and point).
    fn solid_ray_hit(
        &mut self,
        camera: &Camera,
        aspect: f64,
        ndc: [f64; 2],
        hidden: &[String],
    ) -> Option<(usize, f64, pathcraft_mesh::RayHit)> {
        let ray = camera.ray(ndc, aspect);
        let origin = Vec3::new(ray.origin[0], ray.origin[1], ray.origin[2]);
        let dir = Vec3::new(ray.dir[0], ray.dir[1], ray.dir[2]);
        let plane = Plane::of(camera);
        let mut best: Option<(usize, f64, pathcraft_mesh::RayHit)> = None;
        for (i, s) in self.solids.iter_mut().enumerate() {
            if hidden.contains(&s.id) {
                continue;
            }
            let Some(mesh) = &s.mesh else { continue };
            let bvh = s
                .bvh
                .get_or_insert_with(|| Bvh::new(mesh).map_err(|e| e.to_string()));
            let Ok(bvh) = bvh else { continue };
            let Some(hit) = bvh.ray_hit(origin, dir) else {
                continue;
            };
            let depth = plane.map([hit.point.x, hit.point.y, hit.point.z])[2];
            if best.is_none_or(|(_, d, _)| depth > d) {
                best = Some((i, depth, hit));
            }
        }
        best
    }

    /// The solid nearest to the eye under normalised device point `ndc` (−1…1, +y up) in a view
    /// of `aspect`, and where the ray meets it: what *Lay flat* picks a face of (M2e.6,
    /// [`super::face`]). `None` for empty space, a hostile query or a scene without solids.
    /// Parts in `hidden` (M2g.2) are not met.
    pub fn solid_at(
        &mut self,
        camera: &Camera,
        aspect: f64,
        ndc: [f64; 2],
        hidden: &[String],
    ) -> Option<SolidHit> {
        if !(ndc.iter().all(|x| x.is_finite()) && aspect.is_finite() && aspect > 0.0) {
            return None;
        }
        let (i, _, hit) = self.solid_ray_hit(camera, aspect, ndc, hidden)?;
        let s = self.solids.get(i)?;
        let corners = s.mesh.as_ref()?.triangle(hit.triangle)?;
        Some(SolidHit {
            part: s.id.clone(),
            triangle: hit.triangle,
            corners: corners.map(|v| [v.x, v.y, v.z]),
            point: [hit.point.x, hit.point.y, hit.point.z],
        })
    }

    /// The mesh of the solid with this id, as the scene gave it (scene frame, mm).
    pub fn solid_mesh(&self, id: &str) -> Option<&Mesh> {
        self.solids
            .iter()
            .find(|s| s.id == id)
            .and_then(|s| s.mesh.as_ref())
    }

    /// What lies under normalised device point `ndc` (−1…1, +y up) in a view of `aspect`,
    /// within `tol` mm on the view plane (the pick radius in pixels times the size of a pixel).
    /// `None` for empty space, a hostile query (NaN, infinite) or an empty scene.
    pub fn pick(
        &mut self,
        camera: &Camera,
        aspect: f64,
        ndc: [f64; 2],
        tol: f64,
        filter: PickFilter<'_>,
    ) -> Option<Picked> {
        if !(ndc.iter().all(|x| x.is_finite())
            && aspect.is_finite()
            && aspect > 0.0
            && tol.is_finite()
            && tol >= 0.0)
        {
            return None;
        }
        let plane = Plane::of(camera);
        let p = [
            ndc[0] * camera.half_height * aspect,
            ndc[1] * camera.half_height,
        ];
        let mut best: Option<Near> = None;
        // A drawing whose scene does not say which chords make which curve has no contours to
        // pick.
        let contours = filter.kinds.contains(PickKind::Contour);
        for (k, d) in self.drawings.iter().enumerate().filter(|(_, d)| {
            contours && !d.curves.is_empty() && !filter.hidden_parts.contains(&d.id)
        }) {
            let boxes = self.drawing_boxes.get(k).map_or(&[][..], Vec::as_slice);
            let lines = near_lines(boxes, &plane, p, tol, d.lines.len()).filter_map(|i| {
                let [a, b] = d.lines.get(i)?;
                Some((i, f(a), f(b)))
            });
            scan(&plane, p, tol, lines, 0, k, &mut best);
        }
        let segments = filter.kinds.contains(PickKind::Segment);
        match filter.playback {
            _ if !segments => {}
            Some((sim, upto)) => {
                let rapids = !filter.hidden.contains(&MoveClass::Rapid);
                let n = sim.classes.len();
                let boxes = match &self.playback_boxes {
                    Some((m, b)) if *m == n => b.as_slice(),
                    _ => &[],
                };
                let lines = near_lines(boxes, &plane, p, tol, n)
                    .take_while(|&i| i < upto)
                    .filter(|&i| {
                        sim.classes.get(i).is_some_and(|&c| {
                            let c = c & !ARC_FLAG;
                            c == seg::FEED || (c == seg::RAPID && rapids)
                        })
                    })
                    .filter_map(|i| {
                        let a = sim.points.get(i)?;
                        let b = sim.points.get(i + 1)?;
                        Some((i, f(&a.tip), f(&b.tip)))
                    });
                scan(&plane, p, tol, lines, 1, 0, &mut best);
            }
            None => {
                if let Some(t) = &self.toolpath {
                    let lines = near_lines(&self.path_boxes, &plane, p, tol, t.segments())
                        .filter(|&i| {
                            t.classes.get(i).is_some_and(|&c| {
                                MoveClass::from_byte(c).is_some_and(|c| !filter.hidden.contains(&c))
                            }) && filter.only_op.is_none_or(|op| t.op_of(i) == Some(op))
                                && t.op_of(i)
                                    .is_none_or(|op| !filter.off_ops.iter().any(|o| o == op))
                        })
                        .filter_map(|i| {
                            let a = t.points.get(i)?;
                            let b = t.points.get(i + 1)?;
                            Some((i, f(&a.tip), f(&b.tip)))
                        });
                    scan(&plane, p, tol, lines, 1, 0, &mut best);
                }
            }
        }
        let hit = if filter.solids {
            self.solid_ray_hit(camera, aspect, ndc, filter.hidden_parts)
                .map(|(i, depth, h)| (i, depth, h.triangle))
        } else {
            None
        };
        // A line hidden behind a surface is not picked.
        let best = best.filter(|n| hit.is_none_or(|(_, depth, _)| n.depth >= depth - tol));
        let parts = filter.kinds.contains(PickKind::Part);
        match (best, hit) {
            (Some(n), _) if n.kind == 0 => {
                let d = self.drawings.get(n.owner)?;
                let curve = d.curve_of(n.index)?;
                // A drawing's copy placed by nesting is picked as that copy (M5.20).
                match self.instance_of(&d.id, curve).filter(|_| parts) {
                    Some(i) => Some(Picked::Instance {
                        part: d.id.clone(),
                        instance: i.id.clone(),
                    }),
                    None => Some(Picked::Contour {
                        part: d.id.clone(),
                        curve,
                    }),
                }
            }
            (Some(n), _) => Some(Picked::Segment(match filter.playback {
                Some((sim, _)) => playback_segment(sim, n.index)?,
                None => preview_segment(self.toolpath.as_ref()?, n.index)?,
            })),
            (None, Some((i, _, triangle))) if parts => {
                let id = self.solids.get(i)?.id.clone();
                match self.instance_of(&id, triangle) {
                    Some(inst) => Some(Picked::Instance {
                        part: id,
                        instance: inst.id.clone(),
                    }),
                    None => Some(Picked::Part { id }),
                }
            }
            (None, Some(_)) => None,
            (None, None) => None,
        }
    }

    /// How many faces the solid `part` has (M2h.11): 0 for a part without faces (a mesh), a
    /// drawing or no such part.
    pub fn face_count(&self, part: &str) -> usize {
        self.solid(part).map_or(0, Solid::face_count)
    }

    /// What a `geometry.select.faces` selection records for face `face` of solid `part`: the
    /// face's index for a STEP part, its first triangle for a mesh part (M2h.11); `None` for no
    /// such face.
    pub fn face_entry(&self, part: &str, face: usize) -> Option<usize> {
        self.solid(part)?.face_entry(face)
    }

    /// The face of solid `part` that the selection entry `entry` names (see
    /// [`Self::face_entry`]): any triangle of a mesh part's face names it.
    pub fn face_named(&self, part: &str, entry: usize) -> Option<usize> {
        self.solid(part)?.face_named(entry)
    }

    /// The SHA-256 of the part file the faces of solid `part` count in; `None` for a part
    /// without faces.
    pub fn faces_sha256(&self, part: &str) -> Option<&str> {
        self.solid(part)
            .filter(|s| s.face_count() > 0)
            .map(|s| s.faces_sha256.as_str())
    }

    /// Face `face` of solid `part` read against +Z (`view.scene`'s `face_kinds`, M2j.8);
    /// `None` for no such face and when the scene does not say.
    pub fn face_kind(&self, part: &str, face: usize) -> Option<&super::scene::FaceKind> {
        self.solid(part)?.face_kinds.get(face)
    }

    /// Whether a solid with this id is in the scene.
    pub fn has_solid(&self, id: &str) -> bool {
        self.solid(id).is_some()
    }

    fn solid(&self, id: &str) -> Option<&Solid> {
        self.solids.iter().find(|s| s.id == id)
    }

    /// The corners of the triangles of face `face` of solid `part` (scene frame, mm); empty
    /// for no such face.
    pub fn face_triangles(&self, part: &str, face: usize) -> impl Iterator<Item = [V3; 3]> + '_ {
        let solid = self.solid(part);
        let run = solid.map(|s| s.face_tris(face)).unwrap_or_default();
        let mesh = solid.and_then(|s| s.mesh.as_ref());
        run.into_iter()
            .filter_map(move |t| mesh?.triangle(t))
            .map(|c| c.map(|v| [v.x, v.y, v.z]))
    }

    /// The face of solid `part` under normalised device point `ndc` (M2h.11): the face of the
    /// triangle the ray through the pointer meets first, when that triangle is `part`'s and
    /// `allow` lets its face through. A face behind another solid, behind a nearer face of
    /// the part or of a part without faces is not picked; nor is anything while solids are
    /// not drawn (`solids`) or `part` is hidden. What a click and the hover pick while an
    /// operation's faces are chosen ([`super::Choosing`]).
    #[allow(clippy::too_many_arguments)]
    pub fn pick_face(
        &mut self,
        camera: &Camera,
        aspect: f64,
        ndc: [f64; 2],
        part: &str,
        solids: bool,
        hidden: &[String],
        allow: impl Fn(usize) -> bool,
    ) -> Option<Picked> {
        if !solids {
            return None;
        }
        let hit = self.solid_at(camera, aspect, ndc, hidden)?;
        if hit.part != part {
            return None;
        }
        let face = self.solid(part)?.face_of(hit.triangle)?;
        allow(face).then(|| Picked::Face {
            part: part.to_owned(),
            face,
        })
    }

    /// How many B-rep edges the solid `part` has (M2j.17): 0 for a mesh part, a drawing or no
    /// such part.
    pub fn edge_count(&self, part: &str) -> usize {
        self.solid(part).map_or(0, |s| s.brep_edges.len())
    }

    /// Why solid `part` offers no edges to pick, each cause in its own words: edges left out
    /// (too many for the view, a mesh that does not index), a part placed as several instances
    /// (the scene gives their faces and edges for a part placed once), a STEP part whose scene
    /// names no edges, or a mesh (STL or 3MF), which has none.
    pub fn no_edges_why(&self, part: &str) -> String {
        let s = self.solid(part);
        if let Some(why) = s.and_then(|s| s.edges_why.clone()) {
            return format!("{part}: {why}");
        }
        if self.instances.iter().any(|i| i.part == part) {
            return format!(
                "{part} is placed as several instances (nesting): the 3D view gives the faces and \
                 edges of a part placed once, so no edges can be picked on it"
            );
        }
        // A STEP part's B-rep faces (a mesh's planar faces are `face_sets`).
        if s.is_some_and(|s| !s.face_ends.is_empty()) {
            return format!("The 3D view gives no edges of {part}");
        }
        format!(
            "{part} has no edges to choose: it is a mesh (STL or 3MF), which states none; a STEP \
             file of the part has its edges"
        )
    }

    /// The SHA-256 of the part file the edges of solid `part` count in (the faces' file);
    /// `None` for a part without edges.
    pub fn edges_sha256(&self, part: &str) -> Option<&str> {
        self.solid(part)
            .filter(|s| !s.brep_edges.is_empty())
            .map(|s| s.faces_sha256.as_str())
    }

    /// The chords of edge `edge` of solid `part` (scene frame, mm); empty for no such edge.
    pub fn edge_lines(&self, part: &str, edge: usize) -> Vec<[V3; 2]> {
        self.edge_chords(part, edge).collect()
    }

    /// [`Self::edge_lines`] without collecting them: what the view draws every frame.
    pub fn edge_chords(&self, part: &str, edge: usize) -> impl Iterator<Item = [V3; 2]> + '_ {
        let s = self.solid(part);
        let mesh = s.and_then(|s| s.mesh.as_ref());
        let vertices = s
            .and_then(|s| s.brep_edges.get(edge))
            .filter(|_| mesh.is_some())
            .map_or(&[][..], |e| e.vertices.as_slice());
        let at = move |v: u32| {
            mesh.and_then(|m| m.vertices().get(v as usize))
                .map(|p| [p.x, p.y, p.z])
        };
        vertices
            .windows(2)
            .filter_map(move |w| Some([at(*w.first()?)?, at(*w.get(1)?)?]))
    }

    /// The edge of solid `part` under normalised device point `ndc` (M2j.17): the edge whose
    /// chords pass nearest the pointer on screen, within `tol`, among those `allow` lets
    /// through, as [`Self::pick_contour`] finds a contour. An edge behind the part's own faces
    /// (the ray's first hit nearer the eye on a face that neither bounds nor touches it) or
    /// behind another solid is not picked; nor is anything while solids are not drawn or `part`
    /// is hidden.
    #[allow(clippy::too_many_arguments)]
    pub fn pick_edge(
        &mut self,
        camera: &Camera,
        aspect: f64,
        ndc: [f64; 2],
        tol: f64,
        part: &str,
        solids: bool,
        hidden: &[String],
        allow: impl Fn(usize) -> bool,
    ) -> Option<Picked> {
        if !(solids
            && ndc.iter().all(|x| x.is_finite())
            && aspect.is_finite()
            && aspect > 0.0
            && tol.is_finite()
            && tol >= 0.0)
            || hidden.iter().any(|h| h == part)
        {
            return None;
        }
        let plane = Plane::of(camera);
        let p = [
            ndc[0] * camera.half_height * aspect,
            ndc[1] * camera.half_height,
        ];
        // The ray's first hit, once: every candidate edge is tested against it.
        let hit = self.solid_ray_hit(camera, aspect, ndc, hidden);
        let (k, s) = self.solids.iter().enumerate().find(|(_, s)| s.id == part)?;
        let mesh = s.mesh.as_ref()?;
        let at = |v: u32| mesh.vertices().get(v as usize).map(|q| [q.x, q.y, q.z]);
        // Hidden behind a surface, as a face is picked where the ray meets the part first: the
        // ray's first hit lies nearer the eye than the edge, on another part or on a face of
        // this one that neither bounds the edge nor touches it at a vertex (so no depth slack
        // that grows with the zoom). Tested per edge, so a hidden edge nearer the pointer on
        // screen gives way to the nearest visible one.
        let visible = |n: &Near| match hit {
            Some((i, depth, h)) if depth > n.depth => {
                let Some(e) = s.brep_edges.get(n.index) else {
                    return false;
                };
                i == k
                    && (s.face_of(h.triangle).is_some_and(|f| e.faces.contains(&f))
                        || mesh
                            .triangles()
                            .get(h.triangle)
                            .is_some_and(|t| t.iter().any(|v| e.vertices.contains(v))))
            }
            _ => true,
        };
        // Half a pixel (the radius is PICK_RADIUS pixels), as `scan` ties.
        let tie = 0.5 * tol / PICK_RADIUS;
        let mut best: Option<Near> = None;
        for (i, e) in s.brep_edges.iter().enumerate() {
            if !allow(i) {
                continue;
            }
            let lines = e
                .vertices
                .windows(2)
                .filter_map(|w| Some((i, at(*w.first()?)?, at(*w.get(1)?)?)));
            let mut near: Option<Near> = None;
            scan(&plane, p, tol, lines, 0, k, &mut near);
            if let Some(n) = near
                && visible(&n)
                && best.is_none_or(|o| n.better_than(&o, tie))
            {
                best = Some(n);
            }
        }
        let best = best?;
        Some(Picked::Edge {
            part: part.to_owned(),
            edge: best.index,
        })
    }

    /// The edges a click on edge `edge` of solid `part` picks (M2j.17): its whole chain round
    /// the outline, the edges of the floor face above it that join it end to end, ascending.
    /// An edge that is not a wall's top below a floor ([`top_of_wall`]: a vertical edge, a
    /// wall's foot on a floor, one beside a slope or a curved face) is refused with the reason,
    /// as is a chain with such an edge in it and a part whose scene reads no face kinds.
    pub fn edge_chain(&self, part: &str, edge: usize) -> Result<Vec<usize>, String> {
        let s = self
            .solid(part)
            .ok_or_else(|| format!("The 3D view shows no part {part}"))?;
        let e = s
            .brep_edges
            .get(edge)
            .ok_or_else(|| format!("{part} has no edge {}", edge.saturating_add(1)))?;
        if s.face_kinds.is_empty() {
            return Err(
                "The 3D view does not say which faces are flat for this setup's tool axis, so \
                 no chain of edges can be picked"
                    .into(),
            );
        }
        let floor = top_of_wall(&s.face_kinds, &e.faces).ok_or_else(|| {
            format!(
                "Edge {} is no edge where a wall meets the flat face above it, which a chamfer \
                 bevels: a vertical edge, the foot of a wall, or an edge beside a slope or a \
                 curved face",
                edge.saturating_add(1)
            )
        })?;
        // The floor's edges, joined end to end from the clicked one.
        let ends =
            |e: &super::scene::Edge| (e.vertices.first().copied(), e.vertices.last().copied());
        let of_floor: Vec<usize> = s
            .brep_edges
            .iter()
            .enumerate()
            .filter(|(_, x)| x.faces.contains(&floor))
            .map(|(i, _)| i)
            .collect();
        let mut chain = std::collections::BTreeSet::from([edge]);
        let mut todo = vec![edge];
        while let Some(i) = todo.pop() {
            let Some(x) = s.brep_edges.get(i) else {
                continue;
            };
            let (a, b) = ends(x);
            for &j in &of_floor {
                if chain.contains(&j) {
                    continue;
                }
                let Some(y) = s.brep_edges.get(j) else {
                    continue;
                };
                let (c, d) = ends(y);
                let meets = [c, d].iter().any(|v| v.is_some() && (*v == a || *v == b));
                if meets {
                    chain.insert(j);
                    todo.push(j);
                }
            }
        }
        // Every edge of the chain is a wall's top below this floor, as a click on it would
        // need: a floor whose outline runs along a wall's foot (a wall rising above it) is no
        // outline a chamfer bevels, and a chain is never more than its edges' clicks.
        if let Some(&bad) = chain.iter().find(|&&j| {
            s.brep_edges
                .get(j)
                .and_then(|x| top_of_wall(&s.face_kinds, &x.faces))
                != Some(floor)
        }) {
            return Err(format!(
                "Edge {} runs round a flat face whose outline also runs along edge {}, which is                  no edge where a wall meets the flat face above it (the foot of a wall, or an                  edge beside a slope or a curved face): a chamfer bevels the whole outline, so                  pick edges of an outline that is all walls' tops",
                edge.saturating_add(1),
                bad.saturating_add(1)
            ));
        }
        Ok(chain.into_iter().collect())
    }

    /// The contour of drawing `part` under normalised device point `ndc`, as [`PickScene::pick`]
    /// finds lines, looking at that drawing alone and at its curves that `allow` lets through:
    /// no solid, no toolpath, no other drawing and no curve left out is picked or hides it.
    /// What a click and the hover pick while an operation's contours are chosen (M2d.1,
    /// [`super::Choosing`]; a chip switched off leaves its curves out, M2c.12). `None` for
    /// anything else, a hostile query or a drawing whose scene does not say which chords make
    /// which curve.
    pub fn pick_contour(
        &self,
        camera: &Camera,
        aspect: f64,
        ndc: [f64; 2],
        tol: f64,
        part: &str,
        allow: impl Fn(usize) -> bool,
    ) -> Option<Picked> {
        if !(ndc.iter().all(|x| x.is_finite())
            && aspect.is_finite()
            && aspect > 0.0
            && tol.is_finite()
            && tol >= 0.0)
        {
            return None;
        }
        let plane = Plane::of(camera);
        let p = [
            ndc[0] * camera.half_height * aspect,
            ndc[1] * camera.half_height,
        ];
        let (k, d) = self
            .drawings
            .iter()
            .enumerate()
            .find(|(_, d)| d.id == part && !d.curves.is_empty())?;
        // Each curve's chords end where the running sum says; a chord is let through when its
        // curve is.
        let ends: Vec<usize> = d
            .curves
            .iter()
            .scan(0usize, |e, &n| {
                *e = e.saturating_add(n);
                Some(*e)
            })
            .collect();
        let allowed: Vec<bool> = (0..d.curves.len()).map(allow).collect();
        let curve_allowed = |chord: usize| {
            let c = ends.partition_point(|&e| e <= chord);
            allowed.get(c).copied().unwrap_or(false)
        };
        let boxes = self.drawing_boxes.get(k).map_or(&[][..], Vec::as_slice);
        let lines = near_lines(boxes, &plane, p, tol, d.lines.len())
            .filter(|&i| curve_allowed(i))
            .filter_map(|i| {
                let [a, b] = d.lines.get(i)?;
                Some((i, f(a), f(b)))
            });
        let mut best: Option<Near> = None;
        scan(&plane, p, tol, lines, 0, k, &mut best);
        Some(Picked::Contour {
            part: d.id.clone(),
            curve: d.curve_of(best?.index)?,
        })
    }

    /// The chords that outline `p` (3D, workpiece frame): a contour's chords, a segment, a
    /// part's bounding box; at most [`MAX_OUTLINE`].
    pub fn outline(&self, p: &Picked) -> Vec<[V3; 2]> {
        match p {
            Picked::Part { id } => {
                let Some(b) = self
                    .solids
                    .iter()
                    .find(|s| s.id == *id)
                    .and_then(|s| s.bounds)
                else {
                    return Vec::new();
                };
                box_edges(&b)
            }
            Picked::Contour { part, curve } => {
                let Some(d) = self.drawing(part) else {
                    return Vec::new();
                };
                let Some(range) = d.chords_of(*curve) else {
                    return Vec::new();
                };
                let lines = d.lines.get(range).unwrap_or(&[]);
                let step = lines.len().div_ceil(MAX_OUTLINE).max(1);
                lines
                    .iter()
                    .step_by(step)
                    .map(|[a, b]| [f(a), f(b)])
                    .collect()
            }
            Picked::Segment(s) => vec![[s.from, s.to]],
            Picked::Face { part, face } => {
                let Some(s) = self.solid(part) else {
                    return Vec::new();
                };
                let Some(cell) = s.face_edges.get(*face) else {
                    return Vec::new();
                };
                let edges = cell.get_or_init(|| s.face_boundary(*face));
                let step = edges.len().div_ceil(MAX_OUTLINE).max(1);
                edges.iter().step_by(step).copied().collect()
            }
            Picked::Edge { part, edge } => {
                let lines = self.edge_lines(part, *edge);
                let step = lines.len().div_ceil(MAX_OUTLINE).max(1);
                lines.into_iter().step_by(step).collect()
            }
            Picked::Instance { part, instance } => self
                .instances
                .iter()
                .find(|i| i.part == *part && i.id == *instance)
                .map(|i| box_edges(&i.bounds))
                .unwrap_or_default(),
        }
    }
}

impl Solid {
    fn face_count(&self) -> usize {
        self.face_ends.len().max(self.face_sets.len())
    }

    /// The triangles of face `face`; empty for no such face.
    fn face_tris(&self, face: usize) -> Vec<usize> {
        if !self.face_sets.is_empty() {
            return self
                .face_sets
                .get(face)
                .map(|set| set.iter().map(|&t| t as usize).collect())
                .unwrap_or_default();
        }
        let Some(&end) = self.face_ends.get(face) else {
            return Vec::new();
        };
        let start = match face.checked_sub(1) {
            Some(before) => self.face_ends.get(before).copied().unwrap_or(end),
            None => 0,
        };
        (start..end).collect()
    }

    /// The face that holds triangle `triangle`.
    fn face_of(&self, triangle: usize) -> Option<usize> {
        if !self.face_sets.is_empty() {
            return self
                .face_of_set
                .get(triangle)
                .copied()
                .flatten()
                .map(|k| k as usize);
        }
        let face = self.face_ends.partition_point(|&end| end <= triangle);
        (face < self.face_ends.len()).then_some(face)
    }

    /// What a selection records for face `face`: its index (a STEP part), or its first
    /// triangle (a mesh part).
    fn face_entry(&self, face: usize) -> Option<usize> {
        if self.face_sets.is_empty() {
            return (face < self.face_ends.len()).then_some(face);
        }
        self.face_sets.get(face)?.first().map(|&t| t as usize)
    }

    /// The face a selection's entry `entry` names: face `entry` (a STEP part), or the face that
    /// holds triangle `entry` (a mesh part).
    fn face_named(&self, entry: usize) -> Option<usize> {
        if self.face_sets.is_empty() {
            return (entry < self.face_ends.len()).then_some(entry);
        }
        self.face_of(entry)
    }

    /// The boundary of face `face`: the edges that exactly one of its triangles has (an edge
    /// two of them share lies inside the face).
    fn face_boundary(&self, face: usize) -> Vec<[V3; 2]> {
        let Some(mesh) = &self.mesh else {
            return Vec::new();
        };
        let mut edges: Vec<(u32, u32)> = self
            .face_tris(face)
            .into_iter()
            .filter_map(|t| mesh.triangles().get(t).copied())
            .flat_map(|[a, b, c]| [(a, b), (b, c), (c, a)])
            .map(|(a, b)| (a.min(b), a.max(b)))
            .collect();
        edges.sort_unstable();
        let corner = |i: u32| mesh.vertices().get(i as usize).map(|v| [v.x, v.y, v.z]);
        edges
            .chunk_by(|a, b| a == b)
            .filter(|same| same.len() == 1)
            .filter_map(|same| {
                let &(a, b) = same.first()?;
                Some([corner(a)?, corner(b)?])
            })
            .collect()
    }
}

/// The twelve edges of a box.
fn box_edges(b: &Bounds) -> Vec<[V3; 2]> {
    let corner = |i: usize| [0, 1, 2].map(|k| if i >> k & 1 == 1 { b.max[k] } else { b.min[k] });
    let mut out = Vec::with_capacity(12);
    for i in 0..8usize {
        for k in 0..3 {
            let j = i | 1 << k;
            if j != i {
                out.push([corner(i), corner(j)]);
            }
        }
    }
    out
}

fn preview_segment(t: &Toolpath, i: usize) -> Option<SegmentPick> {
    let class = MoveClass::from_byte(*t.classes.get(i)?);
    Some(SegmentPick {
        index: i,
        class,
        rapid: class == Some(MoveClass::Rapid),
        op: t.op_of(i).map(str::to_owned),
        line: t.line_of(i),
        file: t
            .line_of(i)
            .and_then(|(file, _)| t.file_name(file))
            .map(str::to_owned),
        step: None,
        from: f(&t.points.get(i)?.tip),
        to: f(&t.points.get(i + 1)?.tip),
    })
}

/// A segment of the playback path: the step it belongs to (the first whose end is past it)
/// and that step's file and line.
fn playback_segment(sim: &SimData, i: usize) -> Option<SegmentPick> {
    let c = *sim.classes.get(i)? & !ARC_FLAG;
    let k = sim.step_ends.partition_point(|&e| (e as usize) <= i);
    let step = k.checked_add(1).filter(|&s| s <= sim.steps())?;
    Some(SegmentPick {
        index: i,
        class: None,
        rapid: c == seg::RAPID,
        op: None,
        line: sim.line_at(step),
        file: sim
            .line_at(step)
            .and_then(|(file, _)| sim.files.get(file))
            .map(|f| f.name.clone())
            .filter(|n| !n.is_empty()),
        step: Some(step),
        from: f(&sim.points.get(i)?.tip),
        to: f(&sim.points.get(i + 1)?.tip),
    })
}

/// The floor above an edge of `faces` (two of them) where a wall meets it from below, as a
/// chamfer bevels (M2j.17, the strategy's scope): one face a floor at height h, the other a
/// wall whose lowest point lies below h and whose highest is h (within
/// `pathcraft_strategy::picked::FLAT_TOL`). `None` for anything else: a wall's foot on a floor
/// (the wall rises above it), a slope, a curved face, or kinds the scene leaves out.
pub(crate) fn top_of_wall(kinds: &[super::scene::FaceKind], faces: &[usize]) -> Option<usize> {
    use super::scene::FaceKindName;
    let tol = pathcraft_strategy::picked::FLAT_TOL;
    let &[a, b] = faces else {
        return None;
    };
    let (ka, kb) = (kinds.get(a)?, kinds.get(b)?);
    let (floor, f, wall) = match (ka.kind, kb.kind) {
        (FaceKindName::Floor, FaceKindName::Wall) => (a, ka, kb),
        (FaceKindName::Wall, FaceKindName::Floor) => (b, kb, ka),
        _ => return None,
    };
    let h = f.height?;
    let (low, high) = (wall.low?, wall.high?);
    (low < h - tol && (high - h).abs() <= tol).then_some(floor)
}
