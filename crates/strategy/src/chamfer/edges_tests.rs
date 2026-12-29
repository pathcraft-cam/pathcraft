//! Chamfers on picked edges (M2j.16) of synthetic B-rep solids: a square boss standing in a
//! square pocket of a frame, its faces planar and numbered, its edges where two faces meet, as
//! a STEP part's import gives them.

use super::*;
use crate::PartEdge;
use crate::PartEdges;
use crate::plan;
use pathcraft_geom::Aabb3;
use pathcraft_geom::Vec3;
use pathcraft_job::Heights;
use pathcraft_job::OpKind;
use pathcraft_job::ToolAxis;
use pathcraft_mesh::Mesh;
use pathcraft_tool::Tool;
use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::sync::Arc;

/// A solid: its mesh, the triangles of face `k` the `edges.face_runs[k]` after those before
/// it, and its edges (each a segment between two vertices, with the faces it bounds).
struct Solid {
    mesh: Mesh,
    edges: PartEdges,
}

/// The solid of `faces`, each a list of triangles (counter-clockwise from outside); vertices
/// at one position are one, and every segment a face's boundary shares with another's is an
/// edge.
fn solid(faces: &[Vec<[Vec3; 3]>]) -> Solid {
    let mut vertices: Vec<Vec3> = Vec::new();
    let index = |v: Vec3, vertices: &mut Vec<Vec3>| match vertices.iter().position(|w| *w == v) {
        Some(i) => i as u32,
        None => {
            vertices.push(v);
            (vertices.len() - 1) as u32
        }
    };
    let mut triangles = Vec::new();
    let mut face_runs = Vec::new();
    let mut bounds: BTreeMap<(u32, u32), BTreeSet<usize>> = BTreeMap::new();
    for (f, tris) in faces.iter().enumerate() {
        face_runs.push(tris.len());
        let mut dir: BTreeSet<(u32, u32)> = BTreeSet::new();
        for t in tris {
            let idx = [
                index(t[0], &mut vertices),
                index(t[1], &mut vertices),
                index(t[2], &mut vertices),
            ];
            triangles.push(idx);
            for k in 0..3 {
                dir.insert((idx[k], idx[(k + 1) % 3]));
            }
        }
        for &(a, b) in &dir {
            if !dir.contains(&(b, a)) {
                bounds.entry((a.min(b), a.max(b))).or_default().insert(f);
            }
        }
    }
    let edges = bounds
        .into_iter()
        .map(|((a, b), fs)| PartEdge {
            vertices: vec![a, b],
            faces: fs.into_iter().collect(),
        })
        .collect();
    Solid {
        mesh: Mesh::new(vertices, triangles).unwrap(),
        edges: PartEdges { edges, face_runs },
    }
}

/// The square `[x0, y0, x1, y1]` grown by `d`, its corners counter-clockwise at height `z`.
fn corners([x0, y0, x1, y1]: [f64; 4], d: f64, z: f64) -> [Vec3; 4] {
    [
        Vec3::new(x0 - d, y0 - d, z),
        Vec3::new(x1 + d, y0 - d, z),
        Vec3::new(x1 + d, y1 + d, z),
        Vec3::new(x0 - d, y1 + d, z),
    ]
}

/// The quad `a b c d` as two triangles.
fn quad(a: Vec3, b: Vec3, c: Vec3, d: Vec3) -> [[Vec3; 3]; 2] {
    [[a, b, c], [a, c, d]]
}

/// The four side faces of square `sq` down its `profile` (each `(grown by, height)`, from the
/// top), facing out of the square (`out`) or into it.
fn sides(sq: [f64; 4], profile: &[(f64, f64)], out: bool) -> Vec<Vec<[Vec3; 3]>> {
    (0..4)
        .map(|k| {
            let mut face = Vec::new();
            for w in profile.windows(2) {
                let (hi, lo) = (corners(sq, w[0].0, w[0].1), corners(sq, w[1].0, w[1].1));
                let (a, b) = (k, (k + 1) % 4);
                let q = if out {
                    quad(lo[a], lo[b], hi[b], hi[a])
                } else {
                    quad(lo[b], lo[a], hi[a], hi[b])
                };
                face.extend(q);
            }
            face
        })
        .collect()
}

