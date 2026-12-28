//! M2b.6: picking in the 3D view, without a renderer: parts by their BVH, contours and
//! toolpath segments by screen distance, occlusion, ties, playback, hostile queries.

use super::camera::Camera;
use super::camera::StandardView;
use super::pick::PICK_RADIUS;
use super::pick::PickFilter;
use super::pick::PickScene;
use super::pick::Picked;
use super::pick::SegmentPick;
use super::playback::SimData;
use super::playback::SimFile;
use super::scene::BlockSpan;
use super::scene::Bounds;
use super::scene::Drawing;
use super::scene::Frame;
use super::scene::PathPoint;
use super::scene::Scene;
use super::scene::Solid;
use super::scene::Toolpath;
use super::*;
use pathcraft_engine::sim::seg;

/// A 10 mm cube; a drawing at its top (curve 0: the cube's top square, curve 1: a line at
/// x = 15); a toolpath of four segments at z 15 and z 5, segment 2 running through the cube's
/// footprint and across curve 1; G-code lines 10…13.
pub(super) fn scene() -> Scene {
    let vertices: Vec<[f32; 3]> = (0..8)
        .map(|i| [0, 1, 2].map(|k| if i >> k & 1 == 1 { 10.0 } else { 0.0 }))
        .collect();
    let t = [
        0, 2, 3, 0, 3, 1, 4, 5, 7, 4, 7, 6, 0, 1, 5, 0, 5, 4, 2, 6, 7, 2, 7, 3, 0, 4, 6, 0, 6, 2,
        1, 3, 7, 1, 7, 5,
    ];
    let triangles = t.as_chunks::<3>().0.to_vec();
    let sq = [[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0]];
    let mut lines: Vec<[[f32; 3]; 2]> = (0..4)
        .map(|i| {
            let (a, b) = (sq[i], sq[(i + 1) % 4]);
            [[a[0], a[1], 10.0], [b[0], b[1], 10.0]]
        })
        .collect();
    lines.push([[15.0, 0.0, 10.0], [15.0, 10.0, 10.0]]);
    // Segments: 0 rapid, 1 plunge, 2 cut (20, 10, 5) → (5, 5, 5), 3 cut (5, 5, 5) → (25, 0, 5).
    let points = [
        [20.0, 0.0, 15.0],
        [20.0, 10.0, 15.0],
        [20.0, 10.0, 5.0],
        [5.0, 5.0, 5.0],
        [25.0, 0.0, 5.0],
    ]
    .map(|tip| PathPoint {
        tip,
        axis: [0.0, 0.0, 1.0],
    })
    .to_vec();
    Scene {
        wcs_origin: None,
        instances: vec![],
        operation: None,
        rotary: None,
        setup: "top".into(),
        frame: Frame::Workpiece,
        stock: None,
        solids: vec![Solid {
            id: "cube".into(),
            vertices,
            triangles,
            faces: Vec::new(),
            planar_faces: Vec::new(),
            faces_sha256: String::new(),
            edges: Vec::new(),
            edges_note: None,
            face_kinds: Vec::new(),
        }],
        drawings: vec![Drawing {
            id: "outline".into(),
            lines,
            curves: vec![4, 1],
            circles: vec![],
            diameters: vec![],
        }],
        toolpath: Some(Toolpath {
            points,
            classes: vec![0, 2, 1, 1],
            totals: vec![],
            blocks: vec![BlockSpan {
                op: "op-1".into(),
                first: 0,
                count: 4,
            }],
            lines: vec![10, 11, 12, 13],
            line_files: vec![(0, 0)],
            file_names: [(0, "T1".to_owned())].into(),
        }),
    }
}

pub(super) fn top_camera() -> Camera {
    let mut c = Camera::default();
    c.set_view(StandardView::Top);
    c.fit(
        &Bounds {
            min: [0.0, 0.0, 0.0],
            max: [25.0, 10.0, 15.0],
        },
        1.0,
    );
    c
}

const TOL: f64 = 0.5;

