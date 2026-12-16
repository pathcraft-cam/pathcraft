//! The run order in the job tree (M2c.7): an operation's row dragged to its new place among its
//! setup's operations, its bin, *Alt+Up* and *Alt+Down*; each one command and one undo step,
//! and a drop anywhere else runs nothing.

use super::*;
use crate::Shell;
use crate::harness::Harness;
use crate::harness::MemHost;
use crate::harness::Queryable;
use crate::harness::Script;
use crate::harness::TALL;
use crate::harness::harness_sized;
use crate::harness::shell_with;
use egui::Key;
use egui::Modifiers;
use serde_json::json;

const POCKET_DXF: &[u8] = include_bytes!("../../../../corpus/07-pocket-rect/part.dxf");
const PART_PATH: &str = crate::abs!("/w/plate.dxf");

/// A facing pass named `id` added to the active setup.
fn add_facing(s: &mut Script<'_, '_>, id: &str) {
    s.click("Toolpaths");
    s.click("Add facing");
    for (label, text) in [
        ("Operation name", id),
        ("Spindle (rpm)", "18000"),
        ("Cut feed (mm/min)", "1200"),
        ("Plunge feed (mm/min)", "300"),
    ] {
        s.type_into(label, text);
    }
    s.click("Add the operation");
}

/// The pocket job with three facing passes after the pocket in its setup `top`, and a second
/// setup `second` with one facing pass, `other`.
fn four_ops() -> Harness<'static, Shell> {
    let mut host = MemHost::default();
    host.files.insert(PART_PATH.to_owned(), POCKET_DXF.to_vec());
    let mut h = harness_sized(shell_with(host), TALL);
    let mut s = Script::new(&mut h);
    crate::harness::build_pocket_job(&mut s, PART_PATH).unwrap();
    for id in ["a", "b", "c"] {
        add_facing(&mut s, id);
    }
    s.click("Job");
    s.click("Add setup");
    crate::harness::fill_new_setup(&mut s, "second", [20, 20, 10]);
    s.click("Add the setup");
    add_facing(&mut s, "other");
    s.click("Operation pocket");
    drop(s);
    assert_eq!(order(&h, 0), ["pocket", "a", "b", "c"]);
    assert_eq!(order(&h, 1), ["other"]);
    h
}

/// The operations of setup `s`, in run order.
fn order(h: &Harness<'_, Shell>, s: usize) -> Vec<String> {
    h.state().job().unwrap()["setups"][s]["operations"]
        .as_array()
        .unwrap()
        .iter()
        .map(|o| o["id"].as_str().unwrap().to_owned())
        .collect()
}

/// The commands run since `from`, without the reads.
fn ran(h: &Harness<'_, Shell>, from: usize) -> Vec<(String, serde_json::Value)> {
    h.state().log()[from..]
        .iter()
        .filter(|r| !crate::actions::READS.contains(&r.id.as_str()))
        .map(|r| (r.id.clone(), r.params.clone()))
        .collect()
}

/// Drags the row of operation `op` to `to`; the commands it ran.
fn drag(h: &mut Harness<'_, Shell>, op: &str, to: egui::Pos2) -> Vec<(String, serde_json::Value)> {
    let from = h.state().log().len();
    Script::new(h).drag(DRAG_OP, &format!("Operation {op}"), to);
    ran(h, from)
}

/// Drags the row of `op` just before (`after`: after) the row of operation `target`.
fn drag_to(
    h: &mut Harness<'_, Shell>,
    op: &str,
    target: &str,
    after: bool,
) -> Vec<(String, serde_json::Value)> {
    let to = Script::new(h).tree_drop_point(&format!("Operation {target}"), after);
    drag(h, op, to)
}

fn undo(h: &mut Harness<'_, Shell>) {
    Script::new(h).key("Undo", Modifiers::COMMAND, Key::Z);
}

fn moved(op: &str, index: usize) -> Vec<(String, serde_json::Value)> {
    vec![("op.move".to_owned(), json!({ "id": op, "index": index }))]
}

