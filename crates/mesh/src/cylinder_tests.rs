#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

use super::*;

/// The side wall of a cylinder of radius `r` from `z0` to `z1` about the axis `axis` through
/// `c`, `n` flats, its triangles facing away from the axis (`boss`) or at it, appended to
/// `verts`/`tris`; returns the new triangles' indices.
#[allow(clippy::too_many_arguments)]
fn wall(
    verts: &mut Vec<Vec3>,
    tris: &mut Vec<[u32; 3]>,
    c: Vec3,
    axis: Vec3,
    r: f64,
    z: (f64, f64),
    n: usize,
    boss: bool,
) -> Vec<usize> {
    let helper = if axis.x.abs() < 0.9 {
        Vec3::new(1.0, 0.0, 0.0)
    } else {
        Vec3::new(0.0, 1.0, 0.0)
    };
    let u = unit(axis.cross(helper)).unwrap();
    let v = axis.cross(u);
    let base = verts.len() as u32;
    for i in 0..n {
        let t = std::f64::consts::TAU * i as f64 / n as f64;
        let d = u * (r * m::cos(t)) + v * (r * m::sin(t));
        verts.push(c + d + axis * z.0);
        verts.push(c + d + axis * z.1);
    }
    let first = tris.len();
    for i in 0..n as u32 {
        let j = (i + 1) % n as u32;
        let (a, b, cc, d) = (
            base + 2 * i,
            base + 2 * j,
            base + 2 * j + 1,
            base + 2 * i + 1,
        );
        if boss {
            tris.push([a, b, cc]);
            tris.push([a, cc, d]);
        } else {
            tris.push([a, cc, b]);
            tris.push([a, d, cc]);
        }
    }
    (first..tris.len()).collect()
}

fn z() -> Vec3 {
    Vec3::new(0.0, 0.0, 1.0)
}

#[test]
fn a_hole_and_a_boss_on_a_mesh() {
    for (boss, side) in [(false, CylinderSide::Hole), (true, CylinderSide::Boss)] {
        let (mut v, mut t) = (Vec::new(), Vec::new());
        let c = Vec3::new(120.0, -40.0, 0.0);
        let all = wall(&mut v, &mut t, c, z(), 4.25, (-3.0, 12.0), 64, boss);
        let m = Mesh::new(v, t).unwrap();
        // Two faces, the halves of the wall.
        let (a, b) = all.split_at(all.len() / 2);
        let cyl = fit(&m, &[a, b]).unwrap();
        assert_eq!(cyl.side, side);
        assert!((cyl.diameter - 8.5).abs() < 1e-9, "{}", cyl.diameter);
        assert!((cyl.length - 15.0).abs() < 1e-9);
        assert!(cyl.axis.approx_eq(UnitVec3::new(z()).unwrap(), 1e-12));
        assert!((cyl.base - Vec3::new(120.0, -40.0, -3.0)).length() < 1e-9);
        // Part of the wall gives the same cylinder.
        let part = fit(&m, &[&a[..10]]).unwrap();
        assert!((part.diameter - 8.5).abs() < 1e-9);
    }
}

#[test]
fn a_tilted_axis_is_reported_as_it_is() {
    let axis = unit(Vec3::new(1.0, 0.0, 1.0)).unwrap();
    let (mut v, mut t) = (Vec::new(), Vec::new());
    let all = wall(
        &mut v,
        &mut t,
        Vec3::new(5.0, 5.0, 5.0),
        axis,
        3.0,
        (0.0, 8.0),
        48,
        true,
    );
    let m = Mesh::new(v, t).unwrap();
    let cyl = fit(&m, &[&all]).unwrap();
    assert!(cyl.axis.approx_eq(UnitVec3::new(axis).unwrap(), 1e-9));
    assert!((cyl.diameter - 6.0).abs() < 1e-9);
    // And never +Z.
    assert!(!cyl.axis.approx_eq(UnitVec3::new(z()).unwrap(), 1e-3));
}