fn all<'a>() -> PickFilter<'a> {
    PickFilter {
        solids: true,
        kinds: super::filter::PickKinds::all(),
        hidden: &[],
        only_op: None,
        off_ops: &[],
        hidden_parts: &[],
        playback: None,
    }
}

fn at(s: &mut PickScene, c: &Camera, p: [f64; 3], filter: PickFilter<'_>) -> Option<Picked> {
    let [x, y, _] = c.project(p, 1.0);
    s.pick(c, 1.0, [x, y], TOL, filter)
}

fn segment(p: Option<Picked>) -> SegmentPick {
    match p {
        Some(Picked::Segment(s)) => s,
        other => panic!("not a segment: {other:?}"),
    }
}

#[test]
fn the_part_under_the_pointer_is_hit_through_its_bvh_and_empty_space_is_nothing() {
    let mut s = PickScene::new(scene());
    let c = top_camera();
    let cube = Some(Picked::Part { id: "cube".into() });
    assert_eq!(at(&mut s, &c, [3.0, 7.0, 10.0], all()), cube);
    // The depth of the point does not matter: the ray runs along the view.
    assert_eq!(at(&mut s, &c, [3.0, 7.0, -50.0], all()), cube);
    // Beside everything.
    assert_eq!(at(&mut s, &c, [12.0, -3.0, 0.0], all()), None);
    // Part hidden: not picked.
    let no_solids = PickFilter {
        solids: false,
        ..all()
    };
    assert_eq!(at(&mut s, &c, [3.0, 7.0, 10.0], no_solids), None);
    // From the front, the right and the iso view: the centre of a face the eye sees.
    for (v, face) in [
        (StandardView::Front, [5.0, 0.0, 5.0]),
        (StandardView::Right, [10.0, 5.0, 5.0]),
        (StandardView::Iso, [5.0, 0.0, 5.0]),
    ] {
        let mut c = top_camera();
        c.set_view(v);
        assert_eq!(at(&mut s, &c, face, all()), cube, "{v:?}");
    }
    // In the iso view the cube's centre lies under its nearest corner, where the drawing's
    // square has a corner: the line on the surface wins.
    let mut iso = top_camera();
    iso.set_view(StandardView::Iso);
    assert!(matches!(
        at(&mut s, &iso, [5.0, 5.0, 5.0], all()),
        Some(Picked::Contour { curve: 0, .. })
    ));
}

#[test]
fn contours_and_segments_are_picked_within_the_pixel_radius() {
    let mut s = PickScene::new(scene());
    let c = top_camera();
    let curve1 = Some(Picked::Contour {
        part: "outline".into(),
        curve: 1,
    });
    assert_eq!(at(&mut s, &c, [15.0, 5.0, 10.0], all()), curve1);
    assert_eq!(at(&mut s, &c, [15.4, 1.0, 0.0], all()), curve1);
    // Just outside the radius: nothing.
    assert_eq!(at(&mut s, &c, [15.6, 1.0, 0.0], all()), None);
    // The cube's top edge is curve 0: on the cube, the line on its surface wins over it.
    assert_eq!(
        at(&mut s, &c, [9.8, 5.0, 10.0], all()),
        Some(Picked::Contour {
            part: "outline".into(),
            curve: 0
        })
    );
    // Segment 3, outside the cube: its class, operation and G-code line.
    let p = segment(at(&mut s, &c, [24.0, 0.25, 5.0], all()));
    assert_eq!(p.index, 3);
    assert_eq!(p.class, Some(MoveClass::Cut));
    assert_eq!(p.op.as_deref(), Some("op-1"));
    assert_eq!(p.line, Some((0, 13)));
    assert_eq!(p.file.as_deref(), Some("T1"));
    assert_eq!((p.from, p.to), ([5.0, 5.0, 5.0], [25.0, 0.0, 5.0]));
    assert_eq!(p.step, None);
    // The rapid at z 15.
    let p = segment(at(&mut s, &c, [20.0, 5.0, 0.0], all()));
    assert_eq!((p.index, p.class), (0, Some(MoveClass::Rapid)));
    // A hidden class is not picked.
    let hidden = [MoveClass::Cut];
    let f = PickFilter {
        hidden: &hidden,
        ..all()
    };
    assert_eq!(at(&mut s, &c, [24.0, 0.25, 5.0], f), None);
    // The radius is the pick radius in pixels times a pixel: a 400-point-high canvas.
    let mut v = View3d::new();
    v.camera = c;
    v.aspect = 1.0;
    let tol = v.pick_tolerance(400.0);
    assert!((tol - PICK_RADIUS * 2.0 * c.half_height / 400.0).abs() < 1e-12);
}

