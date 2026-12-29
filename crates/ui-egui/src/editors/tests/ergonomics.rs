//! M2b.20, editor ergonomics (review E2–E5): *Apply* and *Reset all* stay in view below a long
//! editor, a changed editor says so in its footer and marks its changed fields (M2d.5), Enter
//! applies, leaving a field checks its value with
//! `job.validate` once per change and sends no edit, the stepover shows in both units, and no
//! label, unit or default is cut short. M2g.5: every editor's *Reset all* drops its edits and
//! keeps it open, and its *Close* closes it (asking first while it has changes, see
//! `close.rs`); a new item's editor has *Add* in place of *Apply*.

use super::*;
use crate::harness::NodeT;
use egui::Key;
use egui::Vec2;

const SMALL: Vec2 = Vec2::new(800.0, 600.0);
const LARGE: Vec2 = Vec2::new(1280.0, 800.0);

/// `h` drawn at `size`, settled.
fn resize(h: &mut Harness<'_, Shell>, size: Vec2) {
    h.set_size(size);
    h.run();
}

/// The checks run on leaving a field so far.
fn on_leave(h: &Harness<'_, Shell>) -> usize {
    h.state().checks_on_leave().len()
}

/// Every `job.validate` the shell ran.
fn validates(h: &Harness<'_, Shell>) -> usize {
    h.state()
        .log()
        .iter()
        .filter(|r| r.id == "job.validate")
        .count()
}

fn pocket_value(h: &Harness<'_, Shell>, pointer: &str) -> Value {
    let job = h.state().job().cloned().unwrap();
    job.pointer(&format!("/setups/0/operations/0{pointer}"))
        .cloned()
        .unwrap_or(Value::Null)
}

/// The rectangle the inspector's editors are seen in: under its heading, above the bottom
/// panel's tabs.
fn inspector_view(h: &Harness<'_, Shell>) -> egui::Rect {
    let top = h.get_by_label("Inspector").rect().bottom();
    let bottom = h.get_by_label("Verify").rect().top();
    let x = h.get_by_label("Inspector").rect().left();
    egui::Rect::from_x_y_ranges(x..=x + 400.0, top..=bottom)
}

/// In a long editor at 800 × 600 (the pocket with its Advanced section open, a field changed),
/// *Apply* and *Reset all* stay in the inspector's view wherever it is scrolled: at the top of the form, with
/// fields running on below them, and at its end.
#[test]
fn the_buttons_stay_in_view_in_a_long_editor_at_800x600() {
    let mut h = pocket_job();
    click(&mut h, "Advanced operation fields");
    // A change, so that Apply and Reset all show (M2g.5's footer rule as the owner set it).
    type_into(&mut h, "Step down (mm)", "1.5");
    resize(&mut h, SMALL);
    let view = inspector_view(&h);
    let role = egui::accesskit::Role::ComboBox;
    for (end, label) in [("top", "Tool"), ("end", "Retract")] {
        h.get_by_role_and_label(role, label).scroll_to_me();
        h.run();
        for button in ["Apply operation", "Reset all: operation"] {
            let r = h.get_by_label(button).rect();
            assert!(
                view.expand(1.0).contains_rect(r),
                "{button} at the form's {end}: {r:?} not in {view:?}"
            );
        }
    }
    // Scrolled to the top, the form runs on below the buttons: they are not at its end.
    h.get_by_role_and_label(role, "Tool").scroll_to_me();
    h.run();
    let apply = h.get_by_label("Apply operation").rect();
    let retract = h.get_by_role_and_label(role, "Retract").rect();
    assert!(retract.top() > apply.bottom(), "{retract:?} {apply:?}");
    // The same in the setup's editor, opened from its node in the job tree (M2b.17).
    click(&mut h, "Properties of top");
    open_advanced(&mut h, "Advanced setup fields");
    type_into(&mut h, "Stock size (mm) x", "123");
    h.get_by_label("Stock size (mm) x").scroll_to_me();
    h.run();
    let view = inspector_view(&h);
    for button in [crate::editors::APPLY_PROPERTIES, "Reset all: properties"] {
        let r = h.get_by_label(button).rect();
        assert!(
            view.expand(1.0).contains_rect(r),
            "{button}: {r:?} not in {view:?}"
        );
    }
}