#[test]
fn two_cylinders_are_refused() {
    let (mut v, mut t) = (Vec::new(), Vec::new());
    let a = wall(
        &mut v,
        &mut t,
        Vec3::new(0.0, 0.0, 0.0),
        z(),
        3.0,
        (0.0, 5.0),
        32,
        false,
    );
    // Coaxial, another radius.
    let b = wall(
        &mut v,
        &mut t,
        Vec3::new(0.0, 0.0, 0.0),
        z(),
        3.5,
        (5.0, 9.0),
        32,
        false,
    );
    // Parallel, another centre.
    let c = wall(
        &mut v,
        &mut t,
        Vec3::new(20.0, 0.0, 0.0),
        z(),
        3.0,
        (0.0, 5.0),
        32,
        false,
    );
    let m = Mesh::new(v, t).unwrap();
    assert!(matches!(
        fit(&m, &[&a, &b]),
        Err(CylinderError::OffRadius { .. })
    ));
    assert!(matches!(
        fit(&m, &[&a, &c]),
        Err(CylinderError::OffRadius { .. })
    ));
}

#[test]
fn a_hole_and_a_boss_together_are_refused() {
    let (mut v, mut t) = (Vec::new(), Vec::new());
    let a = wall(
        &mut v,
        &mut t,
        Vec3::new(0.0, 0.0, 0.0),
        z(),
        3.0,
        (0.0, 5.0),
        32,
        false,
    );
    let b = wall(
        &mut v,
        &mut t,
        Vec3::new(0.0, 0.0, 0.0),
        z(),
        3.0,
        (6.0, 9.0),
        32,
        true,
    );
    let m = Mesh::new(v, t).unwrap();
    assert_eq!(
        fit(&m, &[&a, &b]),
        Err(CylinderError::MixedSides {
            face: 1,
            triangle: b[0]
        })
    );
}

#[test]
fn planar_and_tilted_faces_are_refused() {
    let (mut v, mut t) = (Vec::new(), Vec::new());
    let wallt = wall(
        &mut v,
        &mut t,
        Vec3::new(0.0, 0.0, 0.0),
        z(),
        3.0,
        (0.0, 5.0),
        32,
        true,
    );
    let n = v.len() as u32;
    v.extend([
        Vec3::new(10.0, 0.0, 0.0),
        Vec3::new(14.0, 0.0, 0.0),
        Vec3::new(14.0, 4.0, 0.0),
    ]);
    t.push([n, n + 1, n + 2]);
    let floor = t.len() - 1;
    let m = Mesh::new(v, t).unwrap();
    assert_eq!(fit(&m, &[&[floor]]), Err(CylinderError::Planar));
    // One flat of the wall alone is planar too.
    assert_eq!(fit(&m, &[&wallt[..2]]), Err(CylinderError::Planar));
    // The wall and a floor: the floor does not face across the axis.
    assert!(matches!(
        fit(&m, &[&wallt, &[floor]]),
        Err(CylinderError::NotAcrossAxis { face: 1, .. })
    ));
}

#[test]
fn malformed_selections_are_errors() {
    let (mut v, mut t) = (Vec::new(), Vec::new());
    let all = wall(
        &mut v,
        &mut t,
        Vec3::new(0.0, 0.0, 0.0),
        z(),
        3.0,
        (0.0, 5.0),
        16,
        true,
    );
    let m = Mesh::new(v, t).unwrap();
    assert_eq!(fit(&m, &[]), Err(CylinderError::Empty));
    assert_eq!(fit(&m, &[&[]]), Err(CylinderError::Empty));
    assert_eq!(
        fit(&m, &[&all, &[usize::MAX]]),
        Err(CylinderError::UnknownTriangle {
            face: 1,
            triangle: usize::MAX
        })
    );
    // Repeated triangles change nothing.
    let twice = [all[0], all[0], all[5], all[9]];
    assert!(fit(&m, &[&twice]).is_ok());
}
