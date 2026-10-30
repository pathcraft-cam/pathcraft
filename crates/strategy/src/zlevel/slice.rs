//! Plane–mesh sections: the closed loops in which a horizontal plane cuts a closed triangle mesh.
//!
//! Source: topological slicing, S. McMains, C. Séquin, "A coherent sweep plane slicer for layered
//! manufacturing", Proc. 5th ACM Symposium on Solid Modeling and Applications, 1999: every
//! triangle the plane crosses gives one segment between the points where two of its edges cross
//! the plane, and the segments are chained into loops through the mesh edges they share,
//! identified by their vertex indices instead of their coordinates, so a loop closes exactly when
//! the mesh does. Vertices on the plane are settled by one consistent tie-break in the spirit of
//! H. Edelsbrunner, E. P. Mücke, "Simulation of Simplicity", ACM Transactions on Graphics 9(1),
//! 1990: a vertex counts as above the plane only when it is strictly above, so every edge either
//! crosses the plane or not and no case is special. The section at height h is the section just
//! above h (the boundary of the solid's part above h): at the height of a horizontal top face it
//! is empty, at the height of a floor it is the outline of the walls that rise from it.
//!
//! The crossing point of an edge is computed from its lower end towards its upper end, so the
//! two triangles that share an edge, and a clipped triangle and the section at the same height,
//! get the same bits.

use pathcraft_geom::Vec2;
use pathcraft_geom::Vec3;
use pathcraft_mesh::Mesh;
use std::collections::BTreeMap;
use std::fmt;

/// Why a mesh cannot be sliced.
#[derive(Debug, Clone, PartialEq)]
pub enum SliceError {
    /// An edge that only one triangle uses: the mesh is open there (`at`: the edge's middle,
    /// or where the section meets it).
    Open { at: Vec3 },
    /// An edge that more than two triangles use (`at`: the edge's middle).
    NonManifold { at: Vec3, triangles: usize },
}

impl fmt::Display for SliceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SliceError::Open { at } => write!(
                f,
                "the part's mesh is open at ({}, {}, {}): an edge there belongs to one triangle \
                 only, so its sections do not close",
                at.x, at.y, at.z
            ),
            SliceError::NonManifold { at, triangles } => write!(
                f,
                "the part's mesh is not manifold at ({}, {}, {}): an edge there belongs to \
                 {triangles} triangles",
                at.x, at.y, at.z
            ),
        }
    }
}

/// Whether a point at height `z` lies above the plane at `h` (strictly; on it counts as below).
pub(crate) fn above(z: f64, h: f64) -> bool {
    z > h
}

/// Where the edge from `lo` (at or below `h`) to `hi` (above `h`) crosses the plane at `h`,
/// computed from the lower end so every user of the edge gets the same bits.
pub(crate) fn crossing(lo: Vec3, hi: Vec3, h: f64) -> Vec2 {
    let t = (h - lo.z) / (hi.z - lo.z);
    let (a, b) = (lo.xy(), hi.xy());
    a + (b - a) * t
}

/// The triangles with three different vertex indices (the others bound nothing), with their
/// corners.
fn proper(mesh: &Mesh) -> impl Iterator<Item = ([u32; 3], [Vec3; 3])> + '_ {
    mesh.triangles()
        .iter()
        .zip(mesh.iter_triangles())
        .filter(|(t, _)| t[0] != t[1] && t[1] != t[2] && t[2] != t[0])
        .map(|(t, c)| (*t, c))
}

fn key(a: u32, b: u32) -> (u32, u32) {
    (a.min(b), a.max(b))
}

fn vertex(mesh: &Mesh, i: u32) -> Vec3 {
    mesh.vertices()
        .get(i as usize)
        .copied()
        .unwrap_or(Vec3::ZERO)
}

/// Checks that every edge of the mesh belongs to exactly two triangles (closed and manifold);
/// the first edge that does not is the error, in the order of the vertex indices.
pub fn check_closed(mesh: &Mesh) -> Result<(), SliceError> {
    let mut uses: BTreeMap<(u32, u32), usize> = BTreeMap::new();
    for (t, _) in proper(mesh) {
        for (a, b) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
            *uses.entry(key(a, b)).or_insert(0) += 1;
        }
    }
    for (&(a, b), &n) in &uses {
        if n != 2 {
            let at = (vertex(mesh, a) + vertex(mesh, b)) * 0.5;
            return Err(if n < 2 {
                SliceError::Open { at }
            } else {
                SliceError::NonManifold { at, triangles: n }
            });
        }
    }
    Ok(())
}

