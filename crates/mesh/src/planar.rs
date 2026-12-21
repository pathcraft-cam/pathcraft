//! The planar faces of a mesh: its triangles grouped into planes, each marked when it is a facet
//! of a curved surface (M2h.8, *Lay flat*; M2h.11's face selections of a mesh part name them by
//! a triangle).
//!
//! Source: region growing with a smoothness constraint (T. Rabbani, F. A. van den Heuvel and
//! G. Vosselman, "Segmentation of point clouds using smoothness constraint", ISPRS Archives
//! 36(5), 2006, §2): a seed triangle grows over the triangles across its edges whose normals are
//! within an angle of the seed's. Here the angle is tight ([`FACE_ANGLE_DEG`]), so that a group is
//! one plane: the facets of a tessellated curved surface turn by more than that from one to the
//! next and stay apart. An edge between two groups is smooth when their normals differ by less
//! than [`SMOOTH_ANGLE_DEG`] (the dihedral angle test for feature edges); such an edge joins the
//! facets of one curved surface.
//!
//! **The grouping.** Corners are welded by their exact coordinates (−0 as 0), so the triangles of
//! an unwelded mesh (an STL's) share their edges. Triangles of no area (or with two corners on
//! one point) belong to no group. The seeds are taken by area, largest first, ties by index; a
//! seed's group takes every triangle reachable across shared edges whose normal is within
//! [`FACE_ANGLE_DEG`] of the seed's and that no earlier group took. Only an edge of exactly two
//! triangles joins them: an edge of more (a non-manifold edge, two solids touching along it, or
//! a hostile fan of thousands) is a boundary, crossed by neither the growth nor the smooth-edge
//! test, so the work stays linear in the triangles whatever the mesh (the lead's review of
//! M2h.8).
//!
//! **Curved.** A group is a facet of a curved surface ([`PlanarFace::curved`]) when it has a
//! smooth edge to another group of at least [`NEIGHBOUR_SHARE`] of its own area. A cylinder's
//! flats (64 of them, 5.6° apart) are such facets; its ends are not. A pocket's floor that runs
//! into a fillet is not either: the fillet's first flat is a sliver beside it, while each flat
//! of the fillet has a flat of its own size next to it. Two equal planar faces that meet at less
//! than [`SMOOTH_ANGLE_DEG`] read as a curved surface: a crease that shallow is a
//! tessellation's, not a machined edge.
//!
//! **Smooth surfaces** ([`PlanarFaces::surfaces`], D139). The curved faces joined by smooth
//! edges are one smooth surface: a tessellated cylinder's flats, or a cylinder and a fillet
//! that runs into it tangentially. A `thread` on a mesh part names a hole's or a boss's wall by
//! a triangle of it, which names the whole surface (architecture §3, "A thread's faces"); the
//! surface a triangle lies on depends on the mesh alone, as its face does.
//!
//! **Determinism.** The groups, their order (by their seeds: largest triangle first, ties by
//! index) and which group each triangle falls in depend only on the mesh's triangles and
//! vertices, not on any state: the same mesh gives the same groups every time, and a triangle
//! always falls in the same group, so a selection can name a group by any triangle of it
//! ([`PlanarFaces::of_triangle`]). The order is in BTreeMaps and sorts with explicit
//! tie-breaks, no hashing, no threads.
//!
//! **A contract.** Which face a triangle falls in is part of this module's contract: a job's face
//! selection on a mesh part names a face by one of its triangles (M2h.11), so a change of
//! [`FACE_ANGLE_DEG`], of the seed order or of the welding changes which faces saved selections
//! name. Such a change is deliberate, comes with a note of what it changes for saved jobs, and
//! keeps the tests of this module's grouping passing or changes them on purpose. ([`curved`]'s
//! rule, [`SMOOTH_ANGLE_DEG`] and [`NEIGHBOUR_SHARE`], decides which faces are offered, not
//! which face a triangle is in.)
//!
//! [`curved`]: PlanarFace::curved
//!
//! **Hostile input** (AGENTS.md rule 3). A [`crate::Mesh`] has finite coordinates and valid
//! indices; the work is a loop over a work list, each triangle taken once (no recursion), each
//! edge looked at a bounded number of times (non-manifold edges are boundaries), and its memory
//! is linear in the triangles. The caller bounds the mesh's size (a UI thread's
//! budget); nothing here panics or indexes unchecked.
//!
//! Rule 7: a normal is a direction in the mesh's frame; nothing here knows a tool axis.

