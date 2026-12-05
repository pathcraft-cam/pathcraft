//! An operation switched on and off from the job tree (M2d.4): the eye on its row and *H* on
//! the selected operation each run one `op.update` of its `enabled` (one undo step); the 3D
//! view hides a switched-off operation's toolpath at once, by a mask, with no calculation run;
//! its setup is out of date; the row is dimmed; the inspector has no switch of its own.

use super::*;
use crate::Shell;
use crate::harness::Harness;
use crate::harness::NodeT;
use crate::harness::Queryable;
use crate::harness::Script;
use crate::view3d::ViewState;
use crate::view3d::playback_tests::shell_with;
use crate::view3d::playback_tests::two_ops_job;
use crate::view3d::readability_tests::drawn;
use egui::Key;
use egui::Modifiers;
use egui::accesskit::Toggled;
use serde_json::Value;
use serde_json::json;

/// The commands run since `from`, without the reads.
fn ran(h: &Harness<'_, Shell>, from: usize) -> Vec<(String, Value)> {
    h.state().log()[from..]
        .iter()
        .filter(|r| !crate::actions::READS.contains(&r.id.as_str()))
        .map(|r| (r.id.clone(), r.params.clone()))
        .collect()
}

fn switched(op: &str, on: bool) -> Vec<(String, Value)> {
    vec![(
        "op.update".to_owned(),
        json!({ "id": op, "changes": { "enabled": on } }),
    )]
}

/// Whether operation `op` of the open job is switched on (`enabled` absent counts as on).
fn on(h: &Harness<'_, Shell>, op: &str) -> bool {
    let j = h.state().job().unwrap();
    let ops = j["setups"][0]["operations"].as_array().unwrap();
    let o = ops.iter().find(|o| o["id"] == op).unwrap();
    o["enabled"] != false
}

fn click(h: &mut Harness<'_, Shell>, label: &str) -> Vec<(String, Value)> {
    let from = h.state().log().len();
    Script::new(h).click(label);
    ran(h, from)
}

fn key(h: &mut Harness<'_, Shell>, label: &str, m: Modifiers, k: Key) -> Vec<(String, Value)> {
    let from = h.state().log().len();
    Script::new(h).key(label, m, k);
    ran(h, from)
}

/// The two facing passes calculated; the segments of each operation as drawn, by slot.
fn calculated() -> (Harness<'static, Shell>, usize, usize, usize) {
    let mut h = shell_with(two_ops_job());
    h.get_by_label("Calculate all").click();
    h.run();
    let ops = h.state().view().operations().to_vec();
    let (n1, n2) = (ops[0].segments, ops[1].segments);
    assert!(n1 > 0 && n2 > 0);
    let ViewState::Ready(l) = h.state().view().state().clone() else {
        panic!("{:?}", h.state().view().state());
    };
    let free = l.segments - n1 - n2;
    assert_eq!(drawn(&h), [[free, 0, 0], [n1, 0, 0], [n2, 0, 0]]);
    (h, free, n1, n2)
}

/// The eye on an operation's row: open and toggled while it is on, struck and not toggled
/// while it is off. A click runs one `op.update` of `enabled` and nothing else (no
/// calculation); the toolpath is hidden at once and the setup is out of date; the row is
/// dimmed and reads "switched off". One undo switches it on again, and so does the eye.
#[test]
fn the_eye_switches_an_operation_off_and_hides_its_toolpath_at_once() {
    let (mut h, free, n1, n2) = calculated();
    let eye = "Switch off operation op-2";
    assert_eq!(
        h.get_by_label(eye).accesskit_node().toggled(),
        Some(Toggled::True)
    );
    assert!(matches!(
        h.state().program_state("top"),
        ProgramState::Judged(_)
    ));
    // Every operation's row has its eye, not only the hovered or selected one.
    h.get_by_label("Switch off operation op-1");

    assert_eq!(click(&mut h, eye), switched("op-2", false));
    assert!(!on(&h, "op-2") && on(&h, "op-1"));
    // Hidden at once: a mask, before any calculation.
    assert_eq!(drawn(&h), [[free, 0, 0], [n1, 0, 0], [0, 0, n2]]);
    assert_eq!(h.state().view().ops_off(), ["op-2"]);
    // The program is to verify (M2g.3: op-1 does not read the material, its plan stands), and
    // what the view shows of it is out of date.
    assert_eq!(h.state().program_state("top"), ProgramState::ToVerify);
    assert_eq!(h.state().op_status("op-1"), Some(crate::OpStatus::Verified));
    assert!(h.state().view().out_of_date());
    assert!(matches!(
        h.state().export_block(),
        Some(crate::status_bar::ExportBlock::OutOfDate(_))
    ));
    // The row: dimmed, its status in words; the eye struck, its label the other way round.
    let row = h.state().tree_row("Operation op-2").unwrap();
    assert!(row.off);
    assert_eq!(row.status.map(|s| s.text).as_deref(), Some("switched off"));
    assert!(!h.state().tree_row("Operation op-1").unwrap().off);
    assert!(h.query_by_label(eye).is_none());
    let back = "Switch on operation op-2";
    assert_eq!(
        h.get_by_label(back).accesskit_node().toggled(),
        Some(Toggled::False)
    );

    // One undo step.
    assert_eq!(
        key(&mut h, "Undo", Modifiers::COMMAND, Key::Z)
            .into_iter()
            .map(|(id, _)| id)
            .collect::<Vec<_>>(),
        ["job.undo"]
    );
    assert!(on(&h, "op-2"));
    assert_eq!(drawn(&h), [[free, 0, 0], [n1, 0, 0], [n2, 0, 0]]);
    h.get_by_label(eye);
    // Off again, and on with the eye: the job as calculated, nothing out of date.
    key(&mut h, "Redo", Modifiers::COMMAND, Key::Y);
    assert!(!on(&h, "op-2"));
    assert_eq!(click(&mut h, back), switched("op-2", true));
    assert!(on(&h, "op-2"));
    assert_eq!(drawn(&h), [[free, 0, 0], [n1, 0, 0], [n2, 0, 0]]);
    assert!(h.state().view().ops_off().is_empty());
    assert!(!h.state().tree_row("Operation op-2").unwrap().off);
    assert!(h.state().calc_current("top"));
    assert_eq!(h.state().export_block(), None);
}

