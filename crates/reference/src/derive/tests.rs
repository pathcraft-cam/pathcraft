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
        part: None,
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
        part: None,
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
            part: None,
        },
        inside(vec![rect(-5.0, 20.0, 105.0, 30.0)], -20.0),
    ];
    let mesh = derived_part(stock(), &cuts).unwrap();
    assert!((volume(&mesh) - 100.0 * 50.0 * 19.0).abs() < 1e-6);
    // Everything removed is an error, not an empty part.
    let all = [Cut {
        removal: Removal::Everywhere,
        bottom: -20.0,
        part: None,
    }];
    assert!(derived_part(stock(), &all).is_err());
}

/// Faces left at different heights that touch at single points: each sheet gets its own copy
/// of the shared vertex, and the part is a closed, edge-manifold solid of the right volume.
#[test]
fn regions_touching_at_a_corner_make_a_manifold_solid() {
    // Two pockets meeting at a corner (the stock between them stays), at equal and at
    // different depths, and a checkerboard of four.
    for (d1, d2) in [(-5.0, -5.0), (-5.0, -9.0)] {
        let cuts = vec![
            inside(vec![rect(10.0, 10.0, 20.0, 20.0)], d1),
            inside(vec![rect(20.0, 20.0, 30.0, 30.0)], d2),
        ];
        let mesh = derived_part(stock(), &cuts).unwrap();
        let want = 120_000.0 + 100.0 * d1 + 100.0 * d2;
        assert!(
            (volume(&mesh) - want).abs() < 1e-6,
            "{} vs {want}",
            volume(&mesh)
        );
    }
    let mut cuts = Vec::new();
    for (i, j) in [(0, 0), (1, 1), (2, 0), (0, 2), (2, 2), (1, 3), (3, 1)] {
        let (x, y) = (10.0 + 8.0 * i as f64, 10.0 + 8.0 * j as f64);
        cuts.push(inside(
            vec![rect(x, y, x + 8.0, y + 8.0)],
            -2.0 - (i + j) as f64,
        ));
    }
    let mesh = derived_part(stock(), &cuts).unwrap();
    let want = 120_000.0
        - 64.0
            * [0, 2, 2, 2, 4, 4, 4]
                .iter()
                .map(|k| 2.0 + *k as f64)
                .sum::<f64>();
    assert!(
        (volume(&mesh) - want).abs() < 1e-6,
        "{} vs {want}",
        volume(&mesh)
    );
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
            cuts.push(Cut {
                removal,
                bottom,
                part: None,
            });
        }
        let mesh = match derived_part(s, &cuts) {
            Ok(m) => m,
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

fn seg_dist(p: Vec2, a: Vec2, b: Vec2) -> f64 {
    let d = b - a;
    let t = ((p - a).dot(d) / d.dot(d)).clamp(0.0, 1.0);
    (p - (a + d * t)).length()
}

/// The band holds every point within the radius of the curve, and only a little more: a
/// stadium and a square ring have their exact areas within the polygon tolerance, and on a
/// zigzag with sharp turns every sampled point near the curve lies in some piece.
#[test]
fn bands_hold_the_swept_tool() {
    let r = 3.0;
    let depth = 5.0;
    let removed = |rings: Vec<Vec<Vec2>>| {
        let cuts: Vec<Cut> = rings.into_iter().map(|g| inside(vec![g], -depth)).collect();
        (120_000.0 - volume(&derived_part(stock(), &cuts).unwrap())) / depth
    };
    // An open line 40 mm long: a stadium.
    let a = removed(band(&[v(20.0, 30.0), v(60.0, 30.0)], false, r));
    let want = 2.0 * r * 40.0 + m::PI * r * r;
    assert!(a >= want - 1e-6 && a < want + 0.05, "{a} vs {want}");
    // A closed 30 mm square: the square grown by r (rounded corners) less the square shrunk
    // by r.
    let sq = [v(30.0, 15.0), v(60.0, 15.0), v(60.0, 45.0), v(30.0, 45.0)];
    let a = removed(band(&sq, true, r));
    let want = (30.0 * 30.0 + 4.0 * 30.0 * r + m::PI * r * r) - 24.0 * 24.0;
    assert!(a >= want - 1e-6 && a < want + 0.05, "{a} vs {want}");
    // A zigzag with turns of up to 170 degrees, open.
    let zig = [
        v(10.0, 10.0),
        v(40.0, 12.0),
        v(12.0, 15.0),
        v(50.0, 40.0),
        v(52.0, 10.0),
        v(90.0, 50.0),
    ];
    let rings = band(&zig, false, r);
    let cuts: Vec<Cut> = rings.into_iter().map(|g| inside(vec![g], -depth)).collect();
    let mut seed = 0x1234_5678_9abc_def1u64;
    let mut rnd = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 11) as f64 / (1u64 << 53) as f64
    };
    let mut near = 0;
    for _ in 0..20_000 {
        let p = v(rnd() * 100.0, rnd() * 60.0);
        let d = zig
            .windows(2)
            .map(|w| seg_dist(p, w[0], w[1]))
            .fold(f64::INFINITY, f64::min);
        if d <= r {
            near += 1;
            assert!(
                cuts.iter().any(|c| c.removes(p)),
                "{p} at {d} is outside the band"
            );
        } else if d > r + 0.01 {
            assert!(
                !cuts.iter().any(|c| c.removes(p)),
                "{p} at {d} is inside the band"
            );
        }
    }
    assert!(near > 1000, "{near}");
    // The derived part from such a band is a closed solid.
    volume(&derived_part(stock(), &cuts).unwrap());
}