/// The section of `mesh` at height `h`: closed loops of points (the last joins the first), in
/// the order of the triangles that start them. Each loop runs with the solid on its left when
/// the triangles face outwards (counter-clockwise seen from outside). Repeated points (where the
/// section passes through a vertex on the plane) are merged and loops without area dropped.
pub fn section(mesh: &Mesh, h: f64) -> Result<Vec<Vec<Vec2>>, SliceError> {
    // One segment per crossed triangle, from the edge it is left through downwards to the edge
    // it is left through upwards (in the triangle's own order), which puts the solid on the
    // segment's left for an outward-facing triangle.
    let mut segs: Vec<[(u32, u32); 2]> = Vec::new();
    let mut points: BTreeMap<(u32, u32), Vec2> = BTreeMap::new();
    for (t, c) in proper(mesh) {
        let up = c.map(|p| above(p.z, h));
        if up[0] == up[1] && up[1] == up[2] {
            continue;
        }
        let mut down_edge = None;
        let mut up_edge = None;
        for k in 0..3 {
            let (i, j) = (k, (k + 1) % 3);
            let (Some(&ui), Some(&uj)) = (up.get(i), up.get(j)) else {
                continue;
            };
            if ui == uj {
                continue;
            }
            let (Some(&a), Some(&b), Some(&pa), Some(&pb)) =
                (t.get(i), t.get(j), c.get(i), c.get(j))
            else {
                continue;
            };
            let k = key(a, b);
            let (lo, hi) = if ui { (pb, pa) } else { (pa, pb) };
            points.entry(k).or_insert_with(|| crossing(lo, hi, h));
            if ui {
                down_edge = Some(k);
            } else {
                up_edge = Some(k);
            }
        }
        if let (Some(d), Some(u)) = (down_edge, up_edge) {
            segs.push([d, u]);
        }
    }
    // Segment ends at every crossed edge.
    let mut at_edge: BTreeMap<(u32, u32), Vec<(usize, usize)>> = BTreeMap::new();
    for (s, ends) in segs.iter().enumerate() {
        for (e, k) in ends.iter().enumerate() {
            at_edge.entry(*k).or_default().push((s, e));
        }
    }
    let point3 = |k: (u32, u32)| {
        let p = points.get(&k).copied().unwrap_or(Vec2::ZERO);
        Vec3::new(p.x, p.y, h)
    };
    for (&k, ends) in &at_edge {
        match ends.len() {
            2 => {}
            1 => return Err(SliceError::Open { at: point3(k) }),
            n => {
                let at = (vertex(mesh, k.0) + vertex(mesh, k.1)) * 0.5;
                return Err(SliceError::NonManifold { at, triangles: n });
            }
        }
    }
    let mut used = vec![false; segs.len()];
    let mut loops = Vec::new();
    for first in 0..segs.len() {
        if used.get(first).copied().unwrap_or(true) {
            continue;
        }
        // Walk from the segment's start through its end to the next segment at that edge.
        let mut keys: Vec<(u32, u32)> = Vec::new();
        let (mut s, mut e) = (first, 1usize);
        let (mut forward, mut backward) = (0usize, 0usize);
        for _ in 0..=segs.len() {
            if let Some(u) = used.get_mut(s) {
                *u = true;
            }
            let Some(ends) = segs.get(s) else { break };
            let (Some(&from), Some(&to)) = (ends.get(1 - e), ends.get(e)) else {
                break;
            };
            if e == 1 {
                forward += 1;
            } else {
                backward += 1;
            }
            keys.push(from);
            let Some(next) = at_edge
                .get(&to)
                .and_then(|v| v.iter().find(|&&(o, _)| o != s).copied())
            else {
                break;
            };
            if next.0 == first {
                break;
            }
            // Entering the next segment at its end `next.1`, leave it through the other.
            s = next.0;
            e = 1 - next.1;
        }
        let mut ring: Vec<Vec2> = Vec::with_capacity(keys.len());
        for k in keys {
            let p = points.get(&k).copied().unwrap_or(Vec2::ZERO);
            if ring.last() != Some(&p) {
                ring.push(p);
            }
        }
        while ring.len() > 1 && ring.first() == ring.last() {
            ring.pop();
        }
        if ring.len() < 3 || ring_area(&ring) == 0.0 {
            continue;
        }
        if backward > forward {
            ring.reverse();
        }
        loops.push(ring);
    }
    Ok(loops)
}

/// The signed area of a closed ring (positive counter-clockwise).
pub(crate) fn ring_area(ring: &[Vec2]) -> f64 {
    let n = ring.len();
    let mut s = 0.0;
    for i in 0..n {
        if let (Some(a), Some(b)) = (ring.get(i), ring.get((i + 1) % n)) {
            s += a.cross(*b);
        }
    }
    s / 2.0
}

/// Whether `p` lies inside the rings by the even-odd rule.
pub(crate) fn inside_even_odd(rings: &[Vec<Vec2>], p: Vec2) -> bool {
    let mut inside = false;
    for ring in rings {
        let n = ring.len();
        for i in 0..n {
            let (Some(&a), Some(&b)) = (ring.get(i), ring.get((i + 1) % n)) else {
                continue;
            };
            if (a.y > p.y) != (b.y > p.y) {
                let x = a.x + (p.y - a.y) / (b.y - a.y) * (b.x - a.x);
                if x > p.x {
                    inside = !inside;
                }
            }
        }
    }
    inside
}