/// *H* switches the selected operation off and on, with the tree's row focused or nothing
/// focused, exactly as its eye does; never while a text field has the focus, nor with no
/// operation selected.
#[test]
fn h_switches_the_selected_operation() {
    let (mut h, ..) = calculated();
    let h_key = |h: &mut Harness<'_, Shell>| key(h, SWITCH_OFF_OP, Modifiers::NONE, Key::H);
    // Nothing selected: nothing runs.
    assert_eq!(h_key(&mut h), []);
    click(&mut h, "Operation op-1");
    assert_eq!(h_key(&mut h), switched("op-1", false));
    assert!(!on(&h, "op-1"));
    assert_eq!(h_key(&mut h), switched("op-1", true));
    // While typing in the operation's editor: the field's, nothing runs.
    let from = h.state().log().len();
    Script::new(&mut h).type_into("Cut feed (mm/min)", "900");
    assert_eq!(ran(&h, from), []);
    assert_eq!(h_key(&mut h), []);
    assert!(on(&h, "op-1"));
    // The key's name is in the eye's tooltip, as the bin names Delete.
    let ctx = egui::Context::default();
    ctx.set_os(egui::os::OperatingSystem::Nix);
    assert_eq!(
        crate::actions::shortcut_text(&ctx, SWITCH_ON_OP).as_deref(),
        Some("H")
    );
}

/// The inspector has no switch of its own (the tree is the one place): the operation's editor
/// shows no Enabled field, and says where the switch is while the operation is off. Edits not
/// yet applied in the editor stay when the eye is clicked, and its Apply keeps the operation
/// off.
#[test]
fn the_inspector_has_no_switch_and_keeps_its_edits() {
    let (mut h, ..) = calculated();
    click(&mut h, "Operation op-1");
    h.get_by_label("Apply operation");
    assert!(h.query_by_label("Enabled").is_none());
    assert!(
        h.query_by_label_contains("The eye on its row in the job tree")
            .is_none()
    );
    Script::new(&mut h).type_into("Cut feed (mm/min)", "777");
    // Leaving the feed's field for the eye checks it (M2b.20: `job.validate`, sending nothing);
    // the eye sends its switch alone.
    let ran: Vec<(String, Value)> = click(&mut h, "Switch off operation op-1")
        .into_iter()
        .filter(|(id, _)| id != "job.validate")
        .collect();
    assert_eq!(ran, switched("op-1", false));
    // What the switched-off status means, in its tooltip and description (M2d.3).
    let status = h
        .query_all_by_label_contains("Status: ")
        .find_map(|n| n.accesskit_node().description())
        .unwrap_or_default();
    assert_eq!(status, crate::editors::OP_DISABLED);
    assert!(status.contains("The eye on its row in the job tree switches it on"));
    assert!(h.query_by_label("Enabled").is_none());
    // The typed feed is still there, and Apply sends it alone.
    let applied = click(&mut h, "Apply operation");
    let (id, params) = applied.last().cloned().unwrap();
    assert_eq!(id, "op.update");
    assert_eq!(
        params,
        json!({ "id": "op-1", "changes": { "feeds": { "cut": 777.0 } } })
    );
    assert!(!on(&h, "op-1"));
}
