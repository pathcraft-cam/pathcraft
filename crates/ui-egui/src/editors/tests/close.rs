//! M2g.5, the inspector's footer (UI review 4, D77): *Close* closes an editor and, while it
//! has changes not applied yet, asks first: *Apply* (the editor's own apply button, by name)
//! applies them and closes it once the apply went through, *Discard* drops them and closes it,
//! *Keep editing* (or Escape) goes back to the fields. Each changed field has a reset arrow
//! beside it that puts its last applied value back, form-local, with no command; its tooltip
//! names the value.

use super::*;
use crate::workspace::Selection;
use egui::Key;
use egui::Modifiers;

/// The prompt's heading for the operation's editor.
const ASKS: &str = "Apply the changes to the operation?";

fn step_down(h: &Harness<'_, Shell>) -> Value {
    h.state().job().cloned().unwrap()["setups"][0]["operations"][0]["heights"]["step_down"].clone()
}

fn inspecting(h: &Harness<'_, Shell>, heading: &str) -> bool {
    h.query_by_label_contains(&format!("Inspector: {heading}"))
        .is_some()
}

/// The commands run from log entry `from` on, without the reads of what changed.
fn ran(h: &Harness<'_, Shell>, from: usize) -> Vec<String> {
    h.state()
        .log()
        .get(from..)
        .unwrap_or_default()
        .iter()
        .filter(|r| !crate::actions::READS.contains(&r.id.as_str()))
        .map(|r| r.id.clone())
        .collect()
}

/// An existing item's *Close* without changes selects nothing (the job's own editor shows)
/// and runs nothing; with changes it asks, and *Keep editing* and Escape keep the changes and
/// the editor; *Discard* drops them and closes it without a command.
#[test]
fn close_asks_only_with_changes_and_discard_drops_them() {
    let mut h = pocket_job();
    click(&mut h, "Operation pocket");
    let n = h.state().log().len();
    click(&mut h, "Close operation");
    assert_eq!(ran(&h, n), Vec::<String>::new());
    assert_eq!(h.state().ws.selection, Selection::None);
    assert!(inspecting(&h, "Job"));
    assert!(h.query_by_label(ASKS).is_none());

    click(&mut h, "Operation pocket");
    type_into(&mut h, "Step down (mm)", "1.5");
    click(&mut h, "Close operation");
    h.get_by_label(ASKS);
    // The prompt holds the apply button: one of that name.
    h.get_by_label("Apply operation");
    click(&mut h, crate::editors::KEEP_EDITING);
    assert!(h.query_by_label(ASKS).is_none());
    assert!(inspecting(&h, "Operation pocket"));
    assert_eq!(changed_fields(&h), ["Step down (mm)"]);

    click(&mut h, "Close operation");
    h.get_by_label(ASKS);
    Script::new(&mut h).key("Escape", Modifiers::NONE, Key::Escape);
    assert!(h.query_by_label(ASKS).is_none());
    assert!(inspecting(&h, "Operation pocket"));
    assert_eq!(changed_fields(&h), ["Step down (mm)"]);

    let n = h.state().log().len();
    click(&mut h, "Close operation");
    click(&mut h, crate::editors::DISCARD);
    assert_eq!(ran(&h, n), Vec::<String>::new(), "Discard runs nothing");
    assert!(h.query_by_label(ASKS).is_none());
    assert!(!inspecting(&h, "Operation pocket"));
    assert_eq!(step_down(&h), json!(2.0));
    // Opened again, the change is gone.
    click(&mut h, "Operation pocket");
    assert_eq!(changed_fields(&h), Vec::<String>::new());
    h.get_by_label(SAVED);
}

/// The prompt's *Apply* runs the editor's apply (the same commands) and closes the editor
/// once it went through; one the form cannot send keeps the editor open with the problem
/// beside the field.
#[test]
fn the_prompts_apply_applies_and_closes() {
    let mut h = pocket_job();
    click(&mut h, "Operation pocket");
    type_into(&mut h, "Step down (mm)", "1.5");
    click(&mut h, "Close operation");
    let n = h.state().log().len();
    click(&mut h, "Apply operation");
    assert_eq!(ran(&h, n), ["job.validate", "op.update"]);
    assert_eq!(step_down(&h), json!(1.5));
    assert!(
        !inspecting(&h, "Operation pocket"),
        "the editor stayed open"
    );
    assert_eq!(h.state().ws.selection, Selection::None);
    assert!(h.state().ws.close_after.is_none());

    // A value that does not read: nothing sent, the editor open on the problem.
    click(&mut h, "Operation pocket");
    type_into(&mut h, "Step down (mm)", "abc");
    click(&mut h, "Close operation");
    let n = h.state().log().len();
    click(&mut h, "Apply operation");
    for _ in 0..5 {
        h.run();
    }
    assert_eq!(ran(&h, n), Vec::<String>::new());
    assert!(inspecting(&h, "Operation pocket"));
    assert!(
        h.state().ws.forms["op:pocket"]
            .errors
            .contains_key("/heights/step_down")
    );
    assert!(h.state().ws.close_after.is_none());
    assert_eq!(step_down(&h), json!(1.5));
}

