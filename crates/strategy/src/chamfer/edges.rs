//! The edges a chamfer bevels from picked B-rep edges of a STEP part (D137, M2j.16): the
//! picked edges chained into closed loops, each the edge of a region bevelled as a drawing's.
//!
//! Source: a STEP part's B-rep edges and faces as the import counts them (M2j.13); chaining by
//! shared end vertices and a face's boundary as its unpaired directed edges (a closed
//! 2-manifold's faces and edges, de Berg et al., "Computational Geometry", 3rd ed., 2008, §2.2);
//! the level sets of the distance to a loop by `geom::offset` (Liu et al. 2007) and segment
//! crossing by orientation signs and point-to-segment distance (de Berg et al., §2.1).
//!
//! **The scope** is the reference's (`reference::bevel`, M2j.15), refused with its reasons, so
//! that the strategy never cuts a bevel the oracle has no model for: the picked edges chain into
//! closed loops (an open chain is `unsupported`, naming its ends; so is a vertex three picked
//! edges meet, or a closed edge's seam another picked edge ends at); along each loop a vertical
//! wall below meets one horizontal planar face above (normals within `mesh::cylinder::ANGLE_TOL`
//! of across or along +Z, the owner's value of D139), the loop's points at one height (within
//! `cylinder::RADIAL_TOL`); the bevel is no deeper than the wall below it; and no bevel's inner
//! line crosses, touches or comes within `cylinder::RADIAL_TOL` (the reference's `MEET_TOL`) of
//! another's or another edge of the top face.
//! A loop whose top is not the stock top is `unsupported` for M2j.6's reason (an edge below it
//! needs D136's reading of the cone against the part and the material; M2j.7).
//!
//! **The edge.** A loop bounds a region: the part's material where the top face lies inside it
//! (an `outside` chamfer: an outline or a boss), the cavity where the top face lies outside it
//! (`inside`: a hole). The tool bevels it as a drawing's edge (module docs of `chamfer`), the
//! bevel's top at the loop's height, its width the operation's `width`. The side comes from the
//! faces, and the operation's must agree: a `side` they contradict would put the tool into the
//! part, so it is an error naming both, and so are loops of both sides in one operation (as for
//! picked slopes, D132).
//!
//! **What the tool reaches.** The tip runs D + e below the loop (bevel and tip offset); the wall
//! below must reach down to it, or the tip would cut what lies at the wall's foot (an error at
//! `tip_offset` naming both heights). Part material on the tool's side of the loop within the
//! cone's widest reach of it, the centre's distance from the loop and the flank's radius at the
//! loop's height, and above the tip (`picked::material_above`: the far wall of a groove, a ledge
//! beside the loop) is an error with its place.
//!
//! The picked edges' vertices and faces are checked against the mesh and its face runs; one
//! past them is an error, never skipped.

use super::Cone;
use super::faces::TOP_TOL;
use crate::Context;
use crate::PartEdge;
use crate::StrategyError;
use crate::WALL_MARGIN;
use crate::code;
use crate::dropcutter::body::MAX_GRID_WORK;
use crate::picked::material_above;
use crate::profile::LINEARIZE_TOL;
use crate::profile::MAX_POINTS;
use pathcraft_geom::OffsetLimits;
use pathcraft_geom::Polyline;
use pathcraft_geom::Region;
use pathcraft_geom::Vec2;
use pathcraft_geom::Vec3;
use pathcraft_geom::Vertex;
use pathcraft_geom::m;
use pathcraft_job::Chamfer;
use pathcraft_job::ChamferSide;
use pathcraft_job::Selection;
use pathcraft_mesh::Bvh;
use pathcraft_mesh::Mesh;
use pathcraft_mesh::cylinder::ANGLE_TOL;
use pathcraft_mesh::cylinder::RADIAL_TOL;
use std::collections::BTreeMap;
use std::collections::BTreeSet;

/// Most segment pairs the check that the bevels meet nothing compares (AGENTS.md rule 3): the
/// strategy's cap on a part-sized loop of cheap steps, `dropcutter::body::MAX_GRID_WORK`.
pub const MAX_MEET_WORK: u64 = MAX_GRID_WORK as u64;

