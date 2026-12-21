//! The model a chamfer on picked edges is judged against (D137, M2j.15; architecture §3 "Edge
//! selections"): the 3D part with the bevel the job asks for taken off, derived from the job and
//! the part's solid alone (D36), never from `strategy::chamfer` or the toolpath.
//!
//! **Scope** (M2j.16's): the picked edges chain into closed loops, each where a vertical wall
//! below meets a horizontal planar face above (normals within [`FACE_ANGLE_TOL`] of across or
//! along +Z; the loop's points at one height within [`HEIGHT_TOL`]: D139's values in a new use,
//! approved by the owner on 2026-12-21). Anything else is `unsupported`, never guessed: a sloped top, a
//! leaning wall, an open chain (naming its ends), a vertex three picked edges meet, a bevel
//! deeper than the wall below it, a band wider than the top face, and two bevels that meet.
//!
//! **The bevel.** With `w` the operation's `width` and `α` the tool's included angle, the bevel
//! lies `d = w / tan(α/2)` deep on the wall. A point of the top face at distance `s < w` from the
//! loop (on the material's side) is lowered to `h − d·(1 − s/w)`: the plane through the loop
//! lowered by `d` and the loop moved `w` into the material, for a straight run; a cone about a
//! corner where the material turns away (its arc kept within [`crate::tabs::PATH_TOL`] of the
//! circle, the chords inside it); a mitre where it turns in.
//!
//! **The surgery.** The top faces and walls along the loops are rebuilt, everything else of the
//! mesh kept as it is:
//! - each wall triangle is clipped to `z ≤ h − d` (a convex polygon; the points where its edges
//!   cross that height are shared by the triangles on both sides of the edge);
//! - each top face is triangulated again (`geom::triangulate`) with every picked loop replaced
//!   by its inner bevel line;
//! - the bevel's strip joins the wall's new top line to the inner line: per straight run a
//!   convex polygon fanned from its upper corner, per turning-away corner a fan from the corner's
//!   point on the wall.
//!
//! The result must be closed (every edge used once each way, `derive::closed_mesh`); anything
//! else is an error, never a mesh repaired silently. Each of its triangles keeps the face it came
//! from: a kept triangle its own, a clipped wall its wall's, a top face's its top's; the strips
//! of each chamfer form one face of their own, after the part's. The result's triangles are
//! ordered by face, so its face runs count the part's faces as the part's do
//! ([`Bevelled::face_runs`]): a face selection reads the bevelled part as it reads the part, and
//! the chamfer selects its bevels (`faces::target_triangles_bevelled`).
//!
//! **Refused besides the scope:** bevels that meet or touch each other or another edge of the
//! top face, or whose inner line comes within [`MEET_TOL`] of another inner line or boundary, a loop with a segment of no length across the tool axis, and any triangle of a face
//! other than the top and the loop's walls that meets the wedge the bevel removes (the band
//! between the loop and its inner line, from the foot's height up to the top), such as a cavity
//! under the band. The surgery's work is held to [`crate::tabs::MAX_OWNER_WORK`] and its result
//! to [`MAX_OUTPUT`] vertices and triangles; past either the job is `too_large`.
//!
//! **Limits** (safe refusals, not guesses): a wall leaning by less than [`FACE_ANGLE_TOL`] is
//! read as vertical, but its foot drifts by up to `d·tan(FACE_ANGLE_TOL)` from the loop, and the
//! foot's points are matched to the loop within [`HEIGHT_TOL`] and at the foot's height exactly,
//! so such a wall is refused once that drift passes [`HEIGHT_TOL`] (a block leaning 0.0086° is
//! read with `w = 4` and refused with `w = 8`). A wall whose tessellation has no edge below a
//! corner of the loop is refused too.
//!
//! Source: the distance to a polygonal line and its level sets (offset lines meeting at a mitre
//! on the inner side of a corner, a circular arc on the outer side; elementary geometry);
//! clipping a convex polygon by a half-space (Sutherland and Hodgman, "Reentrant polygon
//! clipping", CACM 17(1), 1974); a triangle mesh's faces and edges as a closed 2-manifold
//! (de Berg et al., "Computational Geometry", 3rd ed., 2008, §2.2).

use crate::Error;
use crate::PartView;
use crate::code;
use crate::op_part;
use pathcraft_geom::Vec2;
use pathcraft_geom::Vec3;
use pathcraft_geom::m;
use pathcraft_job::Job;
use pathcraft_job::OpKind;
use pathcraft_job::Selection;
use pathcraft_mesh::Mesh;
use pathcraft_tool::Cutter;
use std::collections::BTreeMap;
use std::collections::BTreeSet;

/// How far a face's normals may lean from +Z (a top) or from across it (a wall), in radians:
/// D139's `mesh::cylinder::ANGLE_TOL` (0.01°) in a new use, approved by the owner
/// on 2026-12-21 (M2j.15).
pub const FACE_ANGLE_TOL: f64 = pathcraft_mesh::cylinder::ANGLE_TOL;

/// How far (mm) the loop's points may lie from one height, and the wall's points from the
/// bevel's foot: D139's `mesh::cylinder::RADIAL_TOL` (1e-3 mm) in a new use, approved by the
/// owner on 2026-12-21 (M2j.15).
pub const HEIGHT_TOL: f64 = pathcraft_mesh::cylinder::RADIAL_TOL;

/// The most vertices and triangles the bevelled part may have together: the derived part's
/// segment cap, [`crate::derive::MAX_SEGMENTS`], in a new use, approved by the owner on
/// 2026-12-21.
pub const MAX_OUTPUT: usize = crate::derive::MAX_SEGMENTS;

/// How close (mm) a bevel's inner line may come to another inner line, or to another boundary
/// of its top face, before the bevels are taken as meeting and refused: D139's
/// `mesh::cylinder::RADIAL_TOL` (1e-3 mm) reused as a distance, approved by the owner on
/// 2026-12-21. Exact touching is lost to rounding (the 40 × 20 block's long sides at `w = 10`
/// leave their inner lines 4e-15 mm apart), so it is refused by this distance.
pub const MEET_TOL: f64 = pathcraft_mesh::cylinder::RADIAL_TOL;