/// A new item's *Close* asks the same way: *Add* adds it and closes the editor, nothing
/// selected; the item is in the job.
#[test]
fn a_new_items_close_adds_with_the_prompts_add() {
    let mut h = pocket_job();
    click(&mut h, "Job");
    click(&mut h, "Add tool");
    for (label, text) in [
        ("Tool name", "spare"),
        ("Cutter diameter (mm)", "3"),
        ("Flute length (mm)", "12"),
        ("Shank diameter (mm)", "3"),
        ("Stickout (mm)", "20"),
        ("Gauge length (mm)", "60"),
        ("Flutes", "2"),
    ] {
        type_into(&mut h, label, text);
    }
    click(&mut h, crate::editors::CLOSE_NEW_TOOL);
    h.get_by_label("Apply the changes to the new tool?");
    let n = h.state().log().len();
    click(&mut h, "Add the tool");
    assert_eq!(ran(&h, n), ["job.validate", "job.edit"]);
    let job = h.state().job().cloned().unwrap();
    assert!(
        job["tools"]
            .as_array()
            .unwrap()
            .iter()
            .any(|t| t["id"] == "spare")
    );
    for _ in 0..3 {
        h.run();
    }
    assert!(!inspecting(&h, "New tool"));
    assert!(
        !inspecting(&h, "Tool spare"),
        "the added tool's editor stayed open"
    );
    assert_eq!(h.state().ws.selection, Selection::None);
}

/// Each changed field has a reset arrow, named "Reset <label>", whose tooltip names the value
/// it goes back to; a click puts that value back into that field alone, runs no command and
/// keeps the editor open. A field without a change has none.
#[test]
fn a_changed_fields_arrow_resets_it_alone() {
    let mut h = pocket_job();
    click(&mut h, "Operation pocket");
    assert!(h.query_by_label("Reset Step down").is_none());
    type_into(&mut h, "Step down (mm)", "1.5");
    type_into(&mut h, "Cut feed (mm/min)", "777");
    assert_eq!(changed_fields(&h), ["Step down (mm)", "Cut feed (mm/min)"]);
    let arrow = h.get_by_label("Reset Step down");
    arrow.hover();
    h.run();
    h.get_by_label_contains("Reset Step down: back to 2 mm, the value last applied");
    h.get_by_label("Reset Cut feed");

    // Leaving the field typed in last checks the values (M2b.20); the arrow sends nothing.
    let n = h.state().log().len();
    click(&mut h, "Reset Step down");
    let sent: Vec<String> = ran(&h, n)
        .into_iter()
        .filter(|c| c != crate::actions::ON_LEAVE)
        .collect();
    assert_eq!(sent, Vec::<String>::new(), "a reset arrow runs nothing");
    assert_eq!(changed_fields(&h), ["Cut feed (mm/min)"]);
    assert_eq!(
        h.state().ws.forms["op:pocket"].values["/heights/step_down"],
        "2"
    );
    assert!(h.query_by_label("Reset Step down").is_none());
    assert!(inspecting(&h, "Operation pocket"));
    h.get_by_label(UNSAVED);

    let n = h.state().log().len();
    click(&mut h, "Reset Cut feed");
    assert_eq!(changed_fields(&h), Vec::<String>::new());
    h.get_by_label(SAVED);
    assert_eq!(ran(&h, n), Vec::<String>::new());
}

/// A field of several values resets whole: a point's parts, and a list with its items (an
/// added item's fields have no saved value and no arrow of their own).
#[test]
fn a_point_and_a_list_reset_whole() {
    let mut h = pocket_job();
    click(&mut h, "Part plate");
    type_into(&mut h, "Position (mm) x", "3");
    type_into(&mut h, "Position (mm) y", "4");
    h.get_by_label("Reset Position").hover();
    h.run();
    h.get_by_label_contains("Reset Position: back to x ");
    click(&mut h, "Reset Position");
    assert_eq!(changed_fields(&h), Vec::<String>::new());
    h.get_by_label(SAVED);

    click(&mut h, "Tool flat6");
    click(&mut h, "Advanced tool fields");
    click(&mut h, "Add preset");
    let marked = changed_fields(&h);
    assert!(marked.contains(&"Feed presets".to_owned()), "{marked:?}");
    assert!(h.query_by_label("Reset Preset spindle").is_none());
    click(&mut h, "Reset Feed presets");
    assert_eq!(changed_fields(&h), Vec::<String>::new());
    h.get_by_label(SAVED);
}