/// A changed editor says so in its footer and marks the changed field (M2d.5; its heading
/// carries no mark); an existing item's *Reset all* (M2g.5) drops the edits without a command
/// and leaves the editor open on the item's values; an apply clears the mark, and so does one
/// that changes nothing ("2.0" for 2 is no change).
#[test]
fn an_existing_items_reset_all_drops_the_edits_and_runs_no_command() {
    let mut h = pocket_job();
    assert_eq!(changed_fields(&h), Vec::<String>::new());
    h.get_by_label(SAVED);
    // Nothing to reset or apply: neither button shows; Close does.
    assert!(
        h.query_by_label("Reset all: operation").is_none(),
        "nothing to reset"
    );
    assert!(
        h.query_by_label("Apply operation").is_none(),
        "nothing to apply"
    );
    h.get_by_label("Close operation");
    assert!(h.query_by_label_contains("Revert").is_none());

    type_into(&mut h, "Step down (mm)", "1.5");
    assert_eq!(changed_fields(&h), ["Step down (mm)"]);
    assert!(!shown(&h, OLD_MARK));
    h.get_by_label(UNSAVED);
    h.get_by_label("Reset all: operation");
    h.get_by_label("Apply operation");
    let n = h.state().log().len();
    let selection = h.state().ws.selection.clone();
    click(&mut h, "Reset all: operation");
    assert_eq!(h.state().log().len(), n, "Reset all runs no command");
    assert_eq!(
        h.state().ws.forms["op:pocket"].values["/heights/step_down"],
        "2"
    );
    assert_eq!(changed_fields(&h), Vec::<String>::new());
    h.get_by_label(SAVED);
    assert_eq!(pocket_value(&h, "/heights/step_down"), json!(2.0));
    // The editor stays open on the operation, still selected.
    assert_eq!(h.state().ws.selection, selection);
    assert!(
        h.query_by_label_contains("Inspector: Operation pocket")
            .is_some()
    );
    assert!(h.query_by_label("Apply operation").is_none());

    // Applied, the mark goes: the form loads again from the changed job.
    type_into(&mut h, "Step down (mm)", "1.5");
    click(&mut h, "Apply operation");
    assert_eq!(pocket_value(&h, "/heights/step_down"), json!(1.5));
    assert_eq!(changed_fields(&h), Vec::<String>::new());
    h.get_by_label(SAVED);

    // The same value typed another way changes nothing, and the mark goes with the apply.
    type_into(&mut h, "Step down (mm)", "1.50");
    assert_eq!(changed_fields(&h), ["Step down (mm)"]);
    let sent = edits_sent(&h);
    click(&mut h, "Apply operation");
    assert_eq!(edits_sent(&h), sent);
    assert_eq!(changed_fields(&h), Vec::<String>::new());

    // Every editor of an existing item names its own Reset all and Close, and they are local.
    for (apply, close, reset) in [
        ("Apply operation", "Close operation", "Reset all: operation"),
        ("Apply setup", "Close setup", "Reset all: setup"),
        (
            crate::editors::APPLY_PROPERTIES,
            "Close properties",
            "Reset all: properties",
        ),
        ("Apply part", "Close part", "Reset all: part"),
        ("Apply tool", "Close tool", "Reset all: tool"),
    ] {
        assert_eq!(close_label(apply), close);
        assert_eq!(reset_label(close), reset);
        assert!(crate::actions::LOCAL.contains(&close), "{close}");
        assert!(is_local_prefix(reset), "{reset}");
    }
    for close in [
        "Close new operation",
        "Close new setup",
        crate::editors::CLOSE_NEW_PROPERTIES,
        crate::editors::CLOSE_NEW_TOOL,
    ] {
        assert!(crate::actions::LOCAL.contains(&close), "{close}");
        assert!(is_local_prefix(&reset_label(close)), "{close}");
    }
}

/// Whether button `name` runs no command by the start of its name.
fn is_local_prefix(name: &str) -> bool {
    crate::actions::LOCAL_PREFIXES
        .iter()
        .any(|p| name.starts_with(p))
}