/// The bevelled part: its mesh and its faces as runs over its triangles (module docs): the
/// part's faces in their order, then one face per chamfer on picked edges, holding its bevels.
#[derive(Debug, Clone)]
pub struct Bevelled {
    pub mesh: Mesh,
    pub face_runs: Vec<usize>,
    /// Each chamfer's index in the setup's operations and the face of its bevels
    /// (`faces::target_triangles_bevelled`).
    pub bevels: Vec<(usize, usize)>,
}

/// One B-rep edge of a STEP part as the import gives it: its chain of the mesh's vertices
/// (closed when it ends where it starts) and the faces whose bounds use it, ascending.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Edge {
    pub vertices: Vec<u32>,
    pub faces: Vec<usize>,
}

/// One bevel the job asks for: a closed loop of the mesh's vertices along the picked edges,
/// the top face above it, its width and depth.
#[derive(Debug, Clone)]
struct Loop {
    /// The chamfer's index in the setup's operations.
    op: usize,
    verts: Vec<u32>,
    top: usize,
    walls: BTreeSet<usize>,
    w: f64,
    d: f64,
    at: String,
}

/// The part `part` of setup `setup` with every bevel its enabled chamfers on picked edges ask
/// for taken off, or `None` when no chamfer picks its edges. `parts` gives the part's solid in
/// the workpiece frame (`PartView::solid`, with its STEP faces and edges).
pub fn bevelled_part<'p>(
    job: &Job,
    setup: usize,
    part: &str,
    parts: &dyn Fn(&str) -> Option<PartView<'p>>,
) -> Result<Option<Bevelled>, Error> {
    let Some(s) = job.setups.get(setup) else {
        return Ok(None);
    };
    let mut loops = Vec::new();
    let mut solid = None;
    let mut work = Work::default();
    for (j, op) in s.operations.iter().enumerate() {
        let (OpKind::Chamfer(c), Selection::Edges(entries)) = (&op.kind, &op.geometry.select)
        else {
            continue;
        };
        if !op.enabled || op_part(job, op) != Some(part) {
            continue;
        }
        let at = format!("/setups/{setup}/operations/{j}");
        let sel = format!("{at}/geometry/select/edges");
        let sv = parts(part).and_then(|v| v.solid).ok_or_else(|| {
            Error::new(
                code::UNSUPPORTED,
                sel.clone(),
                format!("the edges of part `{part}` cannot be read here: its solid is not given"),
            )
        })?;
        let file = job.parts.iter().find(|p| p.id == part);
        if op.geometry.faces_sha256.as_deref() != file.map(|f| f.source.sha256.as_str()) {
            return Err(Error::new(
                code::INVALID_JOB,
                format!("{at}/geometry/faces_sha256"),
                format!(
                    "operation {}'s edges count in another file than part `{part}`'s; choose \
                     them again",
                    op.id
                ),
            ));
        }
        if s.instances_of(part).nth(1).is_some() {
            return Err(Error::new(
                code::UNSUPPORTED,
                sel,
                format!(
                    "part `{part}` has several instances in this setup; edges over several \
                         instances are not defined"
                ),
            ));
        }
        let crate::faces::PartFaces::Step { face_runs, .. } = sv.faces else {
            return Err(Error::new(
                code::UNSUPPORTED,
                sel,
                format!("part `{part}` is a mesh, which has no edges to pick"),
            ));
        };
        let w = c.width;
        if !(w.is_finite() && w > 0.0) {
            return Err(Error::new(
                code::INVALID_VALUE,
                format!("{at}/kind/chamfer/width"),
                format!("a chamfer's width must be above 0, is {w}"),
            ));
        }
        let half = half_angle(job, op, &at)?;
        let d = w / m::tan(half);
        let mut found = chain(sv.mesh, sv.edges, face_runs, entries, w, d, &sel, &mut work)?;
        for l in &mut found {
            l.op = j;
        }
        loops.extend(found);
        solid = Some(sv);
    }
    let Some(sv) = solid else {
        return Ok(None);
    };
    let crate::faces::PartFaces::Step { face_runs, .. } = sv.faces else {
        return Ok(None);
    };
    rebuild(sv.mesh, face_runs, &loops, &mut work).map(Some)
}

/// The surgery's work so far, held to [`crate::tabs::MAX_OWNER_WORK`] (golden rule 3).
#[derive(Debug, Default)]
struct Work(u64);

impl Work {
    /// Adds `n` steps of `what`; past the cap, `too_large` at `at`.
    fn spend(&mut self, n: u64, what: &str, at: &str) -> Result<(), Error> {
        self.0 = self.0.saturating_add(n);
        if self.0 > crate::tabs::MAX_OWNER_WORK {
            return Err(Error::new(
                code::TOO_LARGE,
                at,
                format!(
                    "the bevels need more than {} steps of work ({what})",
                    crate::tabs::MAX_OWNER_WORK
                ),
            ));
        }
        Ok(())
    }
}

/// The point of vertex `v`, or an error at `at` naming it.
fn point(verts: &[Vec3], v: u32, at: &str) -> Result<Vec3, Error> {
    verts.get(v as usize).copied().ok_or_else(|| {
        Error::new(
            code::INVALID_VALUE,
            at,
            format!(
                "vertex {v} is not in the part's mesh of {} vertices",
                verts.len()
            ),
        )
    })
}

/// The tool's half angle (rad) from its raw fields: a chamfer mill's, a V-bit's or an
/// engraver's included angle.
fn half_angle(job: &Job, op: &pathcraft_job::Operation, at: &str) -> Result<f64, Error> {
    let tool = job.tools.iter().find(|t| t.id == op.tool).ok_or_else(|| {
        Error::new(
            code::UNKNOWN_REFERENCE,
            format!("{at}/tool"),
            format!("no tool `{}`", op.tool),
        )
    })?;
    let angle = match tool.tool.cutter {
        Cutter::Chamfer { angle, .. }
        | Cutter::Vbit { angle, .. }
        | Cutter::Engraver { angle, .. } => angle,
        _ => {
            return Err(Error::new(
                code::INVALID_VALUE,
                format!("{at}/tool"),
                format!("tool `{}`: a chamfer cuts with a cone", op.tool),
            ));
        }
    };
    if !(angle.is_finite() && angle > 0.0 && angle < 180.0) {
        return Err(Error::new(
            code::INVALID_VALUE,
            format!("{at}/tool"),
            format!(
                "tool `{}`: an included angle of {angle}° is no cone",
                op.tool
            ),
        ));
    }
    Ok(0.5 * angle.to_radians())
}