/// Rectangles on a 5 mm grid at random depths touch at corners all the time: the part is always
/// a closed manifold solid with the exact volume (the midpoint rule is exact on the grid).
#[test]
fn random_grid_pockets_touching_at_corners() {
    let mut seed = 0xc0ff_ee00_1234_5678u64;
    let mut rnd = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 11) as f64 / (1u64 << 53) as f64
    };
    for case in 0..60 {
        let mut cuts = Vec::new();
        for _ in 0..3 + case % 8 {
            let mut g = |n: f64| (rnd() * n).floor() * 5.0;
            let (x, y) = (g(19.0), g(11.0));
            let (w, h) = (5.0 + g(3.0), 5.0 + g(3.0));
            let depth = 1.0 + g(3.0);
            cuts.push(inside(vec![rect(x, y, x + w, y + h)], -depth));
        }
        let mesh = derived_part(stock(), &cuts).unwrap_or_else(|e| panic!("case {case}: {e}"));
        let mut want = 0.0;
        for i in 0..40 {
            for j in 0..24 {
                let p = v(2.5 * i as f64 + 1.25, 2.5 * j as f64 + 1.25);
                let h = cuts
                    .iter()
                    .filter(|c| c.removes(p))
                    .map(|c| c.bottom)
                    .fold(0.0, f64::min);
                want += (h + 20.0) * 6.25;
            }
        }
        assert!(
            (volume(&mesh) - want).abs() < 1e-6,
            "case {case}: {} vs {want}",
            volume(&mesh)
        );
    }
}

/// A sheet with two parts (issue #305): `a` (20 × 20 at 10..30) and `b` (20 × 20 at 50..70),
/// stock 0..100 × 0..60, 20 deep. A's profile removes everything outside A down to −19.
fn sheet_cuts() -> Vec<Cut> {
    vec![Cut {
        removal: Removal::Outside(vec![rect(10.0, 10.0, 30.0, 30.0)]),
        bottom: -19.0,
        part: Some("a".to_owned()),
    }]
}

fn sheet_standing() -> Vec<Standing> {
    vec![
        Standing {
            part: "a".to_owned(),
            rings: vec![rect(10.0, 10.0, 30.0, 30.0)],
        },
        Standing {
            part: "b".to_owned(),
            rings: vec![rect(50.0, 10.0, 70.0, 30.0)],
        },
    ]
}

#[test]
fn every_instance_stands_against_the_other_parts_cuts() {
    // Without the standing outlines A's profile removes B too: A's column and a 1 mm floor.
    let alone = volume(&derived_part(stock(), &sheet_cuts()).unwrap());
    assert!((alone - (400.0 * 20.0 + 5600.0)).abs() < 1e-6, "{alone}");
    // With them B stays standing.
    let kept = volume(&derived_part_standing(stock(), &sheet_cuts(), &sheet_standing()).unwrap());
    assert!((kept - (800.0 * 20.0 + 5200.0)).abs() < 1e-6, "{kept}");
    // B's own pocket still removes from B, and facing (no particular part) from both.
    let mut cuts = sheet_cuts();
    cuts.push(Cut {
        removal: Removal::Inside(vec![rect(55.0, 15.0, 65.0, 25.0)]),
        bottom: -5.0,
        part: Some("b".to_owned()),
    });
    cuts.push(Cut {
        removal: Removal::Everywhere,
        bottom: -1.0,
        part: None,
    });
    let both = volume(&derived_part_standing(stock(), &cuts, &sheet_standing()).unwrap());
    let want = 400.0 * 19.0 + 300.0 * 19.0 + 100.0 * 15.0 + 5200.0;
    assert!((both - want).abs() < 1e-6, "{both} vs {want}");
}

