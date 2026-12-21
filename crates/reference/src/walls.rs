//! A profile's picked walls as closed loops (D134, M2j.3; architecture §3 "Picked faces of 2.5D
//! operations"): the reference's own reading of the walls, from the part's triangles alone,
//! for the tabs it rebuilds ([`crate::tabs`]). Nothing here reads `strategy::picked` (D36).
//!
//! * **The band.** The picked triangles fall into bands: sets joined by shared edges (an edge
//!   two picked triangles share, in opposite directions, as a closed mesh has them). A band's
//!   boundary is the edges of its triangles no other picked triangle shares, chained head to
//!   tail into loops.
//! * **A closed chain** of walls is a band with two boundary loops, its top and its bottom. The
//!   loop is the bottom one (the lower mean height of its points), projected along the tool
//!   axis; with vertical walls the top projects onto the same outline. The band's bottom is its
//!   lowest point.
//! * **An open chain** is a band with one boundary loop (the walls' outline runs along the
//!   bottom, up an end, back along the top and down the other end): an error naming its ends,
//!   the two boundary edges steepest along the axis. A band with more than two loops (walls
//!   with a hole through them), an edge more than two picked triangles share, and a boundary
//!   vertex two loops pass through are `unsupported`, never guessed.
//! * **Projection.** Consecutive points of the loop closer than `geom`'s `MIN_SEGMENT` in the
//!   plane (a vertical step of the bottom edge) are one point; a loop left with fewer than
//!   three points encloses nothing and is an open chain too.
//!
//! The faces' kinds (floor, wall, slope) are not read: a profile's picked faces are taken as its
//! walls. A pick the strategy refuses (a floor or a slope among them) gives no program to
//! verify.
//!
//! Source: the boundary of a triangulated surface as its edges used once, and its connected
//! components by shared edges (elementary combinatorial topology; M. de Berg et al.,
//! "Computational Geometry", 3rd ed., 2008, §2.2, the doubly-connected edge list); an annulus
//! has two boundary circles and a disc one (its Euler characteristic).

use crate::Error;
use crate::code;
use pathcraft_geom::MIN_SEGMENT;
use pathcraft_geom::Vec2;
use pathcraft_mesh::Mesh;
use std::collections::BTreeMap;

/// One closed chain of picked walls: its bottom outline in the plane, not repeating its first
/// point, and its lowest height.
#[derive(Debug, Clone, PartialEq)]
pub struct WallLoop {
    pub pts: Vec<Vec2>,
    pub bottom: f64,
}