use crate::hull::unit;
use pathcraft_geom::Vec3;
use pathcraft_geom::m;
use std::collections::BTreeMap;

/// Triangles whose normals are within this angle of a group's seed are one planar face,
/// degrees: far above `f32` noise, far below a tessellation's step (5.6° for 64 segments).
pub const FACE_ANGLE_DEG: f64 = 0.5;
/// An edge between two groups whose normals differ by less than this is smooth (one curved
/// surface), degrees; at this angle or more it is an edge of the part (an 18-sided prism's flats
/// are its faces).
pub const SMOOTH_ANGLE_DEG: f64 = 20.0;
/// A group with a smooth edge to a group of at least this share of its own area is a facet of
/// a curved surface.
pub const NEIGHBOUR_SHARE: f64 = 0.25;

/// A planar group of a mesh's triangles.
#[derive(Debug, Clone, PartialEq)]
pub struct PlanarFace {
    /// Unit outward normal: the area-weighted mean of its triangles' (by their winding).
    pub normal: Vec3,
    /// The area centroid.
    pub centroid: Vec3,
    /// mm².
    pub area: f64,
    /// Its triangles, by index into the mesh's triangles ([`crate::Mesh::triangles`]),
    /// ascending.
    pub triangles: Vec<usize>,
    /// Whether it is a facet of a curved surface (see the module docs).
    pub curved: bool,
}

/// The planar faces of a mesh ([`planar_faces`]).
#[derive(Debug, Clone, PartialEq)]
pub struct PlanarFaces {
    /// In the order of their seeds (see the module docs).
    pub faces: Vec<PlanarFace>,
    /// For each triangle of the mesh, by index, its face (an index into [`Self::faces`]);
    /// `None` for a triangle of no area.
    pub of_triangle: Vec<Option<usize>>,
    /// The smooth surfaces: the curved faces joined by smooth edges (module docs, "Smooth
    /// surfaces"), each its triangles, ascending, in the order of their first faces.
    pub surfaces: Vec<Vec<usize>>,
    /// For each face, by index, its smooth surface (an index into [`Self::surfaces`]); `None`
    /// for a face that is not curved.
    pub surface_of_face: Vec<Option<usize>>,
}

impl PlanarFaces {
    /// The face triangle `triangle` falls in.
    pub fn face_of(&self, triangle: usize) -> Option<&PlanarFace> {
        self.faces.get((*self.of_triangle.get(triangle)?)?)
    }

    /// The smooth surface triangle `triangle` lies on (an index into [`Self::surfaces`]);
    /// `None` for a triangle of no curved face.
    pub fn surface_of(&self, triangle: usize) -> Option<usize> {
        *self
            .surface_of_face
            .get((*self.of_triangle.get(triangle)?)?)?
    }
}

/// A coordinate's bits, with −0 as 0, for welding corners by exact coordinates.
fn key(p: Vec3) -> [u64; 3] {
    [p.x, p.y, p.z].map(|x| if x == 0.0 { 0u64 } else { x.to_bits() })
}

/// A triangle kept for grouping: its welded corners, its corners, unit normal and area, and its
/// index in the mesh.
type Tri = ([u32; 3], [Vec3; 3], Vec3, f64, usize);

