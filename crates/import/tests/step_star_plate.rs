//! The star plate of M2j.12's corpus part, written as a STEP file in code
//! (`pathcraft_import::step::star_plate_file`): it imports as one closed solid with its 35 faces
//! (planes, the inner corners' cylinders and cones, the pocket's cone and cylinder) and their
//! B-rep edges, at the size it was asked for.
#![cfg(feature = "step")]

use pathcraft_geom::Vec3;
use pathcraft_geom::m;
use pathcraft_import::step::Limits;
use pathcraft_import::step::StarPlate;
use pathcraft_import::step::read;
use pathcraft_import::step::star_plate_file;
use pathcraft_mesh::stl::Units;

const STAR: StarPlate = StarPlate {
    tips: 5,
    tip_r: 65.0,
    inner_r: 36.0,
    fillet: 5.0,
    height: 18.0,
    chamfer: 4.0,
    pocket_r: 30.0,
    pocket_depth: 15.0,
    pocket_chamfer: 1.0,
};

/// The area of the triangles at height `z` facing `up` (or down).
fn flat_area(m: &pathcraft_mesh::Mesh, z: f64, up: bool) -> f64 {
    let v = m.vertices();
    m.triangles()
        .iter()
        .map(|t| t.map(|i| v[i as usize]))
        .filter(|[a, b, c]| [a, b, c].iter().all(|p| (p.z - z).abs() < 1e-9))
        .map(|[a, b, c]| (b - a).cross(c - a))
        .filter(|n| (n.z > 0.0) == up)
        .map(|n| n.length() / 2.0)
        .sum()
}

#[test]
fn the_star_plate_imports_with_its_faces_and_edges() {
    let text = star_plate_file(&STAR);
    let (mesh, report) = match read(text.as_bytes(), Units::Millimetres, Limits::default()) {
        Ok(r) => r,
        Err(e) => panic!("{e}"),
    };
    assert_eq!(report.solids, 1);
    // A bottom, 10 walls, 5 cylinders, 10 strips, 5 cones, a top, the pocket's cone, wall and
    // floor; each with triangles.
    assert_eq!(report.faces, 35);
    assert_eq!(report.face_triangles.len(), 35);
    assert!(report.face_triangles.iter().all(|&t| t > 0), "{report:?}");
    // 15 at each of three levels (10 lines, 5 arcs), 5 times 6 between them, 3 circles.
    assert_eq!(report.edges.len(), 78);
    assert!(report.edges.iter().all(|e| e.faces.len() == 2));
    // The tips at r = 65 from +Y; the lowest two at y = -65 cos 36°.
    let b = report.bbox;
    let (s18, c18) = m::sin_cos_deg(18.0);
    let close = |a: f64, e: f64| (a - e).abs() < 1e-6;
    assert!(close(b.max.y, 65.0) && close(b.max.x, 65.0 * c18), "{b:?}");
    assert!(close(b.min.x, -65.0 * c18) && close(b.min.z, 0.0) && close(b.max.z, 18.0));
    let (_, c36) = m::sin_cos_deg(36.0);
    assert!(close(b.min.y, -65.0 * c36), "{b:?} {s18}");
    // The bottom: the star of sharp corners with each inner corner's notch filled by its
    // rounding (the area between the two tangents and the arc).
    let (s36, _) = m::sin_cos_deg(36.0);
    let star = 5.0 * 65.0 * 36.0 * s36;
    let tip = Vec3::new(0.0, 65.0, 0.0);
    let (si, ci) = m::sin_cos_deg(126.0);
    let corner = Vec3::new(36.0 * ci, 36.0 * si, 0.0);
    let next = Vec3::new(
        65.0 * m::cos(m::deg_to_rad(162.0)),
        65.0 * m::sin(m::deg_to_rad(162.0)),
        0.0,
    );
    let u = (corner - tip) * (1.0 / (corner - tip).length());
    let w = (next - corner) * (1.0 / (next - corner).length());
    let turn = m::acos(u.dot(w));
    let t = 5.0 * m::tan(turn / 2.0);
    let notch = 5.0 * (5.0 * t - 25.0 * turn / 2.0);
    let bottom = flat_area(&mesh, 0.0, false);
    assert!(
        (bottom - (star + notch)).abs() < 0.5,
        "{bottom} {}",
        star + notch
    );
    // The pocket's floor, a disc of radius 30 at z = 3.
    let floor = flat_area(&mesh, 3.0, true);
    assert!((floor - m::PI * 900.0).abs() < 1.0, "{floor}");
}