/// A new item's editor has its add button, *Reset all* and *Close* (M2g.5), no *Revert*;
/// *Close* is enabled before any change, runs no command and closes the editor; *Reset all*
/// puts the values it starts with back and keeps it open; with a change, *Close* asks first
/// and the prompt's *Discard* closes it with its edits, so that it opens again on the
/// template.
#[test]
fn a_new_items_editor_has_add_reset_all_and_close() {
    let mut h = pocket_job();
    let cases: [(&[&str], &str, &str, &str, &str); 3] = [
        (
            &["Toolpaths", "Add pocket"],
            "New operation",
            "Add the operation",
            "Close new operation",
            "Step down (mm)",
        ),
        (
            &["Job", "Add setup"],
            "New setup",
            "Add the setup",
            "Close new setup",
            "Stock size (mm) x",
        ),
        (
            &["Job", "Add tool"],
            "New tool",
            "Add the tool",
            crate::editors::CLOSE_NEW_TOOL,
            "Cutter diameter (mm)",
        ),
    ];
    for (open, heading, add, close, field) in cases {
        let open_editor = |h: &mut Harness<'_, Shell>| {
            for label in open {
                click(h, label);
            }
            assert!(
                h.query_by_label_contains(&format!("Inspector: {heading}"))
                    .is_some(),
                "{open:?}: no heading {heading}"
            );
        };
        let is_open = |h: &Harness<'_, Shell>| {
            h.query_by_label_contains(&format!("Inspector: {heading}"))
                .is_some()
        };
        let reset = reset_label(close);
        open_editor(&mut h);
        h.get_by_label(add);
        assert!(
            !h.get_by_label(close).accesskit_node().is_disabled(),
            "{close} before a change"
        );
        assert!(
            h.query_by_label(&reset).is_none(),
            "{reset} before a change"
        );
        assert!(h.query_by_label_contains("Revert").is_none(), "{heading}");
        // Unchanged, Close closes at once.
        let n = h.state().log().len();
        click(&mut h, close);
        assert!(!is_open(&h), "{close} left the editor open");
        assert!(h.query_by_label(crate::editors::DISCARD).is_none());

        // Reset all: the starting values back, the editor open.
        open_editor(&mut h);
        type_into(&mut h, field, "17");
        assert_eq!(changed_fields(&h), [field], "{heading}");
        assert!(!shown(&h, OLD_MARK));
        h.get_by_label(UNSAVED);
        click(&mut h, &reset);
        assert!(
            changed_fields(&h).is_empty(),
            "{heading}: marked after {reset}"
        );
        assert!(is_open(&h), "{reset} closed the editor");
        h.get_by_label(SAVED);

        // Changed, Close asks; Discard closes with the edits.
        type_into(&mut h, field, "17");
        click(&mut h, close);
        assert!(is_open(&h));
        click(&mut h, crate::editors::DISCARD);
        // Nothing sent: at most the field's check on leaving it (`job.validate`, which reads),
        // now that a new setup starts complete from the current one (M2m.15).
        let sent: Vec<&str> = h.state().log()[n..]
            .iter()
            .map(|r| r.id.as_str())
            .filter(|id| *id != "job.validate" && !crate::actions::READS.contains(id))
            .collect();
        assert!(sent.is_empty(), "{close} runs no command: {sent:?}");
        assert!(!is_open(&h), "{close} left the editor open");

        // Opened again, the edit is gone.
        open_editor(&mut h);
        assert!(
            changed_fields(&h).is_empty(),
            "{heading}: marked after {close}"
        );
        h.get_by_label(SAVED);
        click(&mut h, close);
    }
}