/// Most triangles the reading of the loops' faces looks at, each face once (AGENTS.md rule 3):
/// the same cap.
pub const MAX_FACE_WORK: usize = MAX_GRID_WORK;

/// How a face lies: horizontal facing up, vertical, or otherwise.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Lie {
    Up,
    Vertical,
    Other,
}

/// One closed loop of picked edges: its vertices (the mesh's, in order, not repeating the
/// first), its top face and walls, and the side its material lies on.
struct Loop {
    verts: Vec<u32>,
    top: usize,
    walls: BTreeSet<usize>,
    /// Whether the material lies inside the loop (an `outside` chamfer).
    material_inside: bool,
}

/// Picked edges at one height: the regions their loops bound and the height of the bevel's
/// lower end.
#[derive(Debug, Clone)]
pub(super) struct Edges {
    pub regions: Vec<Region>,
    pub low: f64,
}

/// The edges of the picked loops, grouped by height (lowest first), or the error for loops the
/// operation cannot bevel (module docs). `depth` is the bevel's depth along the axis
/// (`width` / tan θ), `cone` the tool's.
pub(super) fn edges(
    op: &Chamfer,
    ctx: &Context,
    cone: &Cone,
    depth: f64,
) -> Result<Vec<Edges>, StrategyError> {
    let sel = format!("{}/geometry/select/edges", ctx.op_pointer);
    let unsupported = |m: String| StrategyError::new(code::UNSUPPORTED, sel.clone(), m);
    let Selection::Edges(entries) = &ctx.select else {
        return Err(unsupported("the operation picks no edges".into()));
    };
    let (Some(part), Some(mesh)) = (ctx.part_edges.as_deref(), ctx.solid.as_deref()) else {
        return Err(StrategyError::new(
            code::UNSUPPORTED,
            format!("{}/geometry/select", ctx.op_pointer),
            "the part's edges are not given here: only a STEP part's B-rep edges can be picked",
        ));
    };
    // The face of each triangle, and each face's triangles.
    // The runs must sum to the mesh's triangles before anything is allocated by them.
    let covered = part
        .face_runs
        .iter()
        .try_fold(0usize, |a, &n| a.checked_add(n));
    if covered != Some(mesh.triangle_count()) {
        return Err(StrategyError::new(
            code::INVALID_VALUE,
            sel.clone(),
            "the part's faces do not cover its mesh",
        ));
    }
    let mut face_tris: Vec<Vec<usize>> = Vec::with_capacity(part.face_runs.len());
    let mut start = 0usize;
    for &n in &part.face_runs {
        let end = start.saturating_add(n);
        face_tris.push((start..end).collect());
        start = end;
    }
    let mut picked: Vec<&PartEdge> = Vec::with_capacity(entries.len());
    let mut seen = BTreeMap::new();
    for (i, &e) in entries.iter().enumerate() {
        let edge = usize::try_from(e)
            .ok()
            .and_then(|k| part.edges.get(k))
            .ok_or_else(|| {
                StrategyError::new(
                    code::INVALID_VALUE,
                    format!("{sel}/{i}"),
                    format!(
                        "the chamfer picks edge {e}, but the part has {} edges",
                        part.edges.len()
                    ),
                )
            })?;
        if let Some(before) = seen.insert(e, i) {
            return Err(StrategyError::new(
                code::INVALID_VALUE,
                format!("{sel}/{i}"),
                format!("edge {e} is picked twice (entries {before} and {i})"),
            ));
        }
        if edge.vertices.len() < 2 {
            return Err(StrategyError::new(
                code::INVALID_VALUE,
                format!("{sel}/{i}"),
                format!("edge {e} has fewer than two points"),
            ));
        }
        if let Some(v) = edge
            .vertices
            .iter()
            .find(|&&v| mesh.vertices().get(v as usize).is_none())
        {
            return Err(StrategyError::new(
                code::INVALID_VALUE,
                format!("{sel}/{i}"),
                format!(
                    "edge {e} runs through vertex {v}, but the part's mesh has {} vertices",
                    mesh.vertices().len()
                ),
            ));
        }
        if let Some(f) = edge.faces.iter().find(|&&f| f >= face_tris.len()) {
            return Err(StrategyError::new(
                code::INVALID_VALUE,
                format!("{sel}/{i}"),
                format!(
                    "edge {e} bounds face {f}, but the part has {} faces",
                    face_tris.len()
                ),
            ));
        }
        picked.push(edge);
    }
    // Every vertex of a picked edge lies in the mesh (checked above); one that does not is an
    // error here too, never a point made up.
    let pos = |v: u32| {
        mesh.vertices().get(v as usize).copied().ok_or_else(|| {
            StrategyError::new(
                code::INVALID_VALUE,
                sel.clone(),
                format!("vertex {v} lies past the part's mesh"),
            )
        })
    };
    let loops = chain(ctx, mesh, &picked, &face_tris, &unsupported)?;
    check_sides(op, ctx, mesh, &loops)?;
    let bvh = Bvh::new(mesh).map_err(|e| {
        StrategyError::new(
            code::INVALID_VALUE,
            sel.clone(),
            format!("the part's mesh: {e}"),
        )
    })?;
    let under = op.tip_offset;
    let allow = ctx.heights.allowance_xy.unwrap_or(0.0).max(0.0);
    let stock_top = ctx.stock.max.z;
    let mut groups: Vec<Edges> = Vec::new();
    let mut regions_of: Vec<(Region, Vec<Vec2>, usize, bool)> = Vec::new();
    for l in &loops {
        ctx.checkpoint()?;
        let pts3: Vec<Vec3> = l.verts.iter().map(|&v| pos(v)).collect::<Result<_, _>>()?;
        let h = pts3.first().map_or(0.0, |p| p.z);
        if pts3.iter().any(|p| (p.z - h).abs() > RADIAL_TOL) {
            return Err(unsupported(
                "the picked edges do not lie at one height".into(),
            ));
        }
        if pts3.len() < 3 {
            return Err(unsupported("a loop of fewer than three points".into()));
        }
        if (h - stock_top).abs() > TOP_TOL {
            return Err(unsupported(format!(
                "the picked edges lie at {h:.3}, not at the stock top {stock_top}: chamfer \
                 bevels edges at the stock top; an edge below it, after a facing, is not \
                 implemented"
            )));
        }
        // The bevel is no deeper than the wall below it, and the wall reaches down to the tip
        // (bevel, tip offset and the margin below the loop).
        let low = h - depth;
        let tip = low - under - WALL_MARGIN;
        let on_loop: BTreeSet<u32> = l.verts.iter().copied().collect();
        for &f in &l.walls {
            for &t in face_tris.get(f).map(Vec::as_slice).unwrap_or(&[]) {
                let tri = mesh.triangles().get(t).copied().ok_or_else(|| {
                    StrategyError::new(
                        code::INVALID_VALUE,
                        sel.clone(),
                        format!("face {f} names triangle {t}, past the part's mesh"),
                    )
                })?;
                for v in tri {
                    let p = pos(v)?;
                    if on_loop.contains(&v) {
                        continue;
                    }
                    if p.z > low + RADIAL_TOL {
                        return Err(unsupported(format!(
                            "the bevel is deeper than the wall below it near ({}, {}, {})",
                            p.x, p.y, p.z
                        )));
                    }
                    if p.z > tip + RADIAL_TOL {
                        return Err(StrategyError::new(
                            code::INVALID_VALUE,
                            format!("{}/kind/chamfer/tip_offset", ctx.op_pointer),
                            format!(
                                "the wall below the picked edges ends at {:.3} near ({}, {}): the \
                                 tip runs at {tip:.3} ({depth:.3} mm of bevel and {under} mm of \
                                 tip offset below the edge at {h}) and would cut what lies at the \
                                 wall's foot; use a smaller tip offset or a narrower bevel",
                                p.z, p.x, p.y
                            ),
                        ));
                    }
                }
            }
        }
        let pts: Vec<Vec2> = pts3.iter().map(|p| Vec2::new(p.x, p.y)).collect();
        let region = loop_region(&pts, &sel)?;
        // The part beside the loop, within the cone's reach and above the tip.
        let centre = cone.a + under * cone.t + allow + WALL_MARGIN;
        let widest = (cone.a + (h - tip) * cone.t).min(cone.big_r);
        let beside = tool_side(&region, l.material_inside, centre + widest, &sel)?;
        let geom = |e: pathcraft_geom::GeomError| {
            StrategyError::new(
                code::INVALID_VALUE,
                sel.clone(),
                format!("the area beside the picked edges: {e}"),
            )
        };
        if let Some(at) = material_above(
            mesh,
            &bvh,
            &beside,
            tip,
            &ctx.cancel,
            &ctx.op_pointer,
            &geom,
        )? {
            return Err(StrategyError::new(
                code::INVALID_VALUE,
                sel.clone(),
                format!(
                    "the part stands within the tool's reach beside the picked edges near ({}, \
                     {}), above the tip at {tip:.3}: a chamfer bevels an edge with a wall below \
                     it at least as deep as the tip, and the tool would cut what stands there",
                    at.x, at.y
                ),
            ));
        }
        regions_of.push((region.clone(), pts, l.top, l.material_inside));
        match groups.iter_mut().find(|g| (g.low - low).abs() <= TOP_TOL) {
            Some(g) => g.regions.push(region),
            None => groups.push(Edges {
                regions: vec![region],
                low,
            }),
        }
    }
    meets(&sel, op.width, mesh, &face_tris, &regions_of, &unsupported)?;
    groups.sort_by(|a, b| a.low.total_cmp(&b.low));
    Ok(groups)
}

