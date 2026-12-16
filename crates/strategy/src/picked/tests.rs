//! The picked faces on synthetic solids: a plate turned from a profile over a regular polygon
//! (its sides planar faces, as a STEP part's), with a chamfer on its outline and a pocket.

use super::*;
use pathcraft_geom::m;

/// A closed solid swept round +Z from a profile of (apothem, height) points over a regular
/// polygon of `n` sides, its sides parallel to the axes for `n` = 4. A point with apothem 0 is
/// the axis (a cap). Each profile segment gives one face per polygon side, a cap one face; the
/// face of segment `s`, side `k` is `s · n + k` (a cap's is `s · n`). With `welded` false every
/// triangle has its own vertices.
struct Lathe {
    mesh: Mesh,
    face_of: Vec<u32>,
}

fn lathe(n: usize, profile: &[(f64, f64)], welded: bool) -> Lathe {
    let corner = |r: f64, k: usize| {
        let rho = r / m::cos(m::PI / n as f64);
        let t = 2.0 * m::PI * k as f64 / n as f64 + m::PI / n as f64;
        (rho * m::cos(t), rho * m::sin(t))
    };
    let mut tris: Vec<[Vec3; 3]> = Vec::new();
    let mut face_of = Vec::new();
    for (s, w) in profile.windows(2).enumerate() {
        let ((ra, za), (rb, zb)) = (w[0], w[1]);
        for k in 0..n {
            let id = if ra == 0.0 || rb == 0.0 {
                s * n
            } else {
                s * n + k
            } as u32;
            let p = |r: f64, z: f64, k: usize| {
                let (x, y) = corner(r, k % n);
                Vec3::new(x, y, z)
            };
            let (a0, a1, b0, b1) = (
                p(ra, za, k),
                p(ra, za, k + 1),
                p(rb, zb, k),
                p(rb, zb, k + 1),
            );
            if ra != 0.0 {
                tris.push([a0, a1, b1]);
                face_of.push(id);
            }
            if rb != 0.0 {
                tris.push([a0, b1, b0]);
                face_of.push(id);
            }
        }
    }
    // Outward normals: flip everything when the signed volume is negative.
    let volume: f64 = tris.iter().map(|[a, b, c]| a.dot(b.cross(*c))).sum();
    if volume < 0.0 {
        for t in &mut tris {
            t.swap(1, 2);
        }
    }
    let mut vertices: Vec<Vec3> = Vec::new();
    let mut triangles = Vec::new();
    for t in &tris {
        let mut idx = [0u32; 3];
        for (j, v) in t.iter().enumerate() {
            let found = if welded {
                vertices.iter().position(|w| w == v)
            } else {
                None
            };
            idx[j] = match found {
                Some(i) => i as u32,
                None => {
                    vertices.push(*v);
                    (vertices.len() - 1) as u32
                }
            };
        }
        triangles.push(idx);
    }
    Lathe {
        mesh: Mesh::new(vertices, triangles).unwrap(),
        face_of,
    }
}

/// A square plate 40 x 40 x 10 with a 2 mm x 45° chamfer round its top and a 16 x 16 pocket 6
/// deep. Segments: 0 bottom cap, 1 outer walls, 2 chamfer, 3 top, 4 pocket walls, 5 floor.
const PLATE: &[(f64, f64)] = &[
    (0.0, 0.0),
    (20.0, 0.0),
    (20.0, 8.0),
    (18.0, 10.0),
    (8.0, 10.0),
    (8.0, 4.0),
    (0.0, 4.0),
];

fn plate() -> Lathe {
    lathe(4, PLATE, true)
}

fn segment(s: u32) -> Vec<u32> {
    if s == 0 || s == 5 {
        vec![s * 4]
    } else {
        (0..4).map(|k| s * 4 + k).collect()
    }
}

/// Picks the faces `entries` of `l` along `axis`.
fn pick<'a>(l: &'a Lathe, entries: &[u32], axis: UnitVec3) -> Result<Picked<'a>, StrategyError> {
    let of: Vec<Option<u32>> = l
        .face_of
        .iter()
        .map(|f| entries.contains(f).then_some(*f))
        .collect();
    read_mesh(&l.mesh, &of, entries, axis, "/setups/0/operations/0")
}