/// Every editor the job tree opens in the inspector (M2b.17) has the footer, the marks of
/// changed fields (M2d.5) and the on-leave check: an operation, the part, a tool, the setup
/// (from its node and from its origin's), and a new operation, setup and tool. A value that
/// does not read is marked on leaving its field, and marked as changed; the heading
/// ("Inspector: …") carries no mark; *Reset all*, the editor's own, runs no command, drops
/// the edits and keeps the editor open, and *Close* (M2g.5) closes it once it has no changes;
/// in an editor of the job, leaving a changed field runs one `job.validate`. No editor has a
/// *Revert*. The machine's node, whose choice applies at once, has neither.
#[test]
fn every_editor_of_the_job_tree_has_the_footer_mark_and_checks() {
    let mut h = pocket_job();
    // (how it is opened, its heading, a number field, another field, a valid other value,
    // its Close, whether it is a new item's)
    type Case<'a> = (
        &'a [&'a str],
        &'a str,
        &'a str,
        &'a str,
        Option<&'a str>,
        &'a str,
        bool,
    );
    let cases: [Case<'_>; 8] = [
        (
            &["Operation pocket"],
            "Operation pocket",
            "Step down (mm)",
            "Cut feed (mm/min)",
            Some("1.5"),
            "Close operation",
            false,
        ),
        (
            &["Part plate"],
            "Part plate",
            "Position (mm) x",
            "Position (mm) y",
            Some("1"),
            "Close part",
            false,
        ),
        (
            &["Tool flat6"],
            "Tool flat6",
            "Cutter diameter (mm)",
            "Tool description",
            Some("6.5"),
            "Close tool",
            false,
        ),
        // The job's one setup, quiet (M2c.10): its properties.
        (
            &["Properties of top"],
            "Properties",
            "Stock size (mm) x",
            "Stock size (mm) y",
            Some("81"),
            "Close properties",
            false,
        ),
        (
            &["Origin of top"],
            "Properties",
            "Stock size (mm) x",
            "Stock size (mm) y",
            Some("82"),
            "Close properties",
            false,
        ),
        (
            &["Toolpaths", "Add pocket"],
            "New operation",
            "Step down (mm)",
            "Operation name",
            None,
            "Close new operation",
            true,
        ),
        (
            &["Job", "Add setup"],
            "New setup",
            "Stock size (mm) x",
            "Setup name",
            None,
            "Close new setup",
            true,
        ),
        (
            &["Job", "Add tool"],
            "New tool",
            "Cutter diameter (mm)",
            "Tool description",
            None,
            crate::editors::CLOSE_NEW_TOOL,
            true,
        ),
    ];
    for (open, heading, field, other, valid, close, new) in cases {
        let reset = reset_label(close);
        for label in open {
            click(&mut h, label);
        }
        assert!(
            h.query_by_label_contains(&format!("Inspector: {heading}"))
                .is_some(),
            "{open:?}: no heading {heading}"
        );
        assert!(
            changed_fields(&h).is_empty(),
            "{heading}: marked before a change"
        );
        h.get_by_label(SAVED);
        assert!(h.query_by_label_contains("Revert").is_none(), "{heading}");
        // Reset all has nothing to drop yet and does not show; Close closes any time.
        assert!(h.query_by_label(&reset).is_none(), "{reset}");
        assert!(
            !h.get_by_label(close).accesskit_node().is_disabled(),
            "{close}"
        );

        // A value that does not read: marked on leaving it, without a command.
        let n = h.state().log().len();
        type_into(&mut h, field, "abc");
        click(&mut h, other);
        h.get_by_label_contains("not a number: abc");
        assert_eq!(
            h.state().log().len(),
            n,
            "{heading}: a check that cannot read ran"
        );
        assert_eq!(changed_fields(&h), [field], "{heading}");
        assert!(!shown(&h, OLD_MARK));
        h.get_by_label(UNSAVED);
        h.get_by_label(&reset);

        // Reset all: the edits, their marks and problems gone, no command, the editor open.
        click(&mut h, &reset);
        assert_eq!(h.state().log().len(), n, "{reset} runs no command");
        assert!(
            changed_fields(&h).is_empty(),
            "{heading}: marked after {reset}"
        );
        assert!(h.query_by_label_contains("not a number: abc").is_none());
        assert!(
            h.query_by_label_contains(&format!("Inspector: {heading}"))
                .is_some(),
            "{reset} closed the editor"
        );
        h.get_by_label(SAVED);

        // In an editor of the job, a changed value that reads is checked on leaving it.
        if let Some(v) = valid {
            let (checks, sent) = (on_leave(&h), edits_sent(&h));
            type_into(&mut h, field, v);
            click(&mut h, other);
            assert_eq!(on_leave(&h), checks + 1, "{heading}: no check on leaving");
            assert_eq!(edits_sent(&h), sent);
            click(&mut h, &reset);
        }
        // Unchanged, Close closes the editor without asking.
        if new {
            click(&mut h, close);
            assert!(
                h.query_by_label_contains(&format!("Inspector: {heading}"))
                    .is_none(),
                "{close} left the editor open"
            );
        }
    }

    // The machine's choice applies at once: nothing unsaved, no footer.
    click(&mut h, crate::job_tree::MACHINE);
    assert!(h.query_by_label_contains("Inspector: Machine").is_some());
    assert!(h.query_by_label_contains("Reset all").is_none());
    // No Close but the ribbon's *Close job* (M2i.1).
    assert_eq!(
        h.query_all_by_label_contains("Close").count(),
        h.query_all_by_label(crate::ribbon::CLOSE_JOB).count()
    );
    assert!(!shown(&h, SAVED));
    assert!(changed_fields(&h).is_empty());
}