/// The unit normal of triangle `t` (zero for one of no area).
fn normal(mesh: &Mesh, t: usize) -> Vec3 {
    mesh.triangle(t).map_or(Vec3::ZERO, |[a, b, c]| {
        let n = (b - a).cross(c - a);
        let l = n.length();
        if l > 0.0 { n * (1.0 / l) } else { Vec3::ZERO }
    })
}

fn lie(mesh: &Mesh, tris: &[usize]) -> Lie {
    let (up, across) = (m::cos(ANGLE_TOL), m::sin(ANGLE_TOL));
    let ns: Vec<Vec3> = tris
        .iter()
        .map(|&t| normal(mesh, t))
        .filter(|n| n.length() > 0.0)
        .collect();
    if ns.is_empty() {
        Lie::Other
    } else if ns.iter().all(|n| n.z >= up) {
        Lie::Up
    } else if ns.iter().all(|n| n.z.abs() <= across) {
        Lie::Vertical
    } else {
        Lie::Other
    }
}

/// The picked edges chained into closed loops, each with its top face, walls and side.
fn chain(
    ctx: &Context,
    mesh: &Mesh,
    picked: &[&PartEdge],
    face_tris: &[Vec<usize>],
    unsupported: &dyn Fn(String) -> StrategyError,
) -> Result<Vec<Loop>, StrategyError> {
    let missing = |v: u32| {
        StrategyError::new(
            code::INVALID_VALUE,
            format!("{}/geometry/select/edges", ctx.op_pointer),
            format!("vertex {v} lies past the part's mesh"),
        )
    };
    let pos = |v: u32| {
        mesh.vertices()
            .get(v as usize)
            .copied()
            .ok_or_else(|| missing(v))
    };
    let at = |p: Vec3| format!("({}, {}, {})", p.x, p.y, p.z);
    // Each face's lie, read once: the faces along the loops, their triangles counted against
    // MAX_FACE_WORK.
    let mut lies: BTreeMap<usize, Lie> = BTreeMap::new();
    let mut work = 0usize;
    // Open edges by their ends; an edge that ends where it starts is a loop of its own.
    let mut by_end: BTreeMap<u32, Vec<usize>> = BTreeMap::new();
    for (k, e) in picked.iter().enumerate() {
        if let (Some(&a), Some(&b)) = (e.vertices.first(), e.vertices.last())
            && a != b
        {
            by_end.entry(a).or_default().push(k);
            by_end.entry(b).or_default().push(k);
        }
    }
    // A closed edge is a loop of its own: its seam must not be another picked edge's end, or the
    // walk would run on into them.
    if let Some(&v) = picked
        .iter()
        .filter(|e| e.vertices.len() > 1 && e.vertices.first() == e.vertices.last())
        .filter_map(|e| e.vertices.first())
        .find(|v| by_end.contains_key(v))
    {
        let p = pos(v)?;
        return Err(unsupported(format!(
            "a closed picked edge and other picked edges meet at {}; such a chain is not read",
            at(p)
        )));
    }
    if let Some((&v, _)) = by_end.iter().find(|(_, ks)| ks.len() > 2) {
        let p = pos(v)?;
        return Err(unsupported(format!(
            "three or more picked edges meet at {}; such a chain is not read",
            at(p)
        )));
    }
    let ends: Vec<String> = by_end
        .iter()
        .filter(|(_, ks)| ks.len() == 1)
        .map(|(&v, _)| pos(v).map(at))
        .collect::<Result<_, _>>()?;
    if !ends.is_empty() {
        return Err(unsupported(format!(
            "the picked edges do not close into a loop: the chain ends at {}",
            ends.join(" and ")
        )));
    }
    let mut used = vec![false; picked.len()];
    let mut out = Vec::new();
    for start in 0..picked.len() {
        if used.get(start).copied().unwrap_or(true) {
            continue;
        }
        let mut verts: Vec<u32> = Vec::new();
        let mut members: Vec<usize> = Vec::new();
        let mut k = start;
        let mut at_v = picked.get(start).and_then(|e| e.vertices.first().copied());
        // Each step takes an unused edge, so the walk ends within the edges' count.
        for _ in 0..=picked.len() {
            let Some(e) = picked.get(k) else { break };
            if let Some(u) = used.get_mut(k) {
                *u = true;
            }
            members.push(k);
            let mut run: Vec<u32> = e.vertices.clone();
            if e.vertices.first().copied() != at_v {
                run.reverse();
            }
            if let Some((&last, rest)) = run.split_last() {
                verts.extend_from_slice(rest);
                at_v = Some(last);
            }
            let next = at_v.and_then(|v| by_end.get(&v)).and_then(|ks| {
                ks.iter()
                    .copied()
                    .find(|&j| j != k && !used.get(j).copied().unwrap_or(true))
            });
            match next {
                Some(j) => k = j,
                None => break,
            }
        }
        // The loop's faces: each picked edge has a top face and a wall.
        let mut top = None;
        let mut walls = BTreeSet::new();
        for &j in &members {
            for &f in picked.get(j).map(|e| e.faces.as_slice()).unwrap_or(&[]) {
                let lie_f = match lies.get(&f) {
                    Some(&l) => l,
                    None => {
                        ctx.checkpoint()?;
                        let tris = face_tris.get(f).map(Vec::as_slice).unwrap_or(&[]);
                        work = work.saturating_add(tris.len());
                        if work > MAX_FACE_WORK {
                            return Err(StrategyError::new(
                                code::TOO_LARGE,
                                format!("{}/geometry/select/edges", ctx.op_pointer),
                                "the faces along the picked edges have too many triangles to read",
                            ));
                        }
                        let l = lie(mesh, tris);
                        lies.insert(f, l);
                        l
                    }
                };
                match lie_f {
                    Lie::Up => {
                        if top.is_some_and(|t| t != f) {
                            return Err(unsupported(
                                "a loop of picked edges runs along two top faces; such a loop \
                                 is not read"
                                    .into(),
                            ));
                        }
                        top = Some(f);
                    }
                    Lie::Vertical => {
                        walls.insert(f);
                    }
                    Lie::Other => {
                        return Err(unsupported(format!(
                            "face {f} along the picked edges is neither a horizontal face above \
                             nor a vertical wall below; such an edge is not read"
                        )));
                    }
                }
            }
        }
        let Some(top) = top else {
            return Err(unsupported(
                "the picked edges have no horizontal face above them".into(),
            ));
        };
        if walls.is_empty() {
            return Err(unsupported(
                "the picked edges have no vertical wall below them".into(),
            ));
        }
        let material_inside = top_inside(mesh, face_tris, top, &verts).ok_or_else(|| {
            unsupported("the top face does not meet the picked edges along a triangle edge".into())
        })?;
        out.push(Loop {
            verts,
            top,
            walls,
            material_inside,
        });
    }
    Ok(out)
}

