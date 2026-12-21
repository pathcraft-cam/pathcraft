use super::*;
use pathcraft_geom::Vec3;

/// A closed box `[0, 40] × [0, 20] × [z0, z1]`: bottom (triangles 0–1), top (2–3), and its sides
/// -y (4–5), +x (6–7), +y (8–9), -x (10–11), outward-facing.
pub(crate) fn box_mesh(z0: f64, z1: f64) -> Mesh {
    let v = |x: f64, y: f64, z: f64| Vec3::new(x, y, z);
    let verts = vec![
        v(0.0, 0.0, z0),
        v(40.0, 0.0, z0),
        v(40.0, 20.0, z0),
        v(0.0, 20.0, z0),
        v(0.0, 0.0, z1),
        v(40.0, 0.0, z1),
        v(40.0, 20.0, z1),
        v(0.0, 20.0, z1),
    ];
    let tris = vec![
        [0, 2, 1],
        [0, 3, 2],
        [4, 5, 6],
        [4, 6, 7],
        [0, 1, 5],
        [0, 5, 4],
        [1, 2, 6],
        [1, 6, 5],
        [2, 3, 7],
        [2, 7, 6],
        [3, 0, 4],
        [3, 4, 7],
    ];
    Mesh::new(verts, tris).unwrap()
}

fn mask(on: &[usize]) -> Vec<bool> {
    (0..12).map(|t| on.contains(&t)).collect()
}

const AT: &str = "/setups/0/operations/0/geometry/select";

#[test]
fn four_walls_close_into_their_bottom_outline() {
    let m = box_mesh(-12.0, 0.0);
    let loops = wall_loops(&m, &mask(&[4, 5, 6, 7, 8, 9, 10, 11]), AT).unwrap();
    assert_eq!(loops.len(), 1);
    let l = &loops[0];
    assert_eq!(l.bottom, -12.0);
    assert_eq!(l.pts.len(), 4, "{:?}", l.pts);
    for c in [
        Vec2::new(0.0, 0.0),
        Vec2::new(40.0, 0.0),
        Vec2::new(40.0, 20.0),
        Vec2::new(0.0, 20.0),
    ] {
        assert!(l.pts.contains(&c), "{c:?}: {:?}", l.pts);
    }
}

#[test]
fn walls_that_do_not_close_are_an_error_naming_their_ends() {
    let m = box_mesh(-12.0, 0.0);
    // -y, +x and +y: the chain ends at the -x edges, (0, 0) and (0, 20).
    let e = wall_loops(&m, &mask(&[4, 5, 6, 7, 8, 9]), AT).unwrap_err();
    assert_eq!(e.code, code::INVALID_VALUE, "{e:?}");
    assert_eq!(e.pointer, AT);
    assert!(e.message.contains("(0, 0)"), "{}", e.message);
    assert!(e.message.contains("(0, 20)"), "{}", e.message);
}

#[test]
fn a_closed_surface_and_a_mask_of_another_size_are_refused() {
    let m = box_mesh(-12.0, 0.0);
    // The whole box has no boundary at all: no loop, nothing to profile.
    assert_eq!(wall_loops(&m, &[true; 12], AT), Ok(Vec::new()));
    let e = wall_loops(&m, &[true; 11], AT).unwrap_err();
    assert_eq!(e.code, code::INVALID_VALUE);
}

#[test]
fn walls_with_a_floor_through_their_bottom_have_one_boundary_and_are_open() {
    // The walls and the bottom: one band, one boundary loop (the top), so no closed chain of
    // walls alone; the strategy refuses a floor among a profile's walls.
    let m = box_mesh(-12.0, 0.0);
    let e = wall_loops(&m, &mask(&[0, 1, 4, 5, 6, 7, 8, 9, 10, 11]), AT).unwrap_err();
    assert_eq!(e.code, code::INVALID_VALUE, "{e:?}");
}
