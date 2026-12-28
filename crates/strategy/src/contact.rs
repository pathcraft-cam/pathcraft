//! Masks by contact: a cutter location belongs to a set of the part's triangles when the point
//! where its cutter touches the part lies on one of them. A raster limited to picked faces
//! (M2m.5) keeps a cutter location only where its contact lies on a picked face.
//!
//! Source: the contact is the drop-cutter's (inverse tool offset, B. K. Choi, R. B. Jerard,
//! "Sculptured Surface Machining: Theory and Applications", Kluwer 1998, as in
//! `pathcraft_mesh::dropcutter`), which names the touched triangle and whether the point lies
//! inside it, on one of its edges or at one of its corners. A point on an edge or a corner lies
//! on every triangle that has that edge or corner (the closed triangles of a surface mesh,
//! M. de Berg et al., "Computational Geometry", 3rd ed., Springer 2008, §2.2 on the doubly
//! connected edge list: the faces incident to an edge and a vertex).
//!
//! **The rule.** A contact inside a triangle lies on that triangle. A contact on an edge or at a
//! corner lies on every triangle with that edge or corner, so it is in the mask only when all of
//! them are: an edge between two picked triangles (inside a picked face, or between two picked
//! faces) keeps its contacts, an edge between a picked and an unpicked triangle does not. Which
//! triangle the drop-cutter names for such a contact is an accident of its search order, so the
//! mask never reads the name alone.
//!
//! Why not keep an edge shared with one picked triangle: a cutter whose contact stays on an edge
//! is rolling over it, a convex edge (at a concave one the cutter touches the two sides, not the
//! edge). Rolling over the edge at the foot of a picked slope, where an unpicked wall falls away
//! below it, the cutter goes down beside the wall as far as its radius reaches, which cuts a
//! slot round the part into the stock beside it. And it removes nothing a kept location does
//! not: while the contact stays on a convex edge the cutter takes material at the edge alone,
//! which the locations touching the picked face next to it reach as their contact comes to the
//! edge.
//!
//! Edges and corners are matched by their points' exact coordinates, so a mesh whose faces do
//! not share vertex indices (a STEP part's faces, each tessellated on its own) still joins them
//! where they meet; no tolerance is involved.
//!
//! Triangles turned down (an overhang's underside, the part's base) are in no mask: a tool
//! along +Z touches the part only on its upper envelope.

use pathcraft_geom::Vec3;
use pathcraft_mesh::Contact;
use pathcraft_mesh::ContactKind;
use pathcraft_mesh::Mesh;
use std::collections::BTreeMap;
use std::collections::BTreeSet;

/// A triangle whose normal points down by more than this (in the cosine against +Z) is turned
/// down (as the waterline's faces read it).
pub(crate) const DOWN_COS: f64 = 1e-9;

/// A point's coordinates as a key: their bits, with -0 read as 0.
type Key = [u64; 3];

fn key(p: Vec3) -> Key {
    let b = |x: f64| {
        if x == 0.0 {
            0.0f64.to_bits()
        } else {
            x.to_bits()
        }
    };
    [b(p.x), b(p.y), b(p.z)]
}

/// An edge's key, its ends in order.
fn edge_key(a: Vec3, b: Vec3) -> (Key, Key) {
    let (ka, kb) = (key(a), key(b));
    if ka <= kb { (ka, kb) } else { (kb, ka) }
}

/// Whether triangle `t` is turned down.
pub(crate) fn faces_down(t: &[Vec3; 3]) -> bool {
    let n = (t[1] - t[0]).cross(t[2] - t[0]);
    let len = n.length();
    len > 0.0 && n.z / len < -DOWN_COS
}

/// The triangles of a part a mask keeps, each with its label (a picked face's entry), and the
/// edges and corners every triangle at which is kept, with their triangles' labels.
pub struct ContactMask {
    /// Each triangle's label, in the mesh's order (`None`: not in the mask).
    labels: Vec<Option<u32>>,
    /// The edges and corners of kept triangles: whether every triangle there is kept, and the
    /// labels of those that are.
    edges: BTreeMap<(Key, Key), (bool, BTreeSet<u32>)>,
    corners: BTreeMap<Key, (bool, BTreeSet<u32>)>,
    /// The part's triangles as points (an edge or corner contact is read through them).
    part: Vec<[Vec3; 3]>,
}

impl ContactMask {
    /// The mask of `part`'s triangles that `label` labels (one per triangle, in the mesh's
    /// order; a shorter list leaves the rest out), less those turned down.
    pub fn new(part: &Mesh, label: &[Option<u32>]) -> ContactMask {
        let tris: Vec<[Vec3; 3]> = part.iter_triangles().collect();
        let labels: Vec<Option<u32>> = tris
            .iter()
            .enumerate()
            .map(|(k, t)| label.get(k).copied().flatten().filter(|_| !faces_down(t)))
            .collect();
        let mut edges: BTreeMap<(Key, Key), (bool, BTreeSet<u32>)> = BTreeMap::new();
        let mut corners: BTreeMap<Key, (bool, BTreeSet<u32>)> = BTreeMap::new();
        for (t, l) in tris.iter().zip(&labels) {
            let Some(l) = l else {
                continue;
            };
            for i in 0..3 {
                let (a, b) = (t[i], t[(i + 1) % 3]);
                edges
                    .entry(edge_key(a, b))
                    .or_insert((true, BTreeSet::new()))
                    .1
                    .insert(*l);
                corners
                    .entry(key(a))
                    .or_insert((true, BTreeSet::new()))
                    .1
                    .insert(*l);
            }
        }
        // A triangle left out spoils its edges and corners for the kept ones.
        for (t, l) in tris.iter().zip(&labels) {
            if l.is_some() {
                continue;
            }
            for i in 0..3 {
                let (a, b) = (t[i], t[(i + 1) % 3]);
                if let Some(e) = edges.get_mut(&edge_key(a, b)) {
                    e.0 = false;
                }
                if let Some(c) = corners.get_mut(&key(a)) {
                    c.0 = false;
                }
            }
        }
        ContactMask {
            labels,
            edges,
            corners,
            part: tris,
        }
    }