/// Whether the top face lies inside the loop `verts`: from the top face's triangle on the loop's
/// first segment (its third corner's side) and the loop's turning sense. `None` when no top
/// triangle lies on that segment.
fn top_inside(mesh: &Mesh, face_tris: &[Vec<usize>], top: usize, verts: &[u32]) -> Option<bool> {
    let plane = |v: u32| mesh.vertices().get(v as usize).map(|p| Vec2::new(p.x, p.y));
    let (&v0, &v1) = (verts.first()?, verts.get(1)?);
    let mut side = 0.0;
    for &t in face_tris.get(top)? {
        let tri = mesh.triangles().get(t)?;
        for k in 0..3 {
            let (a, b) = (tri.get(k)?, tri.get((k + 1) % 3)?);
            if (*a == v0 && *b == v1) || (*a == v1 && *b == v0) {
                let third = *tri.get((k + 2) % 3)?;
                let (p, q, r) = (plane(v0)?, plane(v1)?, plane(third)?);
                side = (q - p).cross(r - p).signum();
            }
        }
    }
    if side == 0.0 {
        return None;
    }
    let n = verts.len();
    let area: f64 = (0..n)
        .filter_map(|k| Some(plane(*verts.get(k)?)?.cross(plane(*verts.get((k + 1) % n)?)?)))
        .sum();
    // Counter-clockwise (area > 0) has its inside on the left of each segment.
    Some((area > 0.0) == (side > 0.0))
}

