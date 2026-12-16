//! The picked faces of a 3D part (M2j.2): what `profile`, `pocket` and `chamfer` read from a
//! `faces` selection (architecture §3 "Face selections") in place of a drawing's curves.
//!
//! Source: elementary solid geometry of a closed, consistently oriented triangle mesh (each edge
//! used once in each direction, the outward normal by the right-hand rule), the boundary of a
//! set of its triangles as the directed edges whose reverse is not in the set (M. de Berg et al.,
//! "Computational Geometry: Algorithms and Applications", 3rd ed., Springer 2008, §2.2, the
//! doubly-connected edge list's half-edges and their twins), and the parallel projection of a
//! face along the tool axis.
//!
//! **Kinds.** Each picked face is read against the operation's tool axis `a` in the workpiece
//! frame, from its triangles' unit normals `n` (triangles without area left out):
//! - a **floor** faces the tool and is flat across the axis: every `n·a` above [`WALL_COS`]
//!   and its vertices within [`FLAT_TOL`] of one height along the axis;
//! - a **wall** is parallel to the axis: every `|n·a|` at most [`WALL_COS`] (0.006°: over a
//!   wall 100 mm high its trace moves 0.01 mm);
//! - a **slope** faces the tool at one angle to the axis, a planar or conical chamfer: every
//!   `n·a` above [`WALL_COS`] and the angles `acos(n·a)` within [`SLOPE_TOL_DEG`] of each
//!   other; its angle is their area-weighted mean;
//! - a face with a triangle turned away from the tool (`n·a` below −[`WALL_COS`]) is
//!   **turned away**: an underside, which a tool along this axis cannot reach;
//! - anything else (a fillet between a wall and a floor, a freeform surface) is **curved**.
//!
//! What a kind means is the operation's: each refuses the kinds it cannot cut, located at the
//! face's entry, and a face turned away is `unsupported_axis_mode` (golden rule 7), never read
//! as if the axis were another.
//!
//! **Boundaries.** The faces of one kind are taken together, so the edges two picked faces share
//! (a wall's corner with the next wall, a mitre between two chamfer strips) are no boundary. The
//! boundary edges chain into cycles, which on a closed mesh always close. A directed boundary
//! edge `e` of a triangle with normal `n` has its face on its left seen from outside, so the face
//! lies towards `n × e`: above the edge when `(n × e)·a > 0` (a **lower** edge), below it when
//! negative (an **upper** edge); an edge along the axis has no length across it. A lower edge
//! has the face's normal, turned across the axis, on its right: a cycle of lower edges seen
//! from the tool runs counter-clockwise round material (the tool outside it) and clockwise
//! round a cavity (the tool inside it).
//! - Walls: a cycle of lower and axial edges alone is a **wall loop**, projected along the
//!   axis; one of upper and axial edges alone is its top, and a cycle with both is a band of
//!   walls that does not close round the part: an error naming where it ends.
//! - Slopes: likewise a **band** is a lower cycle (where the slope meets the wall below it)
//!   with the upper cycle nearest it (where it meets the face above); its width across the axis
//!   is measured from each to the other.
//! - Floors at one height: their boundary cycles, projected, nest into regions (even-odd,
//!   `geom::regions_from_loops`). Across each boundary edge the mesh's neighbouring triangle
//!   says whether the part **rises** there (an island's or the pocket's wall), **drops** (a
//!   hole below the floor) or goes on **level** (an unpicked face at the same height).
//!
//! Vertices are joined by position, so faces that share an edge share it even where an import
//! kept their vertices apart. Every count is bounded by the mesh's triangles; a cycle is walked
//! at most once per edge.
//!
//! **The part over an area.** [`material_over`] finds part material above a height inside a
//! region: each triangle over the region is clipped to the part above the height plus
//! [`MATERIAL_MARGIN`] (I. E. Sutherland, G. W. Hodgman, "Reentrant polygon clipping",
//! Communications of the ACM 17(1), 1974) and its projection tested against the region shrunk
//! by the same margin. For a closed mesh the projection of the triangles above a height is the
//! projection of the solid above it (`zlevel::material`'s note), so nothing standing there is
//! missed; the margin keeps the walls on the region's boundary out of it.

use crate::Context;
use crate::StrategyError;
use crate::code;
use crate::fixed_axis;
use pathcraft_geom::OffsetLimits;
use pathcraft_geom::Polyline;
use pathcraft_geom::Region;
use pathcraft_geom::UnitVec3;
use pathcraft_geom::Vec2;
use pathcraft_geom::Vec3;
use pathcraft_geom::Vertex;
use pathcraft_geom::m;
use pathcraft_geom::regions_from_loops;
use pathcraft_job::Selection;
use pathcraft_mesh::Bvh;
use pathcraft_mesh::Mesh;
use std::collections::BTreeMap;

/// A floor's vertices lie within this (mm) of one height along the axis.
pub const FLAT_TOL: f64 = 1e-4;
/// A wall's triangles have `|n·a|` at most this (the cosine of 89.994°).
pub const WALL_COS: f64 = 1e-4;
/// A slope's triangles turn from the axis by angles at most this far apart (degrees): the
/// facets of a tessellated cone lean a little off its generators.
pub const SLOPE_TOL_DEG: f64 = 0.5;
/// What [`material_over`] keeps off the region's boundary and the height (mm).
pub const MATERIAL_MARGIN: f64 = 1e-3;
/// Points closer than this (mm) across the axis are one point of a projected loop.
const SAME_POINT: f64 = 1e-9;
/// A triangle with less area (mm²) has no normal.
const NO_AREA: f64 = 1e-12;

