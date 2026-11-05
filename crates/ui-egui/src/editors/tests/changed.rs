//! M2d.5, changed values marked where they are (UI review 3): a field whose value differs from
//! the saved one has a dot before its label, a tinted fill and the note "Changed: was <saved
//! value>" as its tooltip and accessibility description; a field changed back is unmarked; the
//! editor's heading carries no mark and its footer says whether anything is unsaved. Field kinds
//! and editors: numbers, choices, switches, variants (the origin's corner picker too), a point's
//! parts, a matrix, text, a list and its items; the operation, setup, part, tool and job
//! editors.

use super::ergonomics::open_advanced;
use super::*;
use crate::corner_picker::Spot;
use egui::Shape;

/// The fields marked as changed, sorted (an editor draws them in its own order).
fn marked(h: &Harness<'_, Shell>) -> Vec<String> {
    let mut v = changed_fields(h);
    v.sort();
    v
}

fn sorted(labels: &[&str]) -> Vec<String> {
    let mut v: Vec<String> = labels.iter().map(|s| (*s).to_owned()).collect();
    v.sort();
    v
}

/// The note of changed field `label`.
fn note_of(h: &Harness<'_, Shell>, label: &str) -> Option<String> {
    changed_notes(h)
        .into_iter()
        .find(|(l, _)| l == label)
        .map(|(_, n)| n)
}

/// No mark of unsaved changes on the editor's heading `heading` ("Operation pocket"): it is
/// the title alone, as before any change.
fn heading_unmarked(h: &Harness<'_, Shell>, heading: &str) {
    assert!(
        h.query_by_label_contains(&format!("Inspector: {heading}"))
            .is_some(),
        "no heading {heading}"
    );
    assert!(!shown(h, OLD_MARK));
    assert!(!shown(h, "unsaved"));
    assert!(h.query_by_label_contains("● ").is_none());
}

/// Every shape drawn last frame, flattened.
fn shapes(h: &Harness<'_, Shell>) -> Vec<Shape> {
    fn walk(s: &Shape, out: &mut Vec<Shape>) {
        match s {
            Shape::Vec(v) => v.iter().for_each(|s| walk(s, out)),
            s => out.push(s.clone()),
        }
    }
    let mut out = Vec::new();
    for c in &h.output().shapes {
        walk(&c.shape, &mut out);
    }
    out
}

/// Whether the field `label` is drawn with the changed tint, and whether a changed dot is drawn
/// left of it on its line (the label column).
fn tint_and_dot(h: &Harness<'_, Shell>, label: &str) -> (bool, bool) {
    let field = h.get_by_label(label).rect();
    let all = shapes(h);
    let tinted = all.iter().any(|s| match s {
        Shape::Rect(r) => {
            r.fill == theme::color::CHANGED && r.rect.expand(1.0).contains_rect(field.shrink(2.0))
        }
        _ => false,
    });
    let dot = all.iter().any(|s| match s {
        Shape::Circle(c) => {
            // On the field's line, or on the label's above it (a stacked row).
            c.fill == theme::color::WARNING
                && c.center.x < field.left()
                && c.center.y > field.top() - 2.0 * field.height()
                && c.center.y < field.bottom()
        }
        _ => false,
    });
    (tinted, dot)
}