/// The closed loops of the picked triangles `picked` (a mask over `mesh`'s triangles), in the
/// order of their bands' lowest triangle. `at` locates errors (the operation's
/// `geometry/select`).
pub fn wall_loops(mesh: &Mesh, picked: &[bool], at: &str) -> Result<Vec<WallLoop>, Error> {
    let tris = mesh.triangles();
    let verts = mesh.vertices();
    if picked.len() != tris.len() {
        return Err(Error::new(
            code::INVALID_VALUE,
            at,
            format!(
                "the picked faces cover {} triangles, but the part has {}",
                picked.len(),
                tris.len()
            ),
        ));
    }
    let chosen: Vec<usize> = (0..tris.len())
        .filter(|&i| picked.get(i).copied().unwrap_or(false))
        .collect();
    // Directed edges of the picked triangles, each with its triangle.
    let mut directed: BTreeMap<(u32, u32), usize> = BTreeMap::new();
    for &t in &chosen {
        let Some(&[a, b, c]) = tris.get(t) else {
            continue;
        };
        for e in [(a, b), (b, c), (c, a)] {
            if directed.insert(e, t).is_some() {
                return Err(Error::new(
                    code::UNSUPPORTED,
                    at,
                    format!(
                        "the picked faces meet more than twice at the edge from vertex {} to {}",
                        e.0, e.1
                    ),
                ));
            }
        }
    }
    // Bands: union-find over triangles joined by an edge used in both directions.
    let mut parent: BTreeMap<usize, usize> = chosen.iter().map(|&t| (t, t)).collect();
    fn find(parent: &mut BTreeMap<usize, usize>, mut t: usize) -> usize {
        // Path halving; each step moves to a strictly earlier root candidate, so it ends.
        for _ in 0..=parent.len() {
            let p = parent.get(&t).copied().unwrap_or(t);
            if p == t {
                return t;
            }
            let g = parent.get(&p).copied().unwrap_or(p);
            parent.insert(t, g);
            t = g;
        }
        t
    }
    let mut boundary: BTreeMap<u32, (u32, usize)> = BTreeMap::new();
    for (&(a, b), &t) in &directed {
        match directed.get(&(b, a)) {
            Some(&u) => {
                let (ra, rb) = (find(&mut parent, t), find(&mut parent, u));
                if ra != rb {
                    parent.insert(ra.max(rb), ra.min(rb));
                }
            }
            None => {
                if boundary.insert(a, (b, t)).is_some() {
                    return Err(Error::new(
                        code::UNSUPPORTED,
                        at,
                        format!("two boundary loops of the picked faces pass through vertex {a}"),
                    ));
                }
            }
        }
    }
    // Chain the boundary into loops, each under its band's root.
    let mut loops: BTreeMap<usize, Vec<Vec<u32>>> = BTreeMap::new();
    let mut left = boundary.clone();
    while let Some((start, t)) = left.iter().next().map(|(&v, &(_, t))| (v, t)) {
        let band = find(&mut parent, t);
        let mut ring = vec![start];
        let mut at_v = start;
        loop {
            let Some((next, _)) = left.remove(&at_v) else {
                return Err(Error::new(
                    code::UNSUPPORTED,
                    at,
                    format!("the boundary of the picked faces breaks off at vertex {at_v}"),
                ));
            };
            if next == start {
                break;
            }
            ring.push(next);
            at_v = next;
        }
        loops.entry(band).or_default().push(ring);
    }
    let pos = |v: u32| verts.get(v as usize).copied();
    let mut out = Vec::new();
    for rings in loops.values() {
        let mut points = Vec::with_capacity(rings.len());
        for r in rings {
            let p: Option<Vec<_>> = r.iter().map(|&v| pos(v)).collect();
            let p = p.ok_or_else(|| {
                Error::new(
                    code::INVALID_VALUE,
                    at,
                    "a picked triangle names a vertex past the part's",
                )
            })?;
            points.push(p);
        }
        let bottom = points
            .iter()
            .flatten()
            .map(|p| p.z)
            .fold(f64::INFINITY, f64::min);
        match points.as_slice() {
            [one] => return Err(open_chain(one, at)),
            [a, b] => {
                let mean = |r: &[pathcraft_geom::Vec3]| {
                    r.iter().map(|p| p.z).sum::<f64>() / r.len().max(1) as f64
                };
                let low = if mean(b) < mean(a) { b } else { a };
                let pts = project(low);
                if pts.len() < 3 {
                    return Err(open_chain(low, at));
                }
                out.push(WallLoop { pts, bottom });
            }
            _ => {
                return Err(Error::new(
                    code::UNSUPPORTED,
                    at,
                    format!(
                        "picked walls whose outline has {} loops (walls with a hole through \
                         them) are not read",
                        points.len()
                    ),
                ));
            }
        }
    }
    Ok(out)
}

/// A loop's points in the plane, consecutive ones closer than `MIN_SEGMENT` (and the last and
/// the first) taken as one.
fn project(ring: &[pathcraft_geom::Vec3]) -> Vec<Vec2> {
    let mut out: Vec<Vec2> = Vec::with_capacity(ring.len());
    for p in ring {
        let q = Vec2::new(p.x, p.y);
        if out.last().is_none_or(|l| (q - *l).length() >= MIN_SEGMENT) {
            out.push(q);
        }
    }
    while out.len() > 1
        && let (Some(f), Some(l)) = (out.first(), out.last())
        && (*f - *l).length() < MIN_SEGMENT
    {
        out.pop();
    }
    out
}

/// The error for a band whose walls do not close, naming its ends: the two boundary edges
/// steepest along the axis (the chain's end edges).
fn open_chain(ring: &[pathcraft_geom::Vec3], at: &str) -> Error {
    let n = ring.len();
    let mut edges: Vec<(f64, Vec2)> = (0..n)
        .filter_map(|i| {
            let (a, b) = (ring.get(i)?, ring.get((i + 1) % n)?);
            let dz = (b.z - a.z).abs();
            let flat = Vec2::new(b.x - a.x, b.y - a.y).length();
            let steep = if dz + flat > 0.0 {
                dz / (dz + flat)
            } else {
                0.0
            };
            Some((steep, Vec2::new(0.5 * (a.x + b.x), 0.5 * (a.y + b.y))))
        })
        .collect();
    edges.sort_by(|x, y| y.0.total_cmp(&x.0));
    let ends: Vec<String> = edges
        .iter()
        .take(2)
        .map(|(_, p)| format!("({}, {})", p.x, p.y))
        .collect();
    Error::new(
        code::INVALID_VALUE,
        at,
        format!(
            "the picked walls do not close into a loop: the chain ends at {}",
            ends.join(" and ")
        ),
    )
}

#[cfg(test)]
pub(crate) mod tests;