/// The ring between square `outer` and square `inner` grown by `d`, at height `z`, facing up.
fn ring(outer: [f64; 4], inner: [f64; 4], d: f64, z: f64) -> Vec<[Vec3; 3]> {
    let (o, i) = (corners(outer, 0.0, z), corners(inner, d, z));
    (0..4)
        .flat_map(|k| {
            let n = (k + 1) % 4;
            quad(o[k], o[n], i[n], i[k])
        })
        .collect()
}

const FRAME: [f64; 4] = [0.0, 0.0, 40.0, 40.0];
const BOSS: [f64; 4] = [15.0, 15.0, 25.0, 25.0];

/// A frame 40 × 40 × 10 with a square pocket `pocket` (floor at `floor`) round a boss 10 × 10
/// up to 10, its sides down `boss` (as [`sides`]' profile, ending at the floor). Faces: 0 the
/// bottom, 1–4 the outer walls, 5 the frame's top, 6–9 the pocket's walls, 10 its floor, 11–14
/// the boss's sides, 15 its top.
fn boss_in_pocket(pocket: [f64; 4], floor: f64, boss: &[(f64, f64)]) -> Solid {
    let mut faces: Vec<Vec<[Vec3; 3]>> = Vec::new();
    let b = corners(FRAME, 0.0, 0.0);
    faces.push(quad(b[0], b[3], b[2], b[1]).to_vec());
    faces.extend(sides(FRAME, &[(0.0, 10.0), (0.0, 0.0)], true));
    faces.push(ring(FRAME, pocket, 0.0, 10.0));
    faces.extend(sides(pocket, &[(0.0, 10.0), (0.0, floor)], false));
    let foot = boss.last().map_or(0.0, |p| p.0);
    faces.push(ring(pocket, BOSS, foot, floor));
    faces.extend(sides(BOSS, boss, true));
    let t = corners(BOSS, 0.0, 10.0);
    faces.push(quad(t[0], t[1], t[2], t[3]).to_vec());
    solid(&faces)
}

/// The edges of `s` whose two faces are `a` and `b`.
fn between(s: &Solid, a: usize, b: usize) -> Vec<u32> {
    s.edges
        .edges
        .iter()
        .enumerate()
        .filter(|(_, e)| e.faces == [a.min(b), a.max(b)])
        .map(|(i, _)| i as u32)
        .collect()
}

/// The boss's top edges: between its top (15) and its sides (11–14).
fn boss_top(s: &Solid) -> Vec<u32> {
    (11..15).flat_map(|f| between(s, f, 15)).collect()
}

/// A 90° chamfer mill of 12 mm with a 2 mm tip flat: a = 1, tan θ = 1, flank 5 mm high.
fn tool() -> Tool {
    Tool {
        number: 3,
        name: "bevel".into(),
        cutter: Cutter::Chamfer {
            d: 12.0,
            angle: 90.0,
            tip_d: 2.0,
        },
        measured_d: None,
        flute_length: 10.0,
        shank_d: 6.0,
        stickout: 30.0,
        gauge_length: 70.0,
        flutes: 2,
        center_cutting: true,
        max_ramp_angle: None,
        holder: vec![],
    }
}

/// The edges `picked` of `s` picked, on a stock the frame's box.
fn ctx(s: &Solid, picked: &[u32]) -> Context {
    Context {
        op_pointer: "/setups/0/operations/0".into(),
        setup_pointer: "/setups/0".into(),
        tool: tool(),
        tool_axis: ToolAxis::default(),
        stock: Aabb3 {
            min: Vec3::new(0.0, 0.0, 0.0),
            max: Vec3::new(40.0, 40.0, 10.0),
        },
        wcs_origin: Vec3::ZERO,
        part_top: Some(10.0),
        heights: Heights::default(),
        min_core: pathcraft_job::MIN_CORE_DEFAULT,
        safe_z: 15.0,
        planar: None,
        solid: Some(Arc::new(s.mesh.clone())),
        select: Selection::Edges(picked.to_vec()),
        wants_leads: false,
        keep_down: false,
        helix_r: None,
        material: None,
        cancel: Default::default(),
        fixtures: Vec::new(),
        feed_cap: None,
        faces: None,
        part_edges: Some(Arc::new(s.edges.clone())),
    }
}

