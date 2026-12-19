//! M5.53 (prototype): the cylinder a STEP part's B-rep faces lie on, fitted from the import's
//! tessellation (`pathcraft_mesh::cylinder`), is the file's exact cylinder: a block's drilled
//! holes are holes of their drawn diameters, its rounded corners bosses of the fillet's, a
//! cylinder's two seam halves one boss; a plane among them is refused.
#![cfg(feature = "step")]

use pathcraft_geom::UnitVec3;
use pathcraft_geom::Vec3;
use pathcraft_import::step::Limits;
use pathcraft_import::step::block_file;
use pathcraft_import::step::cylinder_file;
use pathcraft_import::step::read;
use pathcraft_mesh::cylinder::CylinderError;
use pathcraft_mesh::cylinder::CylinderSide;
use pathcraft_mesh::cylinder::fit;
use pathcraft_mesh::stl::Units;

/// Each face's triangle indices, from the report's runs.
fn faces(runs: &[usize]) -> Vec<Vec<usize>> {
    let mut start = 0;
    runs.iter()
        .map(|&n| {
            let f = (start..start + n).collect();
            start += n;
            f
        })
        .collect()
}

fn plus_z() -> UnitVec3 {
    UnitVec3::new(Vec3::new(0.0, 0.0, 1.0)).unwrap()
}

#[test]
fn a_blocks_holes_and_fillets_are_its_cylinders() {
    let (l, w, h, rf) = (60.0, 40.0, 12.0, 6.0);
    let holes = [[20.0, 20.0, 5.0], [42.0, 15.0, 3.0]];
    let (m, report) = read(
        block_file([l, w, h], rf, &holes).as_bytes(),
        Units::Millimetres,
        Limits::default(),
    )
    .unwrap();
    let mut found_holes = Vec::new();
    let mut found_bosses = 0;
    for f in faces(&report.face_triangles) {
        match fit(&m, &[&f]) {
            Ok(c) => {
                assert!(c.axis.approx_eq(plus_z(), 1e-12));
                assert!((c.length - h).abs() < 1e-9);
                assert!(c.base.z.abs() < 1e-9);
                match c.side {
                    CylinderSide::Hole => found_holes.push(c),
                    CylinderSide::Boss => {
                        assert!((c.diameter - 2.0 * rf).abs() < 1e-9, "{}", c.diameter);
                        found_bosses += 1;
                    }
                }
            }
            Err(e) => assert_eq!(e, CylinderError::Planar),
        }
    }
    assert_eq!(found_bosses, 4);
    assert_eq!(found_holes.len(), holes.len());
    for [x, y, r] in holes {
        assert!(
            found_holes
                .iter()
                .any(|c| (c.diameter - 2.0 * r).abs() < 1e-9
                    && (c.base - Vec3::new(x, y, 0.0)).length() < 1e-9),
            "hole at ({x}, {y}) r {r}: {found_holes:?}"
        );
    }
}

#[test]
fn a_seamed_cylinders_halves_are_one_boss_and_its_end_is_refused() {
    let (r, h) = (12.5, 30.0);
    let (m, report) = read(
        cylinder_file(r, h, true).as_bytes(),
        Units::Millimetres,
        Limits::default(),
    )
    .unwrap();
    let fs = faces(&report.face_triangles);
    let curved: Vec<&[usize]> = fs
        .iter()
        .filter(|f| fit(&m, &[f.as_slice()]).is_ok())
        .map(|f| f.as_slice())
        .collect();
    assert!(!curved.is_empty());
    let c = fit(&m, &curved).unwrap();
    assert_eq!(c.side, CylinderSide::Boss);
    assert!((c.diameter - 2.0 * r).abs() < 1e-9);
    assert!((c.length - h).abs() < 1e-9);
    // Every face: the ends do not face across the axis.
    let all: Vec<&[usize]> = fs.iter().map(|f| f.as_slice()).collect();
    assert!(matches!(
        fit(&m, &all),
        Err(CylinderError::NotAcrossAxis { .. } | CylinderError::Planar)
    ));
}