/// The planar faces of `mesh` (see the module docs).
pub fn planar_faces(mesh: &crate::Mesh) -> PlanarFaces {
    // Corners welded by exact coordinates, so that triangles of an unwelded mesh (an STL's)
    // still share their edges.
    let mut ids: BTreeMap<[u64; 3], u32> = BTreeMap::new();
    let mut tris: Vec<Tri> = Vec::new();
    for (index, t) in mesh.iter_triangles().enumerate() {
        let mut c = [0u32; 3];
        for (k, p) in t.iter().enumerate() {
            let next = u32::try_from(ids.len()).unwrap_or(u32::MAX);
            let id = *ids.entry(key(*p)).or_insert(next);
            if let Some(ck) = c.get_mut(k) {
                *ck = id;
            }
        }
        let cross = (t[1] - t[0]).cross(t[2] - t[0]);
        let Some(n) = unit(cross) else { continue };
        if c[0] == c[1] || c[1] == c[2] || c[0] == c[2] {
            continue;
        }
        tris.push((c, t, n, cross.length() / 2.0, index));
    }
    // The triangles on each undirected edge.
    let mut edges: BTreeMap<(u32, u32), Vec<usize>> = BTreeMap::new();
    for (i, (c, ..)) in tris.iter().enumerate() {
        for (a, b) in [(c[0], c[1]), (c[1], c[2]), (c[2], c[0])] {
            edges.entry((a.min(b), a.max(b))).or_default().push(i);
        }
    }
    let cos_face = m::cos(m::deg_to_rad(FACE_ANGLE_DEG));
    let mut order: Vec<usize> = (0..tris.len()).collect();
    order.sort_by(|&a, &b| {
        let area = |i: usize| tris.get(i).map_or(0.0, |t| t.3);
        area(b).total_cmp(&area(a)).then(a.cmp(&b))
    });
    let mut region_of: Vec<Option<usize>> = vec![None; tris.len()];
    let mut regions: Vec<PlanarFace> = Vec::new();
    for &seed in &order {
        if region_of.get(seed).is_none_or(|r| r.is_some()) {
            continue;
        }
        let Some(&(_, _, seed_n, _, _)) = tris.get(seed) else {
            continue;
        };
        let id = regions.len();
        if let Some(r) = region_of.get_mut(seed) {
            *r = Some(id);
        }
        let (mut sum_n, mut moment, mut area) = (Vec3::ZERO, Vec3::ZERO, 0.0);
        let mut members = Vec::new();
        let mut todo = vec![seed];
        while let Some(i) = todo.pop() {
            let Some((c, t, n, a, index)) = tris.get(i) else {
                continue;
            };
            sum_n = sum_n + *n * *a;
            moment = moment + (t[0] + t[1] + t[2]) * (*a / 3.0);
            area += *a;
            members.push(*index);
            for (p, q) in [(c[0], c[1]), (c[1], c[2]), (c[2], c[0])] {
                // Only across a manifold edge (two triangles); see the module docs.
                let across = edges
                    .get(&(p.min(q), p.max(q)))
                    .filter(|list| list.len() == 2);
                for &j in across.into_iter().flatten() {
                    let free = region_of.get(j).is_some_and(|r| r.is_none());
                    let near = tris.get(j).is_some_and(|u| u.2.dot(seed_n) >= cos_face);
                    if free && near {
                        if let Some(r) = region_of.get_mut(j) {
                            *r = Some(id);
                        }
                        todo.push(j);
                    }
                }
            }
        }
        let normal = unit(sum_n).unwrap_or(seed_n);
        let centroid = if area > 0.0 {
            moment * (1.0 / area)
        } else {
            Vec3::ZERO
        };
        members.sort_unstable();
        regions.push(PlanarFace {
            normal,
            centroid,
            area,
            triangles: members,
            curved: false,
        });
    }
    // Smooth edges between regions: a region with one to a region of comparable area is a facet
    // of a curved surface.
    let cos_smooth = m::cos(m::deg_to_rad(SMOOTH_ANGLE_DEG));
    let mut curved = vec![false; regions.len()];
    let mut smooth: Vec<(usize, usize)> = Vec::new();
    for list in edges.values().filter(|list| list.len() == 2) {
        for (k, &i) in list.iter().enumerate() {
            for &j in list.iter().skip(k + 1) {
                let (Some(Some(ri)), Some(Some(rj))) = (region_of.get(i), region_of.get(j)) else {
                    continue;
                };
                if ri == rj {
                    continue;
                }
                let (Some(a), Some(b)) = (regions.get(*ri), regions.get(*rj)) else {
                    continue;
                };
                if a.normal.dot(b.normal) <= cos_smooth {
                    continue;
                }
                smooth.push(((*ri).min(*rj), (*ri).max(*rj)));
                if b.area >= NEIGHBOUR_SHARE * a.area
                    && let Some(f) = curved.get_mut(*ri)
                {
                    *f = true;
                }
                if a.area >= NEIGHBOUR_SHARE * b.area
                    && let Some(f) = curved.get_mut(*rj)
                {
                    *f = true;
                }
            }
        }
    }
    for (r, f) in regions.iter_mut().zip(curved) {
        r.curved = f;
    }
    let (surfaces, surface_of_face) = smooth_surfaces(&regions, &smooth);
    let mut of_triangle = vec![None; mesh.triangles().len()];
    for (k, r) in regions.iter().enumerate() {
        for &i in &r.triangles {
            if let Some(slot) = of_triangle.get_mut(i) {
                *slot = Some(k);
            }
        }
    }
    PlanarFaces {
        faces: regions,
        of_triangle,
        surfaces,
        surface_of_face,
    }
}