/// The region a loop bounds, counter-clockwise.
fn loop_region(pts: &[Vec2], sel: &str) -> Result<Region, StrategyError> {
    let poly = Polyline::new(pts.iter().map(|&p| Vertex::line(p)).collect(), true);
    let bad = |m: String| StrategyError::new(code::INVALID_VALUE, sel.to_owned(), m);
    let poly = poly.map_err(|e| bad(format!("the picked loop is no curve: {e}")))?;
    let area = poly
        .signed_area()
        .ok_or_else(|| bad("the picked loop is not closed".into()))?;
    let ccw = if area >= 0.0 { poly } else { poly.reversed() };
    Region::new(ccw, Vec::new()).map_err(|e| bad(format!("the picked loop bounds no region: {e}")))
}

/// The error for loops of both sides in one operation, or for a `side` the faces contradict
/// (module docs): the bevel would then lie in the part.
fn check_sides(
    op: &Chamfer,
    ctx: &Context,
    mesh: &Mesh,
    loops: &[Loop],
) -> Result<(), StrategyError> {
    let name = |s: ChamferSide| match s {
        ChamferSide::Outside => "outside",
        ChamferSide::Inside => "inside",
    };
    let side = |l: &Loop| {
        if l.material_inside {
            ChamferSide::Outside
        } else {
            ChamferSide::Inside
        }
    };
    let near = |l: &Loop| {
        l.verts
            .first()
            .and_then(|&v| mesh.vertices().get(v as usize))
            .map_or_else(String::new, |p| format!(" near ({}, {})", p.x, p.y))
    };
    let at = format!("{}/kind/chamfer/side", ctx.op_pointer);
    let outer = loops.iter().find(|l| side(l) == ChamferSide::Outside);
    let inner = loops.iter().find(|l| side(l) == ChamferSide::Inside);
    if let (Some(o), Some(i)) = (outer, inner) {
        return Err(StrategyError::new(
            code::INVALID_VALUE,
            at,
            format!(
                "the picked edges bound both the part's material (the loop{}, bevelled \
                 outside) and a cavity (the loop{}, bevelled inside); an operation cuts one \
                 side: pick each side's edges in an operation of its own",
                near(o),
                near(i)
            ),
        ));
    }
    if let Some(l) = loops.iter().find(|l| side(l) != op.side) {
        return Err(StrategyError::new(
            code::INVALID_VALUE,
            at,
            format!(
                "the picked edges{} bound {}: their bevel lies {} them, and the side `{}` would \
                 put the tool into the part",
                near(l),
                if l.material_inside {
                    "the part's material"
                } else {
                    "a cavity"
                },
                name(side(l)),
                name(op.side)
            ),
        ));
    }
    Ok(())
}