/// Enter in a field applies the editor (M2b.14), also at 800 × 600 where the footer sits over
/// the form, for a field at the form's end.
#[test]
fn enter_applies_with_the_footer_in_view() {
    let mut h = pocket_job();
    resize(&mut h, SMALL);
    let sent = edits_sent(&h);
    type_into(&mut h, "Plunge feed (mm/min)", "250");
    assert!(h.get_by_label("Plunge feed (mm/min)").is_focused());
    h.key_press(Key::Enter);
    h.run();
    assert_eq!(edits_sent(&h), sent + 1);
    assert_eq!(pocket_value(&h, "/feeds/plunge"), json!(250.0));
    assert!(changed_fields(&h).is_empty());
}

/// Leaving a field checks the values: once every field reads, `job.validate` runs on the job
/// as the edit would leave it, once per change, and its problem is marked beside the field
/// before *Apply*, with no edit sent and nothing in the Messages tab. A value that does not
/// read is marked without a command.
#[test]
fn leaving_a_field_marks_a_bad_value_without_sending_an_edit() {
    let mut h = pocket_job();
    let sent = edits_sent(&h);
    let (checks, runs) = (on_leave(&h), validates(&h));
    let messages = h.state().messages().current().len();

    type_into(&mut h, "Stepover (× Ø)", "1.5");
    assert_eq!(on_leave(&h), checks, "typing is no leaving");
    // Into another field: the stepover is left.
    click(&mut h, "Step down (mm)");
    assert_eq!(on_leave(&h), checks + 1);
    assert_eq!(validates(&h), runs + 1);
    h.get_by_label("⚠ must be above 0 and at most 1, is 1.5");
    // Leaving again without a change, and frames going by, check nothing more.
    click(&mut h, "Cut feed (mm/min)");
    click(&mut h, "Step down (mm)");
    h.run();
    assert_eq!(validates(&h), runs + 1);
    assert_eq!(edits_sent(&h), sent);
    assert_eq!(h.state().messages().current().len(), messages);
    // The check is the one Apply runs, on an inline job.
    let i = *h.state().checks_on_leave().last().unwrap();
    let r = &h.state().log()[i];
    assert_eq!(r.id, "job.validate");
    assert_eq!(
        r.params["job"]["setups"][0]["operations"][0]["kind"]["pocket"]["stepover"],
        json!(1.5)
    );

    // A value that does not read is marked on leaving it, without a command.
    type_into(&mut h, "Cut feed (mm/min)", "fast");
    click(&mut h, "Step down (mm)");
    assert_eq!(validates(&h), runs + 1);
    h.get_by_label("⚠ not a number: fast");
    // Corrected, both marks go once the values are checked again.
    type_into(&mut h, "Cut feed (mm/min)", "1000");
    type_into(&mut h, "Stepover (× Ø)", "0.5");
    click(&mut h, "Step down (mm)");
    // One check on leaving the feed (the stepover still 1.5), one on leaving the stepover.
    assert_eq!(validates(&h), runs + 3);
    assert!(!shown(&h, "⚠ must be above 0 and at most 1, is 0.5"));
    assert!(h.query_by_label_contains("⚠").is_none());
    assert_eq!(edits_sent(&h), sent);
    // Apply then sends the edit, after its own check.
    click(&mut h, "Apply operation");
    assert_eq!(edits_sent(&h), sent + 1);
    assert_eq!(validates(&h), runs + 4);
}

/// A new operation's empty required fields are not marked when the user leaves another field:
/// they are not wrong yet, and the validator waits until every field reads.
#[test]
fn leaving_a_field_of_a_new_operation_marks_only_what_was_changed() {
    let mut h = pocket_job();
    click(&mut h, "Toolpaths");
    click(&mut h, "Add pocket");
    let runs = validates(&h);
    type_into(&mut h, "Stepover (× Ø)", "abc");
    click(&mut h, "Operation name");
    h.get_by_label("⚠ not a number: abc");
    assert!(!shown(&h, "⚠ required"));
    assert_eq!(validates(&h), runs);
}