/// In the operation's editor, a change marks exactly the field changed, of every kind the
/// editor has (a number, a choice, a switch, a variant), with the tint and the dot; the heading
/// stays unmarked and the footer says "Unsaved changes"; each field changed back is unmarked,
/// and with all of them back the footer says "No unsaved changes".
#[test]
fn a_change_marks_exactly_its_field_and_changing_it_back_unmarks_it() {
    let mut h = pocket_job();
    open_advanced(&mut h, "Advanced operation fields");
    heading_unmarked(&h, "Operation pocket");
    assert_eq!(marked(&h), Vec::<String>::new());
    assert_eq!(tint_and_dot(&h, "Step down (mm)"), (false, false));

    type_into(&mut h, "Step down (mm)", "1.5");
    assert_eq!(marked(&h), ["Step down (mm)"]);
    assert_eq!(tint_and_dot(&h, "Step down (mm)"), (true, true));
    assert_eq!(tint_and_dot(&h, "Cut feed (mm/min)"), (false, false));
    heading_unmarked(&h, "Operation pocket");
    h.get_by_label(UNSAVED);

    choose(&mut h, "Direction", "Conventional");
    click(&mut h, "Enabled");
    choose(&mut h, "Entry", "Ramp");
    let all = ["Step down (mm)", "Direction", "Enabled", "Entry"];
    assert_eq!(marked(&h), sorted(&all));
    for label in ["Direction", "Entry"] {
        assert_eq!(tint_and_dot(&h, label), (true, true), "{label}");
    }
    assert!(tint_and_dot(&h, "Enabled").1, "the switch's dot");
    // The ramp's angle, shown with the new choice, is not changed itself.
    h.get_by_label("Ramp angle (deg)");
    heading_unmarked(&h, "Operation pocket");

    // Changed back one by one, each is unmarked; the others stay marked.
    type_into(&mut h, "Step down (mm)", "2");
    assert_eq!(marked(&h), sorted(&all[1..]));
    assert_eq!(tint_and_dot(&h, "Step down (mm)"), (false, false));
    choose(&mut h, "Direction", "Climb");
    click(&mut h, "Enabled");
    assert_eq!(marked(&h), ["Entry"]);
    h.get_by_label(UNSAVED);
    choose(&mut h, "Entry", "Helix");
    assert_eq!(marked(&h), Vec::<String>::new());
    h.get_by_label(SAVED);
}

/// The note names the saved value with its unit, as the field's tooltip and its
/// accessibility description; an empty saved value says the default it stood for.
#[test]
fn the_note_names_the_saved_value() {
    let mut h = pocket_job();
    open_advanced(&mut h, "Advanced operation fields");
    let was = |h: &Harness<'_, Shell>, label: &str| note_of(h, label).unwrap_or_default();
    type_into(&mut h, "Step down (mm)", "1.5");
    assert_eq!(was(&h, "Step down (mm)"), "Changed: was 2 mm");
    type_into(&mut h, "Cut feed (mm/min)", "999");
    let feed = was(&h, "Cut feed (mm/min)");
    assert!(
        feed.starts_with("Changed: was ") && feed.ends_with(" mm/min"),
        "{feed}"
    );
    click(&mut h, "Enabled");
    assert_eq!(was(&h, "Enabled"), "Changed: was on");
    choose(&mut h, "Entry", "Plunge");
    assert_eq!(was(&h, "Entry"), "Changed: was Helix");
    choose(&mut h, "Direction", "Conventional");
    assert_eq!(was(&h, "Direction"), "Changed: was Climb");

    // The tooltip of the field, on hovering it.
    h.get_by_label("Step down (mm)").hover();
    h.run();
    h.get_by_label("Changed: was 2 mm");
}

/// A field the validator marks with a problem and that is changed shows both: the problem
/// under it (in place of its hint) and the change's dot, tint and note; correcting the value
/// to the saved one leaves neither.
#[test]
fn a_changed_field_with_a_problem_shows_both() {
    let mut h = pocket_job();
    let saved = h.state().ws.forms["op:pocket"].values["/kind/pocket/stepover"].clone();
    type_into(&mut h, "Stepover (× Ø)", "1.5");
    click(&mut h, "Step down (mm)");
    h.get_by_label("⚠ must be above 0 and at most 1, is 1.5");
    assert_eq!(marked(&h), ["Stepover (× Ø)"]);
    assert_eq!(tint_and_dot(&h, "Stepover (× Ø)"), (true, true));
    let note = note_of(&h, "Stepover (× Ø)").unwrap_or_default();
    assert!(note.starts_with("Changed: was "), "{note}");

    type_into(&mut h, "Stepover (× Ø)", &saved);
    click(&mut h, "Step down (mm)");
    assert!(
        h.query_by_label_contains("must be above 0 and at most 1")
            .is_none()
    );
    assert_eq!(marked(&h), Vec::<String>::new());
}

