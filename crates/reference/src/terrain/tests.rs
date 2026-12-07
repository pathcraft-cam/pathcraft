use super::*;

fn v(x: f64, y: f64) -> Vec2 {
    Vec2::new(x, y)
}

fn stock() -> Aabb3 {
    Aabb3 {
        min: Vec3::new(0.0, 0.0, -5.0),
        max: Vec3::new(10.0, 10.0, 0.0),
    }
}

fn cell(poly: Vec<Vec2>, z: Affine) -> Cell {
    Cell { poly, z }
}

fn volume(mesh: &Mesh) -> f64 {
    assert_eq!(pathcraft_oracle::solid::first_open_edge(mesh), None);
    mesh.iter_triangles()
        .map(|[a, b, c]| a.dot(b.cross(c)) / 6.0)
        .sum()
}

#[test]
fn cells_with_t_junctions_and_steps_make_a_closed_solid() {
    // Left half a slope from 0 down to −2; the right half split in two at y = 3 (a corner on
    // the left half's edge), one cell flat at −1 (a step), one cut through.
    let slope = Affine {
        a: -0.4,
        b: 0.0,
        c: 0.0,
    };
    let cells = [
        cell(
            vec![v(0.0, 0.0), v(5.0, 0.0), v(5.0, 10.0), v(0.0, 10.0)],
            slope,
        ),
        cell(
            vec![v(5.0, 0.0), v(10.0, 0.0), v(10.0, 3.0), v(5.0, 3.0)],
            Affine::constant(-1.0),
        ),
        cell(
            vec![v(5.0, 3.0), v(10.0, 3.0), v(10.0, 10.0), v(5.0, 10.0)],
            Affine::constant(-7.0),
        ),
    ];
    let mesh = terrain(stock(), &cells).unwrap();
    // Slope: 50 mm² at a mean height 4 above the bottom; the flat cell 15 mm² at 4.
    let want = 50.0 * 4.0 + 15.0 * 4.0;
    assert!((volume(&mesh) - want).abs() < 1e-9, "{}", volume(&mesh));
}

#[test]
fn a_gap_between_cells_is_an_error() {
    let cells = [cell(
        vec![v(0.0, 0.0), v(10.0, 0.0), v(10.0, 9.0), v(0.0, 9.0)],
        Affine::constant(0.0),
    )];
    let e = terrain(stock(), &cells).unwrap_err();
    assert!(e.contains("cover"), "{e}");
}

#[test]
fn hostile_heights_are_errors_not_panics() {
    let cells = [cell(
        vec![v(0.0, 0.0), v(10.0, 0.0), v(10.0, 10.0), v(0.0, 10.0)],
        Affine::constant(f64::NAN),
    )];
    assert!(terrain(stock(), &cells).is_err());
}
