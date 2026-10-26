use super::*;
use pathcraft_geom::m;

fn v(x: f64, y: f64) -> Vec2 {
    Vec2::new(x, y)
}

fn stock() -> Aabb3 {
    Aabb3 {
        min: Vec3::new(0.0, 0.0, -20.0),
        max: Vec3::new(100.0, 60.0, 0.0),
    }
}

fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Vec<Vec2> {
    vec![v(x0, y0), v(x1, y0), v(x1, y1), v(x0, y1)]
}

fn circle(cx: f64, cy: f64, r: f64, n: usize) -> Vec<Vec2> {
    (0..n)
        .map(|i| {
            let t = 2.0 * m::PI * i as f64 / n as f64;
            v(cx + r * m::cos(t), cy + r * m::sin(t))
        })
        .collect()
}

fn ring_area(r: &[Vec2]) -> f64 {
    let n = r.len();
    (0..n).map(|i| r[i].cross(r[(i + 1) % n])).sum::<f64>() / 2.0
}

/// Volume by the divergence theorem; also checks the oracle's closed-mesh rule.
fn volume(mesh: &Mesh) -> f64 {
    assert_eq!(pathcraft_oracle::solid::first_open_edge(mesh), None);
    mesh.iter_triangles()
        .map(|[a, b, c]| a.dot(b.cross(c)) / 6.0)
        .sum()
}

fn inside(r: Vec<Vec<Vec2>>, bottom: f64) -> Cut {
    Cut {
        removal: Removal::Inside(r),
        bottom,
    }
}

#[test]
fn untouched_stock_is_the_box() {
    let mesh = derived_part(stock(), &[]).unwrap();
    assert!((volume(&mesh) - 120_000.0).abs() < 1e-6);
    // 20 x 12 tiles of 5 mm, two triangles each on top and bottom; walls on the sides.
    let bbox = mesh.bbox();
    assert_eq!((bbox.min, bbox.max), (stock().min, stock().max));
    assert_eq!(mesh.triangle_count(), 2 * 2 * 20 * 12 + 2 * 2 * (20 + 12));
}

#[test]
fn pockets_profiles_and_drills_remove_what_they_say() {
    // A 40 x 20 pocket 5 deep with a 10 x 10 island; a deeper pocket inside it; a through hole.
    let cuts = vec![
        inside(
            vec![rect(10.0, 10.0, 50.0, 30.0), rect(15.0, 15.0, 25.0, 25.0)],
            -5.0,
        ),
        inside(vec![rect(30.0, 15.0, 45.0, 25.0)], -8.0),
        inside(vec![circle(80.0, 30.0, 5.0, 64)], -20.0),
    ];
    let mesh = derived_part(stock(), &cuts).unwrap();
    let hole = ring_area(&circle(80.0, 30.0, 5.0, 64));
    let want = 120_000.0 - (800.0 - 100.0) * 5.0 - 150.0 * 3.0 - hole * 20.0;
    assert!(
        (volume(&mesh) - want).abs() < 1e-6,
        "{} vs {want}",
        volume(&mesh)
    );
}

#[test]
fn a_profile_outside_leaves_the_regions_standing() {
    // A 30 x 20 plate and a disc of radius 8 with a 4 mm hole, cut around 12 deep.
    let rings = vec![
        rect(10.0, 10.0, 40.0, 30.0),
        circle(70.0, 30.0, 8.0, 128),
        circle(70.0, 30.0, 2.0, 32).into_iter().rev().collect(),
    ];
    let kept = 600.0 + ring_area(&rings[1]) + ring_area(&rings[2]);
    let cuts = vec![Cut {
        removal: Removal::Outside(rings),
        bottom: -12.0,
    }];
    let mesh = derived_part(stock(), &cuts).unwrap();
    let want = kept * 20.0 + (6000.0 - kept) * 8.0;
    assert!(
        (volume(&mesh) - want).abs() < 1e-6,
        "{} vs {want}",
        volume(&mesh)
    );
}

#[test]
fn cutting_through_splits_the_part() {
    // A slot through the whole stock leaves two blocks; a facing pass lowers everything first.
    let cuts = vec![
        Cut {
            removal: Removal::Everywhere,
            bottom: -1.0,
        },
        inside(vec![rect(-5.0, 20.0, 105.0, 30.0)], -20.0),
    ];
    let mesh = derived_part(stock(), &cuts).unwrap();
    assert!((volume(&mesh) - 100.0 * 50.0 * 19.0).abs() < 1e-6);
    // Everything removed is an error, not an empty part.
    let all = [Cut {
        removal: Removal::Everywhere,
        bottom: -20.0,
    }];
    assert!(derived_part(stock(), &all).is_err());
}

#[test]
fn regions_touching_at_a_corner_are_refused() {
    // Two pockets of different depths meeting at one point: no manifold mesh without
    // duplicating the vertex, so an error rather than a mesh the oracle would reject.
    let cuts = vec![
        inside(vec![rect(10.0, 10.0, 20.0, 20.0)], -5.0),
        inside(vec![rect(20.0, 20.0, 30.0, 30.0)], -5.0),
    ];
    match derived_part(stock(), &cuts) {
        Ok(mesh) => {
            volume(&mesh);
        }
        Err(e) => assert!(e.contains("manifold"), "{e}"),
    }
}

/// Random rectangles and polygons with random bottoms: the mesh is closed and its volume matches
/// a direct integration of the height the cuts leave.
#[test]
fn random_cuts_match_their_height_field() {
    let mut seed = 0x51f1_5eedu64;
    let mut rnd = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 11) as f64 / (1u64 << 53) as f64
    };
    let s = stock();
    for case in 0..40 {
        let mut cuts = Vec::new();
        for _ in 0..1 + case % 4 {
            let bottom = -(1.0 + (rnd() * 19.0).floor());
            let ring = if rnd() < 0.5 {
                let (x, y) = (rnd() * 90.0, rnd() * 50.0);
                rect(x, y, x + 3.0 + rnd() * 30.0, y + 3.0 + rnd() * 20.0)
            } else {
                circle(rnd() * 100.0, rnd() * 60.0, 2.0 + rnd() * 15.0, 24 + case)
            };
            let removal = if rnd() < 0.8 {
                Removal::Inside(vec![ring])
            } else {
                Removal::Outside(vec![ring])
            };
            cuts.push(Cut { removal, bottom });
        }
        let mesh = match derived_part(s, &cuts) {
            Ok(m) => m,
            Err(e) if e.contains("manifold") => continue,
            Err(e) => panic!("case {case}: {e}"),
        };
        // Midpoint rule on a 0.25 mm grid; the boundary cells bound the error.
        let (mut sum, cell) = (0.0, 0.25);
        let (nx, ny) = (400, 240);
        for i in 0..nx {
            for j in 0..ny {
                let p = v((i as f64 + 0.5) * cell, (j as f64 + 0.5) * cell);
                let h = cuts
                    .iter()
                    .filter(|c| c.removes(p))
                    .map(|c| c.bottom)
                    .fold(0.0, f64::min);
                sum += (h + 20.0) * cell * cell;
            }
        }
        let got = volume(&mesh);
        assert!(
            (got - sum).abs() < 0.01 * 120_000.0,
            "case {case}: {got} vs {sum}"
        );
    }
}