/// The face of each triangle, from the STEP runs; `None` where they do not cover the mesh
/// exactly. The runs are summed with checks before anything is allocated by them (as
/// `faces::runs_end` walks them), so hostile runs cannot overflow.
fn face_of(face_runs: &[usize], triangles: usize) -> Option<Vec<usize>> {
    let mut end = 0usize;
    for &n in face_runs {
        end = end.checked_add(n).filter(|&e| e <= triangles)?;
    }
    if end != triangles {
        return None;
    }
    let mut out = Vec::with_capacity(triangles);
    for (f, &n) in face_runs.iter().enumerate() {
        out.extend(std::iter::repeat_n(f, n));
    }
    Some(out)
}

/// The triangles of each face, as ranges over the mesh's (the runs are contiguous), checked as
/// [`face_of`] checks them.
fn face_ranges(face_runs: &[usize], triangles: usize) -> Option<Vec<std::ops::Range<usize>>> {
    let mut out = Vec::with_capacity(face_runs.len());
    let mut end = 0usize;
    for &n in face_runs {
        let next = end.checked_add(n).filter(|&e| e <= triangles)?;
        out.push(end..next);
        end = next;
    }
    (end == triangles).then_some(out)
}

/// The unit normal of triangle `t` (zero for one of no area).
fn normal(mesh: &Mesh, t: usize) -> Vec3 {
    mesh.triangle(t).map_or(Vec3::ZERO, |[a, b, c]| {
        let n = (b - a).cross(c - a);
        let l = n.length();
        if l > 0.0 { n * (1.0 / l) } else { Vec3::ZERO }
    })
}

/// How a face lies: horizontal facing up, vertical, or otherwise.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Lie {
    Up,
    Vertical,
    Other,
}

