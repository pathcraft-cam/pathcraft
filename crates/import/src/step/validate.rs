//! The checks on the tessellation (see the module documentation of `step`): every declared face
//! meshed, every shell closed, manifold, consistently oriented and enclosing a positive volume,
//! and the mesh's bounding box against the B-rep's.

use super::Limits;
use super::StepError;
use super::TOLERANCE_MM;
use super::model;
use super::model::Index;
use super::model::Part;
use super::tessellate::SolidMesh;
use pathcraft_geom::Aabb3;
use pathcraft_geom::Vec3;
use pathcraft_mesh::Mesh;
use std::collections::BTreeMap;

/// Vertices closer than this (mm) are one vertex: copies of a point that are a few ulps apart
/// are merged, and a real gap of this size is far below anything a cutter resolves.
pub(super) const WELD_MM: f64 = 1e-6;

/// Merges vertices within [`WELD_MM`], in first-appearance order: a vertex becomes the earliest
/// earlier vertex within the distance, if any (a uniform grid of cell [`WELD_MM`], searched in
/// the 27 cells around it).
struct Weld {
    cells: BTreeMap<[i64; 3], Vec<u32>>,
}

impl Weld {
    fn new() -> Self {
        Weld {
            cells: BTreeMap::new(),
        }
    }

    fn cell(p: Vec3) -> Option<[i64; 3]> {
        let c = |x: f64| {
            let q = (x / WELD_MM).floor();
            // |x| below 9e9 mm keeps the cell index well inside i64.
            (q.abs() < 9e15).then_some(q as i64)
        };
        Some([c(p.x)?, c(p.y)?, c(p.z)?])
    }

    /// The index of `p` (mm) among `vertices`, adding it when it is new.
    fn insert(&mut self, vertices: &mut Vec<Vec3>, p: Vec3) -> Result<u32, StepError> {
        let cell = Weld::cell(p).ok_or(StepError::Malformed {
            id: None,
            message: "the tessellation has a coordinate beyond 9e9 mm".into(),
        })?;
        let mut best: Option<u32> = None;
        for dx in -1..=1 {
            for dy in -1..=1 {
                for dz in -1..=1 {
                    let key = [cell[0] + dx, cell[1] + dy, cell[2] + dz];
                    for &i in self.cells.get(&key).into_iter().flatten() {
                        let near = vertices.get(i as usize).is_some_and(|&q| {
                            let d = q - p;
                            d.dot(d) <= WELD_MM * WELD_MM
                        });
                        if near && best.is_none_or(|b| i < b) {
                            best = Some(i);
                        }
                    }
                }
            }
        }
        if let Some(i) = best {
            return Ok(i);
        }
        let i = u32::try_from(vertices.len()).map_err(|_| StepError::TooLarge {
            what: "vertices",
            limit: u32::MAX as usize,
        })?;
        vertices.push(p);
        self.cells.entry(cell).or_default().push(i);
        Ok(i)
    }
}

