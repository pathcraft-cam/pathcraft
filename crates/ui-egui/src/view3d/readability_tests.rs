//! Tests of the preview's readability (M2b.21, UX-14, review findings V1, V3 and K3): the view
//! buttons with their names, one operation shown alone, the others hidden, as a mask
//! (the segments counted per operation), rapids dashed and hidden by the legend, the fit after
//! a setup's first calculation, and the view reloading without *Reload view*.

use super::buffers::OpFocus;
use super::buffers::SceneBuffers;
use super::buffers::Shade;
use super::playback_tests::shell_with;
use super::playback_tests::two_ops_job;
use super::scene::BlockSpan;
use super::scene::Bounds;
use super::scene::PathPoint;
use super::scene::Toolpath;
use super::*;
use crate::Shell;
use crate::harness::EngineDispatch;
use crate::harness::Harness;
use crate::harness::MemHost;
use crate::harness::NodeT;
use crate::harness::Queryable;
use egui::accesskit::Role;
use serde_json::json;

/// The code (class and operation slot) of line vertex `v`.
fn code_of(b: &SceneBuffers, v: u32) -> u32 {
    let at = v as usize * buffers::LINE_VERTEX_BYTES + 12;
    u32::from_le_bytes(b.lines[at..at + 4].try_into().unwrap())
}

/// The first vertex of each index pair of `indices`.
fn firsts(indices: &[u8]) -> Vec<u32> {
    indices
        .chunks(8)
        .map(|c| u32::from_le_bytes(c[..4].try_into().unwrap()))
        .collect()
}

/// How the shader draws each toolpath segment, counted per operation slot (0: none):
/// `[full, dimmed, hidden]` (nothing is dimmed since D62's review: an operation is shown alone,
/// the others hidden).
fn shades(b: &SceneBuffers, segments: usize, visible: u32, focus: OpFocus) -> Vec<[usize; 3]> {
    let mut out = vec![[0; 3]; b.ops.len() + 1];
    for v in firsts(&b.line_indices).into_iter().take(segments) {
        let code = code_of(b, v);
        let (_, slot) = buffers::split_code(code);
        let k = match buffers::shade(code, visible, focus) {
            Shade::Full => 0,
            Shade::Hidden => 2,
        };
        out[slot as usize][k] += 1;
    }
    out
}

/// Six segments in two operations (`a`: a rapid and two cuts; `b`: a rapid, a cut and a
/// plunge) along a tilted tool axis (rule 7: nothing here reads it), with a stock.
fn two_op_scene() -> Scene {
    let points = (0..7)
        .map(|i| PathPoint {
            tip: [i as f32, (i % 2) as f32, 5.0 - i as f32 * 0.5],
            axis: [0.6, 0.0, 0.8],
        })
        .collect();
    let classes = [
        MoveClass::Rapid,
        MoveClass::Cut,
        MoveClass::Cut,
        MoveClass::Rapid,
        MoveClass::Cut,
        MoveClass::Plunge,
    ]
    .map(|c| c.id())
    .to_vec();
    Scene {
        instances: vec![],
        operation: None,
        rotary: None,
        setup: "top".into(),
        frame: Frame::Workpiece,
        wcs_origin: None,
        stock: Some(Bounds {
            min: [0.0, 0.0, 0.0],
            max: [6.0, 1.0, 5.0],
        }),
        solids: vec![],
        drawings: vec![],
        toolpath: Some(Toolpath {
            points,
            classes,
            totals: vec![],
            blocks: vec![
                BlockSpan {
                    op: "a".into(),
                    first: 0,
                    count: 3,
                },
                BlockSpan {
                    op: "b".into(),
                    first: 3,
                    count: 3,
                },
            ],
            lines: vec![],
            line_files: vec![],
            file_names: Default::default(),
        }),
    }
}

