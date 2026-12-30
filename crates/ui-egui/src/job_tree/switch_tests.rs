//! Hiding and switching off (M2g.2, the owner's review 4; M2d.4 before it). The eye on an
//! operation's and a part's row, its menu entry and *H* on the selected one hide its toolpath
//! or the part in the 3D view: view state, no command, no undo step, no status change. The *In
//! program* switch on an operation's row and in its inspector, its menu entry and *P* run one
//! `op.update` of its `enabled` (one undo step): the 3D view hides a switched-off operation's
//! toolpath at once, by a mask, with no calculation run; its setup is out of date; the row is
//! dimmed.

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

fn toggled(h: &Harness<'_, Shell>, label: &str) -> Option<Toggled> {
    h.get_by_label(label).accesskit_node().toggled()
}

/// The eye on an operation's row only hides: open and toggled while its toolpath is shown,
/// struck and not toggled while it is hidden. A click runs no command and leaves the job, the
/// undo history, the program's state, the export and the row's status as they were; the
/// toolpath is hidden at once by the view's mask. Undo does not undo it.
#[test]
fn the_eye_hides_an_operations_toolpath_and_changes_nothing_else() {
    let (mut h, free, n1, n2) = calculated();
    let eye = "Hide operation op-2";
    assert_eq!(toggled(&h, eye), Some(Toggled::True));
    // Every operation's row has its eye, not only the hovered or selected one.
    h.get_by_label("Hide operation op-1");
    let job = h.state().job().unwrap().clone();
    let status = h.state().tree_row("Operation op-2").unwrap().status;

    assert_eq!(click(&mut h, eye), []);
    assert_eq!(drawn(&h), [[free, 0, 0], [n1, 0, 0], [0, 0, n2]]);
    assert_eq!(h.state().view().ops_hidden(), ["op-2"]);
    // Nothing else changed: the job, the program, the export, the row's status and dimming.
    assert_eq!(h.state().job().unwrap(), &job);
    assert!(on(&h, "op-2"));
    assert!(matches!(
        h.state().program_state("top"),
        ProgramState::Judged(_)
    ));
    assert!(h.state().calc_current("top"));
    assert!(!h.state().view().out_of_date());
    assert_eq!(h.state().export_block(), None);
    let row = h.state().tree_row("Operation op-2").unwrap();
    assert!(row.hidden && !row.off);
    assert_eq!(row.status, status);
    // The eye struck, its label the other way round; the switch still on.
    assert!(h.query_by_label(eye).is_none());
    assert_eq!(toggled(&h, "Show operation op-2"), Some(Toggled::False));
    assert_eq!(
        toggled(&h, "Switch off operation op-2"),
        Some(Toggled::True)
    );
    // No undo step: Undo has nothing of it to take back.
    assert!(h.state().ws.job.as_ref().unwrap().undo.is_empty());

    // Shown again with the eye.
    assert_eq!(click(&mut h, "Show operation op-2"), []);
    assert_eq!(drawn(&h), [[free, 0, 0], [n1, 0, 0], [n2, 0, 0]]);
    assert!(h.state().view().ops_hidden().is_empty());
    assert!(!h.state().tree_row("Operation op-2").unwrap().hidden);
}

