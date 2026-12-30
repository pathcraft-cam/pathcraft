//! M2c.1, one name per item: every editor has one Name field, which edits the item's id; a
//! rename is one `job.edit` (one undo step) that renames every field naming the item, which
//! `job.references` lists; the selection and the active setup follow it; a Name the validator
//! rejects (taken, or not an id) is marked beside the field and nothing is sent.

use super::*;

/// The undo steps of the open job.
fn undo_len(h: &Harness<'_, Shell>) -> usize {
    h.state().ws.job.as_ref().map_or(0, |j| j.undo.len())
}

/// The commands sent since `from`, without the reads.
fn sent_since(h: &Harness<'_, Shell>, from: usize) -> Vec<String> {
    h.state().log()[from..]
        .iter()
        .map(|r| r.id.clone())
        .filter(|id| !crate::actions::READS.contains(&id.as_str()))
        .collect()
}

/// Every editor has exactly one field on the item's id, labelled "<Kind> name"; the format's
/// free-text names of setups and operations are not shown, and a tool's is its Description.
#[test]
fn every_editor_has_one_name_field() {
    for (editor, fields) in every_editor() {
        let mut names = Vec::new();
        let mut free = Vec::new();
        walk(&fields, false, &mut |f, _| match f.ptr.as_str() {
            "/id" => names.push(f.label.clone()),
            // A fixture's name (M2l.6) is the fixture's own, in the setup's list.
            "/name" if f.label == "Fixture name" => {}
            "/name" => free.push(f.label.clone()),
            _ => {}
        });
        let want = match editor.as_str() {
            "setup" | "new setup" => "Setup name",
            "part" => "Part name",
            "tool" => "Tool name",
            "laser" => "Laser name",
            _ => "Operation name",
        };
        assert_eq!(names, [want], "{editor}");
        assert!(free.is_empty(), "{editor}: {free:?}");
    }
    let mut description = Vec::new();
    walk(&tool_fields(), false, &mut |f, _| {
        if f.ptr == "/tool/name" {
            description.push((f.label.clone(), f.fallback.clone()));
        }
    });
    assert_eq!(
        description,
        [("Tool description".to_owned(), Some("/id".to_owned()))]
    );
}

/// Each editor of the pocket job shows its one Name, with the item's id in it; the job's one
/// setup is quiet and shows none (M2c.10), a setup among two does.
#[test]
fn each_editor_shows_the_name() {
    let mut h = pocket_job();
    click(&mut h, "Properties of top");
    assert!(!shown(&h, "Setup name"));
    click(&mut h, "Job");
    click(&mut h, "Add setup");
    crate::harness::fill_new_setup(&mut Script::new(&mut h), "flip", [80, 60, 15]);
    click(&mut h, "Add the setup");
    for (node, label, id) in [
        ("Tool flat6", "Tool name", "flat6"),
        ("Part plate", "Part name", "plate"),
        ("Setup top", "Setup name", "top"),
        ("Operation pocket", "Operation name", "pocket"),
    ] {
        click(&mut h, node);
        assert_eq!(h.get_all_by_label(label).count(), 1, "{node}");
        assert_eq!(h.get_by_label(label).value().as_deref(), Some(id), "{node}");
        assert!(!shown(&h, "Setup id") && !shown(&h, "Operation id") && !shown(&h, "Tool id"));
    }
    // A new operation's Name may stay empty: the engine gives it the first free one.
    click(&mut h, "Toolpaths");
    click(&mut h, "Add pocket");
    assert_eq!(h.get_all_by_label("Operation name").count(), 1);
    assert_eq!(
        h.get_by_label("Operation name").value().as_deref(),
        Some("")
    );
}

