//! A pocket on picked faces (M2j.4) of solids turned from a profile over a square
//! (`picked::tests::lathe`): the plate's 16 x 16 pocket 6 deep, an island, a hole below the floor,
//! an undercut, and every refusal.

use crate::Context;
use crate::Plan;
use crate::Severity;
use crate::code;
use crate::picked::tests::Lathe;
use crate::picked::tests::lathe;
use crate::picked::tests::plate;
use crate::picked::tests::segment;
use crate::plan;
use pathcraft_geom::Aabb3;
use pathcraft_geom::Vec3;
use pathcraft_job::CutDirection;
use pathcraft_job::Heights;
use pathcraft_job::OpKind;
use pathcraft_job::Pocket;
use pathcraft_job::PocketPattern;
use pathcraft_job::Selection;
use pathcraft_job::ToolAxis;
use pathcraft_tool::Cutter;
use pathcraft_tool::Tool;
use std::sync::Arc;

fn tool(d: f64) -> Tool {
    Tool {
        number: 1,
        name: "flat".into(),
        cutter: Cutter::Flat { d },
        measured_d: None,
        flute_length: 20.0,
        shank_d: d,
        stickout: 30.0,
        gauge_length: 70.0,
        flutes: 2,
        center_cutting: true,
        max_ramp_angle: None,
        holder: vec![],
    }
}

/// A pocket with a 6 mm end mill on the picked faces `entries` of `l` (its stock the plate's
/// box, 40 x 40 x 10, the workpiece frame the mesh's).
fn ctx(l: &Lathe, entries: &[u32], bottom: Option<f64>) -> Context {
    let of: Vec<Option<u32>> = l
        .face_of
        .iter()
        .map(|f| entries.contains(f).then_some(*f))
        .collect();
    Context {
        op_pointer: "/setups/0/operations/0".into(),
        setup_pointer: "/setups/0".into(),
        tool: tool(6.0),
        tool_axis: ToolAxis::default(),
        stock: Aabb3 {
            min: Vec3::new(-20.0, -20.0, 0.0),
            max: Vec3::new(20.0, 20.0, 10.0),
        },
        wcs_origin: Vec3::ZERO,
        part_top: Some(10.0),
        heights: Heights {
            bottom,
            step_down: Some(3.0),
            ..Heights::default()
        },
        min_core: pathcraft_job::MIN_CORE_DEFAULT,
        safe_z: 15.0,
        planar: None,
        solid: Some(Arc::new(l.mesh.clone())),
        select: Selection::Faces(entries.to_vec()),
        wants_leads: false,
        keep_down: false,
        helix_r: None,
        material: None,
        cancel: Default::default(),
        fixtures: Vec::new(),
        feed_cap: None,
        faces: Some(Arc::from(of)),
        part_edges: None,
    }
}

fn pocket() -> OpKind {
    OpKind::Pocket(Pocket {
        clears: None,
        stepover: 0.4,
        pattern: PocketPattern::Offset,
        angle: 0.0,
        direction: CutDirection::Climb,
        feed_modulation: false,
        rest: false,
    })
}

fn points(p: &Plan) -> Vec<Vec3> {
    p.toolpath
        .chains
        .iter()
        .flat_map(|c| c.points.iter().copied())
        .collect()
}

fn lowest(p: &Plan) -> f64 {
    points(p).iter().map(|q| q.z).fold(f64::INFINITY, f64::min)
}

/// The plate's pocket from its floor and walls: the region the floor's square, the depth its
/// height, every cut inside the square shrunk by the tool's radius; no warning.
#[test]
fn a_pocket_on_its_floor_clears_the_floors_square_to_its_height() {
    let l = plate();
    let mut picked = vec![20];
    picked.extend(segment(4));
    let p = plan(&pocket(), &ctx(&l, &picked, None)).unwrap();
    assert!(!p.toolpath.chains.is_empty());
    assert_eq!(lowest(&p), 4.0);
    for q in points(&p) {
        assert!(q.x.abs() <= 5.0 + 1e-6 && q.y.abs() <= 5.0 + 1e-6, "{q}");
    }
    // Only the square's corners, which a round tool cannot reach, are warned of.
    assert!(
        p.diagnostics
            .iter()
            .all(|d| d.severity != Severity::Warning || d.code == code::UNREACHABLE),
        "{:?}",
        p.diagnostics
    );
    // The floor alone gives the same pocket: walls only widen the oracle's target.
    let alone = plan(&pocket(), &ctx(&l, &[20], None)).unwrap();
    assert_eq!(alone.toolpath, p.toolpath);
}

/// A bottom the user gives above the floor is taken; a warning names both (D132). One that
/// agrees says nothing.
#[test]
fn a_bottom_above_the_floor_is_a_warning_and_is_taken() {
    let l = plate();
    let p = plan(&pocket(), &ctx(&l, &[20], Some(5.0))).unwrap();
    assert_eq!(lowest(&p), 5.0);
    let notes: Vec<_> = p
        .diagnostics
        .iter()
        .filter(|d| d.code == code::FACES_DIFFER)
        .collect();
    assert_eq!(notes.len(), 1, "{:?}", p.diagnostics);
    assert_eq!(notes[0].severity, Severity::Warning);
    assert_eq!(notes[0].pointer, "/setups/0/operations/0/heights/bottom");
    assert!(
        notes[0].message.contains("5 mm") && notes[0].message.contains("4 mm"),
        "{}",
        notes[0].message
    );
    let same = plan(&pocket(), &ctx(&l, &[20], Some(4.0))).unwrap();
    assert!(
        same.diagnostics
            .iter()
            .all(|d| d.code != code::FACES_DIFFER)
    );
}

