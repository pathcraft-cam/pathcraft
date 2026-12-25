//! The picked faces of a 3D part (M2j.2): what `profile`, `pocket` and `chamfer` read from a
//! `faces` selection (architecture §3 "Face selections") in place of a drawing's curves.
//!
//! Source: elementary solid geometry of a closed, consistently oriented triangle mesh (each edge
//! used once in each direction, the outward normal by the right-hand rule, so its signed volume
//! `Σ a·(b × c) / 6` is positive), the boundary of a set of its triangles as the directed edges
//! whose reverse is not in the set (M. de Berg et al., "Computational Geometry: Algorithms and
//! Applications", 3rd ed., Springer 2008, §2.2, the doubly-connected edge list's half-edges and
//! their twins), and the parallel projection of a face along the tool axis.
//!
//! **Orientation.** The sides below follow from the triangles' winding, so a solid wound inward
//! (its signed volume not positive) would read every side the other way round: it is refused at
//! the operation's part, never read.
//!
//! **Kinds.** Each picked face is read against the operation's tool axis `a` in the workpiece
//! frame, from its triangles' unit normals `n` (triangles without area left out):
//! - a **floor** faces the tool and is flat across the axis: every `n·a` above [`WALL_COS`]
//!   and its vertices within [`FLAT_TOL`] of one height along the axis;
//! - a **wall** is parallel to the axis: every `|n·a|` at most [`WALL_COS`] (0.006°: over a
//!   wall 100 mm high its trace moves 0.01 mm);
//! - a **slope** faces the tool at one angle to the axis, a planar or conical chamfer: every
//!   `n·a` above [`WALL_COS`] and the angles `acos(n·a)` within [`SLOPE_TOL_DEG`] of each
//!   other, its angle their area-weighted mean; or, where they spread further, its vertices
//!   on one cone about an axis parallel to `a` within [`FLAT_TOL`] (`cone`, M2j.11: a cone's
//!   tessellated facets lean off its generators), its angle the cone's normal's;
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
//! boundary edges chain into cycles, which close on a closed, consistently wound mesh; a walk
//! that does not close is an error with its place. A directed boundary edge `e` of a triangle
//! with normal `n` has its face on its left seen from outside, so the face lies towards
//! `n × e`: above the edge when `(n × e)·a > 0` (a **lower** edge), below it when negative (an
//! **upper** edge); an edge along the axis has no length across it (**axial**). A lower edge
//! has the face's normal, turned across the axis, on its right: a cycle of lower edges seen
//! from the tool runs counter-clockwise round material (the tool outside it) and clockwise
//! round a cavity (the tool inside it).
//!
//! The picked faces of a kind fall into **pieces**, the sets connected across shared edges, and
//! each piece's cycles are read together:
//! - Walls: each cycle of lower and axial edges is a **wall loop**, projected along the axis.
//!   A cycle with both lower and upper edges is, in a piece without a wall loop, a band of walls
//!   that does not close round the part, and in a piece with one, an opening through the walls
//!   (a window or a slot): each an error naming its places. A piece without a lower cycle is
//!   an error too.
//! - Slopes: a **band** is a piece with exactly one lower cycle (where the slopes meet what lies
//!   below them) and one upper cycle (where they meet what lies above them); its width across the
//!   axis is measured from each loop to the other. Slopes that meet below (a V-groove, a pit:
//!   no lower cycle), meet above (a cone's tip: no upper one), have an opening, or are two bands
//!   joined are each an error at the piece, never a band dropped or paired with another
//!   piece's loop.
//! - Floors at one height: their boundary cycles, projected, nest into regions (even-odd,
//!   `geom::regions_from_loops`). Across each boundary edge the mesh's neighbouring triangle
//!   says whether the part **rises** there (an island's or the pocket's wall), **drops** (a
//!   hole below the floor) or goes on **level** (an unpicked face at the same height).
//!
//! Vertices are joined by position, so faces that share an edge share it even where an import
//! kept their vertices apart. The half-edges are indexed once and each is walked once; at most
//! [`MAX_BOUNDARY_EDGES`] boundary edges are read (`too_large` past it), and the long loops
//! check the operation's cancellation token.
//!
//! **The part over an area.** [`Picked::material_over`] finds part material above a height
//! inside a region: each triangle over the region is clipped to the part above the height plus
//! [`MATERIAL_MARGIN`] (I. E. Sutherland, G. W. Hodgman, "Reentrant polygon clipping",
//! Communications of the ACM 17(1), 1974) and its projection tested against the region shrunk by
//! the same margin. For a closed mesh the projection of the triangles above a height is the
//! projection of the solid above it (`zlevel::material`'s note), so nothing standing there is
//! missed; the margin keeps the walls on the region's boundary out of it. The distances and
//! region tests look segments up in a uniform grid, so their work grows with what lies near a
//! point, not with the whole loop.