/// What a picked face is against the tool axis (module docs).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum FaceKind {
    /// Flat across the axis, facing the tool, at `height` along it.
    Floor { height: f64 },
    /// Parallel to the axis.
    Wall,
    /// Facing the tool at `angle_deg` from the axis (0: a floor; 90: a wall).
    Slope { angle_deg: f64 },
    /// With a triangle turned away from the tool.
    TurnedAway,
    /// None of these.
    Curved,
}

impl FaceKind {
    /// The kind as a message names it.
    pub fn name(&self) -> &'static str {
        match self {
            FaceKind::Floor { .. } => "a floor",
            FaceKind::Wall => "a wall",
            FaceKind::Slope { .. } => "a slope",
            FaceKind::TurnedAway => "turned away from the tool",
            FaceKind::Curved => "curved",
        }
    }
}

/// One picked face.
#[derive(Debug, Clone, PartialEq)]
pub struct Face {
    /// The selection's entry (a STEP face index, or the triangle naming a mesh's planar face).
    pub entry: u32,
    /// Its position in the selection: the face's location is `geometry/select/faces/{index}`.
    pub index: usize,
    pub kind: FaceKind,
    /// Its triangles in the solid, in order.
    pub triangles: Vec<usize>,
    /// The lowest and highest of its vertices along the axis.
    pub low: f64,
    pub high: f64,
}

/// The side of a closed loop the tool is on, from the faces' normals.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolSide {
    /// The loop runs round material: the tool is outside it.
    Outside,
    /// The loop runs round a cavity: the tool is inside it.
    Inside,
}

/// A closed loop of picked walls (module docs).
#[derive(Debug, Clone, PartialEq)]
pub struct WallLoop {
    /// The walls' trace across the axis, closed, the walls' normals on its right.
    pub path: Polyline,
    pub side: ToolSide,
    /// The lowest and highest point of its walls along the axis.
    pub low: f64,
    pub high: f64,
    /// The picked faces (indices into [`Picked::faces`]) along it, in order, each once.
    pub faces: Vec<usize>,
}

/// A closed band of picked slopes (module docs).
#[derive(Debug, Clone, PartialEq)]
pub struct Band {
    /// Where the slopes meet what lies below them, closed, their normals on its right.
    pub lower: Polyline,
    /// Where they meet what lies above them, closed, in the same sense.
    pub upper: Polyline,
    pub side: ToolSide,
    /// The heights of the lower and the upper loop along the axis (their extremes: the lowest
    /// point of the lower one, the highest of the upper one).
    pub low: f64,
    pub high: f64,
    /// The least and greatest distance across the axis between the two loops, measured from
    /// the vertices of each to the other.
    pub width_min: f64,
    pub width_max: f64,
    /// The slopes' angles from the axis: the least and greatest of the faces' means (degrees).
    pub angle_min_deg: f64,
    pub angle_max_deg: f64,
    pub faces: Vec<usize>,
}

/// What the part does beyond a floor's boundary loop.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Beyond {
    /// It rises: a wall up from the floor along the whole loop.
    Rises,
    /// It drops: a hole or step down along the whole loop.
    Drops,
    /// It goes on at the floor's height along the whole loop (an unpicked face).
    Level,
    /// Some of these along the loop.
    Mixed,
}

/// The picked floors at one height.
#[derive(Debug, Clone, PartialEq)]
pub struct Floor {
    pub height: f64,
    /// Their boundary loops, projected, each with what lies beyond it.
    pub loops: Vec<(Polyline, Beyond)>,
    /// The regions the loops bound, even-odd.
    pub regions: Vec<Region>,
    pub faces: Vec<usize>,
}

/// The picked faces of the operation's solid, in the selection's order.
#[derive(Debug, Clone)]
pub struct Picked<'a> {
    mesh: &'a Mesh,
    /// Each vertex's representative: the first vertex at its position.
    weld: Vec<u32>,
    pub faces: Vec<Face>,
    axis: Vec3,
    pointer: String,
}

/// A directed edge of the mesh, by welded vertices, with the triangle it belongs to.
#[derive(Debug, Clone, Copy)]
struct HalfEdge {
    from: u32,
    to: u32,
    triangle: usize,
}

/// How a boundary edge lies against its face (module docs).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EdgeRole {
    Lower,
    Upper,
    Axial,
}

/// Reads the operation's picked faces: `ctx.solid` with `ctx.faces`, for a `faces` selection,
/// classified against the tool axis. Errors: no solid or no faces (`invalid_value` at the
/// selection), a tool axis this build does not machine (`unsupported_axis_mode`), a selected
/// face with no triangle of area (`invalid_value` at its entry).
pub fn read(ctx: &Context) -> Result<Picked<'_>, StrategyError> {
    let select_at = format!("{}/geometry/select", ctx.op_pointer);
    let axis: UnitVec3 = fixed_axis(&ctx.tool_axis, &ctx.op_pointer)?;
    let Selection::Faces(entries) = &ctx.select else {
        return Err(StrategyError::new(
            code::INVALID_VALUE,
            select_at,
            "the operation reads picked faces of a 3D part (`faces`)",
        ));
    };
    let (Some(mesh), Some(of)) = (ctx.solid.as_deref(), ctx.faces.as_deref()) else {
        return Err(StrategyError::new(
            code::INVALID_VALUE,
            select_at,
            "the picked faces need their 3D part's mesh, which was not given",
        ));
    };
    read_mesh(mesh, of, entries, axis, &ctx.op_pointer)
}