#[test]
fn a_surface_hides_what_lies_behind_it_and_ties_go_to_what_is_nearer() {
    let mut s = PickScene::new(scene());
    let c = top_camera();
    // Segment 2 runs at z 5 inside the cube's footprint: from above, the cube's top hides it.
    let inside = [8.0, 6.0, 5.0];
    assert_eq!(
        at(&mut s, &c, inside, all()),
        Some(Picked::Part { id: "cube".into() })
    );
    let no_solids = PickFilter {
        solids: false,
        ..all()
    };
    let p = segment(at(&mut s, &c, inside, no_solids));
    assert_eq!((p.index, p.line), (2, Some((0, 12))));
    // Where segment 2 crosses curve 1 (x = 15) both are under the pointer: the contour, at
    // z 10, is nearer to the eye than the segment at z 5.
    let cross = [15.0, 10.0 - 5.0 / 3.0, 7.0];
    assert_eq!(
        at(&mut s, &c, cross, all()),
        Some(Picked::Contour {
            part: "outline".into(),
            curve: 1
        })
    );
    // Seen from below, the segment is nearer.
    let mut below = c;
    below.pitch = -below.pitch;
    let p = segment(at(&mut s, &below, cross, no_solids));
    assert_eq!(p.index, 2);
    // From the front: segment 3's end, beside the cube.
    let mut front = c;
    front.set_view(StandardView::Front);
    let p = segment(at(&mut s, &front, [25.0, 0.0, 5.0], all()));
    assert_eq!(p.index, 3);
}

/// The playback path: rapid, feed, the jump to the next file; three steps.
fn sim() -> SimData {
    let pt = |x: f32, z: f32| PathPoint {
        tip: [x, 0.0, z],
        axis: [0.0, 0.0, 1.0],
    };
    SimData {
        setup: "top".into(),
        pass: true,
        files: vec![
            SimFile {
                name: "T1".into(),
                tool: Some(1),
            },
            SimFile {
                name: "T2".into(),
                tool: Some(2),
            },
        ],
        tools: vec![],
        points: vec![pt(30.0, 5.0), pt(40.0, 5.0), pt(40.0, -1.0), pt(30.0, 5.0)],
        classes: vec![seg::RAPID, seg::FEED, seg::JUMP],
        step_ends: vec![1, 2, 3],
        step_files: vec![0, 0, 1],
        step_lines: vec![7, 8, 1],
        tool_changes: vec![(0, 1), (2, 2)],
        max_stocks: 16,
        ..SimData::default()
    }
}