/// The stepover in both units, from the operation's tool (a 6 mm cutter): a pocket's fraction
/// of the diameter also in mm, a raster's mm also as a fraction, live as it is typed, and the
/// default an empty field stands for.
#[test]
fn the_stepover_shows_in_both_units() {
    let mut h = pocket_job();
    // The second unit under the field; what the field is for is in its tooltip (M2d.3).
    h.get_by_label("0.4 × Ø = 2.4 mm");
    assert!(
        h.query_by_label_contains("Distance between passes")
            .is_none()
    );
    type_into(&mut h, "Stepover (× Ø)", "0.5");
    h.get_by_label_contains("0.5 × Ø = 3 mm");
    // Empty, the format's default.
    type_into(&mut h, "Stepover (× Ø)", "");
    h.get_by_label_contains("default 0.4 × Ø = 2.4 mm");

    let mut h = solid_job();
    click(&mut h, "Operation shallow");
    h.get_by_label_contains("1 mm = 0.167 × Ø");
    type_into(&mut h, "Stepover (mm)", "1.2");
    h.get_by_label_contains("1.2 mm = 0.2 × Ø");
    click(&mut h, "Operation rough");
    h.get_by_label_contains("0.3 × Ø = 1.8 mm");

    // Without a tool diameter there is no second value.
    let ctx = OpContext::default();
    for kind in ["pocket", "dropcutter"] {
        walk(&op_fields(kind, &ctx), false, &mut |f, _| {
            assert!(f.also.is_none(), "{}", f.label);
        });
    }
}

/// No field label, unit, choice or default is cut short in any editor at 1280 × 800 or
/// 800 × 600 (review E2: "mm/…", "Verify against …", "default (the only …"): every editor
/// drawn with its Advanced section open, the texts noted as cut (`theme::take_cuts`) are none.
#[test]
fn no_label_unit_or_default_is_cut_in_the_editors() {
    let mut h = pocket_job();
    let mut cut = Vec::new();
    for size in [LARGE, SMALL] {
        resize(&mut h, size);
        let mut look = |h: &mut Harness<'_, Shell>, what: &str| {
            h.run();
            for c in theme::take_cuts(&h.ctx) {
                cut.push(format!("{what} at {size:?}: {c:?}"));
            }
        };
        theme::take_cuts(&h.ctx);
        click(&mut h, "Operation pocket");
        open_advanced(&mut h, "Advanced operation fields");
        look(&mut h, "pocket");
        click(&mut h, "Toolpaths");
        for (kind, label) in crate::ribbon::OP_KINDS {
            if !h.query_by_label(label).is_some() {
                continue;
            }
            click(&mut h, label);
            open_advanced(&mut h, "Advanced operation fields");
            look(&mut h, kind);
        }
        click(&mut h, "Close new operation");
        click(&mut h, "Properties of top");
        open_advanced(&mut h, "Advanced setup fields");
        look(&mut h, "setup");
        click(&mut h, "Job");
        click(&mut h, "Add setup");
        open_advanced(&mut h, "Advanced setup fields");
        look(&mut h, "new setup");
        click(&mut h, "Close new setup");
        click(&mut h, "Part plate");
        open_advanced(&mut h, "Advanced part fields");
        look(&mut h, "part");
        click(&mut h, "Tool flat6");
        open_advanced(&mut h, "Advanced tool fields");
        look(&mut h, "tool");
        click(&mut h, "Job");
        click(&mut h, "Add tool");
        open_advanced(&mut h, "Advanced tool fields");
        look(&mut h, "new tool");
        click(&mut h, crate::editors::CLOSE_NEW_TOOL);
        click(&mut h, crate::job_tree::MACHINE);
        look(&mut h, "machine");
    }
    assert!(cut.is_empty(), "{cut:#?}");
}

/// Opens the collapsed Advanced section labelled `label` unless a field in it shows.
pub(super) fn open_advanced(h: &mut Harness<'_, Shell>, label: &str) {
    // A laser operation's advanced fields hold its focus height (M5.13), a cutter's the
    // retract.
    let inside: &[&str] = match label {
        "Advanced operation fields" => &["Retract", "Focus height (mm)"],
        "Advanced setup fields" => &["Workholding"],
        "Advanced part fields" => &["Rotate, scale, mirror row 1 column 1"],
        _ => &["Measured diameter (mm)"],
    };
    let any = |h: &Harness<'_, Shell>| inside.iter().any(|i| shown(h, i));
    if !any(h) {
        click(h, label);
    }
    assert!(any(h), "{label}: {inside:?}");
}

/// The detector the test above relies on sees a cut: a default wider than its field.
#[test]
fn a_default_wider_than_its_field_is_noted_as_cut() {
    let mut h = egui_kittest::Harness::builder()
        .with_size([300.0, 100.0])
        .build_ui(|ui| {
            let mut s = String::new();
            theme::text_edit(ui, &mut s, "Narrow", "a default far too long to fit", 60.0);
        });
    h.run();
    assert_eq!(theme::take_cuts(&h.ctx), ["a default far too long to fit"]);
    // Taken, they are gone.
    assert!(theme::take_cuts(&h.ctx).is_empty());
}
