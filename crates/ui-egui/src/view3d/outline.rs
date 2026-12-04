//! The outline of a selected part's body (M2g.6): its silhouette edges from the view's
//! direction, drawn over the scene in the accent while the GPU tints the body.
//!
//! An edge is on the silhouette where one of its two triangles faces the eye and the other
//! faces away; an edge of one triangle (the mesh's border) or of more than two (a non-manifold
//! edge) is always drawn. The view is orthographic, so a triangle faces the eye when its normal
//! points along the eye direction. Vertices are welded by position first, so a mesh stored as
//! separate triangles (an STL) has the same edges as an indexed one. Degenerate triangles have
//! no facing and are left out.
//!
//! Source: T. Akenine-Möller, E. Haines, N. Hoffman et al., *Real-Time Rendering*, 4th ed.,
//! §15.2 "Silhouette edge rendering" (edges shared by a front- and a back-facing polygon).

use std::collections::BTreeMap;

type V3 = [f64; 3];

/// Most edges an outline draws; a larger silhouette is cut to these (the painter draws each
/// as a line).
pub const MAX_EDGES: usize = 20_000;

/// A mesh's welded edges with the triangles beside them, built once per part.
#[derive(Debug, Clone, Default)]
pub struct Edges {
    normals: Vec<V3>,
    edges: Vec<Edge>,
}

#[derive(Debug, Clone)]
struct Edge {
    ends: [V3; 2],
    /// The first two triangles beside it (indices into `normals`).
    triangles: [u32; 2],
    /// How many triangles are beside it.
    count: u32,
}

fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn cross(a: V3, b: V3) -> V3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn dot(a: V3, b: V3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

impl Edges {
    /// The edges of the triangles `triangles` over `vertices`; an index outside `vertices` or
    /// a triangle without area is left out.
    pub fn new(vertices: &[V3], triangles: &[[u32; 3]]) -> Edges {
        // Weld: the same position is the same vertex (-0.0 and 0.0 alike).
        let mut welded: BTreeMap<[u64; 3], u32> = BTreeMap::new();
        let mut id = Vec::with_capacity(vertices.len());
        for v in vertices {
            let key = v.map(|x| (x + 0.0).to_bits());
            let next = u32::try_from(welded.len()).unwrap_or(u32::MAX);
            id.push(*welded.entry(key).or_insert(next));
        }
        let mut out = Edges::default();
        let mut by_ends: BTreeMap<[u32; 2], usize> = BTreeMap::new();
        for t in triangles {
            let (Some(p), Some(w)) = (
                t.iter()
                    .map(|&i| vertices.get(i as usize).copied())
                    .collect::<Option<Vec<V3>>>(),
                t.iter()
                    .map(|&i| id.get(i as usize).copied())
                    .collect::<Option<Vec<u32>>>(),
            ) else {
                continue;
            };
            let (Some(&[a, b, c]), Some(&[wa, wb, wc])) =
                (p.first_chunk::<3>(), w.first_chunk::<3>())
            else {
                continue;
            };
            let n = cross(sub(b, a), sub(c, a));
            if wa == wb || wb == wc || wc == wa || dot(n, n) == 0.0 || !dot(n, n).is_finite() {
                continue;
            }
            let Ok(ti) = u32::try_from(out.normals.len()) else {
                break;
            };
            out.normals.push(n);
            for (u, v, pu, pv) in [(wa, wb, a, b), (wb, wc, b, c), (wc, wa, c, a)] {
                let key = if u < v { [u, v] } else { [v, u] };
                match by_ends.get(&key) {
                    Some(&e) => {
                        if let Some(edge) = out.edges.get_mut(e) {
                            if edge.count == 1 {
                                edge.triangles[1] = ti;
                            }
                            edge.count = edge.count.saturating_add(1);
                        }
                    }
                    None => {
                        by_ends.insert(key, out.edges.len());
                        out.edges.push(Edge {
                            ends: [pu, pv],
                            triangles: [ti, ti],
                            count: 1,
                        });
                    }
                }
            }
        }
        out
    }

    /// The silhouette seen along `eye` (the unit vector towards the eye of an orthographic
    /// view), at most [`MAX_EDGES`] edges.
    pub fn silhouette(&self, eye: V3) -> Vec<[V3; 2]> {
        let facing = |t: u32| {
            self.normals
                .get(t as usize)
                .is_some_and(|n| dot(*n, eye) > 0.0)
        };
        self.edges
            .iter()
            .filter(|e| e.count != 2 || facing(e.triangles[0]) != facing(e.triangles[1]))
            .take(MAX_EDGES)
            .map(|e| e.ends)
            .collect()
    }

    /// How many edges the mesh has.
    pub fn len(&self) -> usize {
        self.edges.len()
    }

    pub fn is_empty(&self) -> bool {
        self.edges.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::Edges;
    use super::V3;

    /// A unit cube of 12 triangles, outward normals, as separate triangles when `soup`.
    fn cube(soup: bool) -> (Vec<V3>, Vec<[u32; 3]>) {
        let v: Vec<V3> = (0..8)
            .map(|i| [0, 1, 2].map(|k| f64::from((i >> k) & 1)))
            .collect();
        // Faces as quads (counter-clockwise from outside), split in two.
        let quads = [
            [0, 2, 3, 1], // z = 0
            [4, 5, 7, 6], // z = 1
            [0, 1, 5, 4], // y = 0
            [2, 6, 7, 3], // y = 1
            [0, 4, 6, 2], // x = 0
            [1, 3, 7, 5], // x = 1
        ];
        let tris: Vec<[u32; 3]> = quads
            .iter()
            .flat_map(|q| [[q[0], q[1], q[2]], [q[0], q[2], q[3]]])
            .collect();
        if !soup {
            return (v, tris);
        }
        let mut sv = Vec::new();
        let mut st = Vec::new();
        for t in tris {
            let n = sv.len() as u32;
            sv.extend(t.map(|i| v[i as usize]));
            st.push([n, n + 1, n + 2]);
        }
        (sv, st)
    }

    #[test]
    fn a_cube_seen_from_above_is_outlined_by_its_top_square() {
        for soup in [false, true] {
            let (v, t) = cube(soup);
            let e = Edges::new(&v, &t);
            // 12 cube edges and 6 face diagonals.
            assert_eq!(e.len(), 18, "soup {soup}");
            // From straight above, the side faces are seen edge-on (not facing the eye): the
            // top's rim is the silhouette.
            let s = e.silhouette([0.0, 0.0, 1.0]);
            assert_eq!(s.len(), 4, "soup {soup}");
            assert!(s.iter().all(|[a, b]| a[2] == 1.0 && b[2] == 1.0));
            // From a corner direction, six edges of the hexagon.
            let d = 1.0 / 3f64.sqrt();
            let s = e.silhouette([d, d * 1.1, d * 0.9]);
            assert_eq!(s.len(), 6, "soup {soup}");
            // No diagonal is ever on it.
            assert!(s.iter().all(|[a, b]| {
                let diff = (0..3).filter(|&k| a[k] != b[k]).count();
                diff == 1
            }));
        }
    }

    #[test]
    fn border_edges_are_always_drawn_and_bad_triangles_are_left_out() {
        let v = vec![
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [2.0, 0.0, 0.0],
        ];
        // One triangle, a degenerate one (collinear), one out of range: an open sheet.
        let e = Edges::new(&v, &[[0, 1, 2], [0, 1, 3], [0, 1, 9]]);
        assert_eq!(e.len(), 3);
        assert_eq!(e.silhouette([0.0, 0.0, 1.0]).len(), 3);
        assert_eq!(e.silhouette([0.0, 0.0, -1.0]).len(), 3);
        assert!(Edges::new(&[], &[]).is_empty());
        assert!(Edges::new(&v, &[]).silhouette([0.0, 0.0, 1.0]).is_empty());
    }
}