/// A renamed tool: the operation cutting with it follows, in the same `job.edit` (one undo
/// step, after the reference read), the tool stays selected, and Undo takes both back.
#[test]
fn renaming_a_tool_renames_its_operations_in_one_undo_step() {
    let mut h = pocket_job();
    let before = h.state().job().cloned().unwrap();
    click(&mut h, "Tool flat6");
    let (from, undo) = (h.state().log().len(), undo_len(&h));
    type_into(&mut h, "Tool name", "endmill-6");
    click(&mut h, "Apply tool");
    let job = h.state().job().cloned().unwrap();
    assert_eq!(
        job["tools"][0]["id"],
        "endmill-6",
        "{:?}",
        h.state().problem_lines()
    );
    assert_eq!(job["setups"][0]["operations"][0]["tool"], "endmill-6");
    assert_eq!(undo_len(&h), undo + 1);
    let sent = sent_since(&h, from);
    assert_eq!(
        sent.iter().filter(|c| *c == "job.edit").count(),
        1,
        "{sent:?}"
    );
    assert!(sent.contains(&"job.references".to_owned()), "{sent:?}");
    assert_eq!(h.state().selection(), &Selection::Tool("endmill-6".into()));
    h.get_by_label("Tool endmill-6");
    click(&mut h, "Job");
    click(&mut h, "Undo");
    assert_eq!(h.state().job(), Some(&before));
}

/// A renamed part: every field naming it follows (here an operation's geometry), one undo step.
#[test]
fn renaming_a_part_renames_every_reference() {
    let mut h = pocket_job();
    let patch = json!({ "patch": [
        { "op": "add", "path": "/setups/0/operations/0/geometry/part", "value": "plate" }
    ] });
    assert!(h.state_mut().edit("job.edit", patch).is_some());
    click(&mut h, "Part plate");
    let undo = undo_len(&h);
    type_into(&mut h, "Part name", "bracket");
    type_into(&mut h, "Position (mm) x", "12");
    click(&mut h, "Apply part");
    let job = h.state().job().cloned().unwrap();
    assert_eq!(
        job["parts"][0]["id"],
        "bracket",
        "{:?}",
        h.state().problem_lines()
    );
    assert_eq!(job["parts"][0]["transform"][0][3], json!(12.0));
    assert_eq!(
        job["setups"][0]["operations"][0]["geometry"]["part"],
        "bracket"
    );
    assert_eq!(undo_len(&h), undo + 1, "the Name and the move in one step");
    assert_eq!(h.state().selection(), &Selection::Part("bracket".into()));
}

/// The active setup renamed stays active and selected (a setup among two: the job's one asks no
/// name, M2c.10).
#[test]
fn renaming_the_active_setup_keeps_it_active() {
    let mut h = pocket_job();
    click(&mut h, "Job");
    click(&mut h, "Add setup");
    crate::harness::fill_new_setup(&mut Script::new(&mut h), "flip", [80, 60, 15]);
    click(&mut h, "Add the setup");
    click(&mut h, "Setup top");
    let undo = undo_len(&h);
    type_into(&mut h, "Setup name", "first");
    click(&mut h, "Apply setup");
    assert_eq!(
        h.state().job().unwrap()["setups"][0]["id"],
        "first",
        "{:?}",
        h.state().problem_lines()
    );
    assert_eq!(undo_len(&h), undo + 1);
    assert_eq!(h.state().selected_setup(), Some("first"));
    assert_eq!(h.state().selection(), &Selection::Setup("first".into()));
}

/// A renamed operation nothing names is one `op.update`; it stays selected.
#[test]
fn renaming_an_operation_keeps_it_selected() {
    let mut h = pocket_job();
    click(&mut h, "Operation pocket");
    let (from, undo) = (h.state().log().len(), undo_len(&h));
    type_into(&mut h, "Operation name", "rough");
    click(&mut h, "Apply operation");
    assert_eq!(
        h.state().job().unwrap()["setups"][0]["operations"][0]["id"],
        "rough",
        "{:?}",
        h.state().problem_lines()
    );
    assert_eq!(undo_len(&h), undo + 1);
    assert!(sent_since(&h, from).contains(&"op.update".to_owned()));
    assert_eq!(h.state().selection(), &Selection::Op("rough".into()));
}

