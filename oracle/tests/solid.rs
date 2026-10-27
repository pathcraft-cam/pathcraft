//! The bounding-volume hierarchy against brute force: the distance query that the exact part
//! check and the heightmap's gouge re-check (#13) rely on must find the nearest triangle, so a
//! wrong pruning step cannot hide behind the closest-point routine.

mod common;
use common::*;
use pathcraft_geom::Vec3;
use pathcraft_geom::m;
use pathcraft_mesh::Mesh;
use pathcraft_oracle::solid::Bvh;
use pathcraft_oracle::solid::closest_on_triangle;

/// A bumpy 40 × 40 cell surface over 0..80 × 0..60: 3200 small triangles of many slopes.
fn bumpy() -> Mesh {
    let n = 40;
    let mut verts = Vec::new();
    for j in 0..=n {
        for i in 0..=n {
            let (x, y) = (80.0 * i as f64 / n as f64, 60.0 * j as f64 / n as f64);
            verts.push(v(x, y, 3.0 * m::sin(x / 7.0) * m::cos(y / 5.0) - 4.0));
        }
    }
    let id = |i: usize, j: usize| (j * (n + 1) + i) as u32;
    let mut tris = Vec::new();
    for j in 0..n {
        for i in 0..n {
            tris.push([id(i, j), id(i + 1, j), id(i + 1, j + 1)]);
            tris.push([id(i, j), id(i + 1, j + 1), id(i, j + 1)]);
        }
    }
    Mesh::new(verts, tris).unwrap()
}

/// The 10 × 40 box rotated 23° about z: walls that do not run with the grid.
fn slanted_box() -> Mesh {
    let (s, c) = m::sin_cos_deg(23.0);
    map_mesh(&box_mesh(v(5.0, 5.0, -10.0), v(45.0, 15.0, 0.0)), |x, y| {
        let (dx, dy) = (x - 25.0, y - 10.0);
        (25.0 + c * dx - s * dy, 10.0 + s * dx + c * dy)
    })
}

fn brute(mesh: &Mesh, p: Vec3) -> f64 {
    mesh.iter_triangles()
        .map(|t| (closest_on_triangle(p, &t) - p).length())
        .fold(f64::INFINITY, f64::min)
}

#[test]
fn bvh_distance_equals_brute_force() {
    let mut seed = 0x6a09_e667_f3bc_c908u64;
    let mut rnd = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 11) as f64 / (1u64 << 53) as f64
    };
    for mesh in [bumpy(), slanted_box()] {
        let bvh = Bvh::new(&mesh);
        let b = mesh.bbox();
        let tris: Vec<[Vec3; 3]> = mesh.iter_triangles().collect();
        for k in 0..3000 {
            let p = if k % 2 == 0 {
                // Anywhere in and around the mesh.
                let mut t = |lo: f64, hi: f64| lo - 10.0 + (hi - lo + 20.0) * rnd();
                let (x, y) = (t(b.min.x, b.max.x), t(b.min.y, b.max.y));
                v(x, y, t(b.min.z, b.max.z))
            } else {
                // Within a hair of the surface, on either side: the cases the re-check judges.
                let tri = tris[(rnd() * tris.len() as f64) as usize % tris.len()];
                let (u, w) = (rnd(), rnd());
                let (u, w) = if u + w > 1.0 {
                    (1.0 - u, 1.0 - w)
                } else {
                    (u, w)
                };
                let q = tri[0] + (tri[1] - tri[0]) * u + (tri[2] - tri[0]) * w;
                let nrm = (tri[1] - tri[0]).cross(tri[2] - tri[0]);
                let h = (rnd() - 0.5) * 0.04;
                q + nrm * (h / nrm.length())
            };
            let (fast, slow) = (bvh.distance(p), brute(&mesh, p));
            assert!(
                (fast - slow).abs() <= 1e-12 * (1.0 + slow),
                "{p}: bvh {fast}, brute force {slow}"
            );
        }
    }
}