/// Checks the face counts, merges each shell's vertices ([`Weld`]), checks that every shell is
/// closed and outward, and returns the mesh in millimetres (`scale`: mm per file unit) with
/// the number of its triangles each face gave, in the faces' order (solids in entity order,
/// faces in shell order): the faces' triangles follow each other in the mesh in that order.
pub(super) fn build(
    part: &Part,
    solids: &[SolidMesh],
    scale: f64,
    limits: &Limits,
    cancel: &pathcraft_geom::Cancel,
) -> Result<(Mesh, Vec<usize>, Vec<super::StepEdge>), StepError> {
    let stop = || cancel.check().map_err(|_| StepError::Cancelled);
    check_faces(part, solids)?;
    let mut vertices: Vec<Vec3> = Vec::new();
    let mut triangles: Vec<[u32; 3]> = Vec::new();
    let mut face_triangles: Vec<usize> = Vec::with_capacity(part.face_count());
    let mut edges: Vec<super::StepEdge> = Vec::new();
    for (solid, meshed) in part.solids.iter().zip(solids) {
        let first_vertex = vertices.len();
        let first_triangle = triangles.len();
        let mut weld = Weld::new();
        for face in meshed.faces.iter().flatten() {
            stop()?;
            let face_first = triangles.len();
            let mut local = Vec::with_capacity(face.positions.len());
            for p in &face.positions {
                let v = Vec3::new(p[0], p[1], p[2]) * scale;
                if !v.is_finite() {
                    return Err(StepError::Malformed {
                        id: Some(solid.id),
                        message: "the tessellation has a NaN or infinite coordinate".into(),
                    });
                }
                local.push(weld.insert(&mut vertices, v)?);
            }
            for t in &face.triangles {
                let (Some(&a), Some(&b), Some(&c)) =
                    (local.get(t[0]), local.get(t[1]), local.get(t[2]))
                else {
                    return Err(StepError::Malformed {
                        id: Some(solid.id),
                        message: "the tessellation refers to a vertex that does not exist".into(),
                    });
                };
                // A triangle with two equal corners covers nothing; its edges cancel out.
                if a == b || b == c || c == a {
                    continue;
                }
                if triangles.len() >= limits.max_triangles {
                    return Err(StepError::TooLarge {
                        what: "triangles",
                        limit: limits.max_triangles,
                    });
                }
                triangles.push([a, b, c]);
            }
            face_triangles.push(triangles.len().saturating_sub(face_first));
        }
        // The solid's edges: their samples are points of its faces, which the weld knows (a
        // sample no face used would add a vertex no triangle uses, which `check_closed` does
        // not see; it is kept, harmless, and the edge still names it).
        let face_offset = face_triangles
            .len()
            .saturating_sub(meshed.faces.iter().flatten().count());
        for e in &meshed.edges {
            stop()?;
            let mut chain: Vec<u32> = Vec::with_capacity(e.points.len());
            for p in &e.points {
                let v = Vec3::new(p[0], p[1], p[2]) * scale;
                let i = weld.insert(&mut vertices, v)?;
                if chain.last() != Some(&i) {
                    chain.push(i);
                }
            }
            let mut faces: Vec<usize> = e
                .faces
                .iter()
                .map(|&f| face_offset.saturating_add(f))
                .collect();
            faces.sort_unstable();
            faces.dedup();
            edges.push(super::StepEdge {
                vertices: chain,
                faces,
            });
        }
        let origin = vertices.get(first_vertex).copied();
        let shell_triangles = triangles.get(first_triangle..).unwrap_or_default();
        stop()?;
        check_closed(solid.shell, &vertices, shell_triangles)?;
        stop()?;
        if signed_volume(&vertices, shell_triangles, origin) <= 0.0 {
            return Err(StepError::Inverted { shell: solid.shell });
        }
    }
    stop()?;
    let mesh = Mesh::new(vertices, triangles).map_err(|e| StepError::Malformed {
        id: None,
        message: format!("the tessellation is not a valid mesh: {e}"),
    })?;
    Ok((mesh, face_triangles, edges))
}

/// Every declared face was meshed with at least one triangle.
fn check_faces(part: &Part, solids: &[SolidMesh]) -> Result<(), StepError> {
    let declared = part.face_count();
    let meshed = solids
        .iter()
        .flat_map(|s| &s.faces)
        .filter(|f| f.as_ref().is_some_and(|f| !f.triangles.is_empty()))
        .count();
    if solids.len() != part.solids.len() {
        return Err(StepError::FacesMissing {
            declared,
            meshed,
            first: None,
        });
    }
    for (solid, m) in part.solids.iter().zip(solids) {
        if m.faces.len() != solid.faces.len() {
            return Err(StepError::FacesMissing {
                declared,
                meshed,
                first: None,
            });
        }
        // The faces keep the shell's order, so the first unmeshed one is known.
        let missing = m
            .faces
            .iter()
            .position(|f| f.as_ref().is_none_or(|f| f.triangles.is_empty()));
        if let Some(i) = missing {
            return Err(StepError::FacesMissing {
                declared,
                meshed,
                first: solid.faces.get(i).copied(),
            });
        }
    }
    Ok(())
}

/// Every edge of the shell is used exactly twice, once in each direction (closed, edge-manifold
/// and consistently oriented).
pub(super) fn check_closed(
    shell: u64,
    vertices: &[Vec3],
    triangles: &[[u32; 3]],
) -> Result<(), StepError> {
    // Undirected edge -> (uses from low to high index, uses from high to low).
    let mut edges: BTreeMap<(u32, u32), (u32, u32)> = BTreeMap::new();
    for t in triangles {
        for (a, b) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
            let e = edges.entry((a.min(b), a.max(b))).or_insert((0, 0));
            if a < b {
                e.0 = e.0.saturating_add(1);
            } else {
                e.1 = e.1.saturating_add(1);
            }
        }
    }
    let mut bad = edges.iter().filter(|(_, c)| **c != (1, 1));
    let Some((&(a, b), &(up, down))) = bad.next() else {
        return Ok(());
    };
    let problem = match up + down {
        1 => "an edge with a triangle on one side only (a hole)",
        2 => "two triangles that disagree in orientation",
        _ => "an edge shared by more than two triangles",
    };
    let at = match (vertices.get(a as usize), vertices.get(b as usize)) {
        (Some(&p), Some(&q)) => (p + q) * 0.5,
        _ => Vec3::ZERO,
    };
    Err(StepError::NotClosed {
        shell,
        at,
        problem,
        edges: 1 + bad.count(),
    })
}

