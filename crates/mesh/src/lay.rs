//! The faces a part can be laid down on (M2h.8, *Lay flat*): every facet of its convex hull and
//! every planar face of its own, each with how the part would rest on it. A curved face is never
//! one of them.
//!
//! Source: the hull, its merged facets and the resting test are [`crate::hull`]'s (quickhull and
//! the statics of a rigid body on a plane, its `//! Source:` note). The planar faces are found
//! by region growing with a smoothness constraint (T. Rabbani, F. A. van den Heuvel and
//! G. Vosselman, "Segmentation of point clouds using smoothness constraint", ISPRS Archives
//! 36(5), 2006, §2): a seed triangle, largest first, grows over the triangles across its edges
//! whose normals are within an angle of the seed's. Here the angle is tight
//! ([`FACE_ANGLE_DEG`]), so that a region is one plane: the facets of a tessellated curved
//! surface turn by more than that from one to the next and stay apart. An edge between two
//! regions is smooth when their normals differ by less than [`SMOOTH_ANGLE_DEG`] (the dihedral
//! angle test for feature edges); such an edge joins the facets of one curved surface.
//!
//! **Planar faces.** A region is a planar face of the part unless it is a facet of a curved
//! surface: it has a smooth edge to another region at least [`NEIGHBOUR_SHARE`] of its own area.
//! A cylinder's flats (64 of them, 5.6° apart) are such facets; its ends are faces. A pocket's
//! floor that runs into a fillet stays a face: the fillet's first flat is a sliver beside it,
//! while each flat of the fillet has a flat of its own size next to it. Two equal planar faces
//! that meet at less than [`SMOOTH_ANGLE_DEG`] read as a curved surface: a crease that shallow
//! is a tessellation's, not a machined edge.
//!
//! **Hull facets.** Every facet [`crate::hull::merge_facets`] gives, those that bridge hollows or
//! curved faces included (the facet across an L's notch, a pocket's open top), unless it lies on
//! a curved face: the regions of the part in its plane are all facets of curved surfaces and
//! cover at least half of it (the flats of a cylinder's side). A planar face of the part in a
//! hull facet's plane is that facet, offered once.
//!
//! **Fit** ([`Fit`]). A hull facet the part rests on stably (`rest_facets`: its centre of mass
//! projects inside with the margin) is [`Fit::Rests`], the recommended ones; any other hull
//! facet is [`Fit::Tips`]: laid on it, the part would tip over. A planar face of the part that
//! is not on the hull is [`Fit::Inside`]: laid with it down, the part rests on other points,
//! those of its hull along the same direction (the hull facet of that normal when there is one,
//! named by [`Fit::Inside::like`]). None is left out: the caller shows every one with its fit.
//!
//! **Order.** Resting facets by area, largest first; then the others of the hull by area; then
//! the faces inside the hull by area.
//!
//! **Hostile input** (AGENTS.md rule 3). Everything [`crate::hull::rest_facets`] refuses is
//! refused the same way; more triangles than twice [`RestOptions::max_points`] are
//! [`HullError::TooManyPoints`]. Triangles of no area take part in nothing. Nothing here panics
//! or indexes unchecked; the region growing is a loop over a work list, each triangle taken once.
//!
//! Rule 7: a face's normal is a direction in the mesh's frame; nothing here knows a table or a
//! tool axis.

use crate::hull::HullError;
use crate::hull::HullFacet;
use crate::hull::MassCentre;
use crate::hull::RestOptions;
use crate::hull::clearance;
use crate::hull::cmp_vec;
use crate::hull::merge_facets;
use crate::hull::rest_frame;
use crate::hull::unit;
use pathcraft_geom::Vec3;
use pathcraft_geom::m;
use std::collections::BTreeMap;

/// Triangles whose normals are within this angle of a region's seed are one planar face,
/// degrees: far above `f32` noise, far below a tessellation's step (5.6° for 64 segments).
pub const FACE_ANGLE_DEG: f64 = 0.5;
/// An edge between two regions whose normals differ by less than this is smooth (one curved
/// surface), degrees; at this angle or more it is an edge of the part (an 18-sided prism's flats
/// are its faces).
pub const SMOOTH_ANGLE_DEG: f64 = 20.0;
/// A region with a smooth edge to a region of at least this share of its own area is a facet of
/// a curved surface.
pub const NEIGHBOUR_SHARE: f64 = 0.25;