/// The setup's editor: a number, a choice and the origin picked on the drawing (a variant whose
/// corner is its choice) are marked, the origin's note in the drawing's words.
#[test]
fn the_setups_editor_marks_its_changed_fields() {
    let mut h = pocket_job();
    click(&mut h, "Setup top");
    heading_unmarked(&h, "Setup top");
    assert_eq!(marked(&h), Vec::<String>::new());

    let x = h.state().ws.forms["setup:top"].values["/stock/shape/box/size/0"].clone();
    type_into(&mut h, "Stock size (mm) x", "99");
    choose(&mut h, "Material", "Wood");
    let back_right = Spot::Corner {
        x: "max",
        y: "max",
        z: "top",
    };
    click(&mut h, &back_right.label());
    assert_eq!(
        marked(&h),
        sorted(&["Stock size (mm) x", "Material", "Coordinate origin"])
    );
    // The part's own note; the row's label names every part in its tooltip.
    assert_eq!(
        note_of(&h, "Stock size (mm) x"),
        Some(format!("Changed: was {x} mm"))
    );
    assert_eq!(
        note_of(&h, "Material").as_deref(),
        Some("Changed: was Aluminium")
    );
    let was = crate::labels::corner("min", "min", "top");
    assert_eq!(
        note_of(&h, "Coordinate origin"),
        Some(format!("Changed: was the {was}"))
    );
    heading_unmarked(&h, "Setup top");
    h.get_by_label(UNSAVED);

    // The corner picked back: unmarked.
    let front_left = Spot::Corner {
        x: "min",
        y: "min",
        z: "top",
    };
    click(&mut h, &front_left.label());
    assert_eq!(marked(&h), sorted(&["Stock size (mm) x", "Material"]));
}

/// The part's editor: a point's parts are marked one by one (the changed part tinted, the
/// note on it), and so are a matrix's numbers.
#[test]
fn the_parts_editor_marks_a_points_part_and_a_matrix_number() {
    let mut h = pocket_job();
    click(&mut h, "Part plate");
    heading_unmarked(&h, "Part plate");
    let y = h.state().ws.forms["part:plate"].values["/transform/1/3"].clone();
    type_into(&mut h, "Move (mm) y", "5");
    assert_eq!(marked(&h), ["Move (mm) y"]);
    assert_eq!(
        note_of(&h, "Move (mm) y"),
        Some(format!("Changed: was {y} mm"))
    );
    assert_eq!(tint_and_dot(&h, "Move (mm) y"), (true, true));
    assert!(!tint_and_dot(&h, "Move (mm) x").0, "only the part changed");

    open_advanced(&mut h, "Advanced part fields");
    let cell = "Rotate, scale, mirror row 2 column 2";
    type_into(&mut h, cell, "2");
    // The cell, and the matrix's name with the matrix as saved, row by row.
    let matrix = "Rotate, scale, mirror";
    assert_eq!(marked(&h), sorted(&["Move (mm) y", cell, matrix]));
    assert_eq!(note_of(&h, cell).as_deref(), Some("Changed: was 1"));
    assert_eq!(
        note_of(&h, matrix).as_deref(),
        Some("Changed: was 1 0 0; 0 1 0; 0 0 1")
    );
    type_into(&mut h, cell, "1");
    type_into(&mut h, "Move (mm) y", &y);
    assert_eq!(marked(&h), Vec::<String>::new());
    h.get_by_label(SAVED);
}

/// The tool's editor: text, a number, a switch, the cutter's kind (an internally tagged
/// variant) and the feed presets (a list: an added item marks the list and its new fields;
/// removed again, nothing is marked).
#[test]
fn the_tools_editor_marks_text_numbers_choices_and_its_list() {
    let mut h = pocket_job();
    click(&mut h, "Tool flat6");
    heading_unmarked(&h, "Tool flat6");
    type_into(&mut h, "Tool description", "a new description");
    type_into(&mut h, "Cutter diameter (mm)", "6.5");
    click(&mut h, "Centre cutting");
    choose(&mut h, "Cutter", "Ball end mill");
    assert_eq!(
        marked(&h),
        sorted(&[
            "Tool description",
            "Cutter diameter (mm)",
            "Centre cutting",
            "Cutter"
        ])
    );
    assert_eq!(
        note_of(&h, "Cutter diameter (mm)").as_deref(),
        Some("Changed: was 6 mm")
    );
    assert_eq!(
        note_of(&h, "Cutter").as_deref(),
        Some("Changed: was Flat end mill")
    );
    click(&mut h, "Cancel tool");
    assert_eq!(marked(&h), Vec::<String>::new());

    open_advanced(&mut h, "Advanced tool fields");
    let presets = h.state().ws.forms["tool:flat6"].values["/presets#"].clone();
    let n: usize = presets.parse().unwrap();
    click(&mut h, "Add preset");
    let new = changed_fields(&h);
    assert!(new.contains(&"Feed presets".to_owned()), "{new:?}");
    assert!(new.contains(&"Preset spindle (rpm)".to_owned()), "{new:?}");
    let list = note_of(&h, "Feed presets").unwrap_or_default();
    let was = match n {
        0 => "Changed: was no presets".to_owned(),
        1 => "Changed: was 1 preset".to_owned(),
        n => format!("Changed: was {n} presets"),
    };
    assert_eq!(list, was);
    assert_eq!(
        note_of(&h, "Preset spindle (rpm)").as_deref(),
        Some(crate::form::NEW_NOTE)
    );
    click(&mut h, &format!("Remove preset {}", n + 1));
    assert_eq!(marked(&h), Vec::<String>::new());
    h.get_by_label(SAVED);
}