/// Six times the signed volume enclosed by the triangles, about `origin` (near the shell, for
/// accuracy); positive when they face outwards.
fn signed_volume(vertices: &[Vec3], triangles: &[[u32; 3]], origin: Option<Vec3>) -> f64 {
    let o = origin.unwrap_or(Vec3::ZERO);
    triangles
        .iter()
        .filter_map(|t| {
            let a = *vertices.get(t[0] as usize)? - o;
            let b = *vertices.get(t[1] as usize)? - o;
            let c = *vertices.get(t[2] as usize)? - o;
            Some(a.dot(b.cross(c)))
        })
        .sum()
}

/// The mesh holds every B-rep vertex, and lies within the B-rep's upper bound, both within
/// [`TOLERANCE_MM`] (plus rounding relative to the part's size).
pub(super) fn bounding_boxes(
    index: &Index<'_>,
    part: &Part,
    mesh: &Mesh,
    scale: f64,
) -> Result<(), StepError> {
    let b = model::bounds(index, part)?;
    let mm = |b: Aabb3| Aabb3 {
        min: b.min * scale,
        max: b.max * scale,
    };
    let (vertices, upper) = (mm(b.vertices), mm(b.upper));
    let m = mesh.bbox();
    let size = m.size();
    let tol = TOLERANCE_MM + 1e-9 * size.dot(size).sqrt();
    let within = |inner: Aabb3, outer: Aabb3| {
        let lo = outer.min - inner.min;
        let hi = inner.max - outer.max;
        lo.x <= tol && lo.y <= tol && lo.z <= tol && hi.x <= tol && hi.y <= tol && hi.z <= tol
    };
    if !within(vertices, m) {
        return Err(StepError::BoundingBox {
            message: format!(
                "the B-rep's vertices span {} to {} mm, the mesh only {} to {} mm",
                vertices.min, vertices.max, m.min, m.max
            ),
        });
    }
    if !within(m, upper) {
        return Err(StepError::BoundingBox {
            message: format!(
                "the mesh spans {} to {} mm, beyond the B-rep's bound {} to {} mm",
                m.min, m.max, upper.min, upper.max
            ),
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cube() -> (Vec<Vec3>, Vec<[u32; 3]>) {
        let v = (0..8)
            .map(|i| {
                Vec3::new(
                    f64::from(i & 1),
                    f64::from((i >> 1) & 1),
                    f64::from((i >> 2) & 1),
                )
            })
            .collect();
        let t = vec![
            [0, 2, 1],
            [1, 2, 3],
            [4, 5, 6],
            [5, 7, 6],
            [0, 1, 4],
            [1, 5, 4],
            [2, 6, 3],
            [3, 6, 7],
            [0, 4, 2],
            [2, 4, 6],
            [1, 3, 5],
            [3, 7, 5],
        ];
        (v, t)
    }

    #[test]
    fn a_closed_cube_passes_and_encloses_its_volume() {
        let (v, t) = cube();
        assert_eq!(check_closed(1, &v, &t), Ok(()));
        assert_eq!(signed_volume(&v, &t, v.first().copied()), 6.0);
    }

    #[test]
    fn a_missing_triangle_is_a_hole() {
        let (v, mut t) = cube();
        t.pop();
        let e = check_closed(7, &v, &t).unwrap_err();
        assert!(e.to_string().contains("#7"), "{e}");
        assert!(e.to_string().contains("a hole"), "{e}");
        assert!(e.to_string().contains("STL or 3MF"), "{e}");
    }

    #[test]
    fn a_flipped_triangle_is_found() {
        let (v, mut t) = cube();
        t[0] = [0, 1, 2];
        let e = check_closed(1, &v, &t).unwrap_err();
        assert!(e.to_string().contains("disagree in orientation"), "{e}");
    }

    #[test]
    fn a_doubled_triangle_is_non_manifold() {
        let (v, mut t) = cube();
        t.push([0, 2, 1]);
        t.push([0, 1, 2]);
        let e = check_closed(1, &v, &t).unwrap_err();
        assert!(e.to_string().contains("more than two"), "{e}");
    }

    #[test]
    fn an_inside_out_cube_has_negative_volume() {
        let (v, t) = cube();
        let t: Vec<[u32; 3]> = t.iter().map(|&[a, b, c]| [a, c, b]).collect();
        assert_eq!(check_closed(1, &v, &t), Ok(()));
        assert!(signed_volume(&v, &t, v.first().copied()) < 0.0);
    }
}