/// The eye on a part's row hides the part in the 3D view (its solid left out of the draw calls
/// and of picking) and runs nothing; *H* on the selected part does the same, and the part's
/// menu offers it under the eye's name.
#[test]
fn the_eye_hides_a_part() {
    let (mut h, ..) = calculated();
    let job = h.state().job().unwrap().clone();
    assert_eq!(toggled(&h, "Hide part block"), Some(Toggled::True));
    assert_eq!(click(&mut h, "Hide part block"), []);
    assert_eq!(h.state().view().parts_hidden(), ["block"]);
    assert!(h.state().tree_row("Part block").unwrap().hidden);
    assert_eq!(toggled(&h, "Show part block"), Some(Toggled::False));
    assert_eq!(h.state().job().unwrap(), &job);
    assert!(h.state().calc_current("top"));
    assert!(h.state().ws.job.as_ref().unwrap().undo.is_empty());
    // The menu offers the eye beside the bin (and the inspector's *Replace file…*, M2n.3).
    let labels: Vec<String> = h
        .state()
        .menu_entries(&crate::workspace::Selection::Part("block".into()))
        .into_iter()
        .map(|e| e.label)
        .collect();
    assert_eq!(
        labels,
        [
            "Remove part block",
            "Show part block",
            crate::replace_file::REPLACE_FILE
        ]
    );
    // H on the selected part shows it again.
    click(&mut h, "Part block");
    let h_key = |h: &mut Harness<'_, Shell>| key(h, HIDE_PART, Modifiers::NONE, Key::H);
    assert_eq!(h_key(&mut h), []);
    assert!(h.state().view().parts_hidden().is_empty());
    assert_eq!(h_key(&mut h), []);
    assert_eq!(h.state().view().parts_hidden(), ["block"]);
    // A job opened starts with everything shown.
    assert!(
        h.state_mut()
            .open_job("job.open", json!({ "job": two_ops_job(), "discard": true }))
    );
    h.run();
    assert!(h.state().view().parts_hidden().is_empty());
}

/// The *In program* switch on an operation's row: on and toggled while the operation is in
/// the program, off and not toggled while it is not. A click runs one `op.update` of
/// `enabled` and nothing else (no calculation); the toolpath is hidden at once and the setup
/// is out of date; the row is dimmed and reads "switched off". One undo switches it on again,
/// and so does the switch.
#[test]
fn the_switch_takes_an_operation_out_of_the_program() {
    let (mut h, free, n1, n2) = calculated();
    let switch = "Switch off operation op-2";
    assert_eq!(toggled(&h, switch), Some(Toggled::True));
    h.get_by_label("Switch off operation op-1");

    assert_eq!(click(&mut h, switch), switched("op-2", false));
    assert!(!on(&h, "op-2") && on(&h, "op-1"));
    // Hidden at once: a mask, before any calculation.
    assert_eq!(drawn(&h), [[free, 0, 0], [n1, 0, 0], [0, 0, n2]]);
    assert_eq!(h.state().view().ops_hidden(), ["op-2"]);
    // The program is to verify (M2g.3: op-1 does not read the material, its plan stands), and
    // what the view shows of it is out of date.
    assert_eq!(h.state().program_state("top"), ProgramState::ToVerify);
    assert_eq!(h.state().op_status("op-1"), Some(crate::OpStatus::Verified));
    assert!(h.state().view().out_of_date());
    assert!(matches!(
        h.state().export_block(),
        Some(crate::status_bar::ExportBlock::OutOfDate(_))
    ));
    // The row: dimmed, its status in words; the switch off, its label the other way round;
    // the eye still open.
    let row = h.state().tree_row("Operation op-2").unwrap();
    assert!(row.off && !row.hidden);
    assert_eq!(row.status.map(|s| s.text).as_deref(), Some("switched off"));
    assert!(h.query_by_label(switch).is_none());
    let back = "Switch on operation op-2";
    assert_eq!(toggled(&h, back), Some(Toggled::False));
    assert_eq!(toggled(&h, "Hide operation op-2"), Some(Toggled::True));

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
    // Off again, and on with the switch: the job as calculated, nothing out of date.
    key(&mut h, "Redo", Modifiers::COMMAND, Key::Y);
    assert!(!on(&h, "op-2"));
    assert_eq!(click(&mut h, back), switched("op-2", true));
    assert!(on(&h, "op-2"));
    assert_eq!(drawn(&h), [[free, 0, 0], [n1, 0, 0], [n2, 0, 0]]);
    assert!(h.state().view().ops_hidden().is_empty());
    assert!(!h.state().tree_row("Operation op-2").unwrap().off);
    assert!(h.state().calc_current("top"));
    assert_eq!(h.state().export_block(), None);
}

