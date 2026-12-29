//! Masks by contact: a cutter location belongs to a set of the part's triangles when the point
//! where its cutter touches the part lies on one of them. A raster limited to picked faces
//! (M2m.5) keeps a cutter location only where its contact lies on a picked face, and a slope
//! range (D160, `crate::slope`) only where it lies on a facet in the range.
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
//! them are: an edge between two triangles in the mask keeps its contacts, an edge between one
//! in the mask and one out of it does not. Which triangle the drop-cutter names for such a
//! contact is an accident of its search order, so the mask never reads the name alone. The
//! drop-cutter also names an edge for a contact at one of its ends, rounded a little way along
//! it (a quad's diagonal, for a cutter touching the quad's corner), so an edge's contact within
//! `dropcutter::ON_EDGE` of an end is that corner's.
//!
//! Why not keep an edge one triangle in the mask has: a cutter whose contact stays on an edge is
//! rolling over it, a convex edge (at a concave one the cutter touches the two sides, not the
//! edge). Rolling over the edge at the foot of a slope in the mask, where a wall out of it falls
//! away below, the cutter goes down beside the wall as far as its radius reaches, which cuts a
//! slot round the part into the stock beside it. And it removes nothing a kept position does
//! not: while the contact stays on a convex edge the cutter takes material at the edge alone,
//! which the positions touching the triangle in the mask next to it reach as their contact
//! comes to the edge. Such a contact lies on the mask's border ([`ContactMask::on_border`]).
//! Where the cutter beyond the edge overlaps no material, rolling over cuts no slot, and it
//! finishes the edge where nothing else reaches it (beside a part's outline at the stock's
//! edge): a caller may keep such a contact ([`ContactMask::over_air`], D166). Beyond the edge
//! is, for each triangle left out there, the cutter's footprint on that triangle's outer side
//! of the contact in the plan.
//!
//! Edges and corners are matched by their points' exact coordinates, so a mesh whose faces do
//! not share vertex indices (a STEP part's faces, each tessellated on its own) still joins them
//! where they meet.
//!
//! Triangles turned down (an overhang's underside, the part's base) are in no mask: a tool
//! along +Z touches the part only on its upper envelope.

use crate::dropcutter::body::Material;
use pathcraft_geom::Vec2;
use pathcraft_geom::Vec3;
use pathcraft_mesh::Contact;
use pathcraft_mesh::ContactKind;
use pathcraft_mesh::Mesh;
use std::collections::BTreeMap;
use std::collections::BTreeSet;

/// A triangle whose normal points down by more than this (in the cosine against +Z) is turned
/// down (as the waterline's faces read it).
pub(crate) const DOWN_COS: f64 = 1e-9;

/// A contact this close (mm) to an end of the edge the drop-cutter names lies at that end: the
/// distance at which the raster counts a point as on its boundary (`dropcutter::ON_EDGE`).
const AT_END: f64 = crate::dropcutter::ON_EDGE;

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

/// The end of the edge from `a` to `b` that `p` lies at, within [`AT_END`]; `None` for a point
/// along it.
fn at_end(p: Vec3, a: Vec3, b: Vec3) -> Option<Vec3> {
    [a, b].into_iter().find(|&e| (p - e).length() <= AT_END)
}

/// Whether triangle `t` is turned down.
pub(crate) fn faces_down(t: &[Vec3; 3]) -> bool {
    let n = (t[1] - t[0]).cross(t[2] - t[0]);
    let len = n.length();
    len > 0.0 && n.z / len < -DOWN_COS
}

/// An edge or a corner of kept triangles: the labels of the kept triangles there, and the
/// triangles left out there (indices into the part).
#[derive(Debug, Default)]
struct Spot {
    labels: BTreeSet<u32>,
    out: Vec<usize>,
}

