use super::*;
use pathcraft_geom::Vec3;

const AT: &str = "/setups/0/operations/0/geometry";

fn area(r: &[Vec2]) -> f64 {
    let n = r.len();
    (0..n).map(|k| r[k].cross(r[(k + 1) % n])).sum::<f64>() / 2.0
}

/// Quads (each two triangles) at height `z`, as a mesh; `flip` turns them to face down.
fn quads(qs: &[[(f64, f64); 4]], z: f64, flip: bool) -> Mesh {
    let mut verts = Vec::new();
    let mut tris = Vec::new();
    for q in qs {
        let b = verts.len() as u32;
        for &(x, y) in q {
            verts.push(Vec3::new(x, y, z));
        }
        if flip {
            tris.push([b, b + 2, b + 1]);
            tris.push([b, b + 3, b + 2]);
        } else {
            tris.push([b, b + 1, b + 2]);
            tris.push([b, b + 2, b + 3]);
        }
    }
    Mesh::new(verts, tris).unwrap()
}

#[test]
fn a_box_has_its_outline_as_one_counter_clockwise_loop() {
    let m = crate::walls::tests::box_mesh(-12.0, 0.0);
    let loops = silhouette(&m, AT).unwrap();
    assert_eq!(loops.len(), 1, "{loops:?}");
    assert!((area(&loops[0]) - 800.0).abs() < 1e-9, "{loops:?}");
    for c in [(0.0, 0.0), (40.0, 0.0), (40.0, 20.0), (0.0, 20.0)] {
        assert!(loops[0].contains(&Vec2::new(c.0, c.1)), "{c:?}: {loops:?}");
    }
}

/// A 30 × 30 plate with a 10 × 10 through-hole: the hole is a hole of the outline, its loop
/// clockwise (the covered side on the left), whichever way the triangles face.
#[test]
fn a_through_hole_is_a_hole_and_the_facing_does_not_matter() {
    let ring = [
        [(0.0, 0.0), (30.0, 0.0), (20.0, 10.0), (10.0, 10.0)],
        [(30.0, 0.0), (30.0, 30.0), (20.0, 20.0), (20.0, 10.0)],
        [(30.0, 30.0), (0.0, 30.0), (10.0, 20.0), (20.0, 20.0)],
        [(0.0, 30.0), (0.0, 0.0), (10.0, 10.0), (10.0, 20.0)],
    ];
    for flip in [false, true] {
        let loops = silhouette(&quads(&ring, 0.0, flip), AT).unwrap();
        assert_eq!(loops.len(), 2, "{loops:?}");
        let mut a: Vec<f64> = loops.iter().map(|l| area(l)).collect();
        a.sort_by(f64::total_cmp);
        assert!(
            (a[0] + 100.0).abs() < 1e-9 && (a[1] - 900.0).abs() < 1e-9,
            "{a:?}"
        );
    }
}

/// Overlapping triangles (a step on a plate, a pocket's floor under its top) are one union; two
/// apart are two loops.
#[test]
fn overlaps_join_and_separate_pieces_stay_apart() {
    let plate = [(0.0, 0.0), (30.0, 0.0), (30.0, 30.0), (0.0, 30.0)];
    let step = [(5.0, 5.0), (40.0, 5.0), (40.0, 25.0), (5.0, 25.0)];
    let mut verts = Vec::new();
    let mut tris = Vec::new();
    for (q, z) in [(plate, 0.0), (step, 3.0)] {
        let b = verts.len() as u32;
        for (x, y) in q {
            verts.push(Vec3::new(x, y, z));
        }
        tris.push([b, b + 1, b + 2]);
        tris.push([b, b + 2, b + 3]);
    }
    let loops = silhouette(&Mesh::new(verts, tris).unwrap(), AT).unwrap();
    assert_eq!(loops.len(), 1, "{loops:?}");
    assert!((area(&loops[0]) - (900.0 + 10.0 * 20.0)).abs() < 1e-9);

    let apart = [
        [(0.0, 0.0), (10.0, 0.0), (10.0, 10.0), (0.0, 10.0)],
        [(20.0, 0.0), (30.0, 0.0), (30.0, 10.0), (20.0, 10.0)],
    ];
    let loops = silhouette(&quads(&apart, 0.0, false), AT).unwrap();
    assert_eq!(loops.len(), 2);
    assert!(loops.iter().all(|l| (area(l) - 100.0).abs() < 1e-9));
}

/// Two squares touching at a corner: the outline passes the corner twice, `unsupported`.
#[test]
fn an_outline_touching_itself_is_unsupported() {
    let touch = [
        [(0.0, 0.0), (10.0, 0.0), (10.0, 10.0), (0.0, 10.0)],
        [(10.0, 10.0), (20.0, 10.0), (20.0, 20.0), (10.0, 20.0)],
    ];
    let e = silhouette(&quads(&touch, 0.0, false), AT).unwrap_err();
    assert_eq!(e.code, code::UNSUPPORTED, "{e:?}");
}