/// A row dropped first, in the middle and last runs one `op.move` with the index the command
/// counts without the operation, selects the operation, and one undo puts it back.
#[test]
fn a_dragged_operation_goes_where_it_is_dropped() {
    let mut h = four_ops();
    // First: c before the pocket.
    assert_eq!(drag_to(&mut h, "c", "pocket", false), moved("c", 0));
    assert_eq!(order(&h, 0), ["c", "pocket", "a", "b"]);
    assert_eq!(h.state().selection(), &Selection::Op("c".into()));
    undo(&mut h);
    assert_eq!(order(&h, 0), ["pocket", "a", "b", "c"]);
    // In the middle: the pocket after b, downwards.
    assert_eq!(drag_to(&mut h, "pocket", "b", true), moved("pocket", 2));
    assert_eq!(order(&h, 0), ["a", "b", "pocket", "c"]);
    undo(&mut h);
    // In the middle, upwards: c before a.
    assert_eq!(drag_to(&mut h, "c", "a", false), moved("c", 1));
    assert_eq!(order(&h, 0), ["pocket", "c", "a", "b"]);
    undo(&mut h);
    // Last: a after c.
    assert_eq!(drag_to(&mut h, "a", "c", true), moved("a", 3));
    assert_eq!(order(&h, 0), ["pocket", "b", "c", "a"]);
    undo(&mut h);
    assert_eq!(order(&h, 0), ["pocket", "a", "b", "c"]);
    // The other setup kept its operation.
    assert_eq!(order(&h, 1), ["other"]);
}

/// Dropped where it is, outside its setup's operations or onto another setup's, a row runs
/// nothing and moves nothing.
#[test]
fn a_drop_elsewhere_does_nothing() {
    let mut h = four_ops();
    // Where it is: just after the row before it, or just before the row after it.
    assert_eq!(drag_to(&mut h, "a", "pocket", true), []);
    assert_eq!(drag_to(&mut h, "a", "b", false), []);
    // Onto the other setup's operation, or its heading.
    assert_eq!(drag_to(&mut h, "a", "other", false), []);
    let heading = h.get_by_label("Setup second").rect().center();
    assert_eq!(drag(&mut h, "a", heading), []);
    // Onto the parts, and out of the tree into the 3D view.
    let parts = h.get_by_label(PARTS).rect().center();
    assert_eq!(drag(&mut h, "a", parts), []);
    let view = h.state().regions().view.center();
    assert_eq!(drag(&mut h, "a", view), []);
    assert_eq!(order(&h, 0), ["pocket", "a", "b", "c"]);
    assert_eq!(order(&h, 1), ["other"]);
}

/// While a row is dragged outside its setup's operations, the pointer shows the drop is not
/// allowed, and the bins hide; over them it shows the grab.
#[test]
fn the_pointer_shows_where_a_drop_is_allowed() {
    let mut h = four_ops();
    let cursor = |h: &Harness<'_, Shell>| h.output().platform_output.cursor_icon;
    let to = Script::new(&mut h).tree_drop_point("Operation pocket", false);
    Script::new(&mut h).hold("Operation c", to);
    assert_eq!(cursor(&h), egui::CursorIcon::Grabbing);
    assert!(h.query_by_label("Remove operation pocket").is_none());
    let other = h.get_by_label("Operation other").rect().center();
    h.hover_at(other);
    h.run();
    assert_eq!(cursor(&h), egui::CursorIcon::NotAllowed);
    // Dropped there: nothing.
    let from = h.state().log().len();
    h.event(egui::Event::PointerButton {
        pos: other,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: Modifiers::NONE,
    });
    h.run();
    assert_eq!(ran(&h, from), []);
}

/// The bin is on every operation's row (M2g.4: dimmed but on the selected and the hovered
/// one's, [`bin_look`]); it runs one `op.remove`, with no question, and one undo brings the
/// operation back.
#[test]
fn the_bin_removes_an_operation_undoably() {
    let mut h = four_ops();
    Script::new(&mut h).click("Operation b");
    h.get_by_label("Remove operation b");
    h.get_by_label("Remove operation c");
    // Hovered, c's row has its bin at full strength; b's stays so while it is selected.
    h.get_by_label("Operation c").hover();
    h.run();
    h.get_by_label("Remove operation c");
    h.get_by_label("Remove operation b");
    // Its tooltip says what it does, the key and the command.
    h.get_by_label("Remove operation c").hover();
    h.run();
    h.get_by_label_contains("Removes the operation, with no question: Undo brings it back");
    h.get_by_label_contains("Shortcut: Delete");
    h.get_by_label_contains("Runs op.remove");
    let from = h.state().log().len();
    Script::new(&mut h).click("Remove operation c");
    assert_eq!(
        ran(&h, from),
        [("op.remove".to_owned(), json!({ "id": "c" }))]
    );
    assert_eq!(order(&h, 0), ["pocket", "a", "b"]);
    assert_eq!(h.state().selection(), &Selection::Op("b".into()));
    undo(&mut h);
    assert_eq!(order(&h, 0), ["pocket", "a", "b", "c"]);
    // The selected operation's own bin.
    let from = h.state().log().len();
    Script::new(&mut h).click("Remove operation b");
    assert_eq!(
        ran(&h, from),
        [("op.remove".to_owned(), json!({ "id": "b" }))]
    );
    assert_eq!(order(&h, 0), ["pocket", "a", "c"]);
}