fn picked<'a>(l: &'a Lathe, entries: &[u32]) -> Picked<'a> {
    pick(l, entries, UnitVec3::Z).unwrap()
}

fn area(p: &Polyline) -> f64 {
    p.signed_area().unwrap()
}

#[test]
fn every_face_of_the_plate_has_its_kind() {
    let l = plate();
    let all: Vec<u32> = (0..6).flat_map(segment).collect();
    let p = picked(&l, &all);
    let kind = |entry: u32| p.faces.iter().find(|f| f.entry == entry).unwrap().kind;
    assert_eq!(kind(0), FaceKind::TurnedAway);
    for e in segment(1).into_iter().chain(segment(4)) {
        assert_eq!(kind(e), FaceKind::Wall, "{e}");
    }
    for e in segment(2) {
        let FaceKind::Slope { angle_deg } = kind(e) else {
            panic!("{e}: {:?}", kind(e));
        };
        assert!((angle_deg - 45.0).abs() < 1e-9, "{angle_deg}");
    }
    for e in segment(3) {
        assert_eq!(kind(e), FaceKind::Floor { height: 10.0 }, "{e}");
    }
    assert_eq!(kind(20), FaceKind::Floor { height: 4.0 });
    // Each face knows its place in the selection.
    for (i, f) in p.faces.iter().enumerate() {
        assert_eq!(f.index, i);
        assert_eq!(
            p.at(i),
            format!("/setups/0/operations/0/geometry/select/faces/{i}")
        );
    }
    assert_eq!(p.select_pointer(), "/setups/0/operations/0/geometry/select");
}

/// The pocket's floor: one region, the 16 x 16 square at height 4, its loop's walls rising.
#[test]
fn a_floor_gives_its_region_height_and_what_rises_round_it() {
    let l = plate();
    let p = picked(&l, &[20]);
    let floors = p.floors().unwrap();
    assert_eq!(floors.len(), 1);
    let f = &floors[0];
    assert_eq!(f.height, 4.0);
    assert_eq!(f.loops.len(), 1);
    assert_eq!(f.loops[0].1, Beyond::Rises);
    assert_eq!(f.regions.len(), 1);
    assert!(
        (f.regions[0].area() - 256.0).abs() < 1e-9,
        "{}",
        f.regions[0].area()
    );
    assert!(f.regions[0].holes().is_empty());
}

/// The top's four faces together: the annulus between the chamfer and the pocket, the part
/// dropping on both sides; the loops shared between the four faces are no boundary.
#[test]
fn floors_together_lose_their_shared_edges() {
    let l = plate();
    let p = picked(&l, &segment(3));
    let floors = p.floors().unwrap();
    assert_eq!(floors.len(), 1);
    let f = &floors[0];
    assert_eq!(f.loops.len(), 2);
    assert!(
        f.loops.iter().all(|(_, b)| *b == Beyond::Drops),
        "{:?}",
        f.loops
    );
    assert_eq!(f.regions.len(), 1);
    assert!((f.regions[0].area() - (36.0 * 36.0 - 256.0)).abs() < 1e-9);
    assert_eq!(f.regions[0].holes().len(), 1);
    // Floors at two heights are two floors, lowest first.
    let p = picked(&l, &[12, 20]);
    let heights: Vec<f64> = p.floors().unwrap().iter().map(|f| f.height).collect();
    assert_eq!(heights, vec![4.0, 10.0]);
}