/// [`read`] from its parts: `of` gives each triangle of `mesh` the entry of `entries` it belongs
/// to.
pub fn read_mesh<'a>(
    mesh: &'a Mesh,
    of: &[Option<u32>],
    entries: &[u32],
    axis: UnitVec3,
    op_pointer: &str,
) -> Result<Picked<'a>, StrategyError> {
    let pointer = format!("{op_pointer}/geometry/select/faces");
    if of.len() != mesh.triangle_count() {
        return Err(StrategyError::new(
            code::INVALID_VALUE,
            pointer,
            format!(
                "the faces name {} triangles, the part has {}",
                of.len(),
                mesh.triangle_count()
            ),
        ));
    }
    let a = axis.get();
    let mut by_entry: BTreeMap<u32, Vec<usize>> = BTreeMap::new();
    for (t, e) in of.iter().enumerate() {
        if let Some(e) = e {
            by_entry.entry(*e).or_default().push(t);
        }
    }
    let mut faces = Vec::with_capacity(entries.len());
    for (index, &entry) in entries.iter().enumerate() {
        let at = format!("{pointer}/{index}");
        let triangles = by_entry.remove(&entry).unwrap_or_default();
        let face = classify(mesh, entry, index, triangles, a).ok_or_else(|| {
            StrategyError::new(
                code::INVALID_VALUE,
                at,
                format!("face {entry} has no triangle with an area"),
            )
        })?;
        faces.push(face);
    }
    Ok(Picked {
        mesh,
        weld: weld(mesh),
        faces,
        axis: a,
        pointer,
    })
}

/// The face of `triangles`, or `None` when none of them has an area.
fn classify(mesh: &Mesh, entry: u32, index: usize, triangles: Vec<usize>, a: Vec3) -> Option<Face> {
    let mut low = f64::INFINITY;
    let mut high = f64::NEG_INFINITY;
    let mut any = false;
    let (mut wall, mut up, mut away) = (true, true, false);
    let (mut c_lo, mut c_hi) = (f64::INFINITY, f64::NEG_INFINITY);
    let (mut weighted, mut total) = (0.0, 0.0);
    for &t in &triangles {
        let Some(p) = mesh.triangle(t) else { continue };
        for v in p {
            let h = v.dot(a);
            low = low.min(h);
            high = high.max(h);
        }
        let Some((n, area)) = normal(p) else { continue };
        any = true;
        let c = n.dot(a);
        if c.abs() > WALL_COS {
            wall = false;
        }
        if c <= WALL_COS {
            up = false;
        }
        if c < -WALL_COS {
            away = true;
        }
        c_lo = c_lo.min(c);
        c_hi = c_hi.max(c);
        weighted += area * m::acos(c.clamp(-1.0, 1.0));
        total += area;
    }
    if !any {
        return None;
    }
    let kind = if away {
        FaceKind::TurnedAway
    } else if wall {
        FaceKind::Wall
    } else if up && high - low <= FLAT_TOL {
        FaceKind::Floor {
            height: 0.5 * (low + high),
        }
    } else if up {
        let spread = m::acos(c_lo.clamp(-1.0, 1.0)) - m::acos(c_hi.clamp(-1.0, 1.0));
        if spread.to_degrees() <= SLOPE_TOL_DEG && total > 0.0 {
            FaceKind::Slope {
                angle_deg: (weighted / total).to_degrees(),
            }
        } else {
            FaceKind::Curved
        }
    } else {
        FaceKind::Curved
    };
    Some(Face {
        entry,
        index,
        kind,
        triangles,
        low,
        high,
    })
}

/// One face of a part as a front end picks it (M2j.8): its kind against the axis, its extent
/// along it, and the faces it shares an edge with.
#[derive(Debug, Clone, PartialEq)]
pub struct Survey {
    /// `None` for a face without a triangle of area.
    pub kind: Option<FaceKind>,
    /// The lowest and highest of its vertices along the axis (`None` without triangles).
    pub low: Option<f64>,
    pub high: Option<f64>,
    /// The faces that share an edge with it, ascending, itself left out.
    pub neighbours: Vec<usize>,
}

