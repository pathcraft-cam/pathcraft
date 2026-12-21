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
//! else is an error, never a mesh repaired silently.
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
) -> Result<Option<Mesh>, Error> {
    let Some(s) = job.setups.get(setup) else {
        return Ok(None);
    };
    let mut loops = Vec::new();
    let mut solid = None;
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
        loops.extend(chain(sv.mesh, sv.edges, face_runs, entries, w, d, &sel)?);
        solid = Some(sv);
    }
    let Some(sv) = solid else {
        return Ok(None);
    };
    let crate::faces::PartFaces::Step { face_runs, .. } = sv.faces else {
        return Ok(None);
    };
    rebuild(sv.mesh, face_runs, &loops).map(Some)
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

/// The face of each triangle, from the STEP runs; `None` where they do not cover the mesh.
fn face_of(face_runs: &[usize], triangles: usize) -> Option<Vec<usize>> {
    let mut out = Vec::with_capacity(triangles);
    for (f, &n) in face_runs.iter().enumerate() {
        out.extend(std::iter::repeat_n(f, n));
    }
    (out.len() == triangles).then_some(out)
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
fn chain(
    mesh: &Mesh,
    edges: &[Edge],
    face_runs: &[usize],
    entries: &[u32],
    w: f64,
    d: f64,
    sel: &str,
) -> Result<Vec<Loop>, Error> {
    let unsupported = |m: String| Error::new(code::UNSUPPORTED, sel, m);
    let tris = face_of(face_runs, mesh.triangle_count()).ok_or_else(|| {
        Error::new(
            code::INVALID_VALUE,
            sel,
            "the part's faces do not cover its mesh",
        )
    })?;
    let face_tris = |f: usize| -> Vec<usize> {
        tris.iter()
            .enumerate()
            .filter(|&(_, &g)| g == f)
            .map(|(t, _)| t)
            .collect()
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
    let pos = |v: u32| mesh.vertices().get(v as usize).copied();
    if let Some((&v, _)) = by_end.iter().find(|(_, ks)| ks.len() > 2) {
        let p = pos(v).unwrap_or(Vec3::ZERO);
        return Err(unsupported(format!(
            "three or more picked edges meet at ({}, {}, {}); such a chain is not read",
            p.x, p.y, p.z
        )));
    }
    if let Some((&v, _)) = by_end.iter().find(|(_, ks)| ks.len() == 1) {
        let ends: Vec<String> = by_end
            .iter()
            .filter(|(_, ks)| ks.len() == 1)
            .filter_map(|(&v, _)| pos(v))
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
        // The loop's faces: each picked edge in it has a top face and a wall.
        let mut top = None;
        let mut walls = BTreeSet::new();
        for (j, e) in picked.iter().enumerate() {
            let in_loop = e.vertices.iter().any(|v| verts.contains(v));
            if !in_loop {
                continue;
            }
            let _ = j;
            for &f in &e.faces {
                match lie(mesh, &face_tris(f)) {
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
        // One height.
        let zs: Vec<f64> = verts.iter().filter_map(|&v| pos(v)).map(|p| p.z).collect();
        let h = zs.first().copied().unwrap_or(0.0);
        if zs.iter().any(|z| (z - h).abs() > HEIGHT_TOL) {
            return Err(unsupported(
                "the picked edges do not lie at one height".into(),
            ));
        }
        if verts.len() < 3 {
            return Err(unsupported("a loop of fewer than three points".into()));
        }
        out.push(Loop {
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

/// The mesh with the loops' bevels taken off (module docs, "The surgery").
fn rebuild(mesh: &Mesh, face_runs: &[usize], loops: &[Loop]) -> Result<Mesh, Error> {
    let at = loops.first().map_or(String::new(), |l| l.at.clone());
    let unsupported = |m: String| Error::new(code::UNSUPPORTED, at.clone(), m);
    let tris_face = face_of(face_runs, mesh.triangle_count()).ok_or_else(|| {
        Error::new(
            code::INVALID_VALUE,
            at.clone(),
            "the part's faces do not cover its mesh",
        )
    })?;
    let mut verts: Vec<Vec3> = mesh.vertices().to_vec();
    let src = mesh.triangles();
    let tops: BTreeSet<usize> = loops.iter().map(|l| l.top).collect();
    let walls: BTreeSet<usize> = loops.iter().flat_map(|l| l.walls.iter().copied()).collect();
    if tops.intersection(&walls).next().is_some() {
        return Err(unsupported("a face is both a top and a wall".into()));
    }
    let pos = |verts: &[Vec3], v: u32| verts.get(v as usize).copied().unwrap_or(Vec3::ZERO);
    let mut out: Vec<[u32; 3]> = Vec::new();
    // Everything else is kept.
    for (t, tri) in src.iter().enumerate() {
        let f = tris_face.get(t).copied().unwrap_or(usize::MAX);
        if !tops.contains(&f) && !walls.contains(&f) {
            out.push(*tri);
        }
    }
    // Each loop's height, depth and plane of its wall's new top.
    let mut per_loop = Vec::new();
    for l in loops {
        let h = pos(&verts, *l.verts.first().unwrap_or(&0)).z;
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
    let mut polys: Vec<Vec<u32>> = Vec::new();
    for (t, tri) in src.iter().enumerate() {
        let f = tris_face.get(t).copied().unwrap_or(usize::MAX);
        let Some(&(_h, low)) = wall_cut.get(&f) else {
            continue;
        };
        for &v in tri {
            let z = pos(&verts, v).z;
            if !loop_verts.contains(&v) && z > low + HEIGHT_TOL {
                let p = pos(&verts, v);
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
            let (pa, pb) = (pos(&verts, a), pos(&verts, b));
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
                        let v = u32::try_from(verts.len() - 1).map_err(|_| {
                            Error::new(code::TOO_LARGE, at.clone(), "too many vertices")
                        })?;
                        crossing.insert(key, v);
                        v
                    }
                };
                poly.push(v);
            }
        }
        if poly.len() >= 3 {
            polys.push(poly);
        }
    }
    // The points on the bevel's foot: every clipped polygon's vertex at `low` on a wall.
    let mut on_foot: BTreeSet<u32> = crossing.values().copied().collect();
    for p in &polys {
        for &v in p {
            for (&f, &(_, low)) in &wall_cut {
                let _ = f;
                if (pos(&verts, v).z - low).abs() <= 0.0 {
                    on_foot.insert(v);
                }
            }
        }
    }
    // Assign the foot points to the loops by their nearest loop segment (in the plane).
    let plane = |v: Vec3| Vec2::new(v.x, v.y);
    let mut loop_pts: Vec<Vec<Vec2>> = Vec::new();
    let mut loop_len: Vec<Vec<f64>> = Vec::new();
    for l in loops {
        let pts: Vec<Vec2> = l.verts.iter().map(|&v| plane(pos(&verts, v))).collect();
        let mut acc = vec![0.0];
        let n = pts.len();
        for k in 0..n {
            let (a, b) = (pts[k], pts[(k + 1) % n]);
            let last = *acc.last().unwrap_or(&0.0);
            acc.push(last + (b - a).length());
        }
        loop_pts.push(pts);
        loop_len.push(acc);
    }
    for &v in &on_foot {
        let p = plane(pos(&verts, v));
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
        let total = *loop_len[li].last().unwrap_or(&0.0);
        // The material's side: the top face's triangle on the loop's first edge.
        let (v0, v1) = (l.verts[0], l.verts[1 % n]);
        let mut side = 0.0;
        for (t, tri) in src.iter().enumerate() {
            if tris_face.get(t) != Some(&l.top) {
                continue;
            }
            for k in 0..3 {
                if (tri[k] == v0 && tri[(k + 1) % 3] == v1)
                    || (tri[k] == v1 && tri[(k + 1) % 3] == v0)
                {
                    let third = tri[(k + 2) % 3];
                    let (a, b, c) = (pts[0], pts[1 % n], plane(pos(&verts, third)));
                    side = (b - a).cross(c - a).signum();
                }
            }
        }
        if side == 0.0 {
            return Err(unsupported(
                "the top face does not meet the picked edges along a triangle edge".into(),
            ));
        }
        // Inward normal of segment k (towards the material).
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
                let k = ((da.abs() / step).ceil() as usize).clamp(1, 1 << 12);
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
                let v = u32::try_from(verts.len() - 1)
                    .map_err(|_| Error::new(code::TOO_LARGE, at.clone(), "too many vertices"))?;
                ids.push(v);
                ring.push(v);
            }
            up_idx.push(ids);
        }
        inner.push(ring);
        // The foot: sorted along the loop; a point at every corner.
        let mut fp = foot.get(li).cloned().unwrap_or_default();
        fp.sort_by(|a, b| a.0.total_cmp(&b.0));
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
        // The strip, segment by segment, and a fan at every corner turning away.
        let _ = low;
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
            let a = *up_idx[i].last().unwrap_or(&0);
            let b = *up_idx[(i + 1) % n].first().unwrap_or(&0);
            // Polygon: chain (along the loop) then b then a; fanned from a.
            let mut poly = chain.clone();
            poly.push(b);
            for w in poly.windows(2) {
                if let [p, q] = w {
                    out.push(facing_up(&verts, [a, *p, *q]));
                }
            }
            // The corner fan at the segment's start.
            if up_idx[i].len() > 1
                && let Some(c) = corner_foot(&fp, t0)
            {
                for w in up_idx[i].windows(2) {
                    if let [p, q] = w {
                        out.push(facing_up(&verts, [c, *q, *p]));
                    }
                }
            }
        }
    }
    // The walls' clipped polygons, fanned.
    for p in &polys {
        if let Some((&first, rest)) = p.split_first() {
            for w in rest.windows(2) {
                if let [a, b] = w {
                    out.push([first, *a, *b]);
                }
            }
        }
    }
    // The top faces: their boundary with each picked loop replaced by its inner line.
    for &f in &tops {
        let ftris: Vec<[u32; 3]> = src
            .iter()
            .enumerate()
            .filter(|(t, _)| tris_face.get(*t) == Some(&f))
            .map(|(_, &tri)| tri)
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
        for r in rings {
            let set: BTreeSet<u32> = r.iter().copied().collect();
            let hit = loops
                .iter()
                .enumerate()
                .find(|(_, l)| l.top == f && l.verts.iter().all(|v| set.contains(v)));
            match hit {
                Some((li, l)) => {
                    let mut ring = inner[li].clone();
                    // Same direction as the face's ring: compare with the loop's order.
                    let i0 = r.iter().position(|v| *v == l.verts[0]).unwrap_or(0);
                    let same = r.get((i0 + 1) % r.len()) == l.verts.get(1);
                    if !same {
                        ring.reverse();
                    }
                    replaced.push(ring);
                }
                None => replaced.push(r),
            }
        }
        let area = |r: &[u32]| -> f64 {
            let n = r.len();
            (0..n)
                .map(|k| plane(pos(&verts, r[k])).cross(plane(pos(&verts, r[(k + 1) % n]))))
                .sum::<f64>()
                / 2.0
        };
        let (outer, holes): (Vec<Vec<u32>>, Vec<Vec<u32>>) =
            replaced.into_iter().partition(|r| area(r) > 0.0);
        let [outer] = outer.as_slice() else {
            return Err(unsupported(format!(
                "top face {f} is not one region after the bevels"
            )));
        };
        // Simple and apart: no two boundary segments of the new face cross.
        let all: Vec<&Vec<u32>> = std::iter::once(outer).chain(holes.iter()).collect();
        let segs: Vec<(Vec2, Vec2)> = all
            .iter()
            .flat_map(|r| {
                let n = r.len();
                (0..n).map(move |k| (r[k], r[(k + 1) % n]))
            })
            .map(|(a, b)| (plane(pos(&verts, a)), plane(pos(&verts, b))))
            .collect();
        let work = (segs.len() as u64).saturating_mul(segs.len() as u64);
        if work > crate::tabs::MAX_OWNER_WORK {
            return Err(Error::new(
                code::TOO_LARGE,
                at.clone(),
                "the bevelled top face has too many edges to check",
            ));
        }
        for (i, &(a, b)) in segs.iter().enumerate() {
            for &(c, d) in segs.iter().skip(i + 1) {
                if a == c || a == d || b == c || b == d {
                    continue;
                }
                if crosses(a, b, c, d) {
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
        out.extend(tri2);
    }
    crate::derive::closed_mesh(verts, out).map_err(|e| {
        Error::new(
            code::UNSUPPORTED,
            at,
            format!("the part with its bevels is not a closed solid: {e}"),
        )
    })
}

/// The triangle wound so that its normal points up (a bevel's facets all face up and away
/// from the material).
fn facing_up(verts: &[Vec3], t: [u32; 3]) -> [u32; 3] {
    let p = |v: u32| verts.get(v as usize).copied().unwrap_or(Vec3::ZERO);
    let n = (p(t[1]) - p(t[0])).cross(p(t[2]) - p(t[0]));
    if n.z < 0.0 { [t[0], t[2], t[1]] } else { t }
}

/// Whether segments `ab` and `cd` cross or touch (sharing no end).
fn crosses(a: Vec2, b: Vec2, c: Vec2, d: Vec2) -> bool {
    let o = |p: Vec2, q: Vec2, r: Vec2| (q - p).cross(r - p);
    let (d1, d2, d3, d4) = (o(c, d, a), o(c, d, b), o(a, b, c), o(a, b, d));
    ((d1 > 0.0) != (d2 > 0.0) && d1 != 0.0 && d2 != 0.0)
        && ((d3 > 0.0) != (d4 > 0.0) && d3 != 0.0 && d4 != 0.0)
}

#[cfg(test)]
mod tests;