/// The outline's walls close into one loop round the material (the tool outside it); the
/// pocket's into one round the cavity (the tool inside it).
#[test]
fn walls_close_into_loops_with_their_side() {
    let l = plate();
    let p = picked(&l, &segment(1));
    let loops = p.wall_loops().unwrap();
    assert_eq!(loops.len(), 1);
    let w = &loops[0];
    assert_eq!(w.side, ToolSide::Outside);
    assert!((area(&w.path) - 1600.0).abs() < 1e-9, "{}", area(&w.path));
    assert_eq!((w.low, w.high), (0.0, 8.0));
    assert_eq!(w.faces.len(), 4);

    let p = picked(&l, &segment(4));
    let loops = p.wall_loops().unwrap();
    assert_eq!(loops.len(), 1);
    let w = &loops[0];
    assert_eq!(w.side, ToolSide::Inside);
    assert!((area(&w.path) + 256.0).abs() < 1e-9, "{}", area(&w.path));
    assert_eq!((w.low, w.high), (4.0, 10.0));
}

/// Walls that do not go round are an error at one of them, naming both ends.
#[test]
fn walls_that_do_not_close_are_an_error_naming_their_ends() {
    let l = plate();
    let p = picked(&l, &[4, 5, 6]);
    let e = p.wall_loops().unwrap_err();
    assert_eq!(e.code, code::INVALID_VALUE);
    assert!(
        e.pointer
            .starts_with("/setups/0/operations/0/geometry/select/faces/"),
        "{e}"
    );
    assert!(e.message.contains("do not close"), "{e}");
    assert_eq!(e.details.len(), 2, "{e:?}");
}

/// A mesh whose triangles keep their own vertices (an STL without shared vertices) gives the
/// same loops: vertices are joined by position.
#[test]
fn vertices_are_joined_by_position() {
    let l = lathe(4, PLATE, false);
    let loops = picked(&l, &segment(1)).wall_loops().unwrap();
    assert_eq!(loops.len(), 1);
    assert!((area(&loops[0].path) - 1600.0).abs() < 1e-9);
    let floors = picked(&l, &[20]).floors().unwrap();
    assert_eq!(floors[0].loops[0].1, Beyond::Rises);
}

/// The chamfer's four strips: one band round the material, 2 mm wide across its sides and
/// 2√2 across its mitred corners, from the wall's top at 8 to the top face at 10.
#[test]
fn slopes_form_a_band_with_its_width_and_angle() {
    let l = plate();
    let p = picked(&l, &segment(2));
    let bands = p.bands().unwrap();
    assert_eq!(bands.len(), 1);
    let b = &bands[0];
    assert_eq!(b.side, ToolSide::Outside);
    assert!((area(&b.lower) - 1600.0).abs() < 1e-9);
    assert!((area(&b.upper) - 1296.0).abs() < 1e-9);
    assert_eq!((b.low, b.high), (8.0, 10.0));
    assert!((b.width_min - 2.0).abs() < 1e-9, "{}", b.width_min);
    assert!(
        (b.width_max - 2.0 * 2f64.sqrt()).abs() < 1e-9,
        "{}",
        b.width_max
    );
    assert!((b.angle_min_deg - 45.0).abs() < 1e-9 && (b.angle_max_deg - 45.0).abs() < 1e-9);
    // Two strips alone do not go round.
    let e = picked(&l, &[8, 9]).bands().unwrap_err();
    assert!(e.message.contains("slopes do not close"), "{e}");
}

/// A chamfer at a pocket's rim runs round the cavity: the tool inside.
#[test]
fn a_rim_chamfer_has_the_tool_inside() {
    // A plate 40 x 40 x 10 with a pocket 16 x 16 whose rim has a 1 mm chamfer.
    let l = lathe(
        4,
        &[
            (0.0, 0.0),
            (20.0, 0.0),
            (20.0, 10.0),
            (9.0, 10.0),
            (8.0, 9.0),
            (8.0, 4.0),
            (0.0, 4.0),
        ],
        true,
    );
    let p = picked(&l, &segment(3));
    let bands = p.bands().unwrap();
    assert_eq!(bands.len(), 1);
    let b = &bands[0];
    assert_eq!(b.side, ToolSide::Inside);
    assert!((b.width_min - 1.0).abs() < 1e-9, "{}", b.width_min);
    assert_eq!((b.low, b.high), (9.0, 10.0));
}