/// A chamfer 1 mm wide, the tip 0.5 mm below the bevel.
fn chamfer(side: ChamferSide) -> OpKind {
    OpKind::Chamfer(Chamfer {
        width: 1.0,
        tip_offset: 0.5,
        side,
        direction: CutDirection::Climb,
    })
}

/// The error of planning `side` on `picked` of `s`, checked for its code, place and words.
fn refused(s: &Solid, picked: &[u32], side: ChamferSide, code: &str, at: &str, says: &[&str]) {
    let e = plan(&chamfer(side), &ctx(s, picked)).unwrap_err();
    assert_eq!(e.code, code, "{e:?}");
    assert_eq!(e.pointer, format!("/setups/0/operations/0{at}"), "{e:?}");
    for w in says {
        assert!(e.message.contains(w), "{w}: {e:?}");
    }
}

/// The boss's top edges in a wide pocket 5 deep: the bevel runs round the boss, the tip 1.5 mm
/// below its top and the centre the cone's 1.5 mm off its sides.
#[test]
fn a_bosss_top_edges_are_bevelled_outside() {
    let s = boss_in_pocket([5.0, 5.0, 35.0, 35.0], 5.0, &[(0.0, 10.0), (0.0, 5.0)]);
    let top = boss_top(&s);
    assert_eq!(top.len(), 4);
    let p = plan(&chamfer(ChamferSide::Outside), &ctx(&s, &top)).unwrap();
    assert!(p.diagnostics.is_empty(), "{:?}", p.diagnostics);
    let cut: Vec<_> = p
        .toolpath
        .chains
        .iter()
        .flat_map(|c| c.points.split_last().map_or(&[][..], |(_, cut)| cut))
        .collect();
    assert!(!cut.is_empty());
    for q in cut {
        assert!((q.z - (8.5 + WALL_MARGIN)).abs() < 1e-9, "{q:?}");
        let dx = (q.x - 20.0).abs() - 5.0;
        let dy = (q.y - 20.0).abs() - 5.0;
        let (dx, dy) = (dx.max(0.0), dy.max(0.0));
        let d = (dx * dx + dy * dy).sqrt();
        assert!((d - (1.5 + WALL_MARGIN)).abs() < 1e-5, "{q:?}: {d}");
    }
}

/// A side the faces contradict would put the tool into the part: an error naming both.
#[test]
fn a_side_the_faces_contradict_is_an_error() {
    let s = boss_in_pocket([5.0, 5.0, 35.0, 35.0], 5.0, &[(0.0, 10.0), (0.0, 5.0)]);
    refused(
        &s,
        &boss_top(&s),
        ChamferSide::Inside,
        code::INVALID_VALUE,
        "/kind/chamfer/side",
        &[
            "bound the part's material",
            "lies outside",
            "`inside` would put the tool",
        ],
    );
    // The pocket's rim bounds a cavity.
    let rim: Vec<u32> = (6..10).flat_map(|f| between(&s, 5, f)).collect();
    assert_eq!(rim.len(), 4);
    refused(
        &s,
        &rim,
        ChamferSide::Outside,
        code::INVALID_VALUE,
        "/kind/chamfer/side",
        &[
            "bound a cavity",
            "lies inside",
            "`outside` would put the tool",
        ],
    );
}

/// Loops of both sides in one operation are an error, whichever side it names.
#[test]
fn both_sides_in_one_operation_are_an_error() {
    let s = boss_in_pocket([5.0, 5.0, 35.0, 35.0], 5.0, &[(0.0, 10.0), (0.0, 5.0)]);
    let mut both = boss_top(&s);
    both.extend((6..10).flat_map(|f| between(&s, 5, f)));
    for side in [ChamferSide::Outside, ChamferSide::Inside] {
        refused(
            &s,
            &both,
            side,
            code::INVALID_VALUE,
            "/kind/chamfer/side",
            &[
                "both the part's material",
                "and a cavity",
                "an operation of its own",
            ],
        );
    }
}