/// The area on the tool's side of the loop bounding `region` (counter-clockwise), within
/// `reach` of it: the region grown by `reach` with the loop as its hole when the material lies
/// inside the loop, else the region with itself shrunk by `reach` as its holes.
fn tool_side(
    region: &Region,
    material_inside: bool,
    reach: f64,
    sel: &str,
) -> Result<Region, StrategyError> {
    let geo = |e: pathcraft_geom::GeomError| {
        StrategyError::new(
            code::INVALID_VALUE,
            sel.to_owned(),
            format!("the area beside the picked edges: {e}"),
        )
    };
    let ccw = region.outer().clone();
    if material_inside {
        let grown = region.offset(reach, OffsetLimits::default()).map_err(geo)?;
        let outer = grown
            .into_iter()
            .next()
            .map(|r| r.outer().clone())
            .unwrap_or_else(|| ccw.clone());
        Region::new(outer, vec![ccw.reversed()]).map_err(geo)
    } else {
        let holes: Vec<Polyline> = region
            .offset(-reach, OffsetLimits::default())
            .map_err(geo)?
            .into_iter()
            .map(|r| r.outer().reversed())
            .collect();
        Region::new(ccw, holes).map_err(geo)
    }
}

/// `unsupported` when the bevels meet each other or another edge of their top faces: each
/// loop's inner line (the loop moved `width` into the material) must be one closed line that
/// crosses no other inner line and no other edge of its top face, and no corner of the top
/// face's other edges may lie within `width` of the loop.
fn meets(
    sel: &str,
    width: f64,
    mesh: &Mesh,
    face_tris: &[Vec<usize>],
    loops: &[(Region, Vec<Vec2>, usize, bool)],
    unsupported: &dyn Fn(String) -> StrategyError,
) -> Result<(), StrategyError> {
    let near = |p: Vec2| {
        unsupported(format!(
            "the bevels meet each other or another edge of the top face near ({}, {})",
            p.x, p.y
        ))
    };
    let plane = |v: u32| mesh.vertices().get(v as usize).map(|p| Vec2::new(p.x, p.y));
    // Each loop's inner line, as segments.
    let mut inner: Vec<Vec<(Vec2, Vec2)>> = Vec::with_capacity(loops.len());
    for (region, pts, _, material_inside) in loops {
        let first = pts.first().copied().unwrap_or(Vec2::ZERO);
        let delta = if *material_inside { -width } else { width };
        let moved = region
            .offset(delta, OffsetLimits::default())
            .map_err(|_| near(first))?;
        let [one] = moved.as_slice() else {
            return Err(near(first));
        };
        if !one.holes().is_empty() {
            return Err(near(first));
        }
        let line = one
            .outer()
            .linearize(LINEARIZE_TOL, MAX_POINTS)
            .map_err(|_| near(first))?;
        inner.push(segments(&line));
    }
    // Each top face's other edges: its boundary (directed edges without their reverse) less
    // the picked loops along it.
    let mut others: BTreeMap<usize, Vec<(Vec2, Vec2)>> = BTreeMap::new();
    let mut corners: BTreeMap<usize, Vec<Vec2>> = BTreeMap::new();
    for &(_, _, top, _) in loops {
        if others.contains_key(&top) {
            continue;
        }
        let tris = face_tris.get(top).map(Vec::as_slice).unwrap_or(&[]);
        let mut dir: BTreeSet<(u32, u32)> = BTreeSet::new();
        for &t in tris {
            let Some(tri) = mesh.triangles().get(t) else {
                continue;
            };
            for k in 0..3 {
                if let (Some(&a), Some(&b)) = (tri.get(k), tri.get((k + 1) % 3)) {
                    dir.insert((a, b));
                }
            }
        }
        let on_picked = |a: u32, b: u32| {
            loops.iter().any(|(_, pts, t, _)| {
                *t == top && {
                    let (pa, pb) = (plane(a), plane(b));
                    pa.is_some_and(|p| pts.contains(&p)) && pb.is_some_and(|p| pts.contains(&p))
                }
            })
        };
        let mut segs = Vec::new();
        let mut pts = Vec::new();
        for &(a, b) in &dir {
            if dir.contains(&(b, a)) || on_picked(a, b) {
                continue;
            }
            if let (Some(pa), Some(pb)) = (plane(a), plane(b)) {
                segs.push((pa, pb));
                pts.push(pa);
            }
        }
        others.insert(top, segs);
        corners.insert(top, pts);
    }
    let total_inner: u64 = inner.iter().map(|v| v.len() as u64).sum();
    let total_other: u64 = others.values().map(|v| v.len() as u64).sum();
    let loop_segs: u64 = loops.iter().map(|l| l.1.len() as u64).sum();
    let work = total_inner
        .saturating_mul(total_inner.saturating_add(total_other))
        .saturating_add(total_other.saturating_mul(loop_segs));
    if work > MAX_MEET_WORK {
        return Err(StrategyError::new(
            code::TOO_LARGE,
            sel.to_owned(),
            "the picked loops and their top faces have too many edges to check",
        ));
    }
    for (li, (_, pts, top, _)) in loops.iter().enumerate() {
        let mine = inner.get(li).map(Vec::as_slice).unwrap_or(&[]);
        // Other bevels' inner lines.
        for theirs in inner.iter().skip(li + 1) {
            for &(a, b) in mine {
                if theirs.iter().any(|&(c, d)| near_or_crossing(a, b, c, d)) {
                    return Err(near(a));
                }
            }
        }
        // The top face's other edges: crossed by the inner line, or a corner within the band.
        let theirs = others.get(top).map(Vec::as_slice).unwrap_or(&[]);
        for &(a, b) in mine {
            if theirs.iter().any(|&(c, d)| near_or_crossing(a, b, c, d)) {
                return Err(near(a));
            }
        }
        let ring = segments(pts);
        for &p in corners.get(top).map(Vec::as_slice).unwrap_or(&[]) {
            if ring.iter().any(|&(a, b)| distance(p, a, b) < width) {
                return Err(near(p));
            }
        }
    }
    Ok(())
}