fn lie(mesh: &Mesh, tris: &[usize]) -> Lie {
    let (up, across) = (m::cos(FACE_ANGLE_TOL), m::sin(FACE_ANGLE_TOL));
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

/// The picked edges `entries` chained into closed loops, each checked against the scope.
#[allow(clippy::too_many_arguments)]
fn chain(
    mesh: &Mesh,
    edges: &[Edge],
    face_runs: &[usize],
    entries: &[u32],
    w: f64,
    d: f64,
    sel: &str,
    work: &mut Work,
) -> Result<Vec<Loop>, Error> {
    let unsupported = |m: String| Error::new(code::UNSUPPORTED, sel, m);
    let ranges = face_ranges(face_runs, mesh.triangle_count()).ok_or_else(|| {
        Error::new(
            code::INVALID_VALUE,
            sel,
            "the part's faces do not cover its mesh",
        )
    })?;
    let face_tris = |f: usize| -> Result<Vec<usize>, Error> {
        ranges
            .get(f)
            .cloned()
            .map(Iterator::collect)
            .ok_or_else(|| {
                Error::new(
                    code::INVALID_VALUE,
                    sel,
                    format!(
                        "an edge names face {f}, but the part has {} faces",
                        ranges.len()
                    ),
                )
            })
    };
    // The picked edges, checked against the part's edges from the job (D36).
    let mut picked: Vec<&Edge> = Vec::new();
    let mut seen = BTreeMap::new();
    for (i, &e) in entries.iter().enumerate() {
        let edge = usize::try_from(e)
            .ok()
            .and_then(|e| edges.get(e))
            .ok_or_else(|| {
                Error::new(
                    code::INVALID_JOB,
                    format!("{sel}/{i}"),
                    format!(
                        "the chamfer picks edge {e}, but the part has {} edges (0 to {})",
                        edges.len(),
                        edges.len().saturating_sub(1)
                    ),
                )
            })?;
        if let Some(before) = seen.insert(e, i) {
            return Err(Error::new(
                code::INVALID_JOB,
                format!("{sel}/{i}"),
                format!("edge {e} is picked twice (entries {before} and {i})"),
            ));
        }
        if edge.vertices.len() < 2 {
            return Err(Error::new(
                code::INVALID_VALUE,
                format!("{sel}/{i}"),
                format!("edge {e} has fewer than two points"),
            ));
        }
        work.spend(edge.vertices.len() as u64, "reading the picked edges", sel)?;
        for &v in &edge.vertices {
            point(mesh.vertices(), v, &format!("{sel}/{i}"))?;
        }
        picked.push(edge);
    }
    // Chain by shared end vertices.
    let mut by_end: BTreeMap<u32, Vec<usize>> = BTreeMap::new();
    for (k, e) in picked.iter().enumerate() {
        if let (Some(&a), Some(&b)) = (e.vertices.first(), e.vertices.last())
            && a != b
        {
            by_end.entry(a).or_default().push(k);
            by_end.entry(b).or_default().push(k);
        }
    }
    let pos = |v: u32| point(mesh.vertices(), v, sel);
    if let Some((&v, _)) = by_end.iter().find(|(_, ks)| ks.len() > 2) {
        let p = pos(v)?;
        return Err(unsupported(format!(
            "three or more picked edges meet at ({}, {}, {}); such a chain is not read",
            p.x, p.y, p.z
        )));
    }
    if let Some((&v, _)) = by_end.iter().find(|(_, ks)| ks.len() == 1) {
        let ends: Vec<String> = by_end
            .iter()
            .filter(|(_, ks)| ks.len() == 1)
            .filter_map(|(&v, _)| pos(v).ok())
            .map(|p| format!("({}, {}, {})", p.x, p.y, p.z))
            .collect();
        let _ = v;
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
        let mut k = start;
        let mut at_v = picked.get(start).and_then(|e| e.vertices.first().copied());
        let mut steps = 0usize;
        loop {
            steps += 1;
            if steps > picked.len() + 1 {
                return Err(unsupported("the picked edges do not chain".into()));
            }
            let Some(e) = picked.get(k) else { break };
            if let Some(u) = used.get_mut(k) {
                *u = true;
            }
            let fwd = e.vertices.first().copied() == at_v;
            let mut chain: Vec<u32> = e.vertices.clone();
            if !fwd {
                chain.reverse();
            }
            // Leave out the last point: the next edge (or the loop's start) repeats it.
            if let Some((&last, rest)) = chain.split_last() {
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
        // The loop's faces: each picked edge in it has a top face and a wall. Each face is
        // read once.
        let in_loop: BTreeSet<u32> = verts.iter().copied().collect();
        let mut top = None;
        let mut walls = BTreeSet::new();
        let mut lies: BTreeMap<usize, Lie> = BTreeMap::new();
        for e in &picked {
            work.spend(e.vertices.len() as u64, "chaining the picked edges", sel)?;
            if !e.vertices.iter().any(|v| in_loop.contains(v)) {
                continue;
            }
            for &f in &e.faces {
                let l = match lies.get(&f) {
                    Some(&l) => l,
                    None => {
                        let tris = face_tris(f)?;
                        work.spend(tris.len() as u64, "reading the faces along the edges", sel)?;
                        let l = lie(mesh, &tris);
                        lies.insert(f, l);
                        l
                    }
                };
                match l {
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
        if verts.len() < 3 {
            return Err(unsupported("a loop of fewer than three points".into()));
        }
        // One height.
        let ps = verts
            .iter()
            .map(|&v| pos(v))
            .collect::<Result<Vec<Vec3>, Error>>()?;
        let h = ps.first().map_or(0.0, |p| p.z);
        if ps.iter().any(|p| (p.z - h).abs() > HEIGHT_TOL) {
            return Err(unsupported(
                "the picked edges do not lie at one height".into(),
            ));
        }
        // No segment without length across the tool axis: its direction is not defined.
        for (k, a) in ps.iter().enumerate() {
            let b = ps.get((k + 1) % ps.len()).copied().unwrap_or(*a);
            if (b.x - a.x == 0.0) && (b.y - a.y == 0.0) {
                return Err(unsupported(format!(
                    "the loop has a segment of no length across the tool axis at ({}, {}, {})",
                    a.x, a.y, a.z
                )));
            }
        }
        out.push(Loop {
            op: 0,
            verts,
            top,
            walls,
            w,
            d,
            at: sel.to_string(),
        });
    }
    Ok(out)
}

/// The mesh with the loops' bevels taken off (module docs, "The surgery"), its triangles ordered
/// by the face each came from.
fn rebuild(
    mesh: &Mesh,
    face_runs: &[usize],
    loops: &[Loop],
    work: &mut Work,
) -> Result<Bevelled, Error> {
    let at = loops.first().map_or(String::new(), |l| l.at.clone());
    let unsupported = |m: String| Error::new(code::UNSUPPORTED, at.clone(), m);
    let too_large = || {
        Error::new(
            code::TOO_LARGE,
            at.clone(),
            format!("the bevelled part needs more than {MAX_OUTPUT} vertices and triangles"),
        )
    };
    let ranges = face_ranges(face_runs, mesh.triangle_count()).ok_or_else(|| {
        Error::new(
            code::INVALID_VALUE,
            at.clone(),
            "the part's faces do not cover its mesh",
        )
    })?;
    let tris_face = face_of(face_runs, mesh.triangle_count()).ok_or_else(|| {
        Error::new(
            code::INVALID_VALUE,
            at.clone(),
            "the part's faces do not cover its mesh",
        )
    })?;
    let mut verts: Vec<Vec3> = mesh.vertices().to_vec();
    let src = mesh.triangles();
    work.spend(src.len() as u64, "reading the part's triangles", &at)?;
    let tops: BTreeSet<usize> = loops.iter().map(|l| l.top).collect();
    let walls: BTreeSet<usize> = loops.iter().flat_map(|l| l.walls.iter().copied()).collect();
    if tops.intersection(&walls).next().is_some() {
        return Err(unsupported("a face is both a top and a wall".into()));
    }
    let pos = |verts: &[Vec3], v: u32| point(verts, v, &at);
    // One face per chamfer after the part's own, holding its bevels.
    let ops: BTreeSet<usize> = loops.iter().map(|l| l.op).collect();
    let bevels: Vec<(usize, usize)> = ops
        .iter()
        .enumerate()
        .map(|(k, &op)| (op, face_runs.len() + k))
        .collect();
    let bevel_face = |op: usize| {
        bevels
            .iter()
            .find(|&&(o, _)| o == op)
            .map_or(face_runs.len(), |&(_, f)| f)
    };
    // Each triangle of the result with the face it came from.
    let mut out: Vec<([u32; 3], usize)> = Vec::new();
    // Everything else is kept.
    for (tri, &f) in src.iter().zip(&tris_face) {
        if !tops.contains(&f) && !walls.contains(&f) {
            out.push((*tri, f));
        }
    }
    // Each loop's height and the height of its foot.
    let mut per_loop = Vec::new();
    for l in loops {
        let first = l
            .verts
            .first()
            .ok_or_else(|| unsupported("an empty loop".into()))?;
        let h = pos(&verts, *first)?.z;
        per_loop.push((h, h - l.d));
    }
    // Walls: one clip height per wall face (from the loop it bounds).
    let mut wall_cut: BTreeMap<usize, (f64, f64)> = BTreeMap::new();
    for (l, &(h, low)) in loops.iter().zip(&per_loop) {
        for &f in &l.walls {
            if let Some(&(h0, low0)) = wall_cut.get(&f)
                && ((h0 - h).abs() > HEIGHT_TOL || (low0 - low).abs() > HEIGHT_TOL)
            {
                return Err(unsupported(format!(
                    "wall face {f} runs under two bevels of other depths"
                )));
            }
            wall_cut.insert(f, (h, low));
        }
    }
    // The loops' vertices: no wall vertex other than them lies above the bevel's foot.
    let loop_verts: BTreeSet<u32> = loops.iter().flat_map(|l| l.verts.iter().copied()).collect();
    let mut crossing: BTreeMap<(u32, u32), u32> = BTreeMap::new();
    // The wall's new top points, per loop: (parameter along the loop, vertex index).
    let mut foot: Vec<Vec<(f64, u32)>> = vec![Vec::new(); loops.len()];
    // The clipped wall polygons with their faces.
    let mut polys: Vec<(Vec<u32>, usize)> = Vec::new();
    for (tri, &f) in src.iter().zip(&tris_face) {
        let Some(&(_h, low)) = wall_cut.get(&f) else {
            continue;
        };
        for &v in tri {
            let p = pos(&verts, v)?;
            if !loop_verts.contains(&v) && p.z > low + HEIGHT_TOL {
                return Err(unsupported(format!(
                    "the bevel is deeper than the wall below it near ({}, {}, {})",
                    p.x, p.y, p.z
                )));
            }
        }
        // Clip the triangle to z <= low (Sutherland–Hodgman, one plane).
        let mut poly = Vec::new();
        for k in 0..3 {
            let (a, b) = (tri[k], tri[(k + 1) % 3]);
            let (pa, pb) = (pos(&verts, a)?, pos(&verts, b)?);
            let (ina, inb) = (pa.z <= low, pb.z <= low);
            if ina {
                poly.push(a);
            }
            if ina != inb {
                let key = (a.min(b), a.max(b));
                let v = match crossing.get(&key) {
                    Some(&v) => v,
                    None => {
                        let (lo, hi) = if a < b { (pa, pb) } else { (pb, pa) };
                        let s = (low - lo.z) / (hi.z - lo.z);
                        let p = Vec3::new(lo.x + s * (hi.x - lo.x), lo.y + s * (hi.y - lo.y), low);
                        verts.push(p);
                        let v = u32::try_from(verts.len() - 1).map_err(|_| too_large())?;
                        crossing.insert(key, v);
                        v
                    }
                };
                poly.push(v);
            }
        }
        if poly.len() >= 3 {
            polys.push((poly, f));
        }
    }
    // The points on the bevel's foot: every clipped polygon's vertex at a wall's foot height.
    let lows: BTreeSet<u64> = wall_cut.values().map(|&(_, low)| low.to_bits()).collect();
    let mut on_foot: BTreeSet<u32> = crossing.values().copied().collect();
    for (p, _) in &polys {
        for &v in p {
            if lows.contains(&pos(&verts, v)?.z.to_bits()) {
                on_foot.insert(v);
            }
        }
    }
    // Assign the foot points to the loops by their nearest loop segment (in the plane).
    let plane = |v: Vec3| Vec2::new(v.x, v.y);
    let mut loop_pts: Vec<Vec<Vec2>> = Vec::new();
    let mut loop_len: Vec<Vec<f64>> = Vec::new();
    for l in loops {
        let pts: Vec<Vec2> = l
            .verts
            .iter()
            .map(|&v| pos(&verts, v).map(plane))
            .collect::<Result<_, _>>()?;
        let mut acc = vec![0.0];
        let n = pts.len();
        let mut last = 0.0;
        for k in 0..n {
            let (a, b) = (pts[k], pts[(k + 1) % n]);
            last += (b - a).length();
            acc.push(last);
        }
        loop_pts.push(pts);
        loop_len.push(acc);
    }
    let segments: u64 = loop_pts.iter().map(|p| p.len() as u64).sum();
    work.spend(
        (on_foot.len() as u64).saturating_mul(segments),
        "matching the bevel's foot to the loops",
        &at,
    )?;
    for &v in &on_foot {
        let p = plane(pos(&verts, v)?);
        let mut best: Option<(f64, usize, f64)> = None;
        for (li, pts) in loop_pts.iter().enumerate() {
            let n = pts.len();
            for k in 0..n {
                let (a, b) = (pts[k], pts[(k + 1) % n]);
                let e = b - a;
                let l2 = e.dot(e);
                let s = if l2 > 0.0 {
                    ((p - a).dot(e) / l2).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                let dist = (p - (a + e * s)).length();
                let par = loop_len[li][k] + s * e.length();
                if best.is_none_or(|(bd, _, _)| dist < bd) {
                    best = Some((dist, li, par));
                }
            }
        }
        if let Some((dist, li, par)) = best {
            if dist > HEIGHT_TOL {
                continue;
            }
            if let Some(f) = foot.get_mut(li) {
                f.push((par, v));
            }
        }
    }
    // Each loop: the inner line, the strip, and the foot points the corners need.
    let mut inner: Vec<Vec<u32>> = Vec::new();
    for (li, l) in loops.iter().enumerate() {
        let (h, low) = per_loop[li];
        let pts = &loop_pts[li];
        let n = pts.len();
        let total = loop_len[li].last().copied().unwrap_or(0.0);
        // The material's side: the top face's triangle on the loop's first edge.
        let (v0, v1) = (l.verts[0], l.verts[1 % n]);
        let mut side = 0.0;
        let top_tris = ranges.get(l.top).cloned().unwrap_or(0..0);
        for t in top_tris {
            let Some(tri) = src.get(t) else { continue };
            for k in 0..3 {
                if (tri[k] == v0 && tri[(k + 1) % 3] == v1)
                    || (tri[k] == v1 && tri[(k + 1) % 3] == v0)
                {
                    let third = tri[(k + 2) % 3];
                    let (a, b, c) = (pts[0], pts[1 % n], plane(pos(&verts, third)?));
                    side = (b - a).cross(c - a).signum();
                }
            }
        }
        if side == 0.0 {
            return Err(unsupported(
                "the top face does not meet the picked edges along a triangle edge".into(),
            ));
        }
        // Inward normal of segment k (towards the material); every segment has a length
        // across the axis (`chain`).
        let nrm = |k: usize| -> Vec2 {
            let (a, b) = (pts[k % n], pts[(k + 1) % n]);
            let e = b - a;
            let l = e.length();
            let left = Vec2::new(-e.y / l, e.x / l);
            left * side
        };
        // The corners' upper points.
        let mut upper: Vec<Vec<Vec2>> = Vec::with_capacity(n);
        for i in 0..n {
            let (np, nn) = (nrm(i + n - 1), nrm(i));
            let p = pts[i];
            let din = pts[i] - pts[(i + n - 1) % n];
            let dout = pts[(i + 1) % n] - pts[i];
            // Turning towards the material: the offset lines meet (a mitre).
            let turn = din.cross(dout) * side;
            if turn > 0.0 {
                let c = np.dot(nn).clamp(-1.0, 1.0);
                let bis = np + nn;
                let bl = bis.length();
                if bl <= 0.0 {
                    return Err(unsupported("a loop turns back on itself".into()));
                }
                let k = l.w / ((1.0 + c) / 2.0).sqrt();
                upper.push(vec![p + bis * (k / bl)]);
            } else if turn < 0.0 {
                let a0 = m::atan2(np.y, np.x);
                let mut a1 = m::atan2(nn.y, nn.x);
                // Sweep the short way round, from np to nn.
                let mut da = a1 - a0;
                while da > std::f64::consts::PI {
                    da -= std::f64::consts::TAU;
                }
                while da < -std::f64::consts::PI {
                    da += std::f64::consts::TAU;
                }
                a1 = a0 + da;
                let step = 2.0 * m::acos((1.0 - crate::tabs::PATH_TOL / l.w).clamp(-1.0, 1.0));
                // As many chords as the arc needs (never clamped: the output cap refuses).
                let need = (da.abs() / step).ceil();
                if !(need.is_finite() && need < MAX_OUTPUT as f64) {
                    return Err(too_large());
                }
                let k = (need as usize).max(1);
                if verts.len().saturating_add(out.len()).saturating_add(k) > MAX_OUTPUT {
                    return Err(too_large());
                }
                let arc: Vec<Vec2> = (0..=k)
                    .map(|j| {
                        let a = a0 + (a1 - a0) * j as f64 / k as f64;
                        p + Vec2::new(m::cos(a), m::sin(a)) * l.w
                    })
                    .collect();
                upper.push(arc);
            } else {
                upper.push(vec![p + nn * l.w]);
            }
        }
        // The upper points as vertices, in loop order.
        let mut up_idx: Vec<Vec<u32>> = Vec::with_capacity(n);
        let mut ring: Vec<u32> = Vec::new();
        for list in &upper {
            let mut ids = Vec::new();
            for &q in list {
                verts.push(Vec3::new(q.x, q.y, h));
                let v = u32::try_from(verts.len() - 1).map_err(|_| too_large())?;
                ids.push(v);
                ring.push(v);
            }
            up_idx.push(ids);
        }
        if verts.len().saturating_add(out.len()) > MAX_OUTPUT {
            return Err(too_large());
        }
        // Nothing but the top and the loop's walls may meet the wedge the bevel removes.
        let inner_pts: Vec<Vec2> = ring
            .iter()
            .map(|&v| pos(&verts, v).map(plane))
            .collect::<Result<_, _>>()?;
        wedge_is_clear(mesh, &tris_face, l, (pts, &inner_pts), (low, h), work, &at)?;
        inner.push(ring);
        // The foot: sorted along the loop; a point at every corner.
        let mut fp = foot.get(li).cloned().unwrap_or_default();
        fp.sort_by(|a, b| a.0.total_cmp(&b.0));
        work.spend(
            (fp.len() as u64).saturating_mul(n as u64),
            "building the bevel's strip",
            &at,
        )?;
        let corner_foot = |fp: &[(f64, u32)], par: f64| -> Option<u32> {
            fp.iter()
                .find(|(t, _)| {
                    (t - par).abs() <= HEIGHT_TOL
                        || (t - par - total).abs() <= HEIGHT_TOL
                        || (t - par + total).abs() <= HEIGHT_TOL
                })
                .map(|&(_, v)| v)
        };
        for i in 0..n {
            let par = loop_len[li][i];
            if corner_foot(&fp, par).is_none() {
                let p = pts[i];
                return Err(unsupported(format!(
                    "the wall has no edge below the loop's corner at ({}, {}); such a wall is \
                     not read",
                    p.x, p.y
                )));
            }
        }
        // The strip, segment by segment, and a fan at every corner turning away: the face of
        // the chamfer's bevels.
        let strip = bevel_face(l.op);
        for i in 0..n {
            let (t0, t1) = (loop_len[li][i], loop_len[li][i + 1]);
            let mut chain: Vec<u32> = Vec::new();
            if let Some(c) = corner_foot(&fp, t0) {
                chain.push(c);
            }
            for &(t, v) in &fp {
                if t > t0 + HEIGHT_TOL && t < t1 - HEIGHT_TOL && !chain.contains(&v) {
                    chain.push(v);
                }
            }
            if let Some(c) = corner_foot(&fp, if i + 1 == n { 0.0 } else { t1 }) {
                chain.push(c);
            }
            let missing = || unsupported("a corner of the loop has no upper point".into());
            let a = *up_idx[i].last().ok_or_else(missing)?;
            let b = *up_idx[(i + 1) % n].first().ok_or_else(missing)?;
            // Polygon: chain (along the loop) then b then a; fanned from a.
            let mut poly = chain.clone();
            poly.push(b);
            for w in poly.windows(2) {
                if let [p, q] = w {
                    out.push((facing_up(&verts, [a, *p, *q], &at)?, strip));
                }
            }
            // The corner fan at the segment's start.
            if up_idx[i].len() > 1
                && let Some(c) = corner_foot(&fp, t0)
            {
                for w in up_idx[i].windows(2) {
                    if let [p, q] = w {
                        out.push((facing_up(&verts, [c, *q, *p], &at)?, strip));
                    }
                }
            }
        }
        let _ = low;
    }
    // The walls' clipped polygons, fanned.
    for (p, f) in &polys {
        if let Some((&first, rest)) = p.split_first() {
            for w in rest.windows(2) {
                if let [a, b] = w {
                    out.push(([first, *a, *b], *f));
                }
            }
        }
    }
    // The top faces: their boundary with each picked loop replaced by its inner line.
    for &f in &tops {
        let ftris: Vec<[u32; 3]> = ranges
            .get(f)
            .cloned()
            .unwrap_or(0..0)
            .filter_map(|t| src.get(t).copied())
            .collect();
        let mut dir: BTreeSet<(u32, u32)> = BTreeSet::new();
        for tri in &ftris {
            for k in 0..3 {
                dir.insert((tri[k], tri[(k + 1) % 3]));
            }
        }
        let mut next: BTreeMap<u32, u32> = BTreeMap::new();
        for &(a, b) in &dir {
            if !dir.contains(&(b, a)) && next.insert(a, b).is_some() {
                return Err(unsupported(format!(
                    "top face {f}'s boundary touches itself"
                )));
            }
        }
        let mut rings: Vec<Vec<u32>> = Vec::new();
        while let Some((&s0, _)) = next.iter().next() {
            let mut r = vec![s0];
            let mut v = s0;
            for _ in 0..=dir.len() {
                let Some(b) = next.remove(&v) else { break };
                if b == s0 {
                    break;
                }
                r.push(b);
                v = b;
            }
            rings.push(r);
        }
        // Replace picked loops by their inner lines, oriented as the ring.
        let mut replaced = Vec::new();
        // The inner lines among the new boundary's rings.
        let mut inner_rings: BTreeSet<Vec<u32>> = BTreeSet::new();
        for r in rings {
            work.spend(r.len() as u64, "reading the top faces' boundaries", &at)?;
            let set: BTreeSet<u32> = r.iter().copied().collect();
            let hit = loops
                .iter()
                .enumerate()
                .find(|(_, l)| l.top == f && l.verts.iter().all(|v| set.contains(v)));
            match hit {
                Some((li, l)) => {
                    let mut ring = inner[li].clone();
                    // Same direction as the face's ring: compare with the loop's order.
                    let i0 = r
                        .iter()
                        .position(|v| Some(v) == l.verts.first())
                        .ok_or_else(|| {
                            unsupported("a loop is not on its top face's boundary".into())
                        })?;
                    let same = r.get((i0 + 1) % r.len()) == l.verts.get(1);
                    if !same {
                        ring.reverse();
                    }
                    inner_rings.insert(ring.clone());
                    replaced.push(ring);
                }
                None => replaced.push(r),
            }
        }
        let flat = |r: &[u32]| -> Result<Vec<Vec2>, Error> {
            r.iter().map(|&v| pos(&verts, v).map(plane)).collect()
        };
        let area = |p: &[Vec2]| -> f64 {
            let n = p.len();
            (0..n).map(|k| p[k].cross(p[(k + 1) % n])).sum::<f64>() / 2.0
        };
        let mut outer = Vec::new();
        let mut holes = Vec::new();
        for r in replaced {
            if area(&flat(&r)?) > 0.0 {
                outer.push(r);
            } else {
                holes.push(r);
            }
        }
        let [outer] = outer.as_slice() else {
            return Err(unsupported(format!(
                "top face {f} is not one region after the bevels"
            )));
        };
        // Simple and apart: no two boundary segments of the new face cross or touch, and no
        // inner line comes within MEET_TOL of another segment.
        let mut segs: Vec<(Vec2, Vec2, bool)> = Vec::new();
        for r in std::iter::once(outer).chain(holes.iter()) {
            let p = flat(r)?;
            let n = p.len();
            let line = inner_rings.contains(r);
            segs.extend((0..n).map(|k| (p[k], p[(k + 1) % n], line)));
        }
        work.spend(
            (segs.len() as u64).saturating_mul(segs.len() as u64),
            "checking the bevelled top face's edges",
            &at,
        )?;
        for (i, &(a, b, la)) in segs.iter().enumerate() {
            for &(c, d, lc) in segs.iter().skip(i + 1) {
                if a == c || a == d || b == c || b == d {
                    continue;
                }
                if crosses(a, b, c, d) || ((la || lc) && segment_distance(a, b, c, d) < MEET_TOL) {
                    return Err(unsupported(format!(
                        "the bevels meet each other or another edge of the top face near ({}, {})",
                        a.x, a.y
                    )));
                }
            }
        }
        let pts2: Vec<Vec2> = verts.iter().map(|&v| plane(v)).collect();
        let tri2 = pathcraft_geom::triangulate(&pts2, outer, &holes).map_err(|e| {
            unsupported(format!(
                "top face {f} cannot be triangulated after the bevels: {e}"
            ))
        })?;
        out.extend(tri2.into_iter().map(|t| (t, f)));
    }
    if verts.len().saturating_add(out.len()) > MAX_OUTPUT {
        return Err(too_large());
    }
    // Ordered by face, so the faces are runs again.
    out.sort_by_key(|&(_, f)| f);
    let mut runs = vec![0usize; face_runs.len() + bevels.len()];
    for &(_, f) in &out {
        match runs.get_mut(f) {
            Some(n) => *n += 1,
            None => return Err(unsupported(format!("a triangle of no face ({f})"))),
        }
    }
    let tris: Vec<[u32; 3]> = out.into_iter().map(|(t, _)| t).collect();
    let mesh = crate::derive::closed_mesh(verts, tris).map_err(|e| {
        Error::new(
            code::UNSUPPORTED,
            at,
            format!("the part with its bevels is not a closed solid: {e}"),
        )
    })?;
    Ok(Bevelled {
        mesh,
        face_runs: runs,
        bevels,
    })
}

/// Refuses a triangle of any face but the loop's top and walls that meets the wedge its bevel
/// removes (module docs): the part of the band between the loop `rings.0` and its inner line
/// `rings.1` (the points inside exactly one of the two), from just above the foot's height
/// `zs.0` up to the top `zs.1`. Taken as that prism, it holds the wedge, so it can only
/// over-refuse. Touching counts as meeting.
fn wedge_is_clear(
    mesh: &Mesh,
    tris_face: &[usize],
    l: &Loop,
    rings: (&[Vec2], &[Vec2]),
    zs: (f64, f64),
    work: &mut Work,
    at: &str,
) -> Result<(), Error> {
    let (outer, inner) = rings;
    let (low, h) = zs;
    let bound = |ps: &[Vec2]| {
        ps.iter().fold(
            (
                f64::INFINITY,
                f64::INFINITY,
                f64::NEG_INFINITY,
                f64::NEG_INFINITY,
            ),
            |(x0, y0, x1, y1), p| (x0.min(p.x), y0.min(p.y), x1.max(p.x), y1.max(p.y)),
        )
    };
    let (a0, b0, a1, b1) = bound(outer);
    let (c0, d0, c1, d1) = bound(inner);
    let (x0, y0, x1, y1) = (a0.min(c0), b0.min(d0), a1.max(c1), b1.max(d1));
    let edges: Vec<(Vec2, Vec2)> = [outer, inner]
        .iter()
        .flat_map(|r| {
            let n = r.len();
            (0..n).map(move |k| (r[k], r[(k + 1) % n]))
        })
        .collect();
    let in_band = |p: Vec2| inside(p, outer) != inside(p, inner);
    for (t, (tri, &f)) in mesh.iter_triangles().zip(tris_face).enumerate() {
        if f == l.top || l.walls.contains(&f) {
            continue;
        }
        // Outside the prism's box: it cannot meet it.
        let zmax = tri.iter().map(|p| p.z).fold(f64::NEG_INFINITY, f64::max);
        let zmin = tri.iter().map(|p| p.z).fold(f64::INFINITY, f64::min);
        if zmax <= low || zmin > h {
            continue;
        }
        if tri.iter().all(|p| p.x < x0) || tri.iter().all(|p| p.x > x1) {
            continue;
        }
        if tri.iter().all(|p| p.y < y0) || tri.iter().all(|p| p.y > y1) {
            continue;
        }
        // The triangle clipped to the slab above the foot, up to the top, seen from above.
        let mut poly: Vec<Vec3> = tri.to_vec();
        poly = clip_z(&poly, low, true);
        poly = clip_z(&poly, h, false);
        if poly.iter().all(|p| p.z <= low) {
            continue;
        }
        let flat: Vec<Vec2> = poly.iter().map(|p| Vec2::new(p.x, p.y)).collect();
        work.spend(
            (flat.len() as u64).saturating_mul(edges.len() as u64 + 1),
            "checking the bevels' wedges",
            at,
        )?;
        let k = flat.len();
        let meets = flat.iter().any(|&p| in_band(p))
            || (0..k).any(|i| {
                let (a, b) = (flat[i], flat[(i + 1) % k]);
                edges.iter().any(|&(c, d)| crosses(a, b, c, d))
            })
            || (k >= 3 && edges.iter().any(|&(c, _)| inside(c, &flat)));
        if meets {
            let p = tri[0];
            return Err(Error::new(
                code::UNSUPPORTED,
                at,
                format!(
                    "triangle {t} of face {f} (near ({}, {}, {})) meets what the bevel removes; \
                     such a part is not read",
                    p.x, p.y, p.z
                ),
            ));
        }
    }
    Ok(())
}

/// The convex polygon `poly` clipped to `z ≥ c` (`keep_above`) or `z ≤ c` (Sutherland and
/// Hodgman, one plane).
fn clip_z(poly: &[Vec3], c: f64, keep_above: bool) -> Vec<Vec3> {
    let keep = |p: Vec3| if keep_above { p.z >= c } else { p.z <= c };
    let n = poly.len();
    let mut out = Vec::with_capacity(n + 1);
    for k in 0..n {
        let (a, b) = (poly[k], poly[(k + 1) % n]);
        if keep(a) {
            out.push(a);
        }
        if keep(a) != keep(b) {
            let s = (c - a.z) / (b.z - a.z);
            out.push(a + (b - a) * s);
        }
    }
    out
}

/// Whether `p` lies inside the closed polygon `ring` (even-odd rule; a point on its boundary
/// may read either way, which the callers' crossing tests cover).
fn inside(p: Vec2, ring: &[Vec2]) -> bool {
    let n = ring.len();
    let mut odd = false;
    for k in 0..n {
        let (a, b) = (ring[k], ring[(k + 1) % n]);
        if (a.y > p.y) != (b.y > p.y) {
            let x = a.x + (p.y - a.y) / (b.y - a.y) * (b.x - a.x);
            if p.x < x {
                odd = !odd;
            }
        }
    }
    odd
}

/// The triangle wound so that its normal points up (a bevel's facets all face up and away
/// from the material).
fn facing_up(verts: &[Vec3], t: [u32; 3], at: &str) -> Result<[u32; 3], Error> {
    let (a, b, c) = (
        point(verts, t[0], at)?,
        point(verts, t[1], at)?,
        point(verts, t[2], at)?,
    );
    let n = (b - a).cross(c - a);
    Ok(if n.z < 0.0 { [t[0], t[2], t[1]] } else { t })
}

/// The distance in the plane between segments `ab` and `cd`.
fn segment_distance(a: Vec2, b: Vec2, c: Vec2, d: Vec2) -> f64 {
    if crosses(a, b, c, d) {
        return 0.0;
    }
    let to = |p: Vec2, q: Vec2, r: Vec2| {
        let e = r - q;
        let l2 = e.dot(e);
        let s = if l2 > 0.0 {
            ((p - q).dot(e) / l2).clamp(0.0, 1.0)
        } else {
            0.0
        };
        (p - (q + e * s)).length()
    };
    to(a, c, d)
        .min(to(b, c, d))
        .min(to(c, a, b))
        .min(to(d, a, b))
}

/// Whether segments `ab` and `cd` cross or touch: a point in common, an end of one on the
/// other, or a collinear overlap. Callers skip pairs that share an end.
fn crosses(a: Vec2, b: Vec2, c: Vec2, d: Vec2) -> bool {
    let o = |p: Vec2, q: Vec2, r: Vec2| (q - p).cross(r - p);
    let (d1, d2, d3, d4) = (o(c, d, a), o(c, d, b), o(a, b, c), o(a, b, d));
    let apart = |u: f64, v: f64| (u > 0.0 && v > 0.0) || (u < 0.0 && v < 0.0);
    if !apart(d1, d2) && !apart(d3, d4) && (d1 != 0.0 || d2 != 0.0 || d3 != 0.0 || d4 != 0.0) {
        // Proper crossing, or an end of one on the line of the other: check it lies on the
        // segment (for a zero orientation) or that the straddles are real.
        let on = |p: Vec2, q: Vec2, r: Vec2| {
            r.x >= p.x.min(q.x) && r.x <= p.x.max(q.x) && r.y >= p.y.min(q.y) && r.y <= p.y.max(q.y)
        };
        if d1 != 0.0 && d2 != 0.0 && d3 != 0.0 && d4 != 0.0 {
            return true;
        }
        return (d1 == 0.0 && on(c, d, a))
            || (d2 == 0.0 && on(c, d, b))
            || (d3 == 0.0 && on(a, b, c))
            || (d4 == 0.0 && on(a, b, d));
    }
    if d1 == 0.0 && d2 == 0.0 && d3 == 0.0 && d4 == 0.0 {
        // Collinear: they touch where their extents along the line overlap.
        let on = |p: Vec2, q: Vec2, r: Vec2| {
            r.x >= p.x.min(q.x) && r.x <= p.x.max(q.x) && r.y >= p.y.min(q.y) && r.y <= p.y.max(q.y)
        };
        return on(a, b, c) || on(a, b, d) || on(c, d, a) || on(c, d, b);
    }
    false
}

#[cfg(test)]
mod tests;