/// One key each, named in the tooltips: *H* hides and shows the selected operation, *P*
/// switches it off and on, with the tree's row or nothing focused; never while a text field has
/// the focus, nor with no operation selected. The menu offers both under their buttons' names.
#[test]
fn h_hides_and_p_switches_the_selected_operation() {
    let (mut h, ..) = calculated();
    let h_key = |h: &mut Harness<'_, Shell>| key(h, HIDE_OP, Modifiers::NONE, Key::H);
    let p_key = |h: &mut Harness<'_, Shell>| key(h, SWITCH_OFF_OP, Modifiers::NONE, Key::P);
    // Nothing selected: nothing runs, nothing is hidden.
    assert_eq!(h_key(&mut h), []);
    assert_eq!(p_key(&mut h), []);
    assert!(h.state().view().ops_hidden().is_empty());
    click(&mut h, "Operation op-1");
    assert_eq!(h_key(&mut h), []);
    assert_eq!(h.state().view().ops_hidden(), ["op-1"]);
    assert!(on(&h, "op-1"));
    assert_eq!(h_key(&mut h), []);
    assert!(h.state().view().ops_hidden().is_empty());
    assert_eq!(p_key(&mut h), switched("op-1", false));
    assert!(!on(&h, "op-1"));
    assert_eq!(p_key(&mut h), switched("op-1", true));
    // While typing in the operation's editor: the field's, nothing runs.
    let from = h.state().log().len();
    Script::new(&mut h).type_into("Cut feed (mm/min)", "900");
    assert_eq!(ran(&h, from), []);
    assert_eq!(h_key(&mut h), []);
    assert_eq!(p_key(&mut h), []);
    assert!(on(&h, "op-1"));
    assert!(h.state().view().ops_hidden().is_empty());
    // The keys' names are in the tooltips.
    let ctx = egui::Context::default();
    ctx.set_os(egui::os::OperatingSystem::Nix);
    let text = |l| crate::actions::shortcut_text(&ctx, l);
    assert_eq!(text(SHOW_OP).as_deref(), Some("H"));
    assert_eq!(text(SWITCH_ON_OP).as_deref(), Some("P"));
    // The menu: the bin, the eye, the switch, the run order, the operations shown.
    let labels: Vec<String> = h
        .state()
        .menu_entries(&crate::workspace::Selection::Op("op-2".into()))
        .into_iter()
        .map(|e| e.label)
        .collect();
    assert_eq!(
        &labels[..3],
        [
            "Remove operation op-2",
            "Hide operation op-2",
            "Switch off operation op-2"
        ]
    );
}

/// The operation's inspector has no *In program* switch and no status: its row in the job tree,
/// always in view, holds both (the owner's testing). The row's switch runs one `op.update` of
/// `enabled`; edits not yet applied in the inspector stay, and its Apply keeps the operation
/// off.
#[test]
fn the_rows_switch_keeps_the_inspectors_edits() {
    let (mut h, ..) = calculated();
    click(&mut h, "Operation op-1");
    h.get_by_label("Close operation");
    assert!(h.query_by_label("In program").is_none());
    assert!(h.query_by_label_contains("Status: ").is_none());
    h.get_by_label_contains("Tool axis: ");
    Script::new(&mut h).type_into("Cut feed (mm/min)", "777");
    // Leaving the feed's field for the switch checks it (M2b.20: `job.validate`, sending
    // nothing); the switch sends itself alone.
    let ran: Vec<(String, Value)> = click(&mut h, "Switch off operation op-1")
        .into_iter()
        .filter(|(id, _)| id != "job.validate")
        .collect();
    assert_eq!(ran, switched("op-1", false));
    assert!(!on(&h, "op-1"));
    // What the switched-off status means, in the row's tooltip under its status (M2d.3).
    h.get_by_label("Operation op-1").hover();
    h.run();
    h.get_by_label_contains(&format!(
        "Status: switched off\n{}",
        crate::job_tree::OP_DISABLED
    ));
    // The typed feed is still there, and Apply sends it alone.
    let applied = click(&mut h, "Apply operation");
    let (id, params) = applied.last().cloned().unwrap();
    assert_eq!(id, "op.update");
    assert_eq!(
        params,
        json!({ "id": "op-1", "changes": { "feeds": { "cut": 777.0 } } })
    );
    assert!(!on(&h, "op-1"));
    // The row's switch says the same.
    assert_eq!(
        toggled(&h, "Switch on operation op-1"),
        Some(Toggled::False)
    );
}