/// The closed line `pts` as its segments.
fn segments(pts: &[Vec2]) -> Vec<(Vec2, Vec2)> {
    let n = pts.len();
    (0..n)
        .filter_map(|k| Some((*pts.get(k)?, *pts.get((k + 1) % n)?)))
        .collect()
}

/// The distance from `p` to the segment `ab`.
fn distance(p: Vec2, a: Vec2, b: Vec2) -> f64 {
    let ab = b - a;
    let l2 = ab.dot(ab);
    let t = if l2 > 0.0 {
        ((p - a).dot(ab) / l2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (p - (a + ab * t)).length()
}

/// Whether segments `ab` and `cd` cross, touch or come within `RADIAL_TOL` of each other (the
/// reference's `MEET_TOL`, the same owner's value): a strict crossing by orientation signs, else
/// the least distance from an end of one to the other.
pub(super) fn near_or_crossing(a: Vec2, b: Vec2, c: Vec2, d: Vec2) -> bool {
    let o = |p: Vec2, q: Vec2, r: Vec2| (q - p).cross(r - p);
    let (d1, d2, d3, d4) = (o(c, d, a), o(c, d, b), o(a, b, c), o(a, b, d));
    let strict = ((d1 > 0.0) != (d2 > 0.0) && d1 != 0.0 && d2 != 0.0)
        && ((d3 > 0.0) != (d4 > 0.0) && d3 != 0.0 && d4 != 0.0);
    strict
        || distance(a, c, d)
            .min(distance(b, c, d))
            .min(distance(c, a, b))
            .min(distance(d, a, b))
            < RADIAL_TOL
}