/// M2b.21: each toolpath vertex carries its operation's slot, so one operation alone is a mask:
/// the segments of each operation are counted under every choice, and the stock's edges (no
/// operation) are never touched by it.
#[test]
fn isolating_an_operation_is_a_mask_counted_per_operation() {
    let b = buffers::build(&two_op_scene()).unwrap();
    assert_eq!(
        b.ops,
        [
            buffers::OpSegments {
                op: "a".into(),
                segments: 3
            },
            buffers::OpSegments {
                op: "b".into(),
                segments: 3
            },
        ]
    );
    let all = buffers::visible_mask(&[], true, true);
    let none = OpFocus::default();
    assert_eq!(shades(&b, 6, all, none), [[0; 3], [3, 0, 0], [3, 0, 0]]);
    // Operation a alone: b's three segments hidden.
    let only_a = OpFocus {
        slot: 1,
        ..OpFocus::default()
    };
    assert_eq!(shades(&b, 6, all, only_a), [[0; 3], [3, 0, 0], [0, 0, 3]]);
    // Operation b alone: a's segments hidden.
    let only_b = OpFocus {
        slot: 2,
        ..OpFocus::default()
    };
    assert_eq!(shades(&b, 6, all, only_b), [[0; 3], [0, 0, 3], [3, 0, 0]]);
    // The legend's mask and the focus together: rapids hidden as well.
    let no_rapids = buffers::visible_mask(&[MoveClass::Rapid], true, true);
    assert_eq!(
        shades(&b, 6, no_rapids, only_b),
        [[0; 3], [0, 0, 3], [2, 0, 1]]
    );
    // The stock's 12 edges have no operation: drawn in full whatever is in focus.
    for v in firsts(&b.line_indices).into_iter().skip(6) {
        let code = code_of(&b, v);
        assert_eq!(buffers::split_code(code), (buffers::CLASS_STOCK, 0));
        for f in [none, only_a, only_b] {
            assert_eq!(buffers::shade(code, all, f), Shade::Full);
        }
    }
}

/// The levels of detail simplify within runs of one class and one operation: no simplified
/// segment spans two operations, so the mask means the same at every level.
#[test]
fn levels_of_detail_keep_the_operations_apart() {
    let n = buffers::LOD_MIN_SEGMENTS + 10_000;
    let points = (0..=n)
        .map(|i| PathPoint {
            tip: [i as f32 * 0.01, 0.0, 0.0],
            axis: [0.0, 0.0, 1.0],
        })
        .collect();
    let half = n / 2 + 7;
    let scene = Scene {
        toolpath: Some(Toolpath {
            points,
            classes: vec![MoveClass::Cut.id(); n],
            totals: vec![],
            blocks: vec![
                BlockSpan {
                    op: "first".into(),
                    first: 0,
                    count: half,
                },
                BlockSpan {
                    op: "second".into(),
                    first: half,
                    count: n - half,
                },
            ],
            lines: vec![],
            line_files: vec![],
            file_names: Default::default(),
        }),
        stock: None,
        ..two_op_scene()
    };
    let b = buffers::build(&scene).unwrap();
    assert_eq!(b.ops.iter().map(|o| o.segments).sum::<usize>(), n);
    assert!(!b.lods.is_empty());
    for lod in &b.lods {
        let mut slots = [false; 3];
        for pair in lod.indices.chunks(8) {
            let a = u32::from_le_bytes(pair[..4].try_into().unwrap());
            let z = u32::from_le_bytes(pair[4..].try_into().unwrap());
            // Segments a..z, each with the code of its first vertex.
            let code = code_of(&b, a);
            assert_eq!(code_of(&b, z - 1), code, "{a}..{z}");
            slots[buffers::split_code(code).1 as usize] = true;
        }
        assert_eq!(slots, [false, true, true]);
    }
}

/// Rapids are drawn dashed (K3: not by colour alone), the preview's and the playback's, and
/// a click on their entry in the 3D view's colour key hides them, dimmed and struck through,
/// and the next shows them again (M2i.2); nothing is rebuilt and no command runs. The key
/// folds to one chip and unfolds again, and what it hid stays hidden meanwhile.
#[test]
fn rapids_are_dashed_and_their_key_entry_hides_and_shows_them() {
    use crate::view3d::{KEY_FOLD, KEY_HIDE, KEY_SHOW, KEY_UNFOLD};
    let dashed = buffers::dashed_mask();
    assert_eq!(
        dashed,
        1 << MoveClass::Rapid.id() | 1 << playback::sim_class(MoveClass::Rapid)
    );
    let mut h = shell_with(two_ops_job());
    h.get_by_label("Calculate all").click();
    h.run();
    let ViewState::Ready(l) = h.state().view().state().clone() else {
        panic!("{:?}", h.state().view().state());
    };
    let total = |c: MoveClass| l.totals.iter().find(|t| t.class == c).unwrap().segments;
    let rapids = total(MoveClass::Rapid);
    let cuts = total(MoveClass::Cut);
    assert!(rapids > 0 && cuts > 0);
    let count_hidden = |h: &Harness<'_, Shell>| -> usize {
        shades(
            &l.buffers,
            l.segments,
            h.state().view().visible_mask(),
            h.state().view().op_focus(),
        )
        .iter()
        .map(|c| c[2])
        .sum()
    };
    assert_eq!(count_hidden(&h), 0);
    let commands = h.state().log().len();
    // The job tree has no row for the move classes: the key is their switch.
    assert!(h.query_by_label("Toolpath display").is_none());
    h.get_by_label(&format!("{KEY_HIDE}Rapid")).click();
    h.run();
    assert!(h.state().view().is_hidden(MoveClass::Rapid));
    assert_eq!(count_hidden(&h), rapids);
    // The hidden entry says what a click does now; the other classes' still hide.
    assert!(h.query_by_label(&format!("{KEY_HIDE}Rapid")).is_none());
    h.get_by_label(&format!("{KEY_HIDE}Cut")).click();
    h.run();
    assert_eq!(count_hidden(&h), rapids + cuts);
    // Folded to its chip, the key hides nothing more and nothing less.
    h.get_by_label(KEY_FOLD).click();
    h.run();
    assert!(h.state().view().key_folded());
    assert!(h.query_by_label(&format!("{KEY_SHOW}Rapid")).is_none());
    assert_eq!(count_hidden(&h), rapids + cuts);
    h.get_by_label(KEY_UNFOLD).click();
    h.run();
    assert!(!h.state().view().key_folded());
    h.get_by_label(&format!("{KEY_SHOW}Rapid")).click();
    h.run();
    h.get_by_label(&format!("{KEY_SHOW}Cut")).click();
    h.run();
    assert!(!h.state().view().is_hidden(MoveClass::Rapid));
    assert_eq!(count_hidden(&h), 0);
    // A mask: no command, and the same buffers.
    assert_eq!(h.state().log().len(), commands);
    let ViewState::Ready(now) = h.state().view().state() else {
        panic!()
    };
    assert!(std::sync::Arc::ptr_eq(&now.buffers, &l.buffers));
}