/// The job's own editor and a new operation's (marked against its starting template and the
/// tool preset that filled it).
#[test]
fn the_job_and_new_item_editors_mark_their_changed_fields() {
    let mut h = pocket_job();
    crate::harness::click_tree_space(&mut Script::new(&mut h));
    heading_unmarked(&h, "Job");
    type_into(&mut h, "Job name", "renamed");
    assert_eq!(marked(&h), ["Job name"]);
    h.get_by_label(UNSAVED);
    click(&mut h, &cancel_label(crate::editors::APPLY_JOB));

    click(&mut h, "Toolpaths");
    click(&mut h, "Add pocket");
    heading_unmarked(&h, "New operation · Pocket · setup top");
    // The tool's preset filled the feeds: no change.
    assert_eq!(marked(&h), Vec::<String>::new());
    type_into(&mut h, "Cut feed (mm/min)", "777");
    assert_eq!(marked(&h), ["Cut feed (mm/min)"]);
    h.get_by_label(UNSAVED);
}

/// A folded "Advanced" section holding changed fields shows it on its header (the dot, and
/// "Changed fields inside: …" as its description and tooltip), so a change is never hidden;
/// unfolded, the header carries no mark (the fields show theirs); with the fields changed back,
/// the folded header is unmarked.
#[test]
fn a_folded_section_names_the_changed_fields_inside() {
    let header = "Advanced operation fields";
    let mut h = pocket_job();
    let description = |h: &Harness<'_, Shell>| {
        use crate::harness::NodeT;
        h.get_by_label(header).accesskit_node().description()
    };
    let dot = |h: &Harness<'_, Shell>| {
        let r = h.get_by_label(header).rect();
        shapes(h).iter().any(|s| match s {
            Shape::Circle(c) => c.fill == theme::color::WARNING && r.contains(c.center),
            _ => false,
        })
    };
    open_advanced(&mut h, header);
    let ramp = "Ramp feed (mm/min)";
    let saved = h.state().ws.forms["op:pocket"].values["/feeds/ramp"].clone();
    choose(&mut h, "Direction", "Conventional");
    type_into(&mut h, ramp, "321");
    // Unfolded: the fields are marked, the header is not.
    assert_eq!(marked(&h), sorted(&["Direction", ramp]));
    assert_eq!(description(&h), None);
    assert!(!dot(&h));

    click(&mut h, header);
    assert!(!shown(&h, "Retract"), "folded");
    let note = description(&h).unwrap_or_default();
    let inside = note
        .strip_prefix(&format!("{}: ", crate::form::INSIDE))
        .unwrap_or_default();
    let mut names: Vec<&str> = inside.split(", ").collect();
    names.sort_unstable();
    assert_eq!(names, ["Direction", ramp], "{note}");
    assert!(dot(&h), "the header's dot");
    h.get_by_label(header).hover();
    h.run();
    h.get_by_label(&note);

    // Unfolded, changed back, folded: no mark.
    click(&mut h, header);
    assert_eq!(description(&h), None);
    choose(&mut h, "Direction", "Climb");
    type_into(&mut h, ramp, &saved);
    click(&mut h, header);
    assert!(!shown(&h, "Retract"), "folded");
    assert_eq!(description(&h), None);
    assert!(!dot(&h));
    assert_eq!(marked(&h), Vec::<String>::new());
}