/// Every face of `mesh` (`of` gives each triangle its face, from 0 to `faces` − 1) read
/// against `axis` as [`read_mesh`] reads a picked one, with its neighbours: the faces across
/// its boundary edges, by vertices joined by position. A front end picks a whole loop of walls
/// or band of slopes from it, never guessing a kind of its own. Triangles of no face and
/// entries of `of` past `faces` are left out.
pub fn survey(mesh: &Mesh, of: &[Option<usize>], faces: usize, axis: UnitVec3) -> Vec<Survey> {
    let a = axis.get();
    let mut triangles: Vec<Vec<usize>> = vec![Vec::new(); faces];
    for (t, f) in of.iter().enumerate() {
        if let Some(list) = f.and_then(|f| triangles.get_mut(f)) {
            list.push(t);
        }
    }
    let weld = weld(mesh);
    let w = |v: u32| {
        weld.get(usize::try_from(v).unwrap_or(usize::MAX))
            .copied()
            .unwrap_or(v)
    };
    // The face of each directed edge, by welded vertices.
    let mut edge_face: BTreeMap<(u32, u32), usize> = BTreeMap::new();
    for (t, tri) in mesh.triangles().iter().enumerate() {
        let Some(f) = of.get(t).copied().flatten().filter(|&f| f < faces) else {
            continue;
        };
        let [p, q, r] = tri.map(w);
        for e in [(p, q), (q, r), (r, p)] {
            edge_face.entry(e).or_insert(f);
        }
    }
    let mut neighbours: Vec<Vec<usize>> = vec![Vec::new(); faces];
    for (&(p, q), &f) in &edge_face {
        if let Some(&g) = edge_face.get(&(q, p))
            && g != f
            && let Some(list) = neighbours.get_mut(f)
        {
            list.push(g);
        }
    }
    triangles
        .into_iter()
        .zip(neighbours)
        .map(|(list, mut near)| {
            near.sort_unstable();
            near.dedup();
            let face = classify(mesh, 0, 0, list, a);
            Survey {
                kind: face.as_ref().map(|f| f.kind),
                low: face.as_ref().map(|f| f.low),
                high: face.as_ref().map(|f| f.high),
                neighbours: near,
            }
        })
        .collect()
}

/// A triangle's unit normal and area, `None` without area.
fn normal(p: [Vec3; 3]) -> Option<(Vec3, f64)> {
    let [a, b, c] = p;
    let n = (b - a).cross(c - a);
    let len = n.length();
    let area = 0.5 * len;
    (area > NO_AREA && len.is_finite()).then(|| (n * (1.0 / len), area))
}

/// Each vertex's representative: the first vertex at the same position (bit for bit).
fn weld(mesh: &Mesh) -> Vec<u32> {
    let mut first: BTreeMap<[u64; 3], u32> = BTreeMap::new();
    mesh.vertices()
        .iter()
        .enumerate()
        .map(|(i, v)| {
            // -0.0 + 0.0 is 0.0: a signed zero is the same position.
            let key = [
                (v.x + 0.0).to_bits(),
                (v.y + 0.0).to_bits(),
                (v.z + 0.0).to_bits(),
            ];
            let i = u32::try_from(i).unwrap_or(u32::MAX);
            *first.entry(key).or_insert(i)
        })
        .collect()
}

impl<'a> Picked<'a> {
    /// The location of picked face `i` (an index into [`Self::faces`]).
    pub fn at(&self, i: usize) -> String {
        let index = self.faces.get(i).map_or(i, |f| f.index);
        format!("{}/{index}", self.pointer)
    }

    /// The location of the selection.
    pub fn select_pointer(&self) -> &str {
        self.pointer.strip_suffix("/faces").unwrap_or(&self.pointer)
    }

    /// The first face (an index into [`Self::faces`]) whose kind `allowed` refuses, with its
    /// kind.
    pub fn refused(&self, allowed: impl Fn(&FaceKind) -> bool) -> Option<(usize, FaceKind)> {
        self.faces
            .iter()
            .enumerate()
            .find(|(_, f)| !allowed(&f.kind))
            .map(|(i, f)| (i, f.kind))
    }

    /// The error for picked face `i`, which the operation cannot cut: `unsupported_axis_mode`
    /// for a face turned away from the tool (it needs another tool axis), `invalid_value`
    /// otherwise; `needs` says what the operation takes ("a pocket takes floors and walls").
    pub fn refuse(&self, i: usize, needs: &str) -> StrategyError {
        let Some(f) = self.faces.get(i) else {
            return StrategyError::new(code::INVALID_VALUE, self.pointer.clone(), needs.to_owned());
        };
        let what = match f.kind {
            FaceKind::Floor { height } => format!("a floor at {}", mm(height)),
            FaceKind::Slope { angle_deg } => format!("a slope at {angle_deg:.1}° to the tool axis"),
            k => k.name().to_owned(),
        };
        let code = if f.kind == FaceKind::TurnedAway {
            code::UNSUPPORTED_AXIS_MODE
        } else {
            code::INVALID_VALUE
        };
        let axis = if f.kind == FaceKind::TurnedAway {
            "; a tool along this setup's axis cannot reach it"
        } else {
            ""
        };
        StrategyError::new(
            code,
            self.at(i),
            format!("face {} is {what}{axis}; {needs}", f.entry),
        )
    }

    /// The picked floors, by height (lowest first), with their loops and regions. Floors whose
    /// heights lie within [`FLAT_TOL`] of each other are one.
    pub fn floors(&self) -> Result<Vec<Floor>, StrategyError> {
        self.require_z()?;
        let mut groups: Vec<(f64, Vec<usize>)> = Vec::new();
        let mut floors: Vec<(usize, f64)> = self
            .faces
            .iter()
            .enumerate()
            .filter_map(|(i, f)| match f.kind {
                FaceKind::Floor { height } => Some((i, height)),
                _ => None,
            })
            .collect();
        floors.sort_by(|x, y| x.1.total_cmp(&y.1).then(x.0.cmp(&y.0)));
        for (i, h) in floors {
            match groups.last_mut() {
                Some((g, members)) if h - *g <= FLAT_TOL => members.push(i),
                _ => groups.push((h, vec![i])),
            }
        }
        let neighbours = if groups.is_empty() {
            BTreeMap::new()
        } else {
            self.neighbours()
        };
        let mut out = Vec::with_capacity(groups.len());
        for (height, members) in groups {
            let cycles = self.cycles(&members)?;
            let mut loops = Vec::new();
            for cycle in &cycles {
                let mut beyond: Option<Beyond> = None;
                for e in cycle {
                    let b = self.beyond(&neighbours, e, height);
                    beyond = Some(match beyond {
                        None => b,
                        Some(x) if x == b => x,
                        Some(_) => Beyond::Mixed,
                    });
                }
                if let Some(path) = self.project(cycle)? {
                    loops.push((path, beyond.unwrap_or(Beyond::Mixed)));
                }
            }
            let rings: Vec<Polyline> = loops.iter().map(|(p, _)| p.clone()).collect();
            let regions = regions_from_loops(&rings).map_err(|e| {
                StrategyError::new(
                    code::INVALID_VALUE,
                    self.at(members.first().copied().unwrap_or(0)),
                    format!(
                        "the boundaries of the floors at {} do not bound regions: {e}",
                        mm(height)
                    ),
                )
            })?;
            out.push(Floor {
                height,
                loops,
                regions,
                faces: members,
            });
        }
        Ok(out)
    }