/// The segments of each operation as the view draws them now: `[full, dimmed, hidden]` by
/// slot.
pub(crate) fn drawn(h: &Harness<'_, Shell>) -> Vec<[usize; 3]> {
    let v = h.state().view();
    let ViewState::Ready(l) = v.state() else {
        panic!("{:?}", v.state());
    };
    shades(&l.buffers, l.segments, v.visible_mask(), v.op_focus())
}

/// M2b.21 (V3): from the job tree's operation rows, one operation's toolpath is shown alone,
/// and all again; each a mask over the same buffers, with the segments of each operation
/// counted, and no command run. (The 3D view's own *Operations shown* list went with M2h.10:
/// the eyes cover it.)
#[test]
fn an_operation_is_shown_alone_from_the_tree() {
    let mut h = shell_with(two_ops_job());
    h.get_by_label("Calculate all").click();
    h.run();
    let ops = h.state().view().operations().to_vec();
    assert_eq!(
        ops.iter().map(|o| o.op.as_str()).collect::<Vec<_>>(),
        ["op-1", "op-2"]
    );
    let (n1, n2) = (ops[0].segments, ops[1].segments);
    assert!(n1 > 0 && n2 > 0);
    let ViewState::Ready(l) = h.state().view().state().clone() else {
        panic!()
    };
    // Segments of no operation (moves between them, if any) are always drawn in full.
    let free = l.segments - n1 - n2;
    assert_eq!(drawn(&h), [[free, 0, 0], [n1, 0, 0], [n2, 0, 0]]);
    let commands = h.state().log().len();

    // The 3D view has no list of the operations shown (M2h.10).
    assert!(h.query_by_label("Operations shown").is_none());

    // The job tree: an operation's row has a menu with the same choices (M2f.5).
    h.get_by_label("Operation op-1").click_secondary();
    h.run();
    h.get_by_label(SHOW_ONLY_OP).click();
    h.run();
    assert_eq!(drawn(&h), [[free, 0, 0], [n1, 0, 0], [0, 0, n2]]);
    h.get_by_label("Operation op-2").click_secondary();
    h.run();
    h.get_by_label(SHOW_ALL_OPS).click();
    h.run();
    assert_eq!(h.state().view().focus(), None);

    // Nothing ran and nothing was rebuilt.
    assert_eq!(h.state().log().len(), commands);
    let ViewState::Ready(now) = h.state().view().state() else {
        panic!()
    };
    assert!(std::sync::Arc::ptr_eq(&now.buffers, &l.buffers));
    assert_eq!(now.generation, l.generation);

    // With one operation alone, a segment of the other is not picked.
    h.get_by_label("Operation op-1").click_secondary();
    h.run();
    h.get_by_label(SHOW_ONLY_OP).click();
    h.run();
    let view = h.state_mut().view_mut();
    let mut hits = std::collections::BTreeSet::new();
    for i in -20..=20 {
        for j in -20..=20 {
            let ndc = [f64::from(i) / 20.0, f64::from(j) / 20.0];
            if let Some(Picked::Segment(s)) = view.pick(ndc, 5.0) {
                hits.insert(s.op.unwrap_or_default());
            }
        }
    }
    assert_eq!(hits, std::collections::BTreeSet::from(["op-1".to_owned()]));
}