use crate::Context;
use crate::StrategyError;
use crate::checkpoint;
use crate::code;
use crate::fixed_axis;
use pathcraft_geom::Aabb2;
use pathcraft_geom::Cancel;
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
use std::collections::BTreeSet;

/// A floor's vertices lie within this (mm) of one height along the axis.
pub const FLAT_TOL: f64 = 1e-4;
/// A wall's triangles have `|n·a|` at most this (the cosine of 89.994°).
pub const WALL_COS: f64 = 1e-4;
/// A slope's triangles turn from the axis by angles at most this far apart (degrees): the
/// facets of a tessellated cone lean a little off its generators.
pub const SLOPE_TOL_DEG: f64 = 0.5;
/// What [`Picked::material_over`] keeps off the region's boundary and the height (mm).
pub const MATERIAL_MARGIN: f64 = 1e-3;
/// The most boundary edges the picked faces of one kind may have.
pub const MAX_BOUNDARY_EDGES: usize = 1 << 22;
/// Points closer than this (mm) across the axis are one point of a projected loop.
const SAME_POINT: f64 = 1e-9;
/// A triangle with less area (mm²) has no normal.
const NO_AREA: f64 = 1e-12;
/// Steps between two checks of the cancellation token.
const STEPS_PER_CHECK: usize = 4096;
/// The most places an error lists.
const LISTED_PLACES: usize = 4;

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
    /// Its area-weighted mean unit normal (a wall's points across the axis).
    pub normal: Vec3,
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
    /// The lowest point of the lower loop and the highest of the upper one, along the axis.
    pub low: f64,
    pub high: f64,
    /// The least and greatest distance across the axis between the two loops, measured from
    /// the vertices of each to the other.
    pub width_min: f64,
    pub width_max: f64,
    /// The slopes' angles from the axis: the least and greatest of the faces' means (degrees).
    pub angle_min_deg: f64,
    pub angle_max_deg: f64,
    /// The band's picked faces (indices into [`Picked::faces`]), ascending.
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
    /// Some of these along the loop, or no neighbour across an edge.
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
    /// Each triangle's picked face (an index into `faces`).
    face_of: Vec<Option<usize>>,
    pub faces: Vec<Face>,
    axis: Vec3,
    op_pointer: String,
    pointer: String,
    cancel: Cancel,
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

/// A boundary cycle of picked faces, with the piece it bounds.
#[derive(Debug, Clone)]
struct Cycle {
    edges: Vec<HalfEdge>,
    piece: usize,
}

/// Reads the operation's picked faces: `ctx.solid` with `ctx.faces`, for a `faces` selection,
/// classified against the tool axis. Errors: no solid or no faces (`invalid_value` at the
/// selection), a tool axis this build does not machine (`unsupported_axis_mode`), a solid wound
/// inward (`invalid_value` at the part), a selected face with no triangle of area
/// (`invalid_value` at its entry).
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
    read_mesh(mesh, of, entries, axis, &ctx.op_pointer, &ctx.cancel)
}