/// The triangles of a part a mask keeps, each with its label, and the edges and corners of kept
/// triangles with what lies there.
pub struct ContactMask {
    /// Each triangle's label, in the mesh's order (`None`: not in the mask).
    labels: Vec<Option<u32>>,
    edges: BTreeMap<(Key, Key), Spot>,
    corners: BTreeMap<Key, Spot>,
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
        let mut edges: BTreeMap<(Key, Key), Spot> = BTreeMap::new();
        let mut corners: BTreeMap<Key, Spot> = BTreeMap::new();
        for (t, l) in tris.iter().zip(&labels) {
            let Some(l) = l else {
                continue;
            };
            for i in 0..3 {
                let (a, b) = (t[i], t[(i + 1) % 3]);
                edges.entry(edge_key(a, b)).or_default().labels.insert(*l);
                corners.entry(key(a)).or_default().labels.insert(*l);
            }
        }
        // A triangle left out spoils its edges and corners for the kept ones.
        for (k, (t, l)) in tris.iter().zip(&labels).enumerate() {
            if l.is_some() {
                continue;
            }
            for i in 0..3 {
                let (a, b) = (t[i], t[(i + 1) % 3]);
                if let Some(e) = edges.get_mut(&edge_key(a, b)) {
                    e.out.push(k);
                }
                if let Some(c) = corners.get_mut(&key(a)) {
                    c.out.push(k);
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

    /// The edge or corner of kept triangles contact `c` lies on, if any (an edge's contact at
    /// its end is the corner's).
    fn spot(&self, c: &Contact) -> Option<&Spot> {
        let t = self.part.get(c.triangle);
        let corner = |k: u8| t.and_then(|t| t.get(usize::from(k)).copied());
        match c.kind {
            ContactKind::Facet => None,
            ContactKind::Edge(k) => match (corner(k), corner((k + 1) % 3)) {
                (Some(a), Some(b)) => match at_end(c.point, a, b) {
                    Some(end) => self.corners.get(&key(end)),
                    None => self.edges.get(&edge_key(a, b)),
                },
                _ => None,
            },
            ContactKind::Vertex(k) => corner(k).and_then(|a| self.corners.get(&key(a))),
        }
    }

    /// The labels of the triangles contact `c` lies on, when the mask keeps it (module note);
    /// empty when it does not.
    pub fn labels(&self, c: &Contact) -> BTreeSet<u32> {
        if matches!(c.kind, ContactKind::Facet) {
            return self
                .labels
                .get(c.triangle)
                .copied()
                .flatten()
                .into_iter()
                .collect();
        }
        match self.spot(c) {
            Some(s) if s.out.is_empty() => s.labels.clone(),
            _ => BTreeSet::new(),
        }
    }

    /// Whether the mask keeps contact `c`.
    pub fn keeps(&self, c: &Contact) -> bool {
        !self.labels(c).is_empty()
    }

    /// Whether contact `c` lies on an edge or a corner that a kept triangle has, without being
    /// kept: on the mask's border, where a cutter rolls over from a kept triangle to one left
    /// out (module note).
    pub fn on_border(&self, c: &Contact) -> bool {
        self.spot(c).is_some_and(|s| !s.out.is_empty())
    }

    /// The labels of the kept triangles at contact `c` on the mask's border, when the cutter
    /// beyond it overlaps no material (D166, module note): for each triangle left out there,
    /// the cutter's footprint (radius `radius` about `centre`) on that triangle's outer side
    /// of the contact, in the plan, meets no material above the cutter's tip `tip`. Empty
    /// otherwise, and for a contact not on the border. A triangle left out that faces straight
    /// up or down has no outer side in the plan: the cutter beyond it is over or under it, and
    /// the contact is not kept.
    pub fn over_air(
        &self,
        c: &Contact,
        centre: Vec2,
        radius: f64,
        tip: f64,
        material: &Material,
    ) -> BTreeSet<u32> {
        let Some(s) = self.spot(c).filter(|s| !s.out.is_empty()) else {
            return BTreeSet::new();
        };
        let at = c.point.xy();
        for &k in &s.out {
            let Some(t) = self.part.get(k) else {
                return BTreeSet::new();
            };
            let n = (t[1] - t[0]).cross(t[2] - t[0]);
            let d = n.xy();
            if d.length().is_nan() || d.length() <= 0.0 {
                return BTreeSet::new();
            }
            if material
                .max_beyond(centre, radius, at, d)
                .is_some_and(|h| h > tip)
            {
                return BTreeSet::new();
            }
        }
        s.labels.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A contact with triangle `triangle` of `part`: inside it, at its corner `k`, or on its
    /// edge `k` at `t` of the way from corner `k`.
    fn contact(part: &Mesh, triangle: usize, kind: ContactKind, t: f64) -> Contact {
        let c = part.triangle(triangle).unwrap_or([Vec3::ZERO; 3]);
        let point = match kind {
            ContactKind::Facet => (c[0] + c[1] + c[2]) * (1.0 / 3.0),
            ContactKind::Vertex(k) => c[usize::from(k)],
            ContactKind::Edge(k) => {
                let (a, b) = (c[usize::from(k)], c[(usize::from(k) + 1) % 3]);
                a + (b - a) * t
            }
        };
        Contact {
            tip: Vec3::ZERO,
            point,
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
                // Turned down, sharing the corner at the origin (written -0).
                v(-0.0, 0.0, 0.0),
                v(0.0, -1.0, 0.0),
                v(-1.0, 0.0, -1.0),
            ],
            vec![[0, 1, 2], [3, 4, 5], [6, 7, 8]],
        )
        .unwrap()
    }

    #[test]
    fn an_edge_or_corner_contact_is_kept_when_every_triangle_there_is() {
        use ContactKind::{Edge, Facet, Vertex};
        let part = two_faces();
        let at = |t: usize, kind: ContactKind| contact(&part, t, kind, 0.5);
        assert!(faces_down(&part.triangle(2).unwrap()));
        // Only the second face is picked.
        let mask = ContactMask::new(&part, &[None, Some(7), Some(9)]);
        assert!(!mask.is_empty());
        // Inside the unpicked triangle: not kept; inside the picked one: kept.
        assert!(!mask.keeps(&at(0, Facet)));
        assert_eq!(mask.labels(&at(1, Facet)), BTreeSet::from([7]));
        // On the shared edge (edge 1 of triangle 0, from (1,0) to (0,1); edge 2 of triangle
        // 1), whichever triangle names it: not kept, the unpicked triangle has it too.
        assert!(!mask.keeps(&at(0, Edge(1))));
        assert!(!mask.keeps(&at(1, Edge(2))));
        // The picked triangle's own corner: kept; a corner of the shared edge is the unpicked
        // triangle's too.
        assert!(mask.keeps(&at(1, Vertex(1))));
        assert!(!mask.keeps(&at(1, Vertex(0))));
        // Its own edge from (1,0) to (1,1): kept along it, not at the shared corner, where the
        // drop-cutter may name the edge for a contact at the corner (within `AT_END`).
        assert_eq!(
            mask.labels(&contact(&part, 1, Edge(0), 0.25)),
            BTreeSet::from([7])
        );
        assert!(mask.keeps(&contact(&part, 1, Edge(0), 1e-4)));
        assert!(!mask.keeps(&contact(&part, 1, Edge(0), 0.0)));
        assert!(!mask.keeps(&contact(&part, 1, Edge(0), 1e-7)));
        // On the border: the shared edge and the picked triangle's edges near the shared
        // corners; never inside the unpicked triangle, nor on its edge away from the picked one.
        assert!(mask.on_border(&at(0, Edge(1))));
        assert!(mask.on_border(&contact(&part, 1, Edge(0), 0.0)));
        assert!(!mask.on_border(&contact(&part, 1, Edge(0), 0.25)));
        assert!(mask.on_border(&at(1, Vertex(0))));
        assert!(!mask.on_border(&at(0, Facet)));
        assert!(!mask.on_border(&contact(&part, 0, Edge(0), 0.25)));
        assert!(!mask.on_border(&at(1, Facet)));
        // The turned down triangle is in no mask, though labelled.
        assert!(!mask.keeps(&at(2, Facet)));
        // A triangle the mesh does not have keeps nothing.
        assert!(!mask.keeps(&at(5, Facet)));
        // Both faces picked: the shared edge is kept, with both labels, whichever names it.
        let both = ContactMask::new(&part, &[Some(3), Some(7)]);
        for c in [at(0, Edge(1)), at(1, Edge(2))] {
            assert_eq!(both.labels(&c), BTreeSet::from([3, 7]));
        }
        // The origin is a corner of the turned down triangle too, written -0 there: not kept,
        // nor an edge's contact at it; along the edge it is.
        assert!(!both.keeps(&at(0, Vertex(0))));
        assert!(!both.keeps(&contact(&part, 0, Edge(0), 0.0)));
        assert_eq!(
            both.labels(&contact(&part, 0, Edge(0), 0.25)),
            BTreeSet::from([3])
        );
    }

    /// Material beyond a line in the plan: a box whose side lies on the line is none (it shares
    /// no area with the half disc), one that reaches past it is the box's top; a grid the
    /// same, cell by cell.
    #[test]
    fn material_beyond_an_edge_is_the_material_on_its_outer_side() {
        let v = Vec2::new;
        let boxed = |x: f64| Material::Box {
            min: v(-14.0, 0.0),
            max: v(x, 10.0),
            top: 3.0,
        };
        let (p, at, d) = (v(15.0, 5.0), v(14.0, 5.0), v(1.0, 0.0));
        assert_eq!(boxed(14.0).max_beyond(p, 3.0, at, d), None);
        assert_eq!(boxed(16.0).max_beyond(p, 3.0, at, d), Some(3.0));
        // Reaching past the line, but out of the disc's reach.
        assert_eq!(boxed(16.0).max_beyond(v(25.0, 5.0), 3.0, at, d), None);
        // The other side.
        assert_eq!(boxed(16.0).max_beyond(p, 3.0, at, v(-1.0, 0.0)), Some(3.0));
        let grid = Material::Grid(crate::dropcutter::body::HeightGrid::from_cells(
            v(-14.0, 0.0),
            v(0.5, 0.5),
            56,
            20,
            &[2.0; 56 * 20],
            3.0,
        ));
        assert_eq!(grid.max_beyond(p, 3.0, at, d), None);
        assert_eq!(
            grid.max_beyond(v(13.0, 5.0), 3.0, v(12.0, 5.0), d),
            Some(2.0)
        );
        // A cell the line crosses bounds the material on both sides: it is left out. The
        // material on the near side stands 5 high up to x = 14.5, beyond it 2.
        let heights: Vec<f64> = (0..20)
            .flat_map(|_| (0..60).map(|i| if i < 29 { 5.0 } else { 2.0 }))
            .collect();
        let split = Material::Grid(crate::dropcutter::body::HeightGrid::from_cells(
            v(0.0, 0.0),
            v(0.5, 0.5),
            60,
            20,
            &heights,
            5.0,
        ));
        assert_eq!(split.max_beyond(p, 3.0, v(14.25, 5.0), d), Some(2.0));
        assert_eq!(split.max_beyond(p, 3.0, v(14.0, 5.0), d), Some(5.0));
        // Cells coarser than a quarter of the radius count where the line crosses them: a
        // coarse grid full of stock is not air beyond the edge, though its only cell in the
        // half disc is a crossed one.
        let coarse = Material::Grid(crate::dropcutter::body::HeightGrid::from_cells(
            v(0.0, 0.0),
            v(2.0, 2.0),
            10,
            10,
            &[3.0; 100],
            3.0,
        ));
        assert_eq!(
            coarse.max_beyond(v(9.2, 11.0), 0.5, v(9.0, 11.0), d),
            Some(3.0)
        );
    }

    #[test]
    fn a_mask_of_nothing_is_empty() {
        let part = two_faces();
        assert!(ContactMask::new(&part, &[]).is_empty());
        assert!(ContactMask::new(&part, &[None, None, Some(1)]).is_empty());
    }
}