/// M2b.21 (V1), M2g.11, M2g.12: the view's orientation and fitting are the view cube's, buttons
/// by their names at every window size; the row holds no view buttons.
#[test]
fn the_view_buttons_carry_their_names() {
    for size in [[1280.0, 800.0], [800.0, 600.0]] {
        let stl = crate::tests::box_stl();
        let mut host = MemHost::default();
        host.files.insert("part.stl".into(), stl.clone());
        let shell = Shell::new(Box::new(EngineDispatch::new(host)));
        let mut h = crate::harness::harness_sized(shell, size);
        h.state_mut()
            .call("job.open", json!({ "job": crate::tests::facing_job(&stl) }))
            .unwrap();
        h.state_mut().refresh();
        h.run();
        h.run();
        for name in [
            "Top",
            "Front",
            "Right",
            "Iso",
            crate::view3d::TURN_LEFT,
            crate::view3d::TILT_UP,
            crate::view3d::VIEW_OPTIONS,
        ] {
            let b = h.get_by_role_and_label(Role::Button, name);
            assert!(!b.accesskit_node().is_disabled(), "{name} at {size:?}");
        }
        assert!(h.query_by_label("Fit").is_none(), "{size:?}");
        assert!(h.query_by_label("Reload view").is_none());
    }
}

/// M2b.21 (V5): the view fits itself to the part, stock and toolpath after a setup's first
/// calculation, once; a later calculation keeps the camera where the user put it.
#[test]
fn the_view_fits_once_after_the_first_calculation() {
    let mut h = shell_with(two_ops_job());
    let moved = |h: &mut Harness<'_, Shell>| {
        let c = h.state_mut().view_mut().camera_mut();
        c.orbit(90.0, 40.0);
        c.half_height *= 3.0;
        c.target[0] += 25.0;
        *c
    };
    let before = moved(&mut h);
    h.get_by_label("Calculate all").click();
    h.run();
    let after = *h.state().view().camera();
    assert_ne!(after.half_height, before.half_height);
    // What Fit gives on the calculated scene, from the same orientation.
    h.state_mut().view_mut().fit();
    let mut fitted = *h.state().view().camera();
    fitted.depth_radius = after.depth_radius;
    assert_eq!(after.target, fitted.target);
    assert_eq!(after.half_height, fitted.half_height);
    assert_eq!((after.yaw, after.pitch), (before.yaw, before.pitch));

    // Calculated again: the camera stays. A verified program's bar offers no Calculate
    // (M2g.10), so the shell calculates it as the button would.
    let before = moved(&mut h);
    h.state_mut().calculate(vec!["top".to_owned()]);
    h.run();
    let after = *h.state().view().camera();
    assert_eq!(
        (after.target, after.half_height, after.yaw, after.pitch),
        (before.target, before.half_height, before.yaw, before.pitch)
    );
    assert!(!h.state().view().fits_next_load());
}

/// M2b.21: there is no *Reload view*; the view runs `view.scene` again by itself after an
/// edit, a calculation and an undo, and shows what changed.
#[test]
fn the_view_reloads_by_itself_without_reload_view() {
    let mut h = shell_with(two_ops_job());
    assert!(h.query_by_label("Reload view").is_none());
    let scenes = |h: &Harness<'_, Shell>| {
        h.state()
            .log()
            .iter()
            .filter(|r| r.id == "view.scene")
            .count()
    };
    let generation = |h: &Harness<'_, Shell>| match h.state().view().state() {
        ViewState::Ready(l) => l.generation,
        s => panic!("{s:?}"),
    };
    let n = scenes(&h);
    let g = generation(&h);

    // A calculation: the toolpath shows.
    h.get_by_label("Calculate all").click();
    h.run();
    assert_eq!(scenes(&h), n + 1);
    assert!(generation(&h) > g);
    let last = h.state().log().last().unwrap();
    assert_eq!(last.id, "view.scene");
    assert!(h.state().view().has_path());

    // An edit: read again, the old toolpath drawn as out of date.
    let g = generation(&h);
    let changed = h.state_mut().edit(
        "op.update",
        json!({ "id": "op-1", "changes": { "feeds": { "cut": 1000 } } }),
    );
    assert!(changed.is_some());
    h.run();
    assert_eq!(scenes(&h), n + 2);
    assert!(generation(&h) > g);
    assert!(h.state().view().dimmed() || h.state().view().has_path());

    // Undo through the ribbon: read again.
    h.get_by_label("Job").click();
    h.run();
    h.get_by_label("Undo").click();
    h.run();
    assert_eq!(scenes(&h), n + 3);
}