/// A Name another setup has, or one with a character a file name cannot hold, is marked
/// beside the field as the validator words it, and nothing is sent.
#[test]
fn a_taken_or_bad_name_is_marked_and_nothing_is_sent() {
    let mut h = pocket_job();
    click(&mut h, "Job");
    click(&mut h, "Add setup");
    crate::harness::fill_new_setup(&mut Script::new(&mut h), "flip", [80, 60, 15]);
    click(&mut h, "Add the setup");
    assert_eq!(h.state().selected_setup(), Some("flip"));
    let job = h.state().job().cloned().unwrap();
    for (name, mark) in [
        ("top", "⚠ duplicate_id: setup id `top` is used twice"),
        (
            "flip/2",
            "⚠ `flip/2` is not an id (1 to 64 of A-Z a-z 0-9 - _ .)",
        ),
    ] {
        h.state_mut().ws.forms.clear();
        h.run();
        let sent = edits_sent(&h);
        type_into(&mut h, "Setup name", name);
        click(&mut h, "Apply setup");
        assert_eq!(edits_sent(&h), sent, "{name}: nothing is sent");
        assert_eq!(h.state().job(), Some(&job));
        h.get_by_label(mark);
    }
}

/// A tool's Description left empty is its Name.
#[test]
fn an_empty_description_is_the_tool_name() {
    let mut h = pocket_job();
    click(&mut h, "Job");
    click(&mut h, "Add tool");
    for (label, text) in [
        ("Tool name", "flat3"),
        ("Cutter diameter (mm)", "3"),
        ("Flute length (mm)", "12"),
        ("Shank diameter (mm)", "3"),
        ("Stickout (mm)", "20"),
        ("Gauge length (mm)", "60"),
        ("Flutes", "2"),
    ] {
        type_into(&mut h, label, text);
    }
    click(&mut h, "Add the tool");
    let job = h.state().job().cloned().unwrap();
    assert_eq!(
        job["tools"][1]["id"],
        "flat3",
        "{:?}",
        h.state().problem_lines()
    );
    assert_eq!(job["tools"][1]["tool"]["name"], "flat3");
}

/// M2n.7: the job's notes (`meta.notes`) are a field of the job's own editor: applied in one
/// edit beside the name, shown again from the job, and left out of the job when emptied, as the
/// format writes them.
#[test]
fn the_jobs_notes_are_edited_with_its_name() {
    let mut h = pocket_job();
    crate::harness::click_tree_space(&mut Script::new(&mut h));
    let name = h.state().job().unwrap()["meta"]["name"].clone();
    assert!(h.state().job().unwrap()["meta"].get("notes").is_none());
    let undo = undo_len(&h);
    let notes = "Oak, batch 12: check the clamps after the first pass";
    type_into(&mut h, crate::editors::nodes::NOTES, notes);
    click(&mut h, crate::editors::APPLY_JOB);
    let meta = h.state().job().unwrap()["meta"].clone();
    assert_eq!(meta["notes"], notes, "{:?}", h.state().problem_lines());
    assert_eq!(meta["name"], name);
    assert_eq!(undo_len(&h), undo + 1);
    // Read back from the job into the field.
    h.state_mut().ws.forms.clear();
    h.run();
    assert_eq!(h.state().ws.forms["job"].values["/notes"], notes);
    // Emptied: the job holds no notes, not an empty text.
    type_into(&mut h, crate::editors::nodes::NOTES, "");
    click(&mut h, crate::editors::APPLY_JOB);
    let meta = h.state().job().unwrap()["meta"].clone();
    assert!(meta.get("notes").is_none(), "{meta}");
    assert_eq!(meta["name"], name);
}