/// *Alt+Up* and *Alt+Down* move the selected operation one place, one `op.move` each; at either
/// end of its setup, with no operation selected, or while typing in a field, they run nothing.
#[test]
fn alt_up_and_down_move_the_selected_operation() {
    let mut h = four_ops();
    let key = |h: &mut Harness<'_, Shell>, k: Key| {
        let from = h.state().log().len();
        let label = if k == Key::ArrowUp {
            MOVE_UP
        } else {
            MOVE_DOWN
        };
        Script::new(h).key(label, Modifiers::ALT, k);
        ran(h, from)
    };
    Script::new(&mut h).click("Operation b");
    assert_eq!(key(&mut h, Key::ArrowUp), moved("b", 1));
    assert_eq!(order(&h, 0), ["pocket", "b", "a", "c"]);
    assert_eq!(key(&mut h, Key::ArrowUp), moved("b", 0));
    assert_eq!(key(&mut h, Key::ArrowUp), []);
    assert_eq!(h.state().selection(), &Selection::Op("b".into()));
    undo(&mut h);
    undo(&mut h);
    assert_eq!(order(&h, 0), ["pocket", "a", "b", "c"]);
    assert_eq!(key(&mut h, Key::ArrowDown), moved("b", 3));
    assert_eq!(key(&mut h, Key::ArrowDown), []);
    assert_eq!(order(&h, 0), ["pocket", "a", "c", "b"]);
    // Not an operation: the setup's node.
    Script::new(&mut h).click("Setup top");
    assert_eq!(key(&mut h, Key::ArrowDown), []);
    // Typing in a field of the operation's editor.
    Script::new(&mut h).click("Operation a");
    Script::new(&mut h).click("Cut feed (mm/min)");
    assert!(h.ctx.text_edit_focused());
    assert_eq!(key(&mut h, Key::ArrowDown), []);
    assert_eq!(order(&h, 0), ["pocket", "a", "c", "b"]);
}

/// The row's tooltip names the keys, the accessible way to move it.
#[test]
fn the_row_tooltip_names_the_keys() {
    let mut h = four_ops();
    h.get_by_label("Operation a").hover();
    h.run();
    h.get_by_label_contains(
        "Drag it up or down to change the run order, or press Alt+Up and Alt+Down",
    );
}

#[test]
fn drop_gaps_and_move_indices() {
    let spans: Vec<egui::Rect> = (0..3)
        .map(|k| {
            let top = 100.0 + 23.0 * k as f32;
            egui::Rect::from_min_max(egui::pos2(10.0, top), egui::pos2(200.0, top + 22.0))
        })
        .collect();
    let at = |y: f32| drop_gap(&spans, egui::pos2(50.0, y));
    assert_eq!(at(95.0), Some(0));
    assert_eq!(at(105.0), Some(0));
    assert_eq!(at(115.0), Some(1));
    assert_eq!(at(140.0), Some(2));
    assert_eq!(at(160.0), Some(3));
    assert_eq!(at(175.0), Some(3));
    // Too far above, below or beside, and no pointer position that is a number.
    assert_eq!(at(80.0), None);
    assert_eq!(at(190.0), None);
    assert_eq!(drop_gap(&spans, egui::pos2(5.0, 115.0)), None);
    assert_eq!(at(f32::NAN), None);
    assert_eq!(drop_gap(&[], egui::pos2(50.0, 115.0)), None);
    // The operation at 1 of 4: the gaps around it leave it there.
    assert_eq!(move_index(1, 0), Some(0));
    assert_eq!(move_index(1, 1), None);
    assert_eq!(move_index(1, 2), None);
    assert_eq!(move_index(1, 3), Some(2));
    assert_eq!(move_index(1, 4), Some(3));
}

/// M2g.4 (the owner's review 4): every removable row shows its bin, dimmed until the row is
/// hovered or selected, none while something is dragged; the bin keeps room from the eye
/// before it.
#[test]
fn bins_are_always_shown_dimmed_until_hovered_or_selected() {
    assert_eq!(bin_look(false, false), Some(BinLook::Dimmed));
    assert_eq!(bin_look(false, true), Some(BinLook::Full));
    assert_eq!(bin_look(true, true), None);
    assert_eq!(bin_look(true, false), None);
    let h = four_ops();
    // Nothing hovered or selected: every operation's, the tool's and the part's bin.
    for op in ["pocket", "a", "b", "c"] {
        h.get_by_label(&format!("{REMOVE_OP}{op}"));
    }
    h.get_by_label_contains(REMOVE_TOOL);
    h.get_by_label_contains(REMOVE_PART);
    // Room between the eye and the bin.
    let eye = h.get_by_label("Hide operation c").rect();
    let bin = h.get_by_label("Remove operation c").rect();
    assert!(bin.left() - eye.right() >= BIN_GAP - 0.5, "{eye:?} {bin:?}");
}