/// A drafted wall is a slope, not a wall, at its angle; a face of walls and slopes together is
/// curved.
#[test]
fn a_drafted_wall_is_a_slope_and_a_mixed_face_curved() {
    let l = lathe(4, &[(0.0, 0.0), (20.0, 0.0), (19.0, 8.0), (0.0, 8.0)], true);
    let p = picked(&l, &segment(1));
    let FaceKind::Slope { angle_deg } = p.faces[0].kind else {
        panic!("{:?}", p.faces[0].kind);
    };
    let expected = 90.0 - m::atan(1.0 / 8.0).to_degrees();
    assert!((angle_deg - expected).abs() < 1e-9, "{angle_deg}");

    // One entry over a wall and the chamfer above it.
    let l = plate();
    let of: Vec<Option<u32>> = l
        .face_of
        .iter()
        .map(|&f| (f == 4 || f == 8).then_some(4))
        .collect();
    let p = read_mesh(&l.mesh, &of, &[4], UnitVec3::Z, "/op").unwrap();
    assert_eq!(p.faces[0].kind, FaceKind::Curved);
}

/// A face turned away is refused as `unsupported_axis_mode` at its entry; another kind the
/// operation cannot use as `invalid_value`, naming what the face is.
#[test]
fn a_refused_face_names_itself_and_the_axis() {
    let l = plate();
    let p = picked(&l, &[20, 0]);
    let (i, kind) = p.refused(|k| matches!(k, FaceKind::Floor { .. })).unwrap();
    assert_eq!((i, kind), (1, FaceKind::TurnedAway));
    let e = p.refuse(i, "a pocket takes floors and walls");
    assert_eq!(e.code, code::UNSUPPORTED_AXIS_MODE);
    assert_eq!(e.pointer, "/setups/0/operations/0/geometry/select/faces/1");
    assert!(
        e.message.contains("face 0") && e.message.contains("cannot reach"),
        "{e}"
    );

    let p = picked(&l, &[8]);
    let e = p.refuse(0, "a pocket takes floors and walls");
    assert_eq!(e.code, code::INVALID_VALUE);
    assert!(e.message.contains("a slope at 45.0°"), "{e}");
}

/// Picked faces are read against the tool axis: along X the plate's outer walls (normals ±X
/// and ±Y) are no walls, and nothing is projected along an axis other than +Z.
#[test]
fn faces_are_read_against_the_axis() {
    let l = plate();
    let x = UnitVec3::new(Vec3::new(1.0, 0.0, 0.0)).unwrap();
    let p = pick(&l, &segment(1), x).unwrap();
    assert!(p.faces.iter().any(|f| f.kind == FaceKind::TurnedAway));
    let p = pick(&l, &[5, 7], x).unwrap();
    let e = p.wall_loops().unwrap_err();
    assert_eq!(e.code, code::UNSUPPORTED_AXIS_MODE, "{e}");
}

/// A selected face without a triangle of area is an error at its entry; triangles of the wrong
/// count are an error at the selection.
#[test]
fn a_face_without_triangles_is_an_error() {
    let l = plate();
    let of: Vec<Option<u32>> = vec![None; l.mesh.triangle_count()];
    let e = read_mesh(&l.mesh, &of, &[3], UnitVec3::Z, "/op").unwrap_err();
    assert_eq!(e.pointer, "/op/geometry/select/faces/0");
    let e = read_mesh(&l.mesh, &of[1..], &[3], UnitVec3::Z, "/op").unwrap_err();
    assert_eq!(e.pointer, "/op/geometry/select/faces");
}