/// The curved faces of `regions` joined by the smooth edges `smooth` (pairs of face indices):
/// each surface's triangles, ascending, the surfaces in the order of their first faces, and
/// each face's surface. Union by the smaller root, so the result does not depend on the order
/// of the pairs; the paths are halved, so the work stays near linear.
fn smooth_surfaces(
    regions: &[PlanarFace],
    smooth: &[(usize, usize)],
) -> (Vec<Vec<usize>>, Vec<Option<usize>>) {
    let mut parent: Vec<usize> = (0..regions.len()).collect();
    let find = |parent: &mut Vec<usize>, mut x: usize| {
        // Each step moves to a smaller index, so this ends within `regions.len()` steps.
        for _ in 0..=regions.len() {
            let p = parent.get(x).copied().unwrap_or(x);
            if p == x {
                break;
            }
            let gp = parent.get(p).copied().unwrap_or(p);
            if let Some(slot) = parent.get_mut(x) {
                *slot = gp;
            }
            x = gp;
        }
        x
    };
    let curved = |k: usize| regions.get(k).is_some_and(|r| r.curved);
    for &(a, b) in smooth {
        if !(curved(a) && curved(b)) {
            continue;
        }
        let (ra, rb) = (find(&mut parent, a), find(&mut parent, b));
        let (lo, hi) = (ra.min(rb), ra.max(rb));
        if let Some(slot) = parent.get_mut(hi) {
            *slot = lo;
        }
    }
    let mut surfaces: Vec<Vec<usize>> = Vec::new();
    let mut of_root: BTreeMap<usize, usize> = BTreeMap::new();
    let mut surface_of_face = vec![None; regions.len()];
    for (k, r) in regions.iter().enumerate() {
        if !r.curved {
            continue;
        }
        let root = find(&mut parent, k);
        let next = surfaces.len();
        let s = *of_root.entry(root).or_insert(next);
        if s == next {
            surfaces.push(Vec::new());
        }
        if let Some(list) = surfaces.get_mut(s) {
            list.extend(&r.triangles);
        }
        if let Some(slot) = surface_of_face.get_mut(k) {
            *slot = Some(s);
        }
    }
    for list in &mut surfaces {
        list.sort_unstable();
    }
    (surfaces, surface_of_face)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Mesh;

    fn v(x: f64, y: f64, z: f64) -> Vec3 {
        Vec3::new(x, y, z)
    }

    /// A unit cube, each corner its own vertex per triangle (as an STL's), and a sliver.
    fn cube() -> Mesh {
        let c = |k: u32| {
            let b = |i: u32| if k & (1 << i) != 0 { 1.0 } else { 0.0 };
            v(b(0), b(1), b(2))
        };
        let tris: [[u32; 3]; 12] = [
            [0, 2, 3],
            [0, 3, 1],
            [4, 5, 7],
            [4, 7, 6],
            [0, 1, 5],
            [0, 5, 4],
            [2, 6, 7],
            [2, 7, 3],
            [0, 4, 6],
            [0, 6, 2],
            [1, 3, 7],
            [1, 7, 5],
        ];
        let mut vs = Vec::new();
        let mut ts = Vec::new();
        for t in tris {
            let base = vs.len() as u32;
            vs.extend(t.iter().map(|&k| c(k)));
            ts.push([base, base + 1, base + 2]);
        }
        // A triangle of no area.
        vs.extend([v(0.0, 0.0, 0.0), v(1.0, 0.0, 0.0), v(2.0, 0.0, 0.0)]);
        ts.push([36, 37, 38]);
        Mesh::new(vs, ts).unwrap()
    }

    /// An unwelded cube: six faces of two triangles each, flat ones; every triangle's face holds
    /// it; the sliver is in none; the same mesh gives the same faces twice.
    #[test]
    fn a_cube_has_six_faces_and_the_lookup_holds_each_triangle() {
        let mesh = cube();
        let f = planar_faces(&mesh);
        assert_eq!(f.faces.len(), 6);
        assert!(f.faces.iter().all(|x| !x.curved && x.triangles.len() == 2));
        assert!(f.faces.iter().all(|x| (x.area - 1.0).abs() < 1e-12));
        assert_eq!(f.of_triangle.len(), 13);
        for t in 0..12 {
            let face = f.face_of(t).unwrap();
            assert!(face.triangles.contains(&t));
        }
        assert_eq!(f.of_triangle[12], None);
        assert_eq!(planar_faces(&mesh), f);
        // Opposite triangles of one face fall in it together.
        assert_eq!(f.of_triangle[0], f.of_triangle[1]);
        assert_ne!(f.of_triangle[0], f.of_triangle[2]);
    }

    /// A fan of 4 000 triangles on one edge (hostile: each pair would be looked at) returns at
    /// once, each triangle in a face; two cubes that share an edge keep their twelve faces apart.
    #[test]
    fn a_non_manifold_edge_is_a_boundary() {
        let n = 4_000u32;
        let mut vs = vec![v(0.0, 0.0, 0.0), v(0.0, 0.0, 1.0)];
        let mut ts = Vec::new();
        for k in 0..n {
            let a = 2.0 * m::PI * f64::from(k) / f64::from(n);
            vs.push(v(m::cos(a), m::sin(a), 0.5));
            ts.push([0, 1, k + 2]);
        }
        let fan = Mesh::new(vs, ts).unwrap();
        let f = planar_faces(&fan);
        assert!(f.of_triangle.iter().all(Option::is_some));
        assert!(f.faces.iter().all(|x| x.triangles.len() == 1));
        // Cube A [0,1]³ and cube B [1,2]×[1,2]×[0,1] share the edge x = y = 1.
        let cube = |o: Vec3, vs: &mut Vec<Vec3>, ts: &mut Vec<[u32; 3]>| {
            let base = vs.len() as u32;
            for k in 0..8u32 {
                let b = |i: u32| if k & (1 << i) != 0 { 1.0 } else { 0.0 };
                vs.push(o + v(b(0), b(1), b(2)));
            }
            for t in [
                [0, 2, 3],
                [0, 3, 1],
                [4, 5, 7],
                [4, 7, 6],
                [0, 1, 5],
                [0, 5, 4],
                [2, 6, 7],
                [2, 7, 3],
                [0, 4, 6],
                [0, 6, 2],
                [1, 3, 7],
                [1, 7, 5],
            ] {
                ts.push(t.map(|i| base + i));
            }
        };
        let (mut vs, mut ts) = (Vec::new(), Vec::new());
        cube(v(0.0, 0.0, 0.0), &mut vs, &mut ts);
        cube(v(1.0, 1.0, 0.0), &mut vs, &mut ts);
        let f = planar_faces(&Mesh::new(vs, ts).unwrap());
        assert_eq!(f.faces.len(), 12);
        assert!(f.faces.iter().all(|x| x.triangles.len() == 2 && !x.curved));
    }

    /// A 64-sided cylinder: its two ends are faces, its 64 flats curved; 8 sides are faces.
    #[test]
    fn a_cylinders_flats_are_curved_and_its_ends_are_not() {
        let cyl = |n: u32| {
            let ring = |z: f64| {
                (0..n).map(move |k| {
                    let a = 2.0 * m::PI * f64::from(k) / f64::from(n);
                    v(10.0 * m::cos(a), 10.0 * m::sin(a), z)
                })
            };
            let mut vs: Vec<Vec3> = ring(0.0).chain(ring(20.0)).collect();
            vs.extend([v(0.0, 0.0, 0.0), v(0.0, 0.0, 20.0)]);
            let mut ts = Vec::new();
            for i in 0..n {
                let j = (i + 1) % n;
                ts.push([i, j, n + j]);
                ts.push([i, n + j, n + i]);
                ts.push([2 * n, j, i]);
                ts.push([2 * n + 1, n + i, n + j]);
            }
            Mesh::new(vs, ts).unwrap()
        };
        let f = planar_faces(&cyl(64));
        assert_eq!(f.faces.len(), 66);
        assert_eq!(f.faces.iter().filter(|x| x.curved).count(), 64);
        assert!(
            f.faces
                .iter()
                .filter(|x| !x.curved)
                .all(|x| x.normal.z.abs() > 1.0 - 1e-12)
        );
        let f = planar_faces(&cyl(8));
        assert_eq!(f.faces.iter().filter(|x| x.curved).count(), 0);
        assert_eq!(f.faces.len(), 10);
    }

    /// D139: a 64-sided cylinder's flats are one smooth surface, every side triangle on it and
    /// no end's; an 8-sided prism has none. Two cylinders apart are two surfaces, in the order
    /// of their first faces, and the same mesh gives the same surfaces.
    #[test]
    fn a_cylinders_flats_are_one_smooth_surface() {
        let ring = |n: u32, cx: f64, z: f64| {
            (0..n).map(move |k| {
                let a = 2.0 * m::PI * f64::from(k) / f64::from(n);
                v(cx + 10.0 * m::cos(a), 10.0 * m::sin(a), z)
            })
        };
        let cyl = |n: u32, cx: f64, vs: &mut Vec<Vec3>, ts: &mut Vec<[u32; 3]>| {
            let b = vs.len() as u32;
            vs.extend(ring(n, cx, 0.0).chain(ring(n, cx, 20.0)));
            vs.extend([v(cx, 0.0, 0.0), v(cx, 0.0, 20.0)]);
            for i in 0..n {
                let j = (i + 1) % n;
                ts.push([b + i, b + j, b + n + j]);
                ts.push([b + i, b + n + j, b + n + i]);
                ts.push([b + 2 * n, b + j, b + i]);
                ts.push([b + 2 * n + 1, b + n + i, b + n + j]);
            }
        };
        let (mut vs, mut ts) = (Vec::new(), Vec::new());
        cyl(64, 0.0, &mut vs, &mut ts);
        let one = Mesh::new(vs.clone(), ts.clone()).unwrap();
        let f = planar_faces(&one);
        assert_eq!(f.surfaces.len(), 1);
        let sides: Vec<usize> = (0..64usize).flat_map(|i| [4 * i, 4 * i + 1]).collect();
        let mut want = sides.clone();
        want.sort_unstable();
        assert_eq!(f.surfaces[0], want);
        for t in 0..ts.len() {
            let on_side = sides.contains(&t);
            assert_eq!(f.surface_of(t), on_side.then_some(0), "triangle {t}");
        }
        assert_eq!(f.surface_of(usize::MAX), None);
        // Two cylinders apart.
        cyl(64, 50.0, &mut vs, &mut ts);
        let two = Mesh::new(vs, ts).unwrap();
        let f2 = planar_faces(&two);
        assert_eq!(f2.surfaces.len(), 2);
        assert_ne!(f2.surface_of(0), f2.surface_of(256));
        assert!(f2.surface_of(0).is_some() && f2.surface_of(256).is_some());
        assert_eq!(planar_faces(&two), f2);
        // A prism's sides are faces, not a surface.
        let (mut vs, mut ts) = (Vec::new(), Vec::new());
        cyl(8, 0.0, &mut vs, &mut ts);
        let f = planar_faces(&Mesh::new(vs, ts).unwrap());
        assert!(f.surfaces.is_empty());
        assert!(f.surface_of_face.iter().all(Option::is_none));
    }
}
