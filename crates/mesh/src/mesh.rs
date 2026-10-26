use pathcraft_geom::Aabb3;
use pathcraft_geom::Vec3;
use std::fmt;

/// An indexed triangle mesh in millimetres. Every index is valid and every vertex finite;
/// the constructor checks both, so the accessors never fail.
#[derive(Debug, Clone, PartialEq)]
pub struct Mesh {
    vertices: Vec<Vec3>,
    triangles: Vec<[u32; 3]>,
    bbox: Aabb3,
}

#[derive(Debug, Clone, PartialEq)]
pub enum MeshError {
    Empty,
    NonFiniteVertex { index: usize },
    IndexOutOfRange { triangle: usize, index: u32 },
    TooManyVertices,
}

impl fmt::Display for MeshError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            MeshError::Empty => write!(f, "the mesh has no triangles"),
            MeshError::NonFiniteVertex { index } => {
                write!(f, "vertex {index} has a NaN or infinite coordinate")
            }
            MeshError::IndexOutOfRange { triangle, index } => {
                write!(
                    f,
                    "triangle {triangle} refers to vertex {index}, which does not exist"
                )
            }
            MeshError::TooManyVertices => write!(f, "more than 2^32 - 1 vertices"),
        }
    }
}

impl std::error::Error for MeshError {}

impl Mesh {
    pub fn new(vertices: Vec<Vec3>, triangles: Vec<[u32; 3]>) -> Result<Self, MeshError> {
        if triangles.is_empty() {
            return Err(MeshError::Empty);
        }
        if u32::try_from(vertices.len()).is_err() {
            return Err(MeshError::TooManyVertices);
        }
        if let Some(index) = vertices.iter().position(|v| !v.is_finite()) {
            return Err(MeshError::NonFiniteVertex { index });
        }
        for (t, tri) in triangles.iter().enumerate() {
            if let Some(&index) = tri.iter().find(|&&i| i as usize >= vertices.len()) {
                return Err(MeshError::IndexOutOfRange { triangle: t, index });
            }
        }
        // Only vertices that triangles use count towards the box.
        let used = triangles
            .iter()
            .flatten()
            .filter_map(|&i| vertices.get(i as usize).copied());
        let bbox = Aabb3::from_points(used).ok_or(MeshError::Empty)?;
        Ok(Mesh {
            vertices,
            triangles,
            bbox,
        })
    }

    pub fn vertices(&self) -> &[Vec3] {
        &self.vertices
    }

    pub fn triangles(&self) -> &[[u32; 3]] {
        &self.triangles
    }

    pub fn triangle_count(&self) -> usize {
        self.triangles.len()
    }

    /// The corners of triangle `i`, or `None` if there is no such triangle.
    pub fn triangle(&self, i: usize) -> Option<[Vec3; 3]> {
        let t = self.triangles.get(i)?;
        Some([
            *self.vertices.get(t[0] as usize)?,
            *self.vertices.get(t[1] as usize)?,
            *self.vertices.get(t[2] as usize)?,
        ])
    }

    /// Every triangle's corners, in file order.
    pub fn iter_triangles(&self) -> impl Iterator<Item = [Vec3; 3]> + '_ {
        (0..self.triangles.len()).filter_map(|i| self.triangle(i))
    }

    pub fn bbox(&self) -> Aabb3 {
        self.bbox
    }

    /// Triangles with (numerically) zero area: repeated corners or collinear corners.
    pub fn degenerate_count(&self) -> usize {
        self.iter_triangles()
            .filter(|[a, b, c]| (*b - *a).cross(*c - *a) == Vec3::ZERO)
            .count()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(x: f64, y: f64, z: f64) -> Vec3 {
        Vec3::new(x, y, z)
    }

    #[test]
    fn valid_mesh() {
        let m = Mesh::new(
            vec![
                v(0.0, 0.0, 0.0),
                v(1.0, 0.0, 0.0),
                v(0.0, 2.0, 0.0),
                v(9.0, 9.0, 9.0),
            ],
            vec![[0, 1, 2]],
        )
        .unwrap();
        assert_eq!(
            m.triangle(0),
            Some([v(0.0, 0.0, 0.0), v(1.0, 0.0, 0.0), v(0.0, 2.0, 0.0)])
        );
        assert_eq!(m.triangle(1), None);
        // The unused vertex does not widen the box.
        assert_eq!(m.bbox().max, v(1.0, 2.0, 0.0));
        assert_eq!(m.degenerate_count(), 0);
    }

    #[test]
    fn rejects_bad_meshes() {
        assert_eq!(Mesh::new(vec![], vec![]), Err(MeshError::Empty));
        assert_eq!(
            Mesh::new(vec![v(0.0, 0.0, 0.0)], vec![[0, 0, 1]]),
            Err(MeshError::IndexOutOfRange {
                triangle: 0,
                index: 1
            })
        );
        assert_eq!(
            Mesh::new(vec![v(0.0, f64::NAN, 0.0)], vec![[0, 0, 0]]),
            Err(MeshError::NonFiniteVertex { index: 0 })
        );
    }

    #[test]
    fn counts_degenerate_triangles() {
        let m = Mesh::new(
            vec![
                v(0.0, 0.0, 0.0),
                v(1.0, 0.0, 0.0),
                v(2.0, 0.0, 0.0),
                v(0.0, 1.0, 0.0),
            ],
            vec![[0, 1, 2], [0, 0, 3], [0, 1, 3]],
        )
        .unwrap();
        assert_eq!(m.degenerate_count(), 2);
    }
}