/// The oracle reports a cut into a neighbouring instance as a gouge against the part with
/// every instance standing, and not against the part without: a 6 mm end mill runs along
/// y = 20 from A's side into B, 10 mm deep.
#[test]
fn the_oracle_reports_a_cut_into_a_neighbouring_instance() {
    use pathcraft_oracle as o;
    let verify = |part: Mesh| {
        let mut tools = std::collections::BTreeMap::new();
        tools.insert(
            1,
            pathcraft_tool::Tool {
                number: 1,
                name: "6 mm flat".to_owned(),
                cutter: pathcraft_tool::Cutter::Flat { d: 6.0 },
                measured_d: None,
                flute_length: 25.0,
                shank_d: 6.0,
                stickout: 30.0,
                gauge_length: 50.0,
                flutes: 2,
                center_cutting: true,
                max_ramp_angle: None,
                holder: vec![],
            },
        );
        let lim = |name, min, max| o::AxisLimit {
            name,
            min: Some(min),
            max: Some(max),
            max_feed: 5000.0,
        };
        let input = o::VerifyInput {
            part,
            stock: o::StockShape::Box {
                min: stock().min,
                max: stock().max,
            },
            dialect: pathcraft_gcode::Profile::grbl_1_1(),
            tools,
            kinematics: pathcraft_kin::Chain::new(
                ["X", "Y", "Z"]
                    .iter()
                    .zip([
                        Vec3::new(1.0, 0.0, 0.0),
                        Vec3::new(0.0, 1.0, 0.0),
                        Vec3::new(0.0, 0.0, 1.0),
                    ])
                    .map(|(n, d)| pathcraft_kin::Joint {
                        name: (*n).into(),
                        dir: pathcraft_geom::UnitVec3::new(d).unwrap(),
                        kind: pathcraft_kin::JointKind::Linear { limits: None },
                        max_feed: 5000.0,
                        max_accel: 500.0,
                    })
                    .collect(),
                &[],
                &["X", "Y", "Z"],
            )
            .unwrap(),
            limits: o::Limits {
                axes: vec![
                    lim('X', -500.0, 500.0),
                    lim('Y', -500.0, 500.0),
                    lim('Z', -100.0, 100.0),
                ],
                max_cut_feed: 4000.0,
                rpm_min: 1000.0,
                rpm_max: 24000.0,
                wcs_origin: Some(Vec3::ZERO),
            },
            expect: o::Expectations {
                allowance_xy: 0.0,
                allowance_z: 0.0,
                scallop_max: 0.01,
                clearance: o::Clearance::Plane { z: 5.0 },
                rapid_policy: o::RapidPolicy::Retract,
                ignore_regions: vec![],
                faces: None,
                target_triangles: None,
            },
            resolution: o::Resolution::owner(&o::Tolerances::owner().unwrap()),
            start: Vec3::new(0.0, 0.0, 5.0),
            tessellation_tol: None,
            fixtures: vec![],
        };
        let program = "G21\nG17 G90 G91.1 G94\nG54\nG0 Z5\nM3 S18000\nG0 X33 Y20\n\
                       G1 Z-10 F300\nG1 X55 F1000\nG0 Z5\nM5\nM30\n";
        o::verify(program.as_bytes(), &input)
    };
    let gouges = |r: &o::Report| r.with_code(o::code::GOUGE).count();
    let open = verify(derived_part(stock(), &sheet_cuts()).unwrap());
    assert_eq!(gouges(&open), 0, "{:?}", open.findings);
    let kept = verify(derived_part_standing(stock(), &sheet_cuts(), &sheet_standing()).unwrap());
    assert!(gouges(&kept) > 0, "{:?}", kept.findings);
    let g = kept.with_code(o::code::GOUGE).next().unwrap();
    assert_eq!(g.line, 8, "{g:?}");
    // The cutter's edge reaches x = 58, 8 mm into B; the heightmap's vertical depth is 10 mm.
    assert!(
        kept.metrics.max_gouge_mm >= 8.0 - 1e-6,
        "{}",
        kept.metrics.max_gouge_mm
    );
}