/// How the part rests on a face laid down.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Fit {
    /// Stably: its centre of mass projects this far (mm) inside the facet's nearest edge, at
    /// least the margin. The recommended faces.
    Rests { clearance: f64 },
    /// A facet of the hull the part would tip over from: its centre of mass does not project
    /// inside with the margin.
    Tips,
    /// A planar face inside the hull: laid with it down, the part rests on other points. `like`
    /// is the hull face (by index into [`LayFaces::faces`]) along the same normal, whose fit is
    /// then the part's; `None` when the hull has no facet that way (it rests on an edge or a
    /// corner and tips).
    Inside { like: Option<usize> },
}

impl Fit {
    /// Whether the face is a recommended one.
    pub fn recommended(&self) -> bool {
        matches!(self, Fit::Rests { .. })
    }
}

/// A face the part can be laid down on.
#[derive(Debug, Clone, PartialEq)]
pub struct LayFace {
    /// Unit outward normal.
    pub normal: Vec3,
    /// Its plane: `normal · p = offset`.
    pub offset: f64,
    /// The face as triangles, wound counter-clockwise seen from outside: a hull facet's outline
    /// as a fan, a planar face's own triangles.
    pub triangles: Vec<[Vec3; 3]>,
    /// A hull facet's convex outline (counter-clockwise seen from outside); empty for a face
    /// inside the hull.
    pub outline: Vec<Vec3>,
    /// mm².
    pub area: f64,
    /// The area centroid.
    pub centroid: Vec3,
    pub fit: Fit,
}

/// The faces a part can be laid down on ([`lay_faces`]).
#[derive(Debug, Clone, PartialEq)]
pub struct LayFaces {
    pub centre: MassCentre,
    /// The margin applied to the resting test, mm.
    pub margin: f64,
    /// See the module docs for the order.
    pub faces: Vec<LayFace>,
}

/// A planar region of the mesh's triangles.
#[derive(Debug, Clone)]
struct Region {
    normal: Vec3,
    centroid: Vec3,
    area: f64,
    triangles: Vec<[Vec3; 3]>,
    curved: bool,
}

/// Every face `mesh` can be laid down on, with its fit (see the module docs).
pub fn lay_faces(mesh: &crate::Mesh, opts: &RestOptions) -> Result<LayFaces, HullError> {
    let limit = opts.max_points.saturating_mul(2);
    if mesh.triangles().len() > limit {
        return Err(HullError::TooManyPoints {
            limit: opts.max_points,
        });
    }
    let (hull, centre, margin) = rest_frame(mesh, opts)?;
    let c = centre.point();
    let regions = regions(mesh);
    let merge = if opts.merge_angle_deg.is_finite() {
        opts.merge_angle_deg.clamp(0.0, 90.0)
    } else {
        0.0
    };
    let cos_merge = m::cos(m::deg_to_rad(merge.max(FACE_ANGLE_DEG)));
    let tol = 8.0 * hull.eps;
    // Whether a region lies in the plane `n · p = offset`.
    let in_plane = |r: &Region, n: Vec3, offset: f64| {
        r.normal.dot(n) >= cos_merge && (n.dot(r.centroid) - offset).abs() <= tol
    };
    let mut hull_faces: Vec<LayFace> = Vec::new();
    for facet in merge_facets(&hull, opts.merge_angle_deg) {
        let mut curved_area = 0.0;
        let mut flat = false;
        for r in regions
            .iter()
            .filter(|r| in_plane(r, facet.normal, facet.offset))
        {
            if r.curved {
                curved_area += r.area;
            } else {
                flat = true;
            }
        }
        // On a curved face: never offered.
        if !flat && curved_area > 0.0 && 2.0 * curved_area >= facet.area {
            continue;
        }
        let fit = match clearance(&facet, c, hull.eps) {
            Some(clearance) if clearance >= margin => Fit::Rests { clearance },
            _ => Fit::Tips,
        };
        hull_faces.push(hull_face(facet, fit));
    }
    let rank = |f: &Fit| if f.recommended() { 0 } else { 1 };
    hull_faces.sort_by(|a, b| {
        rank(&a.fit)
            .cmp(&rank(&b.fit))
            .then(b.area.total_cmp(&a.area))
            .then(cmp_vec(&a.normal, &b.normal))
    });
    let mut inside: Vec<LayFace> = regions
        .into_iter()
        .filter(|r| !r.curved)
        .filter(|r| !hull_faces.iter().any(|f| in_plane(r, f.normal, f.offset)))
        .map(|r| {
            let like = hull_faces
                .iter()
                .position(|f| f.normal.dot(r.normal) >= cos_merge);
            LayFace {
                normal: r.normal,
                offset: r.normal.dot(r.centroid),
                triangles: r.triangles,
                outline: Vec::new(),
                area: r.area,
                centroid: r.centroid,
                fit: Fit::Inside { like },
            }
        })
        .collect();
    inside.sort_by(|a, b| {
        b.area
            .total_cmp(&a.area)
            .then(cmp_vec(&a.normal, &b.normal))
    });
    hull_faces.extend(inside);
    Ok(LayFaces {
        centre,
        margin,
        faces: hull_faces,
    })
}