/// A step floor 1.2 mm below the edge: the bevel (1 mm) fits the wall, the tip (0.5 mm below
/// it) does not, an error at the tip offset naming both heights.
#[test]
fn the_tip_below_the_walls_foot_is_an_error() {
    let s = boss_in_pocket([5.0, 5.0, 35.0, 35.0], 8.8, &[(0.0, 10.0), (0.0, 8.8)]);
    refused(
        &s,
        &boss_top(&s),
        ChamferSide::Outside,
        code::INVALID_VALUE,
        "/kind/chamfer/tip_offset",
        &["ends at 8.800", "the tip runs at 8.499"],
    );
    // A bevel deeper than the wall stays outside the reference's scope.
    let s = boss_in_pocket([5.0, 5.0, 35.0, 35.0], 9.5, &[(0.0, 10.0), (0.0, 9.5)]);
    refused(
        &s,
        &boss_top(&s),
        ChamferSide::Outside,
        code::UNSUPPORTED,
        "/geometry/select/edges",
        &["deeper than the wall below it"],
    );
}

/// The pocket's wall 3 mm from the boss stands within the cone's reach (1.5 mm centre and
/// 2.5 mm of flank at the top): an error with its place, though the boss's sides reach the
/// tip; 10 mm off, the same edges plan.
#[test]
fn the_part_within_the_cones_reach_is_an_error() {
    let s = boss_in_pocket([12.0, 12.0, 28.0, 28.0], 5.0, &[(0.0, 10.0), (0.0, 5.0)]);
    refused(
        &s,
        &boss_top(&s),
        ChamferSide::Outside,
        code::INVALID_VALUE,
        "/geometry/select/edges",
        &["stands within the tool's reach", "above the tip at 8.499"],
    );
    let s = boss_in_pocket([5.0, 5.0, 35.0, 35.0], 5.0, &[(0.0, 10.0), (0.0, 5.0)]);
    assert!(plan(&chamfer(ChamferSide::Outside), &ctx(&s, &boss_top(&s))).is_ok());
}

/// Three picked edges at a vertex: the boss's top and one of its corners.
#[test]
fn three_edges_at_a_vertex_are_unsupported() {
    let s = boss_in_pocket([5.0, 5.0, 35.0, 35.0], 5.0, &[(0.0, 10.0), (0.0, 5.0)]);
    let mut picked = boss_top(&s);
    picked.extend(between(&s, 11, 12));
    refused(
        &s,
        &picked,
        ChamferSide::Outside,
        code::UNSUPPORTED,
        "/geometry/select/edges",
        &["three or more picked edges meet"],
    );
}

/// The boss's sides curve out below 7.5 (each one face of a vertical and a sloped facet): no
/// vertical wall below the edges, `unsupported`.
#[test]
fn a_curved_wall_is_unsupported() {
    let s = boss_in_pocket(
        [5.0, 5.0, 35.0, 35.0],
        5.0,
        &[(0.0, 10.0), (0.0, 7.5), (1.0, 5.0)],
    );
    refused(
        &s,
        &boss_top(&s),
        ChamferSide::Outside,
        code::UNSUPPORTED,
        "/geometry/select/edges",
        &["neither a horizontal face above nor a vertical wall below"],
    );
}

/// An edge through a vertex past the mesh, or bounding a face past the runs, is an error at its
/// entry, never skipped.
#[test]
fn an_edge_past_the_mesh_is_an_error() {
    let s = boss_in_pocket([5.0, 5.0, 35.0, 35.0], 5.0, &[(0.0, 10.0), (0.0, 5.0)]);
    let top = boss_top(&s);
    let mut bad = s.edges.clone();
    bad.edges[top[1] as usize].vertices.push(u32::MAX);
    let mut c = ctx(&s, &top);
    c.part_edges = Some(Arc::new(bad));
    let e = plan(&chamfer(ChamferSide::Outside), &c).unwrap_err();
    assert_eq!(e.code, code::INVALID_VALUE, "{e:?}");
    assert_eq!(e.pointer, "/setups/0/operations/0/geometry/select/edges/1");
    assert!(e.message.contains("vertex 4294967295"), "{e:?}");
    let mut bad = s.edges.clone();
    bad.edges[top[2] as usize].faces.push(99);
    c.part_edges = Some(Arc::new(bad));
    let e = plan(&chamfer(ChamferSide::Outside), &c).unwrap_err();
    assert_eq!(e.pointer, "/setups/0/operations/0/geometry/select/edges/2");
    assert!(e.message.contains("face 99"), "{e:?}");
}