    /// Whether no triangle is in the mask.
    pub fn is_empty(&self) -> bool {
        self.labels.iter().all(Option::is_none)
    }

    /// The labels of the triangles contact `c` lies on, when the mask keeps it (module note);
    /// empty when it does not.
    pub fn labels(&self, c: &Contact) -> BTreeSet<u32> {
        let t = self.part.get(c.triangle);
        let corner = |k: u8| t.and_then(|t| t.get(usize::from(k)).copied());
        let shared = match c.kind {
            ContactKind::Facet => {
                return self
                    .labels
                    .get(c.triangle)
                    .copied()
                    .flatten()
                    .into_iter()
                    .collect();
            }
            ContactKind::Edge(k) => match (corner(k), corner((k + 1) % 3)) {
                (Some(a), Some(b)) => self.edges.get(&edge_key(a, b)),
                _ => None,
            },
            ContactKind::Vertex(k) => corner(k).and_then(|a| self.corners.get(&key(a))),
        };
        match shared {
            Some((true, labels)) => labels.clone(),
            _ => BTreeSet::new(),
        }
    }

    /// Whether the mask keeps contact `c`.
    pub fn keeps(&self, c: &Contact) -> bool {
        !self.labels(c).is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn contact(triangle: usize, kind: ContactKind) -> Contact {
        Contact {
            tip: Vec3::ZERO,
            point: Vec3::ZERO,
            triangle,
            kind,
        }
    }

    /// Two triangles of separate faces that share an edge by coordinates only (no shared
    /// vertex index), and a third turned down under them.
    fn two_faces() -> Mesh {
        let v = Vec3::new;
        Mesh::new(
            vec![
                v(0.0, 0.0, 0.0),
                v(1.0, 0.0, 0.0),
                v(0.0, 1.0, 0.0),
                // The second face's copy of the shared edge (1,0)-(0,1), and its own corner.
                v(1.0, 0.0, 0.0),
                v(1.0, 1.0, 0.5),
                v(0.0, 1.0, 0.0),
                // Turned down, sharing the corner at the origin.
                v(0.0, 0.0, 0.0),
                v(0.0, 1.0, -0.0),
                v(-1.0, 0.0, -1.0),
            ],
            vec![[0, 1, 2], [3, 4, 5], [6, 8, 7]],
        )
        .unwrap()
    }

    #[test]
    fn an_edge_or_corner_contact_is_kept_when_every_triangle_there_is() {
        let part = two_faces();
        assert!(faces_down(&part.triangle(2).unwrap()));
        // Only the second face is picked.
        let mask = ContactMask::new(&part, &[None, Some(7), Some(9)]);
        assert!(!mask.is_empty());
        // Inside the unpicked triangle: not kept; inside the picked one: kept.
        assert!(!mask.keeps(&contact(0, ContactKind::Facet)));
        assert_eq!(
            mask.labels(&contact(1, ContactKind::Facet)),
            BTreeSet::from([7])
        );
        // On the shared edge (edge 1 of triangle 0, from (1,0) to (0,1); edge 2 of triangle
        // 1), whichever triangle names it: not kept, the unpicked triangle has it too.
        assert!(!mask.keeps(&contact(0, ContactKind::Edge(1))));
        assert!(!mask.keeps(&contact(1, ContactKind::Edge(2))));
        // The picked triangle's own edges and corner: kept.
        assert_eq!(
            mask.labels(&contact(1, ContactKind::Edge(0))),
            BTreeSet::from([7])
        );
        assert!(mask.keeps(&contact(1, ContactKind::Vertex(1))));
        // A corner of the shared edge is the unpicked triangle's too.
        assert!(!mask.keeps(&contact(1, ContactKind::Vertex(0))));
        // The turned down triangle is in no mask, though labelled.
        assert!(!mask.keeps(&contact(2, ContactKind::Facet)));
        // A triangle the mesh does not have keeps nothing.
        assert!(!mask.keeps(&contact(5, ContactKind::Facet)));
        // Both faces picked: the shared edge is kept, with both labels, whichever names it.
        let both = ContactMask::new(&part, &[Some(3), Some(7)]);
        for c in [
            contact(0, ContactKind::Edge(1)),
            contact(1, ContactKind::Edge(2)),
        ] {
            assert_eq!(both.labels(&c), BTreeSet::from([3, 7]));
        }
        // The origin is a corner of the turned down triangle too.
        assert!(!both.keeps(&contact(0, ContactKind::Vertex(0))));
    }

    #[test]
    fn a_mask_of_nothing_is_empty() {
        let part = two_faces();
        assert!(ContactMask::new(&part, &[]).is_empty());
        assert!(ContactMask::new(&part, &[None, None, Some(1)]).is_empty());
    }
}