/// A hull facet as a face: its outline as a fan of triangles.
fn hull_face(facet: HullFacet, fit: Fit) -> LayFace {
    let triangles = match facet.outline.split_first() {
        Some((first, rest)) => rest
            .windows(2)
            .filter_map(|w| Some([*first, *w.first()?, *w.get(1)?]))
            .collect(),
        None => Vec::new(),
    };
    LayFace {
        normal: facet.normal,
        offset: facet.offset,
        triangles,
        outline: facet.outline,
        area: facet.area,
        centroid: facet.centroid,
        fit,
    }
}

/// A coordinate's bits, with −0 as 0, for welding corners by exact coordinates.
fn key(p: Vec3) -> [u64; 3] {
    [p.x, p.y, p.z].map(|x| if x == 0.0 { 0u64 } else { x.to_bits() })
}

/// The mesh's planar regions (see the module docs), each marked curved or not.
fn regions(mesh: &crate::Mesh) -> Vec<Region> {
    // Corners welded by exact coordinates, so that triangles of an unwelded mesh (an STL's)
    // still share their edges.
    let mut ids: BTreeMap<[u64; 3], u32> = BTreeMap::new();
    let mut tris: Vec<([u32; 3], [Vec3; 3], Vec3, f64)> = Vec::new();
    for t in mesh.iter_triangles() {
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
        tris.push((c, t, n, cross.length() / 2.0));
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
    let mut regions: Vec<Region> = Vec::new();
    for &seed in &order {
        if region_of.get(seed).is_none_or(|r| r.is_some()) {
            continue;
        }
        let Some(&(_, _, seed_n, _)) = tris.get(seed) else {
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
            let Some((c, t, n, a)) = tris.get(i) else {
                continue;
            };
            sum_n = sum_n + *n * *a;
            moment = moment + (t[0] + t[1] + t[2]) * (*a / 3.0);
            area += *a;
            members.push(*t);
            for (p, q) in [(c[0], c[1]), (c[1], c[2]), (c[2], c[0])] {
                for &j in edges.get(&(p.min(q), p.max(q))).into_iter().flatten() {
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
        regions.push(Region {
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
    for list in edges.values() {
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
    regions
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Mesh;

    fn v(x: f64, y: f64, z: f64) -> Vec3 {
        Vec3::new(x, y, z)
    }

    /// A closed prism: the counter-clockwise polygon `poly` (seen from +Z) from z = `z0` to `z1`,
    /// each cap a fan from its first corner (the polygon must be star-shaped from it).
    fn prism(poly: &[[f64; 2]], z0: f64, z1: f64) -> (Vec<Vec3>, Vec<[u32; 3]>) {
        let n = poly.len() as u32;
        let mut vs: Vec<Vec3> = poly.iter().map(|p| v(p[0], p[1], z0)).collect();
        vs.extend(poly.iter().map(|p| v(p[0], p[1], z1)));
        let mut ts = Vec::new();
        for i in 0..n {
            let j = (i + 1) % n;
            ts.push([i, j, n + j]);
            ts.push([i, n + j, n + i]);
        }
        for k in 1..n - 1 {
            ts.push([0, k + 1, k]);
            ts.push([n, n + k, n + k + 1]);
        }
        (vs, ts)
    }

    fn mesh(poly: &[[f64; 2]], h: f64) -> Mesh {
        let (vs, ts) = prism(poly, 0.0, h);
        Mesh::new(vs, ts).unwrap()
    }

    fn faces(m: &Mesh) -> LayFaces {
        lay_faces(m, &RestOptions::default()).unwrap()
    }

    fn count(f: &LayFaces, pick: impl Fn(&Fit) -> bool) -> usize {
        f.faces.iter().filter(|x| pick(&x.fit)).count()
    }

    fn rests(f: &Fit) -> bool {
        f.recommended()
    }

    fn tips(f: &Fit) -> bool {
        matches!(f, Fit::Tips)
    }

    fn inside(f: &Fit) -> bool {
        matches!(f, Fit::Inside { .. })
    }

    fn has(f: &LayFaces, n: Vec3, pick: impl Fn(&Fit) -> bool) -> bool {
        f.faces
            .iter()
            .any(|x| pick(&x.fit) && x.normal.dot(n) > 1.0 - 1e-9)
    }

    /// A cube: its six faces, each a hull facet it rests on, recommended; nothing else.
    #[test]
    fn a_cube_offers_its_six_faces_all_recommended() {
        let f = faces(&mesh(
            &[[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0]],
            10.0,
        ));
        assert_eq!(f.faces.len(), 6);
        assert_eq!(count(&f, rests), 6);
        for face in &f.faces {
            assert!((face.area - 100.0).abs() < 1e-9, "{face:?}");
            assert_eq!(face.triangles.len(), 2);
        }
    }

    /// A 64-sided cylinder: its two ends, recommended; its 64 flats are a curved face, never
    /// offered, though each is a facet of its hull. An 8-sided prism's flats are faces: offered,
    /// and it rests on them too.
    #[test]
    fn a_cylinder_offers_its_ends_and_never_its_curved_side() {
        let ring = |n: usize| -> Vec<[f64; 2]> {
            (0..n)
                .map(|k| {
                    let a = 2.0 * m::PI * k as f64 / n as f64;
                    [10.0 * m::cos(a), 10.0 * m::sin(a)]
                })
                .collect()
        };
        let f = faces(&mesh(&ring(64), 20.0));
        assert_eq!(
            f.faces.len(),
            2,
            "{:?}",
            f.faces.iter().map(|x| x.normal).collect::<Vec<_>>()
        );
        assert_eq!(count(&f, rests), 2);
        assert!(has(&f, v(0.0, 0.0, 1.0), rests) && has(&f, v(0.0, 0.0, -1.0), rests));
        let f = faces(&mesh(&ring(8), 20.0));
        assert_eq!(f.faces.len(), 10);
        assert_eq!(count(&f, rests), 10);
    }

    /// A wedge (a right triangle 30 × 10 in XZ, 20 deep in Y): its five faces, all on the hull,
    /// the slope among them; nothing inside.
    #[test]
    fn a_wedge_offers_its_five_faces() {
        // The section in XZ, extruded along Y: built as a prism in XY and turned.
        let (vs, ts) = prism(&[[0.0, 0.0], [30.0, 0.0], [0.0, 10.0]], 0.0, 20.0);
        let vs = vs.into_iter().map(|p| v(p.x, p.z, p.y)).collect();
        // Turning (x, y, z) to (x, z, y) mirrors: wind the triangles the other way.
        let ts = ts.into_iter().map(|[a, b, c]| [a, c, b]).collect();
        let f = faces(&Mesh::new(vs, ts).unwrap());
        assert_eq!(f.faces.len(), 5);
        assert_eq!(count(&f, inside), 0);
        // The slope (normal (1, 0, 3) / √10) is a face of it.
        let slope = v(1.0, 0.0, 3.0) * (1.0 / 10f64.sqrt());
        assert!(f.faces.iter().any(|x| x.normal.dot(slope) > 1.0 - 1e-9));
        assert!(has(&f, v(0.0, 0.0, -1.0), rests));
    }

    /// An L (a 40 × 10 leg and a 10 × 30 leg, 10 high): the hull's facet across the notch,
    /// recommended; the short leg's end, a hull facet the centre falls far beside, offered as
    /// one it tips over from; the notch's two faces inside the hull, offered as such, each like
    /// the hull facet along its normal.
    #[test]
    fn an_l_offers_its_hull_its_notch_and_the_end_it_tips_from() {
        // From (0, 30), which every corner can be seen from (the caps are fans from it).
        let l = [
            [0.0, 30.0],
            [0.0, 0.0],
            [10.0, 0.0],
            [10.0, 20.0],
            [40.0, 20.0],
            [40.0, 30.0],
        ];
        let f = faces(&mesh(&l, 10.0));
        // Hull: top, bottom, the long sides (−X, +Y), the bridge, the two ends (−Y of the short
        // leg, +X of the long one). Inside: the notch's faces (+X at x = 10, −Y at y = 20).
        assert_eq!(
            f.faces.len(),
            9,
            "{:?}",
            f.faces
                .iter()
                .map(|x| (x.normal, x.fit))
                .collect::<Vec<_>>()
        );
        assert_eq!(count(&f, inside), 2);
        // From (10, 0) to (40, 20): outward (2, −3) / √13.
        let bridge = v(2.0, -3.0, 0.0) * (1.0 / 13f64.sqrt());
        assert!(
            f.faces
                .iter()
                .any(|x| x.fit.recommended() && x.normal.dot(bridge) > 1.0 - 1e-9)
        );
        // Both ends: the centre falls far beside each.
        assert!(has(&f, v(0.0, -1.0, 0.0), tips) && has(&f, v(1.0, 0.0, 0.0), tips));
        assert_eq!(count(&f, tips), 2);
        for face in f.faces.iter().filter(|x| inside(&x.fit)) {
            let Fit::Inside { like: Some(k) } = face.fit else {
                panic!("{face:?}");
            };
            assert!(f.faces[k].normal.dot(face.normal) > 1.0 - 1e-9);
            assert!(face.outline.is_empty() && !face.triangles.is_empty());
        }
        // The recommended come first, then the other hull facets, then the faces inside.
        let ranks: Vec<u8> = f
            .faces
            .iter()
            .map(|x| match x.fit {
                Fit::Rests { .. } => 0,
                Fit::Tips => 1,
                Fit::Inside { .. } => 2,
            })
            .collect();
        assert!(ranks.windows(2).all(|w| w[0] <= w[1]), "{ranks:?}");
    }

    /// A block with a pocket: the six outer faces (the top a hull facet across the pocket's
    /// mouth), recommended; the pocket's floor and four walls, inside the hull, each like the
    /// outer face along its normal.
    #[test]
    fn a_pocket_offers_its_floor_and_walls_inside_the_hull() {
        // A 30 × 30 × 10 block, a 10 × 10 pocket 5 deep in the middle of its top: the block as
        // the outer prism without its top, the pocket as a ring of walls and a floor.
        let o = [[0.0, 0.0], [30.0, 0.0], [30.0, 30.0], [0.0, 30.0]];
        let i = [[10.0, 10.0], [20.0, 10.0], [20.0, 20.0], [10.0, 20.0]];
        let mut vs: Vec<Vec3> = Vec::new();
        let mut ts: Vec<[u32; 3]> = Vec::new();
        let at = |p: Vec3, vs: &mut Vec<Vec3>| {
            vs.push(p);
            (vs.len() - 1) as u32
        };
        let ob: Vec<u32> = o.iter().map(|p| at(v(p[0], p[1], 0.0), &mut vs)).collect();
        let ot: Vec<u32> = o.iter().map(|p| at(v(p[0], p[1], 10.0), &mut vs)).collect();
        let it: Vec<u32> = i.iter().map(|p| at(v(p[0], p[1], 10.0), &mut vs)).collect();
        let ib: Vec<u32> = i.iter().map(|p| at(v(p[0], p[1], 5.0), &mut vs)).collect();
        for k in 0..4 {
            let j = (k + 1) % 4;
            // Outer walls, outward.
            ts.push([ob[k], ob[j], ot[j]]);
            ts.push([ob[k], ot[j], ot[k]]);
            // Pocket walls, facing into the pocket.
            ts.push([ib[k], it[j], ib[j]]);
            ts.push([ib[k], it[k], it[j]]);
            // The top's ring between the outer and inner squares.
            ts.push([ot[k], ot[j], it[j]]);
            ts.push([ot[k], it[j], it[k]]);
        }
        // Bottom (down) and pocket floor (up).
        ts.push([ob[0], ob[2], ob[1]]);
        ts.push([ob[0], ob[3], ob[2]]);
        ts.push([ib[0], ib[1], ib[2]]);
        ts.push([ib[0], ib[2], ib[3]]);
        let f = faces(&Mesh::new(vs, ts).unwrap());
        assert_eq!(
            count(&f, rests),
            6,
            "{:?}",
            f.faces
                .iter()
                .map(|x| (x.normal, x.fit))
                .collect::<Vec<_>>()
        );
        assert_eq!(count(&f, inside), 5);
        assert_eq!(f.faces.len(), 11);
        let floor = f
            .faces
            .iter()
            .find(|x| inside(&x.fit) && x.normal.z > 0.5)
            .unwrap();
        assert!((floor.area - 100.0).abs() < 1e-9 && (floor.offset - 5.0).abs() < 1e-9);
        let Fit::Inside { like: Some(k) } = floor.fit else {
            panic!()
        };
        assert!(f.faces[k].normal.z > 1.0 - 1e-9 && f.faces[k].fit.recommended());
    }

    /// A pocket floor running into a fillet stays a face; the fillet's flats are not.
    #[test]
    fn a_floor_beside_a_fillet_is_a_face() {
        // A profile in XZ, extruded 20 along Y: a floor 0 ≤ x ≤ 20 at z = 0, then a quarter
        // round of radius 5 in 8 flats up to a wall at x = 25 rising to z = 10, the top back
        // to x = 0. Built in XY and turned as the wedge is.
        let mut prof = vec![[0.0, 0.0], [20.0, 0.0]];
        for k in 1..=8 {
            let a = m::PI / 2.0 * (k as f64 / 8.0);
            prof.push([20.0 + 5.0 * m::sin(a), 5.0 - 5.0 * m::cos(a)]);
        }
        prof.extend([[25.0, 10.0], [0.0, 10.0]]);
        let (vs, ts) = prism(&prof, 0.0, 20.0);
        let vs = vs.into_iter().map(|p| v(p.x, p.z, p.y)).collect();
        let ts = ts.into_iter().map(|[a, b, c]| [a, c, b]).collect();
        let f = faces(&Mesh::new(vs, ts).unwrap());
        // The floor (−Z out of the material here: the part's bottom) is offered and rests.
        assert!(has(&f, v(0.0, 0.0, -1.0), rests));
        // No fillet flat: every offered normal is an axis or the bridge across the round.
        for face in &f.faces {
            let n = face.normal;
            let axis = [n.x, n.y, n.z].iter().filter(|c| c.abs() > 1e-9).count() == 1;
            assert!(axis || !face.outline.is_empty(), "{face:?}");
        }
    }

    /// Hostile options and meshes give errors, never a panic.
    #[test]
    fn hostile_input_is_an_error() {
        let cube = mesh(&[[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]], 1.0);
        let few = RestOptions {
            max_points: 2,
            ..RestOptions::default()
        };
        assert_eq!(
            lay_faces(&cube, &few),
            Err(HullError::TooManyPoints { limit: 2 })
        );
        let odd = RestOptions {
            merge_angle_deg: f64::NAN,
            margin: f64::INFINITY,
            ..RestOptions::default()
        };
        let f = lay_faces(&cube, &odd).unwrap();
        assert_eq!(f.faces.len(), 6);
        let flat = Mesh::new(
            vec![v(0.0, 0.0, 0.0), v(1.0, 0.0, 0.0), v(0.0, 1.0, 0.0)],
            vec![[0, 1, 2]],
        )
        .unwrap();
        assert_eq!(
            lay_faces(&flat, &RestOptions::default()),
            Err(HullError::Flat)
        );
    }
}