/// An inner line that touches or comes within `RADIAL_TOL` of another line meets it, as the
/// reference's `MEET_TOL` reads it: two holes 2 (r + width) apart, whose inner circles are
/// tangent, are refused like a crossing; lines 2 · `RADIAL_TOL` apart are not.
#[test]
fn lines_that_touch_or_nearly_touch_meet() {
    use super::edges::near_or_crossing as meets;
    use pathcraft_geom::Vec2;
    use pathcraft_mesh::cylinder::RADIAL_TOL;
    let v = Vec2::new;
    // Crossing, and two tangent circles' facets touching at a point.
    assert!(meets(v(0.0, -1.0), v(0.0, 1.0), v(-1.0, 0.0), v(1.0, 0.0)));
    assert!(meets(v(0.0, -1.0), v(0.0, 1.0), v(0.0, 0.0), v(1.0, 0.0)));
    // Collinear and overlapping, and parallel within the tolerance.
    assert!(meets(v(0.0, 0.0), v(2.0, 0.0), v(1.0, 0.0), v(3.0, 0.0)));
    assert!(meets(
        v(0.0, 0.0),
        v(2.0, 0.0),
        v(0.0, RADIAL_TOL / 2.0),
        v(2.0, RADIAL_TOL / 2.0)
    ));
    // Clear of each other.
    assert!(!meets(
        v(0.0, 0.0),
        v(2.0, 0.0),
        v(0.0, 2.0 * RADIAL_TOL),
        v(2.0, 2.0 * RADIAL_TOL)
    ));
    assert!(!meets(v(0.0, 0.0), v(1.0, 0.0), v(2.0, -1.0), v(2.0, 1.0)));
}

/// A pocket 1 mm from the frame's outer edge: the inside bevel's inner line, 1 mm out from the
/// pocket's top edge, lies on the outer edge of the top face (within `RADIAL_TOL`), which the
/// reference refuses, so the strategy does too; 0.01 mm further in it plans.
#[test]
fn a_bevel_on_another_edge_of_the_top_face_is_unsupported() {
    let pocket_top = |s: &Solid| -> Vec<u32> { (6..10).flat_map(|f| between(s, f, 5)).collect() };
    for x in [1.0, 1.0005] {
        let s = boss_in_pocket([x, x, 40.0 - x, 40.0 - x], 5.0, &[(0.0, 10.0), (0.0, 5.0)]);
        refused(
            &s,
            &pocket_top(&s),
            ChamferSide::Inside,
            code::UNSUPPORTED,
            "/geometry/select/edges",
            &["the bevels meet each other or another edge of the top face"],
        );
    }
    let s = boss_in_pocket([1.01, 1.01, 38.99, 38.99], 5.0, &[(0.0, 10.0), (0.0, 5.0)]);
    let p = plan(&chamfer(ChamferSide::Inside), &ctx(&s, &pocket_top(&s)));
    assert!(p.is_ok(), "{p:?}");
}

/// A closed picked edge whose seam another picked edge ends at is refused with that cause,
/// never walked into the other edges.
#[test]
fn a_closed_edges_seam_shared_with_other_picked_edges_is_unsupported() {
    let s = boss_in_pocket([5.0, 5.0, 35.0, 35.0], 5.0, &[(0.0, 10.0), (0.0, 5.0)]);
    let top = boss_top(&s);
    let mut edges = s.edges.clone();
    // The boss's top as one closed edge, its seam where the first top edge starts.
    let mut ring: Vec<u32> = Vec::new();
    let seam = edges.edges[top[0] as usize].vertices[0];
    for &t in &top {
        ring.extend_from_slice(&edges.edges[t as usize].vertices);
    }
    ring.push(seam);
    let faces = edges.edges[top[0] as usize].faces.clone();
    edges.edges.push(crate::PartEdge {
        vertices: vec![seam, ring[1], seam],
        faces,
    });
    let closed = (edges.edges.len() - 1) as u32;
    let mut c = ctx(&s, &[closed, top[0], top[1], top[2], top[3]]);
    c.part_edges = Some(Arc::new(edges));
    let e = plan(&chamfer(ChamferSide::Outside), &c).unwrap_err();
    assert_eq!(e.code, code::UNSUPPORTED, "{e:?}");
    assert!(
        e.message
            .contains("a closed picked edge and other picked edges meet"),
        "{e:?}"
    );
}