/// [`read`] from its parts: `of` gives each triangle of `mesh` the entry of `entries` it belongs
/// to.
pub fn read_mesh<'a>(
    mesh: &'a Mesh,
    of: &[Option<u32>],
    entries: &[u32],
    axis: UnitVec3,
    op_pointer: &str,
    cancel: &Cancel,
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
    let volume: f64 = mesh
        .iter_triangles()
        .map(|[a, b, c]| a.dot(b.cross(c)))
        .sum::<f64>()
        / 6.0;
    if volume <= 0.0 || !volume.is_finite() {
        return Err(StrategyError::new(
            code::INVALID_VALUE,
            format!("{op_pointer}/geometry/part"),
            format!(
                "the part's triangles face inward (its signed volume is {} mm³), so which side \
                 of a picked face is outside cannot be told; export it with its triangles \
                 facing outward",
                mm_plain(volume)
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
    let mut face_of = vec![None; mesh.triangle_count()];
    for (index, &entry) in entries.iter().enumerate() {
        checkpoint(cancel, op_pointer)?;
        let at = format!("{pointer}/{index}");
        let triangles = by_entry.remove(&entry).unwrap_or_default();
        let face = classify(mesh, entry, index, triangles, a).ok_or_else(|| {
            StrategyError::new(
                code::INVALID_VALUE,
                at,
                format!("face {entry} has no triangle with an area"),
            )
        })?;
        for &t in &face.triangles {
            if let Some(slot) = face_of.get_mut(t) {
                *slot = Some(faces.len());
            }
        }
        faces.push(face);
    }
    Ok(Picked {
        mesh,
        weld: weld(mesh),
        face_of,
        faces,
        axis: a,
        op_pointer: op_pointer.to_owned(),
        pointer,
        cancel: cancel.clone(),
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
    let mut sum = Vec3::new(0.0, 0.0, 0.0);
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
        sum = sum + n * area;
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
            // A cone whose facets lean off its generators (M2j.11, `cone`).
            let mut seen = BTreeSet::new();
            let points: Vec<Vec3> = triangles
                .iter()
                .filter_map(|&t| mesh.triangle(t))
                .flatten()
                .filter(|p| seen.insert([p.x.to_bits(), p.y.to_bits(), p.z.to_bits()]))
                .collect();
            match cone::slope_deg(&points, a) {
                Some(angle_deg) => FaceKind::Slope { angle_deg },
                None => FaceKind::Curved,
            }
        }
    } else {
        FaceKind::Curved
    };
    let len = sum.length();
    Some(Face {
        entry,
        index,
        kind,
        triangles,
        low,
        high,
        normal: if len > 0.0 { sum * (1.0 / len) } else { sum },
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
    /// Its area-weighted mean unit normal (`None` without a triangle of area).
    pub normal: Option<Vec3>,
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
                normal: face.as_ref().map(|f| f.normal),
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

/// The representative of `i` in a union-find forest, with path halving.
fn find(parent: &mut [usize], mut i: usize) -> usize {
    while let Some(&p) = parent.get(i) {
        if p == i {
            break;
        }
        let gp = parent.get(p).copied().unwrap_or(p);
        if let Some(slot) = parent.get_mut(i) {
            *slot = gp;
        }
        i = gp;
    }
    i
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
            self.neighbours()?
        };
        let mut out = Vec::with_capacity(groups.len());
        for (height, members) in groups {
            let cycles = self.cycles(&members)?;
            let mut loops = Vec::new();
            for cycle in &cycles {
                let mut beyond: Option<Beyond> = None;
                for e in &cycle.edges {
                    let b = self.beyond(&neighbours, e, height);
                    beyond = Some(match beyond {
                        None => b,
                        Some(x) if x == b => x,
                        Some(_) => Beyond::Mixed,
                    });
                }
                if let Some(path) = self.project(&cycle.edges)? {
                    loops.push((path, beyond.unwrap_or(Beyond::Mixed)));
                }
            }
            let rings: Vec<Polyline> = loops.iter().map(|(p, _)| p.clone()).collect();
            let regions = regions_from_loops(&rings).map_err(|e| {
                StrategyError::new(
                    code::INVALID_VALUE,
                    self.at(members.first().copied().unwrap_or(0)),
                    format!(
                        "the boundaries of the floors at {} do not bound regions (two floors \
                         meet at a point, or a floor touches itself): {e}",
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

    /// The closed loops of the picked walls (module docs). Walls that do not close round the
    /// part, and walls with an opening through them, are an error at one of their faces,
    /// naming the places.
    pub fn wall_loops(&self) -> Result<Vec<WallLoop>, StrategyError> {
        self.require_z()?;
        let members: Vec<usize> = self.of_kind(|k| *k == FaceKind::Wall);
        let cycles = self.cycles(&members)?;
        let pieces = Self::by_piece(&cycles);
        let mut out = Vec::new();
        for list in pieces.values() {
            let mut lowers = Vec::new();
            let mut mixed = Vec::new();
            for &c in list {
                let Some(cycle) = cycles.get(c) else { continue };
                match self.roles(&cycle.edges) {
                    (true, true) => mixed.push(cycle),
                    (true, false) => lowers.push(cycle),
                    _ => {}
                }
            }
            if let Some(cycle) = mixed.first() {
                return Err(if lowers.is_empty() {
                    self.open_band(&cycle.edges, "walls")
                } else {
                    self.opening(&cycle.edges, "walls")
                });
            }
            if lowers.is_empty() {
                let faces: Vec<usize> = list
                    .iter()
                    .filter_map(|&c| cycles.get(c))
                    .flat_map(|c| self.faces_along(&c.edges))
                    .collect();
                return Err(StrategyError::new(
                    code::INVALID_VALUE,
                    self.at(faces.first().copied().unwrap_or(0)),
                    "the picked walls have no lower edge: no floor or face lies below them",
                ));
            }
            for cycle in lowers {
                let faces = self.faces_along(&cycle.edges);
                let Some(path) = self.project(&cycle.edges)? else {
                    continue;
                };
                let (low, high) = self.extent(&faces);
                out.push(WallLoop {
                    side: self.side_of(&path, &faces)?,
                    path,
                    low,
                    high,
                    faces,
                });
            }
        }
        Ok(out)
    }

    /// The closed bands of the picked slopes (module docs): each connected piece of them with its
    /// one lower and one upper loop. Any other piece is an error at one of its faces.
    pub fn bands(&self) -> Result<Vec<Band>, StrategyError> {
        self.require_z()?;
        let members: Vec<usize> = self.of_kind(|k| matches!(k, FaceKind::Slope { .. }));
        let cycles = self.cycles(&members)?;
        let pieces = Self::by_piece(&cycles);
        let mut out = Vec::new();
        for list in pieces.values() {
            let mut lowers = Vec::new();
            let mut uppers = Vec::new();
            let mut mixed = Vec::new();
            let mut faces: BTreeSet<usize> = BTreeSet::new();
            for &c in list {
                let Some(cycle) = cycles.get(c) else { continue };
                faces.extend(self.faces_along(&cycle.edges));
                match self.roles(&cycle.edges) {
                    (true, true) => mixed.push(cycle),
                    (true, false) => lowers.push(cycle),
                    (false, true) => uppers.push(cycle),
                    (false, false) => {}
                }
            }
            let first = faces.first().copied().unwrap_or(0);
            let named = self.entries(&faces);
            if let Some(cycle) = mixed.first() {
                return Err(if lowers.is_empty() || uppers.is_empty() {
                    self.open_band(&cycle.edges, "slopes")
                } else {
                    self.opening(&cycle.edges, "slopes")
                });
            }
            let why = match (lowers.len(), uppers.len()) {
                (1, 1) => None,
                (0, _) => Some(format!(
                    "the picked slopes ({named}) have no lower edge: they meet below (a V-groove \
                     or a pit), where no wall stands under them; a chamfer bevels an edge with a \
                     wall below it"
                )),
                (_, 0) => Some(format!(
                    "the picked slopes ({named}) have no upper edge: they meet above (a cone's \
                     tip or a ridge), where no face lies over them"
                )),
                (l, u) => Some(format!(
                    "the picked slopes ({named}) form one surface with {l} lower and {u} upper \
                     edges (two chamfers that meet, or a slope round several holes); pick the \
                     faces of one chamfer band at a time"
                )),
            };
            if let Some(why) = why {
                return Err(StrategyError::new(code::INVALID_VALUE, self.at(first), why));
            }
            let (Some(lc), Some(uc)) = (lowers.first(), uppers.first()) else {
                continue;
            };
            let (Some(lower), Some(upper)) = (self.project(&lc.edges)?, self.project(&uc.edges)?)
            else {
                continue;
            };
            // An upper cycle has the normals on its left: turned, on its right.
            let upper = upper.reversed();
            let (low, _) = self.heights(&lc.edges);
            let (_, high) = self.heights(&uc.edges);
            let (a_min, a_max) = self.distance_between(&lower, &upper)?;
            let (b_min, b_max) = self.distance_between(&upper, &lower)?;
            let (angle_min_deg, angle_max_deg) = faces
                .iter()
                .filter_map(|&i| match self.faces.get(i)?.kind {
                    FaceKind::Slope { angle_deg } => Some(angle_deg),
                    _ => None,
                })
                .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), a| {
                    (lo.min(a), hi.max(a))
                });
            let along: Vec<usize> = faces.iter().copied().collect();
            out.push(Band {
                side: self.side_of(&lower, &along)?,
                lower,
                upper,
                low,
                high,
                width_min: a_min.min(b_min),
                width_max: a_max.max(b_max),
                angle_min_deg,
                angle_max_deg,
                faces: along,
            });
        }
        Ok(out)
    }

    /// A place where the part has material more than [`MATERIAL_MARGIN`] above `height` along
    /// the axis inside `region` shrunk by the margin, or `None` (module docs). `bvh` is the
    /// solid's. Errors: an axis other than +Z, a region that cannot be shrunk, cancellation.
    pub fn material_over(
        &self,
        bvh: &Bvh,
        region: &Region,
        height: f64,
    ) -> Result<Option<Vec2>, StrategyError> {
        self.require_z()?;
        material_above(
            self.mesh,
            bvh,
            region,
            height,
            &self.cancel,
            &self.op_pointer,
            &|e| self.geom_error(e),
        )
    }

    /// The area on the tool's side of wall loop `w`, as far as `reach` (mm) beyond the loop's
    /// box: inside the loop for [`ToolSide::Inside`]; for [`ToolSide::Outside`], the loop's box
    /// grown by `reach` with the loop as its hole. With [`Self::material_over`] it finds part
    /// material the tool would meet beside the walls (an overhang above an outline, an undercut
    /// in a cavity). Errors for an axis other than +Z.
    pub fn tool_side(&self, w: &WallLoop, reach: f64) -> Result<Region, StrategyError> {
        self.require_z()?;
        let area = w
            .path
            .signed_area()
            .ok_or_else(|| self.geom_message("a wall loop is not closed"))?;
        let ccw = if area >= 0.0 {
            w.path.clone()
        } else {
            w.path.reversed()
        };
        let region = match w.side {
            ToolSide::Inside => Region::new(ccw, Vec::new()),
            ToolSide::Outside => {
                let b = ccw.bbox();
                let r = reach.max(MATERIAL_MARGIN);
                let (lo, hi) = (b.min - Vec2::new(r, r), b.max + Vec2::new(r, r));
                Polyline::new(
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
                )
                .and_then(|outer| Region::new(outer, vec![ccw.reversed()]))
            }
        };
        region.map_err(|e| self.geom_error(e))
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

    fn geom_error(&self, e: pathcraft_geom::GeomError) -> StrategyError {
        self.geom_message(&e.to_string())
    }

    fn geom_message(&self, m: &str) -> StrategyError {
        StrategyError::new(
            code::INVALID_VALUE,
            self.pointer.clone(),
            format!("the picked faces' outline: {m}"),
        )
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

    /// The entries of `faces`, as a message names them ("faces 3, 4 and 7").
    fn entries(&self, faces: &BTreeSet<usize>) -> String {
        let list: Vec<String> = faces
            .iter()
            .filter_map(|&i| self.faces.get(i))
            .map(|f| f.entry.to_string())
            .take(8)
            .collect();
        let more = faces.len().saturating_sub(list.len());
        let mut s = match list.as_slice() {
            [one] => format!("face {one}"),
            [rest @ .., last] => format!("faces {} and {last}", rest.join(", ")),
            [] => "no face".to_owned(),
        };
        if more > 0 {
            s.push_str(&format!(" and {more} more"));
        }
        s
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
        [(a, b), (b, c), (c, a)].map(|(from, to)| HalfEdge {
            from,
            to,
            triangle: t,
        })
    }

    /// The half-edges of the picked faces `members` (indices into [`Self::faces`]), triangles
    /// without area left out.
    fn member_edges(&self, members: &[usize]) -> Vec<HalfEdge> {
        members
            .iter()
            .filter_map(|&i| self.faces.get(i))
            .flat_map(|f| f.triangles.iter().copied())
            .filter(|&t| self.mesh.triangle(t).and_then(normal).is_some())
            .flat_map(|t| self.half_edges(t))
            .filter(|e| e.from != e.to)
            .collect()
    }

    /// The boundary of the picked faces `members` (indices into [`Self::faces`]) as cycles of
    /// half-edges, each with its piece (the members connected across shared edges), each edge
    /// walked once, in a deterministic order. A walk that does not close is an error with its
    /// place.
    fn cycles(&self, members: &[usize]) -> Result<Vec<Cycle>, StrategyError> {
        let edges = self.member_edges(members);
        let inside: BTreeSet<(u32, u32)> = edges.iter().map(|e| (e.from, e.to)).collect();
        // The pieces: members joined across every edge shared inside the set.
        let mut parent: Vec<usize> = (0..self.faces.len()).collect();
        let mut by_pair: BTreeMap<(u32, u32), usize> = BTreeMap::new();
        for e in &edges {
            if let Some(f) = self.face_of.get(e.triangle).copied().flatten() {
                by_pair.entry((e.from, e.to)).or_insert(f);
            }
        }
        for (&(p, q), &f) in &by_pair {
            if let Some(&g) = by_pair.get(&(q, p)) {
                let (rf, rg) = (find(&mut parent, f), find(&mut parent, g));
                if rf != rg
                    && let Some(slot) = parent.get_mut(rf.max(rg))
                {
                    *slot = rf.min(rg);
                }
            }
        }
        // Boundary edges by their start, each list consumed from its end.
        let mut out_of: BTreeMap<u32, Vec<HalfEdge>> = BTreeMap::new();
        let mut count = 0usize;
        for e in edges {
            if !inside.contains(&(e.to, e.from)) {
                count = count.saturating_add(1);
                if count > MAX_BOUNDARY_EDGES {
                    return Err(StrategyError::new(
                        code::TOO_LARGE,
                        self.pointer.clone(),
                        format!(
                            "the picked faces have more than {MAX_BOUNDARY_EDGES} boundary edges"
                        ),
                    ));
                }
                out_of.entry(e.from).or_default().push(e);
            }
        }
        for list in out_of.values_mut() {
            list.sort_by_key(|e| std::cmp::Reverse((e.to, e.triangle)));
        }
        let starts: Vec<u32> = out_of.keys().copied().collect();
        let mut cycles = Vec::new();
        let mut steps = 0usize;
        for start in starts {
            while out_of.get(&start).is_some_and(|l| !l.is_empty()) {
                let mut cycle = Vec::new();
                let mut at = start;
                loop {
                    steps = steps.saturating_add(1);
                    if steps.is_multiple_of(STEPS_PER_CHECK) {
                        checkpoint(&self.cancel, &self.op_pointer)?;
                    }
                    let Some(e) = out_of.get_mut(&at).and_then(Vec::pop) else {
                        let p = self.across(self.position(at));
                        return Err(StrategyError::new(
                            code::INVALID_VALUE,
                            self.pointer.clone(),
                            format!(
                                "the boundary of the picked faces does not close at ({}, {}): \
                                 the part's mesh has a gap or triangles wound against their \
                                 neighbours there",
                                mm_plain(p.x),
                                mm_plain(p.y)
                            ),
                        ));
                    };
                    cycle.push(e);
                    at = e.to;
                    if at == start {
                        break;
                    }
                }
                let piece = cycle
                    .first()
                    .and_then(|e| self.face_of.get(e.triangle).copied().flatten())
                    .map_or(0, |f| find(&mut parent, f));
                cycles.push(Cycle {
                    edges: cycle,
                    piece,
                });
            }
        }
        Ok(cycles)
    }

    /// The cycles (indices) of each piece, the pieces in order.
    fn by_piece(cycles: &[Cycle]) -> BTreeMap<usize, Vec<usize>> {
        let mut out: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        for (i, c) in cycles.iter().enumerate() {
            out.entry(c.piece).or_default().push(i);
        }
        out
    }

    /// For every half-edge of the mesh's triangles, the triangle it belongs to, by its welded
    /// vertices (the first triangle where two share one).
    fn neighbours(&self) -> Result<BTreeMap<(u32, u32), usize>, StrategyError> {
        let mut map = BTreeMap::new();
        for t in 0..self.mesh.triangle_count() {
            if t.is_multiple_of(STEPS_PER_CHECK) {
                checkpoint(&self.cancel, &self.op_pointer)?;
            }
            for e in self.half_edges(t) {
                map.entry((e.from, e.to)).or_insert(t);
            }
        }
        Ok(map)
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

    /// The points across the axis where `cycle`'s axial edges stand, each once.
    fn axial_places(&self, cycle: &[HalfEdge]) -> Vec<Vec2> {
        cycle
            .iter()
            .filter(|e| self.role(e) == EdgeRole::Axial)
            .map(|e| self.across(self.position(e.from)))
            .fold(Vec::new(), |mut v: Vec<Vec2>, p| {
                if !v.iter().any(|q| (*q - p).length() <= SAME_POINT) {
                    v.push(p);
                }
                v
            })
    }

    /// An error at a face along `cycle` with `message` and `places` as details.
    fn placed(
        &self,
        cycle: &[HalfEdge],
        message: String,
        places: &[Vec2],
        what: &str,
    ) -> StrategyError {
        let faces = self.faces_along(cycle);
        let mut err = StrategyError::new(
            code::INVALID_VALUE,
            self.at(faces.first().copied().unwrap_or(0)),
            message,
        );
        for p in places.iter().take(LISTED_PLACES) {
            err.details.push(crate::ErrorDetail {
                code: code::INVALID_VALUE,
                message: what.to_owned(),
                curves: Vec::new(),
                at: Some(*p),
            });
        }
        err
    }

    /// The error for a band of `what` that does not close round the part: its ends are the
    /// cycle's edges along the axis.
    fn open_band(&self, cycle: &[HalfEdge], what: &str) -> StrategyError {
        let ends = self.axial_places(cycle);
        let message = format!(
            "the picked {what} do not close round the part: they end at {}; pick the {what} \
             between those ends too",
            places(&ends)
        );
        self.placed(
            cycle,
            message,
            &ends,
            &format!("the picked {what} end here"),
        )
    }

    /// The error for an opening through a closed band of `what` (a window or a slot): the cycle
    /// runs round the opening.
    fn opening(&self, cycle: &[HalfEdge], what: &str) -> StrategyError {
        let mut corners = self.axial_places(cycle);
        if corners.is_empty() {
            corners = cycle
                .iter()
                .take(1)
                .map(|e| self.across(self.position(e.from)))
                .collect();
        }
        let message = format!(
            "the picked {what} have an opening through them (a window or a slot) beside {}; a \
             tool following them would run into it: pick {what} without openings, or machine \
             the opening by its own operation",
            places(&corners)
        );
        self.placed(
            cycle,
            message,
            &corners,
            "an opening through the picked faces",
        )
    }

    /// The picked faces (indices into [`Self::faces`]) the edges of `cycle` belong to, in order
    /// of first appearance.
    fn faces_along(&self, cycle: &[HalfEdge]) -> Vec<usize> {
        let mut out = Vec::new();
        let mut seen = BTreeSet::new();
        for e in cycle {
            if let Some(i) = self.face_of.get(e.triangle).copied().flatten()
                && seen.insert(i)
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

    /// The tool's side of a loop with the faces' normals on its right: counter-clockwise round
    /// material, clockwise round a cavity. A loop without an area is an error at its faces.
    fn side_of(&self, path: &Polyline, faces: &[usize]) -> Result<ToolSide, StrategyError> {
        match path.signed_area() {
            Some(a) if a > 0.0 => Ok(ToolSide::Outside),
            Some(a) if a < 0.0 => Ok(ToolSide::Inside),
            _ => Err(StrategyError::new(
                code::INVALID_VALUE,
                self.at(faces.first().copied().unwrap_or(0)),
                "a loop of the picked faces encloses no area across the tool axis",
            )),
        }
    }

    /// The least and greatest distance from a vertex of `a` to polyline `b`.
    fn distance_between(&self, a: &Polyline, b: &Polyline) -> Result<(f64, f64), StrategyError> {
        let segments: Vec<(Vec2, Vec2)> = b.segments().map(|s| (s.a, s.b)).collect();
        let grid = SegGrid::new(segments);
        let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
        for (k, v) in a.vertices().iter().enumerate() {
            if k.is_multiple_of(STEPS_PER_CHECK) {
                checkpoint(&self.cancel, &self.op_pointer)?;
            }
            let d = grid.nearest(v.p);
            lo = lo.min(d);
            hi = hi.max(d);
        }
        Ok((lo, hi))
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
            .map_err(|e| self.geom_error(e))
    }
}

/// The places as a message lists them.
fn places(points: &[Vec2]) -> String {
    let list: Vec<String> = points
        .iter()
        .take(LISTED_PLACES)
        .map(|p| format!("({}, {})", mm_plain(p.x), mm_plain(p.y)))
        .collect();
    match list.as_slice() {
        [] => "an unknown place".to_owned(),
        [one] => one.clone(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

/// A place where `mesh` has material more than [`MATERIAL_MARGIN`] above `height` along +Z
/// inside `region` shrunk by the margin, or `None` ([`Picked::material_over`], which checks the
/// axis first). `bvh` is the mesh's; `geom` turns a region that cannot be shrunk into the
/// caller's error; the search checks `cancel` at `op_pointer`.
pub(crate) fn material_above(
    mesh: &Mesh,
    bvh: &Bvh,
    region: &Region,
    height: f64,
    cancel: &Cancel,
    op_pointer: &str,
    geom: &dyn Fn(pathcraft_geom::GeomError) -> StrategyError,
) -> Result<Option<Vec2>, StrategyError> {
    let level = height + MATERIAL_MARGIN;
    let shrunk = region
        .offset(-MATERIAL_MARGIN, OffsetLimits::default())
        .map_err(geom)?;
    for r in shrunk {
        let b = r.bbox();
        let rings: Vec<Vec<Vec2>> = std::iter::once(r.outer())
            .chain(r.holes())
            .map(|p| p.linearize(MATERIAL_MARGIN, MAX_BOUNDARY_EDGES))
            .collect::<Result<_, _>>()
            .map_err(geom)?;
        let grid = SegGrid::of_rings(&rings);
        let mut found = None;
        let mut steps = 0usize;
        let mut stopped = None;
        bvh.for_each_in_xy(b.min, b.max, |t, _| {
            if found.is_some() || stopped.is_some() {
                return;
            }
            steps = steps.wrapping_add(1);
            if steps.is_multiple_of(STEPS_PER_CHECK)
                && let Err(e) = checkpoint(cancel, op_pointer)
            {
                stopped = Some(e);
                return;
            }
            let Some(p) = mesh.triangle(t) else {
                return;
            };
            let poly = clip_above(p, level);
            if poly.is_empty() {
                return;
            }
            found = meet(&poly, &grid);
        });
        if let Some(e) = stopped {
            return Err(e);
        }
        if found.is_some() {
            return Ok(found);
        }
    }
    Ok(None)
}

/// Segments in a uniform grid of square cells, each registered in the cells its box covers.
struct SegGrid {
    segs: Vec<(Vec2, Vec2)>,
    cell: f64,
    bbox: Option<Aabb2>,
    cells: BTreeMap<(i64, i64), Vec<usize>>,
}

impl SegGrid {
    fn of_rings(rings: &[Vec<Vec2>]) -> SegGrid {
        let mut segs = Vec::new();
        for ring in rings {
            let n = ring.len();
            for (i, &a) in ring.iter().enumerate() {
                if let Some(&b) = ring.get((i + 1) % n.max(1)) {
                    segs.push((a, b));
                }
            }
        }
        SegGrid::new(segs)
    }

    fn new(segs: Vec<(Vec2, Vec2)>) -> SegGrid {
        let bbox = Aabb2::from_points(segs.iter().flat_map(|&(a, b)| [a, b]));
        // About one segment per cell along the boundary.
        let cell = bbox.map_or(1.0, |b| {
            let s = b.size();
            let extent = s.x.max(s.y);
            (extent / (segs.len().max(1) as f64).sqrt()).max(1e-6)
        });
        let mut cells: BTreeMap<(i64, i64), Vec<usize>> = BTreeMap::new();
        for (i, &(a, b)) in segs.iter().enumerate() {
            // Samples half a cell apart with the 3 x 3 cells round each: every cell the segment
            // passes through, in work linear in its length.
            let steps = ((b - a).length() / (0.5 * cell)).ceil();
            let steps = if steps.is_finite() {
                steps.min(1e7) as usize
            } else {
                0
            };
            let mut last = None;
            for k in 0..=steps {
                let t = if steps == 0 {
                    0.0
                } else {
                    k as f64 / steps as f64
                };
                let (x, y) = key(cell, a + (b - a) * t);
                if last == Some((x, y)) {
                    continue;
                }
                last = Some((x, y));
                for dx in -1..=1 {
                    for dy in -1..=1 {
                        let list = cells
                            .entry((x.saturating_add(dx), y.saturating_add(dy)))
                            .or_default();
                        if list.last() != Some(&i) {
                            list.push(i);
                        }
                    }
                }
            }
        }
        SegGrid {
            segs,
            cell,
            bbox,
            cells,
        }
    }

    /// The distance from `p` to the nearest segment (infinite without segments): rings of
    /// cells round `p`'s cell, until a ring cannot hold anything nearer.
    fn nearest(&self, p: Vec2) -> f64 {
        let Some(b) = self.bbox else {
            return f64::INFINITY;
        };
        let (cx, cy) = key(self.cell, p);
        // Far enough to cover the whole box from p.
        let far = (b.min - p).length().max((b.max - p).length()) + (b.max - b.min).length();
        let max_ring = ((far / self.cell).ceil() as i64).saturating_add(1);
        let mut best = f64::INFINITY;
        let mut ring = 0i64;
        while ring <= max_ring {
            for x in cx.saturating_sub(ring)..=cx.saturating_add(ring) {
                for y in cy.saturating_sub(ring)..=cy.saturating_add(ring) {
                    if (x - cx).abs() != ring && (y - cy).abs() != ring {
                        continue;
                    }
                    for &i in self.cells.get(&(x, y)).map_or(&[][..], Vec::as_slice) {
                        if let Some(&(a, c)) = self.segs.get(i) {
                            best = best.min(point_segment(p, a, c));
                        }
                    }
                }
            }
            // Every cell beyond this ring lies at least `ring` cells away.
            if best <= ring as f64 * self.cell {
                break;
            }
            ring += 1;
        }
        best
    }

    /// The segments whose cells meet box `b`, each once.
    fn near(&self, b: Aabb2) -> BTreeSet<usize> {
        let (x0, y0) = key(self.cell, b.min);
        let (x1, y1) = key(self.cell, b.max);
        let mut out = BTreeSet::new();
        // A box larger than the grid's own is clamped to it.
        let (gx0, gy0, gx1, gy1) = match self.bbox {
            Some(g) => {
                let (a, b2) = (key(self.cell, g.min), key(self.cell, g.max));
                (a.0, a.1, b2.0, b2.1)
            }
            None => return out,
        };
        for x in x0.max(gx0)..=x1.min(gx1) {
            for y in y0.max(gy0)..=y1.min(gy1) {
                if let Some(list) = self.cells.get(&(x, y)) {
                    out.extend(list.iter().copied());
                }
            }
        }
        out
    }

    /// Whether `p` lies inside the rings (even-odd): crossings of the ray from `p` along +X.
    fn contains(&self, p: Vec2) -> bool {
        let Some(g) = self.bbox else {
            return false;
        };
        if p.y < g.min.y || p.y > g.max.y || p.x > g.max.x {
            return false;
        }
        let ray = Aabb2::from_points([p, Vec2::new(g.max.x, p.y)]);
        let Some(ray) = ray else { return false };
        let mut inside = false;
        for i in self.near(ray) {
            let Some(&(a, b)) = self.segs.get(i) else {
                continue;
            };
            if (a.y > p.y) != (b.y > p.y) {
                let x = a.x + (p.y - a.y) / (b.y - a.y) * (b.x - a.x);
                if x > p.x {
                    inside = !inside;
                }
            }
        }
        inside
    }
}

fn key(cell: f64, p: Vec2) -> (i64, i64) {
    ((p.x / cell).floor() as i64, (p.y / cell).floor() as i64)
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

/// The part of triangle `p` at or above `level` along +Z (Sutherland–Hodgman against one
/// plane), projected along +Z. Callers have checked that the axis is +Z
/// ([`Picked::material_over`]).
fn clip_above(p: [Vec3; 3], level: f64) -> Vec<Vec2> {
    let mut out = Vec::with_capacity(4);
    for i in 0..3 {
        let (Some(&a), Some(&b)) = (p.get(i), p.get((i + 1) % 3)) else {
            continue;
        };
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

/// A point of convex polygon `poly` inside the rings of `grid`, or of the rings inside `poly`,
/// or where their boundaries cross.
fn meet(poly: &[Vec2], grid: &SegGrid) -> Option<Vec2> {
    if let Some(p) = poly.iter().find(|p| grid.contains(**p)) {
        return Some(*p);
    }
    let pb = Aabb2::from_points(poly.iter().copied())?;
    let near = grid.near(pb);
    let n = poly.len();
    let edge =
        |i: usize| -> Option<(Vec2, Vec2)> { Some((*poly.get(i)?, *poly.get((i + 1) % n)?)) };
    let area: f64 = (0..n)
        .filter_map(edge)
        .map(|(a, b)| a.cross(b))
        .sum::<f64>();
    for &i in &near {
        let Some(&(c, d)) = grid.segs.get(i) else {
            continue;
        };
        if area != 0.0
            && (0..n)
                .filter_map(edge)
                .all(|(a, b)| (b - a).cross(c - a) * area.signum() > 0.0)
        {
            return Some(c);
        }
        for (a, b) in (0..n).filter_map(edge) {
            if let Some(x) = cross_point(a, b, c, d) {
                return Some(x);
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

mod cone;

#[cfg(test)]
pub(crate) mod tests;