    /// The closed loops of the picked walls (module docs). A band of walls that does not close
    /// round the part is an error at one of its faces, naming where it ends.
    pub fn wall_loops(&self) -> Result<Vec<WallLoop>, StrategyError> {
        self.require_z()?;
        let members: Vec<usize> = self.of_kind(|k| *k == FaceKind::Wall);
        let mut out = Vec::new();
        for cycle in self.cycles(&members)? {
            let (lower, upper) = self.roles(&cycle);
            if lower && upper {
                return Err(self.open_band(&cycle, "walls"));
            }
            if !lower {
                continue;
            }
            let faces = self.faces_along(&cycle);
            let Some(path) = self.project(&cycle)? else {
                continue;
            };
            let (low, high) = self.extent(&faces);
            out.push(WallLoop {
                side: side_of(&path),
                path,
                low,
                high,
                faces,
            });
        }
        Ok(out)
    }

    /// The closed bands of the picked slopes (module docs), each lower loop with the upper loop
    /// nearest it. A band that does not close round the part, or a lower loop without an upper
    /// one, is an error at one of its faces.
    pub fn bands(&self) -> Result<Vec<Band>, StrategyError> {
        self.require_z()?;
        let members: Vec<usize> = self.of_kind(|k| matches!(k, FaceKind::Slope { .. }));
        let mut lowers = Vec::new();
        let mut uppers = Vec::new();
        for cycle in self.cycles(&members)? {
            let (lower, upper) = self.roles(&cycle);
            if lower && upper {
                return Err(self.open_band(&cycle, "slopes"));
            }
            let faces = self.faces_along(&cycle);
            let heights = self.heights(&cycle);
            let Some(path) = self.project(&cycle)? else {
                continue;
            };
            if lower {
                lowers.push((path, faces, heights));
            } else if upper {
                // An upper cycle has the normals on its left: turned, on its right.
                uppers.push((path.reversed(), faces, heights));
            }
        }
        let mut out = Vec::new();
        for (lower, faces, (low, _)) in lowers {
            let nearest = uppers
                .iter()
                .enumerate()
                .map(|(k, (u, _, _))| (k, distance_between(&lower, u).0))
                .min_by(|x, y| x.1.total_cmp(&y.1).then(x.0.cmp(&y.0)));
            let Some((k, _)) = nearest else {
                return Err(StrategyError::new(
                    code::INVALID_VALUE,
                    self.at(faces.first().copied().unwrap_or(0)),
                    "the picked slopes have no upper edge: they do not end at a face above them",
                ));
            };
            let Some((upper, upper_faces, (_, high))) = uppers.get(k).cloned() else {
                continue;
            };
            let (a_min, a_max) = distance_between(&lower, &upper);
            let (b_min, b_max) = distance_between(&upper, &lower);
            let mut all = faces.clone();
            for f in upper_faces {
                if !all.contains(&f) {
                    all.push(f);
                }
            }
            let (angle_min_deg, angle_max_deg) = all
                .iter()
                .filter_map(|&i| match self.faces.get(i)?.kind {
                    FaceKind::Slope { angle_deg } => Some(angle_deg),
                    _ => None,
                })
                .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), a| {
                    (lo.min(a), hi.max(a))
                });
            out.push(Band {
                side: side_of(&lower),
                lower,
                upper,
                low,
                high,
                width_min: a_min.min(b_min),
                width_max: a_max.max(b_max),
                angle_min_deg,
                angle_max_deg,
                faces: all,
            });
        }
        Ok(out)
    }

    /// Loops are projected along the tool axis +Z only (`unsupported_axis_mode` otherwise).
    fn require_z(&self) -> Result<(), StrategyError> {
        if self.axis == Vec3::new(0.0, 0.0, 1.0) {
            Ok(())
        } else {
            Err(StrategyError::new(
                code::UNSUPPORTED_AXIS_MODE,
                self.pointer.clone(),
                "picked faces are projected along the tool axis +Z only",
            ))
        }
    }

    /// The picked faces (indices into [`Self::faces`]) whose kind `f` accepts.
    fn of_kind(&self, f: impl Fn(&FaceKind) -> bool) -> Vec<usize> {
        self.faces
            .iter()
            .enumerate()
            .filter(|(_, face)| f(&face.kind))
            .map(|(i, _)| i)
            .collect()
    }

    /// The half-edges of a triangle, by welded vertices.
    fn half_edges(&self, t: usize) -> [HalfEdge; 3] {
        let tri = self.mesh.triangles().get(t).copied().unwrap_or([0, 0, 0]);
        let w = |v: u32| {
            self.weld
                .get(usize::try_from(v).unwrap_or(usize::MAX))
                .copied()
                .unwrap_or(v)
        };
        let [a, b, c] = tri.map(w);
        [
            HalfEdge {
                from: a,
                to: b,
                triangle: t,
            },
            HalfEdge {
                from: b,
                to: c,
                triangle: t,
            },
            HalfEdge {
                from: c,
                to: a,
                triangle: t,
            },
        ]
    }

    /// The boundary of the picked faces `members` (indices into [`Self::faces`]) as cycles of
    /// half-edges, each walked once, in a deterministic order (by the first edge's vertices).
    fn cycles(&self, members: &[usize]) -> Result<Vec<Vec<HalfEdge>>, StrategyError> {
        let mut inside: BTreeMap<(u32, u32), usize> = BTreeMap::new();
        for &i in members {
            let Some(face) = self.faces.get(i) else {
                continue;
            };
            for &t in &face.triangles {
                if self.mesh.triangle(t).and_then(normal).is_none() {
                    continue;
                }
                for e in self.half_edges(t) {
                    if e.from != e.to {
                        *inside.entry((e.from, e.to)).or_insert(0) += 1;
                    }
                }
            }
        }
        // Boundary edges by their start, in order.
        let mut out_of: BTreeMap<u32, Vec<HalfEdge>> = BTreeMap::new();
        for &i in members {
            let Some(face) = self.faces.get(i) else {
                continue;
            };
            for &t in &face.triangles {
                if self.mesh.triangle(t).and_then(normal).is_none() {
                    continue;
                }
                for e in self.half_edges(t) {
                    if e.from != e.to && !inside.contains_key(&(e.to, e.from)) {
                        out_of.entry(e.from).or_default().push(e);
                    }
                }
            }
        }
        for list in out_of.values_mut() {
            list.sort_by_key(|e| (e.to, e.triangle));
            list.reverse();
        }
        let mut cycles = Vec::new();
        let budget: usize = out_of.values().map(Vec::len).sum();
        let mut steps = 0usize;
        while let Some((&start, _)) = out_of.iter().find(|(_, l)| !l.is_empty()) {
            let mut cycle = Vec::new();
            let mut at = start;
            loop {
                steps = steps.saturating_add(1);
                if steps > budget {
                    return Err(StrategyError::new(
                        code::INVALID_VALUE,
                        self.pointer.clone(),
                        "the picked faces' boundary does not form cycles",
                    ));
                }
                let Some(e) = out_of.get_mut(&at).and_then(Vec::pop) else {
                    break;
                };
                cycle.push(e);
                at = e.to;
                if at == start {
                    break;
                }
            }
            cycles.push(cycle);
        }
        Ok(cycles)
    }

    /// For every half-edge of the mesh's triangles, the triangle it belongs to, by its welded
    /// vertices (the first triangle where two share one).
    fn neighbours(&self) -> BTreeMap<(u32, u32), usize> {
        let mut map = BTreeMap::new();
        for t in 0..self.mesh.triangle_count() {
            for e in self.half_edges(t) {
                map.entry((e.from, e.to)).or_insert(t);
            }
        }
        map
    }

    /// What the part does across boundary edge `e` of a floor at `height`.
    fn beyond(
        &self,
        neighbours: &BTreeMap<(u32, u32), usize>,
        e: &HalfEdge,
        height: f64,
    ) -> Beyond {
        let Some(&t) = neighbours.get(&(e.to, e.from)) else {
            return Beyond::Mixed;
        };
        let Some(p) = self.mesh.triangle(t) else {
            return Beyond::Mixed;
        };
        // The neighbour's vertex off the shared edge decides.
        let (from, to) = (self.position(e.from), self.position(e.to));
        let off = p
            .iter()
            .copied()
            .max_by(|x, y| {
                let dx = (*x - from).length().min((*x - to).length());
                let dy = (*y - from).length().min((*y - to).length());
                dx.total_cmp(&dy)
            })
            .unwrap_or(from);
        let h = off.dot(self.axis) - height;
        if h > FLAT_TOL {
            Beyond::Rises
        } else if h < -FLAT_TOL {
            Beyond::Drops
        } else {
            Beyond::Level
        }
    }

    fn position(&self, v: u32) -> Vec3 {
        self.mesh
            .vertices()
            .get(usize::try_from(v).unwrap_or(usize::MAX))
            .copied()
            .unwrap_or(Vec3::new(0.0, 0.0, 0.0))
    }

    /// How boundary edge `e` lies against its face.
    fn role(&self, e: &HalfEdge) -> EdgeRole {
        let (from, to) = (self.position(e.from), self.position(e.to));
        let d = to - from;
        let across = d - self.axis * d.dot(self.axis);
        if across.length() <= SAME_POINT {
            return EdgeRole::Axial;
        }
        let Some((n, _)) = self.mesh.triangle(e.triangle).and_then(normal) else {
            return EdgeRole::Axial;
        };
        let up = n.cross(d).dot(self.axis);
        if up > 0.0 {
            EdgeRole::Lower
        } else if up < 0.0 {
            EdgeRole::Upper
        } else {
            EdgeRole::Axial
        }
    }

    /// Whether `cycle` has lower edges, and whether it has upper ones.
    fn roles(&self, cycle: &[HalfEdge]) -> (bool, bool) {
        let mut lower = false;
        let mut upper = false;
        for e in cycle {
            match self.role(e) {
                EdgeRole::Lower => lower = true,
                EdgeRole::Upper => upper = true,
                EdgeRole::Axial => {}
            }
        }
        (lower, upper)
    }

    /// The error for a band of `what` that does not close round the part: its ends are the
    /// cycle's edges along the axis.
    fn open_band(&self, cycle: &[HalfEdge], what: &str) -> StrategyError {
        let ends: Vec<Vec2> = cycle
            .iter()
            .filter(|e| self.role(e) == EdgeRole::Axial)
            .map(|e| self.across(self.position(e.from)))
            .fold(Vec::new(), |mut v: Vec<Vec2>, p| {
                if !v.iter().any(|q| (*q - p).length() <= SAME_POINT) {
                    v.push(p);
                }
                v
            });
        let places = ends
            .iter()
            .take(4)
            .map(|p| format!("({}, {})", mm_plain(p.x), mm_plain(p.y)))
            .collect::<Vec<_>>()
            .join(" and ");
        let faces = self.faces_along(cycle);
        let mut err = StrategyError::new(
            code::INVALID_VALUE,
            self.at(faces.first().copied().unwrap_or(0)),
            format!(
                "the picked {what} do not close round the part: they end at {places}; pick the \
                 {what} between those ends too"
            ),
        );
        for p in ends {
            err.details.push(crate::ErrorDetail {
                code: code::INVALID_VALUE,
                message: format!("the picked {what} end here"),
                curves: Vec::new(),
                at: Some(p),
            });
        }
        err
    }

    /// The picked faces (indices into [`Self::faces`]) the edges of `cycle` belong to, in order
    /// of first appearance.
    fn faces_along(&self, cycle: &[HalfEdge]) -> Vec<usize> {
        let mut face_of: BTreeMap<usize, usize> = BTreeMap::new();
        for (i, f) in self.faces.iter().enumerate() {
            for &t in &f.triangles {
                face_of.entry(t).or_insert(i);
            }
        }
        let mut out = Vec::new();
        for e in cycle {
            if let Some(&i) = face_of.get(&e.triangle)
                && !out.contains(&i)
            {
                out.push(i);
            }
        }
        out
    }

    /// The lowest and highest point of `faces` along the axis.
    fn extent(&self, faces: &[usize]) -> (f64, f64) {
        faces
            .iter()
            .filter_map(|&i| self.faces.get(i))
            .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), f| {
                (lo.min(f.low), hi.max(f.high))
            })
    }

    /// The lowest and highest vertex of `cycle` along the axis.
    fn heights(&self, cycle: &[HalfEdge]) -> (f64, f64) {
        cycle
            .iter()
            .map(|e| self.position(e.from).dot(self.axis))
            .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), h| {
                (lo.min(h), hi.max(h))
            })
    }

    /// A point's coordinates across the axis (the workpiece frame's XY for the axis +Z).
    fn across(&self, p: Vec3) -> Vec2 {
        p.xy()
    }

    /// `cycle` projected along the axis as a closed polyline, the points an axial edge joins
    /// taken once; `None` when fewer than three points remain (a cycle with no extent across
    /// the axis).
    fn project(&self, cycle: &[HalfEdge]) -> Result<Option<Polyline>, StrategyError> {
        self.require_z()?;
        let mut points: Vec<Vec2> = Vec::with_capacity(cycle.len());
        for e in cycle {
            let p = self.across(self.position(e.from));
            if points.last().is_none_or(|q| (*q - p).length() > SAME_POINT) {
                points.push(p);
            }
        }
        while points.len() > 1
            && points
                .first()
                .zip(points.last())
                .is_some_and(|(a, b)| (*a - *b).length() <= SAME_POINT)
        {
            points.pop();
        }
        if points.len() < 3 {
            return Ok(None);
        }
        Polyline::new(points.into_iter().map(Vertex::line).collect(), true)
            .map(Some)
            .map_err(|e| {
                StrategyError::new(
                    code::INVALID_VALUE,
                    self.pointer.clone(),
                    format!("a boundary of the picked faces is not a curve: {e}"),
                )
            })
    }
}