#[test]
fn during_playback_the_path_run_so_far_is_picked_with_its_step_and_line() {
    let mut s = PickScene::new(scene());
    let mut front = top_camera();
    front.set_view(StandardView::Front);
    front.fit(
        &Bounds {
            min: [0.0, 0.0, -1.0],
            max: [40.0, 10.0, 15.0],
        },
        1.0,
    );
    let data = sim();
    let play = |upto| PickFilter {
        solids: true,
        kinds: super::filter::PickKinds::all(),
        hidden: &[],
        only_op: None,
        off_ops: &[],
        hidden_parts: &[],
        playback: Some((&data, upto)),
    };
    // The feed down at x 40, run after two steps: step 2, T1 line 8.
    let p = segment(at(&mut s, &front, [40.0, 0.0, 2.0], play(2)));
    assert_eq!(
        (p.index, p.step, p.line, p.rapid),
        (1, Some(2), Some((0, 8)), false)
    );
    assert_eq!(p.op, None);
    // Not run yet: not drawn, not picked.
    assert_eq!(at(&mut s, &front, [40.0, 0.0, 2.0], play(1)), None);
    // The rapid; hidden with the rapids.
    let p = segment(at(&mut s, &front, [35.0, 0.0, 5.0], play(3)));
    assert_eq!((p.index, p.step, p.rapid), (0, Some(1), true));
    let rapids = [MoveClass::Rapid];
    let f = PickFilter {
        hidden: &rapids,
        ..play(3)
    };
    assert_eq!(at(&mut s, &front, [35.0, 0.0, 5.0], f), None);
    // The jump between files is no move: never picked (its chord runs from (40, -1) back).
    assert_eq!(at(&mut s, &front, [35.0, 0.0, 2.0], play(3)), None);
    // The preview is not picked while playback replaces it.
    assert_eq!(at(&mut s, &front, [25.0, 0.0, 5.0], play(3)), None);
    // With the playback path indexed (culling boxes), the same answers.
    s.set_playback(Some(&data));
    let p = segment(at(&mut s, &front, [40.0, 0.0, 2.0], play(2)));
    assert_eq!((p.index, p.step), (1, Some(2)));
    assert_eq!(at(&mut s, &front, [40.0, 0.0, 2.0], play(1)), None);
    assert_eq!(at(&mut s, &front, [35.0, 0.0, 2.0], play(3)), None);
    s.set_playback(None);
    assert_eq!(
        segment(at(&mut s, &front, [35.0, 0.0, 5.0], play(3))).index,
        0
    );
}

/// Rule 3: empty scenes, hostile queries and broken parts never panic and pick nothing.
#[test]
fn empty_scenes_and_hostile_queries_pick_nothing() {
    let c = top_camera();
    let mut empty = PickScene::new(Scene {
        instances: vec![],
        operation: None,
        rotary: None,
        setup: "top".into(),
        frame: Frame::Job,
        wcs_origin: None,
        stock: None,
        solids: vec![],
        drawings: vec![],
        toolpath: None,
    });
    assert_eq!(empty.pick(&c, 1.0, [0.0, 0.0], TOL, all()), None);
    let mut s = PickScene::new(scene());
    for (ndc, aspect, tol) in [
        ([f64::NAN, 0.0], 1.0, TOL),
        ([0.0, f64::INFINITY], 1.0, TOL),
        ([0.0, 0.0], 0.0, TOL),
        ([0.0, 0.0], f64::NAN, TOL),
        ([0.0, 0.0], 1.0, f64::INFINITY),
        ([0.0, 0.0], 1.0, -1.0),
        ([1e300, -1e300], 1.0, TOL),
    ] {
        assert_eq!(
            s.pick(&c, aspect, ndc, tol, all()),
            None,
            "{ndc:?} {aspect} {tol}"
        );
    }
    // A camera at the edge of its range still answers.
    let mut far = c;
    far.half_height = 1e7;
    far.depth_radius = 1e9;
    let _ = s.pick(&far, 1.0, [0.0, 0.0], 1e6, all());
    // A solid whose mesh does not build, a drawing without curve lists, a toolpath whose
    // blocks and lines are missing: nothing to pick, or a segment without operation and line.
    let mut broken = scene();
    broken.solids[0].triangles.clear();
    broken.drawings[0].curves.clear();
    if let Some(t) = &mut broken.toolpath {
        t.blocks.clear();
        t.lines.clear();
        t.line_files.clear();
    }
    let mut b = PickScene::new(broken);
    assert_eq!(at(&mut b, &c, [3.0, 7.0, 10.0], all()), None);
    assert_eq!(at(&mut b, &c, [15.0, 5.0, 10.0], all()), None);
    let p = segment(at(&mut b, &c, [24.0, 0.25, 5.0], all()));
    assert_eq!((p.op, p.line), (None, None));
    // A playback whose steps do not cover a segment, and a position past the path.
    let mut data = sim();
    data.step_ends = vec![1];
    let mut front = c;
    front.set_view(StandardView::Front);
    let f = PickFilter {
        solids: false,
        kinds: super::filter::PickKinds::all(),
        hidden: &[],
        only_op: None,
        off_ops: &[],
        hidden_parts: &[],
        playback: Some((&data, usize::MAX)),
    };
    let _ = at(&mut b, &front, [40.0, 0.0, 2.0], f);
    // Outlines of things that are not there are empty.
    assert!(b.outline(&Picked::Part { id: "nope".into() }).is_empty());
    assert!(
        b.outline(&Picked::Contour {
            part: "outline".into(),
            curve: 9
        })
        .is_empty()
    );
}