/// The part over an area: nothing stands above the pocket's floor inside it (its walls lie on
/// the boundary), but a wider area reaches under the top.
#[test]
fn material_over_an_area_finds_what_stands_there() {
    let l = plate();
    let bvh = Bvh::new(&l.mesh).unwrap();
    let floor = picked(&l, &[20])
        .floors()
        .unwrap()
        .remove(0)
        .regions
        .remove(0);
    assert_eq!(material_over(&l.mesh, &bvh, &floor, 4.0).unwrap(), None);
    let square = |h: f64| {
        let pts = [(-h, -h), (h, -h), (h, h), (-h, h)];
        let ring = Polyline::new(
            pts.iter()
                .map(|&(x, y)| Vertex::line(Vec2::new(x, y)))
                .collect(),
            true,
        )
        .unwrap();
        Region::new(ring, vec![]).unwrap()
    };
    let found = material_over(&l.mesh, &bvh, &square(10.0), 4.0)
        .unwrap()
        .unwrap();
    assert!(
        found.x.abs() > 8.0 - 1e-6 || found.y.abs() > 8.0 - 1e-6,
        "{found}"
    );
    // Above the top nothing stands anywhere.
    assert_eq!(
        material_over(&l.mesh, &bvh, &square(30.0), 10.0).unwrap(),
        None
    );
    // Just under it, the top stands over the whole plate.
    assert!(
        material_over(&l.mesh, &bvh, &square(30.0), 9.9)
            .unwrap()
            .is_some()
    );
}

/// The tool's side of a wall loop: outside the outline nothing of the plate stands, inside the
/// pocket nothing above its floor; the floor itself stands above a lower height.
#[test]
fn the_tool_side_of_a_wall_loop_holds_no_material_above_the_walls_bottom() {
    let l = plate();
    let bvh = Bvh::new(&l.mesh).unwrap();
    let outline = picked(&l, &segment(1)).wall_loops().unwrap().remove(0);
    let around = tool_side(&outline, 10.0).unwrap();
    assert!(
        (around.area() - (60.0 * 60.0 - 1600.0)).abs() < 1e-9,
        "{}",
        around.area()
    );
    assert_eq!(
        material_over(&l.mesh, &bvh, &around, outline.low).unwrap(),
        None
    );
    let pocket = picked(&l, &segment(4)).wall_loops().unwrap().remove(0);
    let inside = tool_side(&pocket, 10.0).unwrap();
    assert!((inside.area() - 256.0).abs() < 1e-9);
    assert_eq!(
        material_over(&l.mesh, &bvh, &inside, pocket.low).unwrap(),
        None
    );
    assert!(
        material_over(&l.mesh, &bvh, &inside, pocket.low - 1.0)
            .unwrap()
            .is_some()
    );
}

/// The survey of every face: kinds as picked faces have them, and the neighbours that let a
/// front end pick a whole loop of walls.
#[test]
fn the_survey_gives_every_face_its_kind_and_neighbours() {
    let l = plate();
    // The lathe's face ids are sparse (a cap is one id); number them 0.. in id order.
    let mut ids: Vec<u32> = l.face_of.clone();
    ids.sort_unstable();
    ids.dedup();
    let of: Vec<Option<usize>> = l
        .face_of
        .iter()
        .map(|f| ids.iter().position(|g| g == f))
        .collect();
    let s = survey(&l.mesh, &of, ids.len(), UnitVec3::Z);
    assert_eq!(s.len(), 18);
    let by_id = |id: u32| &s[ids.iter().position(|&g| g == id).unwrap()];
    assert_eq!(by_id(0).kind, Some(FaceKind::TurnedAway));
    assert_eq!(by_id(4).kind, Some(FaceKind::Wall));
    assert_eq!(by_id(20).kind, Some(FaceKind::Floor { height: 4.0 }));
    assert_eq!((by_id(4).low, by_id(4).high), (Some(0.0), Some(8.0)));
    // An outer wall meets the bottom, its two neighbouring walls and the chamfer strip above.
    let names = |f: &Survey| -> Vec<u32> { f.neighbours.iter().map(|&i| ids[i]).collect() };
    assert_eq!(names(by_id(4)), vec![0, 5, 7, 8]);
    // The floor meets the four pocket walls.
    assert_eq!(names(by_id(20)), vec![16, 17, 18, 19]);
    // A face with no triangles has no kind; an entry past the faces is left out.
    let mut of2 = of.clone();
    of2[0] = Some(99);
    let s = survey(&l.mesh, &of2, ids.len() + 1, UnitVec3::Z);
    assert_eq!(s.len(), 19);
    assert_eq!(s[18].kind, None);
    assert!(s[18].neighbours.is_empty());
}