/// The tool's side of a loop with the faces' normals on its right: counter-clockwise round
/// material, clockwise round a cavity.
fn side_of(path: &Polyline) -> ToolSide {
    if path.signed_area().unwrap_or(0.0) >= 0.0 {
        ToolSide::Outside
    } else {
        ToolSide::Inside
    }
}

/// The least and greatest distance from a vertex of `a` to polyline `b`.
fn distance_between(a: &Polyline, b: &Polyline) -> (f64, f64) {
    let segments: Vec<(Vec2, Vec2)> = b.segments().map(|s| (s.a, s.b)).collect();
    a.vertices()
        .iter()
        .map(|v| {
            segments
                .iter()
                .map(|&(s, e)| point_segment(v.p, s, e))
                .fold(f64::INFINITY, f64::min)
        })
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), d| {
            (lo.min(d), hi.max(d))
        })
}

fn point_segment(p: Vec2, a: Vec2, b: Vec2) -> f64 {
    let d = b - a;
    let len2 = d.dot(d);
    let t = if len2 > 0.0 {
        ((p - a).dot(d) / len2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (a + d * t - p).length()
}

/// A place where `mesh` (with its `bvh`) has material more than [`MATERIAL_MARGIN`] above
/// `height` (along +Z) inside `region` shrunk by the margin, or `None` (module docs). Errors
/// only when the region cannot be shrunk.
pub fn material_over(
    mesh: &Mesh,
    bvh: &Bvh,
    region: &Region,
    height: f64,
) -> Result<Option<Vec2>, pathcraft_geom::GeomError> {
    let level = height + MATERIAL_MARGIN;
    for r in region.offset(-MATERIAL_MARGIN, OffsetLimits::default())? {
        let b = r.bbox();
        let rings: Vec<Vec<Vec2>> = std::iter::once(r.outer())
            .chain(r.holes())
            .map(|p| p.linearize(MATERIAL_MARGIN, 1 << 20))
            .collect::<Result<_, _>>()?;
        let mut found = None;
        bvh.for_each_in_xy(b.min, b.max, |t, _| {
            if found.is_some() {
                return;
            }
            let Some(p) = mesh.triangle(t) else { return };
            let poly = clip_above(p, level);
            if poly.is_empty() {
                return;
            }
            found = meet(&poly, &r, &rings);
        });
        if found.is_some() {
            return Ok(found);
        }
    }
    Ok(None)
}

/// The area on the tool's side of wall loop `w`, as far as `reach` (mm) beyond the loop's box:
/// inside the loop for [`ToolSide::Inside`]; for [`ToolSide::Outside`], the loop's box grown by
/// `reach` with the loop as its hole. With [`material_over`] it finds part material the tool
/// would meet beside the walls (an overhang above an outline, an undercut in a cavity).
pub fn tool_side(w: &WallLoop, reach: f64) -> Result<Region, pathcraft_geom::GeomError> {
    let ccw = if w.path.signed_area().unwrap_or(0.0) >= 0.0 {
        w.path.clone()
    } else {
        w.path.reversed()
    };
    match w.side {
        ToolSide::Inside => Region::new(ccw, Vec::new()),
        ToolSide::Outside => {
            let b = ccw.bbox();
            let r = reach.max(MATERIAL_MARGIN);
            let (lo, hi) = (b.min - Vec2::new(r, r), b.max + Vec2::new(r, r));
            let outer = Polyline::new(
                [
                    Vec2::new(lo.x, lo.y),
                    Vec2::new(hi.x, lo.y),
                    Vec2::new(hi.x, hi.y),
                    Vec2::new(lo.x, hi.y),
                ]
                .into_iter()
                .map(Vertex::line)
                .collect(),
                true,
            )?;
            Region::new(outer, vec![ccw.reversed()])
        }
    }
}

/// The part of triangle `p` at or above `level` (Sutherland–Hodgman against one plane),
/// projected along +Z.
fn clip_above(p: [Vec3; 3], level: f64) -> Vec<Vec2> {
    let mut out = Vec::with_capacity(4);
    for i in 0..3 {
        let a = p[i];
        let b = p[(i + 1) % 3];
        let (da, db) = (a.z - level, b.z - level);
        if da >= 0.0 {
            out.push(a.xy());
        }
        if (da >= 0.0) != (db >= 0.0) {
            let t = da / (da - db);
            out.push((a + (b - a) * t).xy());
        }
    }
    out
}

/// A point of convex polygon `poly` inside region `r` (whose boundaries are `rings`), or of
/// `r` inside `poly`, or where their boundaries cross.
fn meet(poly: &[Vec2], r: &Region, rings: &[Vec<Vec2>]) -> Option<Vec2> {
    if let Some(p) = poly.iter().find(|p| r.contains(**p)) {
        return Some(*p);
    }
    let n = poly.len();
    let area: f64 = (0..n)
        .map(|i| poly[i].cross(poly[(i + 1) % n]))
        .sum::<f64>();
    if area.abs() > 0.0 {
        for ring in rings {
            for q in ring {
                let inside = (0..n).all(|i| {
                    let (a, b) = (poly[i], poly[(i + 1) % n]);
                    (b - a).cross(*q - a) * area.signum() > 0.0
                });
                if inside {
                    return Some(*q);
                }
            }
        }
    }
    for i in 0..n {
        let (a, b) = (poly[i], poly[(i + 1) % n]);
        for ring in rings {
            let m = ring.len();
            for j in 0..m {
                let (c, d) = (ring[j], ring[(j + 1) % m]);
                if let Some(x) = cross_point(a, b, c, d) {
                    return Some(x);
                }
            }
        }
    }
    None
}

/// Where segments `ab` and `cd` cross properly (each strictly between the other's ends).
fn cross_point(a: Vec2, b: Vec2, c: Vec2, d: Vec2) -> Option<Vec2> {
    let r = b - a;
    let s = d - c;
    let den = r.cross(s);
    if den == 0.0 {
        return None;
    }
    let t = (c - a).cross(s) / den;
    let u = (c - a).cross(r) / den;
    (t > 0.0 && t < 1.0 && u > 0.0 && u < 1.0).then(|| a + r * t)
}

fn mm(v: f64) -> String {
    format!("{} mm", mm_plain(v))
}

fn mm_plain(v: f64) -> String {
    let r = (v * 1000.0).round() / 1000.0;
    format!("{}", if r == 0.0 { 0.0 } else { r })
}

#[cfg(test)]
mod tests;