#[test]
fn outlines_show_the_whole_contour_the_segment_and_the_parts_box() {
    let s = PickScene::new(scene());
    let sq = s.outline(&Picked::Contour {
        part: "outline".into(),
        curve: 0,
    });
    assert_eq!(sq.len(), 4);
    assert_eq!(sq[0], [[0.0, 0.0, 10.0], [10.0, 0.0, 10.0]]);
    let line = s.outline(&Picked::Contour {
        part: "outline".into(),
        curve: 1,
    });
    assert_eq!(line, vec![[[15.0, 0.0, 10.0], [15.0, 10.0, 10.0]]]);
    let edges = s.outline(&Picked::Part { id: "cube".into() });
    assert_eq!(edges.len(), 12);
    for [a, b] in &edges {
        let differ = (0..3).filter(|&k| a[k] != b[k]).count();
        assert_eq!(differ, 1, "an edge of the box runs along one axis");
    }
}

#[test]
fn a_click_selects_and_ctrl_click_adds_or_removes_a_contour() {
    let contour = |part: &str, curve| Picked::Contour {
        part: part.into(),
        curve,
    };
    let mut sel = ViewSelection::default();
    sel.click(Some(&contour("a", 3)), false);
    assert_eq!(sel.contours, Some(("a".into(), vec![3])));
    sel.click(Some(&contour("a", 1)), true);
    sel.click(Some(&contour("a", 7)), true);
    assert_eq!(sel.contours, Some(("a".into(), vec![1, 3, 7])));
    sel.click(Some(&contour("a", 3)), true);
    assert_eq!(sel.contours, Some(("a".into(), vec![1, 7])));
    // Another drawing starts a new set.
    sel.click(Some(&contour("b", 0)), true);
    assert_eq!(sel.contours, Some(("b".into(), vec![0])));
    sel.click(Some(&contour("b", 0)), true);
    assert_eq!(sel.contours, None);
    // A plain click replaces everything; a part with Ctrl keeps the contours.
    sel.click(Some(&contour("a", 2)), false);
    sel.click(Some(&Picked::Part { id: "p".into() }), true);
    assert_eq!(sel.part.as_deref(), Some("p"));
    assert!(sel.contours.is_some());
    sel.click(Some(&Picked::Part { id: "q".into() }), false);
    assert_eq!((sel.part.as_deref(), &sel.contours), (Some("q"), &None));
    // Empty space clears, unless Ctrl is held.
    sel.click(None, true);
    assert!(!sel.is_empty());
    sel.click(None, false);
    assert!(sel.is_empty());
}

#[test]
fn the_view_keeps_contour_picks_across_reloads_while_the_drawing_has_them() {
    let mut v = View3d::new();
    v.set_pick_scene(PickScene::new(scene()));
    v.click(
        Some(Picked::Contour {
            part: "outline".into(),
            curve: 1,
        }),
        false,
    );
    assert_eq!(
        v.take_click().map(|c| c.toggle),
        Some(false),
        "the shell sees the click once"
    );
    assert_eq!(v.take_click(), None);
    v.set_pick_scene(PickScene::new(scene()));
    assert_eq!(v.selection().contours, Some(("outline".into(), vec![1])));
    // The drawing lost its second curve: the pick goes.
    let mut fewer = scene();
    fewer.drawings[0].curves = vec![5];
    v.set_pick_scene(PickScene::new(fewer));
    assert_eq!(v.selection().contours, None);
    // No scene: nothing selected, nothing picked, never a panic.
    v.load(Err(CommandError::new(code::NO_OPEN_JOB, "no job")));
    assert!(v.selection().is_empty());
    assert_eq!(v.pick([0.0, 0.0], 1.0), None);
    assert_eq!(v.screen_pos([0.0, 0.0, 0.0]), None);
}