/// A bottom below the floor would cut into the floor, which is the part: an error at the bottom
/// naming both heights, never a program. Within the floor's flatness it agrees.
#[test]
fn a_bottom_below_the_floor_is_refused() {
    let l = plate();
    let e = plan(&pocket(), &ctx(&l, &[20], Some(3.0))).unwrap_err();
    assert_eq!(e.code, code::INVALID_VALUE, "{e:?}");
    assert_eq!(e.pointer, "/setups/0/operations/0/heights/bottom");
    assert!(
        e.message.contains("3 mm") && e.message.contains("4 mm"),
        "{}",
        e.message
    );
    let near = plan(&pocket(), &ctx(&l, &[20], Some(4.0 - 1e-5))).unwrap();
    assert!(
        near.diagnostics
            .iter()
            .all(|d| d.code != code::FACES_DIFFER)
    );
}

/// Faces a pocket cannot use are refused, naming them: a slope (the chamfer), the bottom
/// (turned away: `unsupported_axis_mode`), floors at two heights, walls without a floor.
#[test]
fn faces_a_pocket_cannot_use_are_refused() {
    let l = plate();
    let e = plan(&pocket(), &ctx(&l, &[20, 8], None)).unwrap_err();
    assert_eq!(e.code, code::INVALID_VALUE, "{e}");
    assert_eq!(e.pointer, "/setups/0/operations/0/geometry/select/faces/1");
    assert!(e.message.contains("slope"), "{e}");

    let e = plan(&pocket(), &ctx(&l, &[20, 0], None)).unwrap_err();
    assert_eq!(e.code, code::UNSUPPORTED_AXIS_MODE, "{e}");

    let mut two = vec![20];
    two.extend(segment(3));
    let e = plan(&pocket(), &ctx(&l, &two, None)).unwrap_err();
    assert_eq!(e.code, code::UNSUPPORTED, "{e}");
    assert!(e.message.contains("one pocket for each height"), "{e}");

    let e = plan(&pocket(), &ctx(&l, &segment(4), None)).unwrap_err();
    assert_eq!(e.code, code::INVALID_VALUE, "{e}");
    assert!(e.message.contains("no floor"), "{e}");
}

/// An island where the part rises from the floor stays standing: no cut comes nearer the boss
/// than the tool's radius.
#[test]
fn an_island_that_rises_from_the_floor_stays_standing() {
    // A pocket 18 x 18 down to 4 round a 4 x 4 boss up to 8.
    let l = lathe(
        4,
        &[
            (0.0, 0.0),
            (20.0, 0.0),
            (20.0, 10.0),
            (9.0, 10.0),
            (9.0, 4.0),
            (2.0, 4.0),
            (2.0, 8.0),
            (0.0, 8.0),
        ],
        true,
    );
    let floor = segment(4);
    let p = plan(&pocket(), &ctx(&l, &floor, None)).unwrap();
    assert_eq!(lowest(&p), 4.0);
    // The boss is the square of half-width 2: every point stays the radius 3 from it (round its
    // corners too, where a pass may start on the arc).
    for q in points(&p) {
        let (dx, dy) = ((q.x.abs() - 2.0).max(0.0), (q.y.abs() - 2.0).max(0.0));
        assert!((dx * dx + dy * dy).sqrt() >= 3.0 - 1e-6, "{q}");
    }
}

/// A hole below the floor is cleared with the rest: the material above it must go.
#[test]
fn a_hole_below_the_floor_is_cleared_with_it() {
    // A pocket 16 x 16 down to 4 with a 6 x 6 hole on down to 2.
    let l = lathe(
        4,
        &[
            (0.0, 0.0),
            (20.0, 0.0),
            (20.0, 10.0),
            (8.0, 10.0),
            (8.0, 4.0),
            (3.0, 4.0),
            (3.0, 2.0),
            (0.0, 2.0),
        ],
        true,
    );
    let p = plan(&pocket(), &ctx(&l, &segment(4), None)).unwrap();
    assert_eq!(lowest(&p), 4.0);
    assert!(
        points(&p).iter().any(|q| q.x.abs().max(q.y.abs()) < 3.0),
        "the hole's area is cut"
    );
}

/// Part material above the floor inside the region (an undercut) is an error with its place,
/// never a cut into it.
#[test]
fn an_undercut_over_the_floor_is_an_error() {
    // The rim at 8, the floor out to 10 under a ceiling at 6.
    let l = lathe(
        4,
        &[
            (0.0, 0.0),
            (20.0, 0.0),
            (20.0, 10.0),
            (8.0, 10.0),
            (8.0, 6.0),
            (10.0, 6.0),
            (10.0, 4.0),
            (0.0, 4.0),
        ],
        true,
    );
    // The floor is the profile's last segment, a cap: face 6 · 4.
    let e = plan(&pocket(), &ctx(&l, &[24], None)).unwrap_err();
    assert_eq!(e.code, code::INVALID_VALUE, "{e}");
    assert!(e.message.contains("stands above the picked floor"), "{e}");
}
