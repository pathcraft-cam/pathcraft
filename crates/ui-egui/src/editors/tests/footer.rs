//! M2d.6, short editor buttons (UI review 3): the footer shows *Apply*, *Reset all* and
//! *Close* (M2g.5; a new item's *Add* in place of *Apply*) while their accessibility names stay
//! specific ("Apply operation", "Reset all: setup", "Close setup"), so that editors drawn
//! together and the tests keep them apart. *Apply* and *Reset all* show only while the form
//! holds unsaved changes (a new item's *Add* always, *Reset all* also while the geometry is
//! chosen); the job's own editor unchanged shows no button.
//! An item is deleted by the bin on its row in the job tree, never in its editor (D62, M2f.2).

use super::*;
use crate::harness::NodeT;
use egui::Key;
use egui::Modifiers;
use egui::Shape;

/// The texts painted inside `rect` last frame.
fn texts_in(output: &egui::FullOutput, rect: egui::Rect) -> Vec<String> {
    fn walk(s: &Shape, rect: egui::Rect, out: &mut Vec<String>) {
        match s {
            Shape::Vec(v) => v.iter().for_each(|s| walk(s, rect, out)),
            Shape::Text(t) if rect.contains_rect(t.visual_bounding_rect()) => {
                out.push(t.galley.text().to_owned());
            }
            _ => {}
        }
    }
    let mut out = Vec::new();
    for c in &output.shapes {
        walk(&c.shape, rect, &mut out);
    }
    out
}

/// The text the button named `name` shows.
fn shown_text(h: &Harness<'_, Shell>, name: &str) -> Vec<String> {
    texts_in(h.output(), h.get_by_label(name).rect())
}

/// The commands that ran from log entry `from` on, with their params, without the reads of
/// what changed.
fn ran(h: &Harness<'_, Shell>, from: usize) -> Vec<(String, Value)> {
    h.state()
        .log()
        .get(from..)
        .unwrap_or_default()
        .iter()
        .filter(|r| !crate::actions::READS.contains(&r.id.as_str()))
        .map(|r| (r.id.clone(), r.params.clone()))
        .collect()
}

/// Every editor's footer shows one word per button and names each button specifically.
/// Unchanged, an existing item's shows *Close* alone, a new item's *Add* and *Close*, the job's
/// own editor no button (nothing to apply, reset or close to); none has *Delete* (D62, M2f.2:
/// the job tree deletes). The texts of *Apply* and *Reset all* are checked where they show,
/// in [`two_editors_side_by_side_keep_distinct_names`].
#[test]
fn the_footer_shows_short_texts_under_specific_names() {
    let mut h = pocket_job();
    type Case<'a> = (&'a [&'a str], &'a str, &'a str, bool);
    let cases: [Case<'_>; 7] = [
        (
            &["Operation pocket"],
            "Apply operation",
            "Close operation",
            false,
        ),
        // The job's one setup is quiet (M2c.10): its properties.
        (
            &["Properties of top"],
            crate::editors::APPLY_PROPERTIES,
            "Close properties",
            false,
        ),
        (&["Part plate"], "Apply part", "Close part", false),
        (&["Tool flat6"], "Apply tool", "Close tool", false),
        (
            &["Toolpaths", "Add pocket"],
            "Add the operation",
            "Close new operation",
            true,
        ),
        (
            &["Job", "Add setup"],
            "Add the setup",
            "Close new setup",
            true,
        ),
        (
            &["Job", "Add tool"],
            "Add the tool",
            crate::editors::CLOSE_NEW_TOOL,
            true,
        ),
    ];
    for (open, apply, close, new) in cases {
        for label in open {
            click(&mut h, label);
        }
        let first = |name: &str| short_text(name).to_owned();
        if new {
            assert_eq!(shown_text(&h, apply), [first(apply)], "{apply}");
        } else {
            assert!(
                h.query_by_label(apply).is_none(),
                "{apply} with nothing to apply"
            );
        }
        assert_eq!(shown_text(&h, close), ["Close"], "{close}");
        let reset = reset_label(close);
        assert!(
            h.query_by_label(&reset).is_none(),
            "{reset} with nothing to reset"
        );
        assert!(
            h.query_by_label_contains("Delete").is_none(),
            "an editor has no Delete ({apply})"
        );
        // A new item's editor closes with its Close.
        if new {
            click(&mut h, close);
        }
    }
    assert_eq!(short_text("Apply operation"), "Apply");
    assert_eq!(short_text("Add the operation"), "Add");
    assert_eq!(short_text("Close new tool"), "Close");
    // The job's own editor (nothing selected, M2c.9): no Close, and unchanged no Apply or
    // Reset all (the owner's testing); a change brings them.
    let mut s = Script::new(&mut h);
    crate::harness::click_tree_space(&mut s);
    h.get_by_label(SAVED);
    assert!(h.query_by_label(crate::editors::APPLY_JOB).is_none());
    assert!(h.query_by_label("Reset all: job").is_none());
    // The ribbon's *Close job* (M2i.1) is the one of that name: the editor has none.
    assert_eq!(h.query_all_by_label("Close job").count(), 1);
    assert!(h.query_by_label_contains("Delete").is_none());
    type_into(&mut h, "Job name", "renamed");
    assert_eq!(shown_text(&h, crate::editors::APPLY_JOB), ["Apply"]);
    assert_eq!(shown_text(&h, "Reset all: job"), [RESET_ALL]);
    click(&mut h, "Reset all: job");
    assert!(h.query_by_label(crate::editors::APPLY_JOB).is_none());
}

const BLOCK_STL: &[u8] = include_bytes!("../../../../../corpus/01-block/part.stl");
const BLOCK_PATH: &str = crate::abs!("/w/block.stl");

/// The pocket job with a part and a tool nothing names, which can be removed: the block
/// imported, and a spare 3 mm tool.
fn job_with_spares() -> Harness<'static, Shell> {
    let mut host = files();
    host.files.insert(BLOCK_PATH.to_owned(), BLOCK_STL.to_vec());
    let mut h = harness_sized(shell_with(host), TALL);
    crate::harness::build_pocket_job(&mut Script::new(&mut h), PART_PATH).unwrap();
    // With a second part the pocket names the drawing it cuts.
    click(&mut h, "Operation pocket");
    choose(&mut h, "Geometry part", "plate");
    click(&mut h, "Apply operation");
    click(&mut h, "Geometry");
    crate::harness::pick_file(&mut h, "Import part…", BLOCK_PATH);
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
    click(&mut h, "Add the tool");
    // A second setup, which has a row and a bin (the job's one is quiet, M2c.10).
    click(&mut h, "Add setup");
    crate::harness::fill_new_setup(&mut Script::new(&mut h), "flip", [80, 60, 15]);
    click(&mut h, "Add the setup");
    let job = h.state().job().cloned().unwrap();
    assert_eq!(job["parts"].as_array().map(Vec::len), Some(2));
    assert_eq!(job["tools"].as_array().map(Vec::len), Some(2));
    assert_eq!(job["setups"].as_array().map(Vec::len), Some(2));
    h
}

/// M2f.2 (D62): the bin on a tool's, a part's, a setup's and an operation's row removes it with
/// one command, the one the Delete key runs on its selected row; one undo step: Undo brings the
/// item back, its editor showing the job's values without the edits dropped with it. The
/// machine, a program and a heading have no bin. Removing an operation whose contours are
/// being chosen ends that mode.
#[test]
fn the_bin_removes_each_kind_with_its_command_and_undo_restores_it() {
    let mut h = job_with_spares();
    // (the node, its bin, the command, a field to change first)
    type Case<'a> = (&'a str, &'a str, &'a str, &'a str);
    let cases: [Case<'_>; 4] = [
        (
            "Operation pocket",
            "Remove operation pocket",
            "op.remove",
            "Step down (mm)",
        ),
        (
            "Setup flip",
            "Remove setup flip",
            "job.edit",
            "Stock size (mm) x",
        ),
        (
            "Part block",
            "Remove part block",
            "job.edit",
            "Position (mm) x",
        ),
        (
            "Tool spare",
            "Remove tool spare",
            "job.edit",
            "Cutter diameter (mm)",
        ),
    ];
    let undo = |h: &mut Harness<'_, Shell>| {
        click(h, "Job");
        click(h, "Undo");
    };
    for (node, bin, command, field) in cases {
        let job = h.state().job().cloned();
        click(&mut h, node);
        type_into(&mut h, field, "7");
        assert_eq!(changed_fields(&h), [field], "{node}");
        let from = h.state().log().len();
        click(&mut h, bin);
        let by_bin = ran(&h, from);
        assert_eq!(by_bin.len(), 1, "{bin}: {by_bin:?}");
        assert_eq!(by_bin[0].0, command, "{bin}");
        assert_ne!(h.state().job().cloned(), job, "{bin} removed nothing");
        assert!(
            h.state().log().iter().skip(from).all(|r| r.error.is_none()),
            "{bin}"
        );
        assert!(h.state().tree_row(node).is_none(), "{bin} left its row");
        undo(&mut h);
        assert_eq!(h.state().job().cloned(), job, "Undo after {bin}");
        // Back, its editor shows the job's values: the edit went with the item.
        click(&mut h, node);
        assert!(changed_fields(&h).is_empty(), "{node} after Undo");
        h.get_by_label(SAVED);

        // The Delete key on its selected row: the same command and params.
        let from = h.state().log().len();
        Script::new(&mut h).key("Delete", Modifiers::NONE, Key::Delete);
        assert_eq!(ran(&h, from), by_bin, "{bin} against Delete");
        undo(&mut h);
        assert_eq!(h.state().job().cloned(), job, "Undo after Delete on {node}");
        assert_eq!(
            crate::actions::action(bin).map(|a| a.commands),
            Some(&[command][..]),
            "{bin}"
        );
    }
    // No bin on the machine, a program, a heading or a setup's properties.
    for node in [
        crate::job_tree::MACHINE,
        "Program of top",
        crate::job_tree::TOOLS,
        "Properties of top",
    ] {
        click(&mut h, node);
        // The bins shown (every removable row's, M2g.4) are those of tools, parts, setups and
        // operations only.
        for bin in h.query_all_by_label_contains("Remove ") {
            let label = bin.accesskit_node().label().unwrap_or_default();
            assert!(
                [
                    crate::job_tree::REMOVE_OP,
                    crate::job_tree::REMOVE_TOOL,
                    crate::job_tree::REMOVE_PART,
                    crate::job_tree::REMOVE_SETUP,
                ]
                .iter()
                .any(|p| label.starts_with(p)),
                "{node}: {label}"
            );
        }
        assert!(
            crate::job_tree::bin_of(h.state().selection()).is_none(),
            "{node}"
        );
    }

    // Choosing the pocket's contours (M2d.1) ends with its removal.
    click(&mut h, "Operation pocket");
    click(&mut h, crate::geometry_mode::SELECT_GEOMETRY);
    assert!(h.state().geometry_mode().is_some());
    click(&mut h, "Remove operation pocket");
    assert!(h.state().geometry_mode().is_none());
    assert!(
        h.state().job().unwrap()["setups"][0]["operations"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    // A bin names its key and what it runs.
    undo(&mut h);
    click(&mut h, "Part block");
    h.get_by_label("Remove part block").hover();
    h.run();
    h.get_by_label_contains("Undo brings it back\nShortcut: Delete\nRuns job.edit");
}

/// Two editors drawn side by side keep their buttons apart: each shows "Apply", "Reset all"
/// and "Close", and each button's accessibility name is its own editor's.
#[test]
fn two_editors_side_by_side_keep_distinct_names() {
    let state = FooterState {
        changed: true,
        elsewhere: 0,
        locating: false,
        choosing: false,
        prompting: false,
    };
    let footers = [
        FooterButtons {
            apply: "Apply operation",
            close: "Close operation",
            closable: true,
            new: false,
        },
        FooterButtons {
            apply: "Apply setup",
            close: "Close setup",
            closable: true,
            new: false,
        },
    ];
    let mut h = crate::harness::egui_kittest::Harness::builder()
        .with_size(egui::vec2(1200.0, 200.0))
        .build_ui(move |ui| {
            crate::theme::apply(ui.ctx());
            ui.columns(2, |c| {
                for (ui, (key, buttons)) in
                    c.iter_mut().zip(["op:a", "setup:b"].iter().zip(&footers))
                {
                    let top = ui.cursor().top();
                    footer_ui(ui, key, top, state, buttons);
                }
            });
        });
    h.run();
    for (name, text) in [
        ("Apply operation", "Apply"),
        ("Reset all: operation", RESET_ALL),
        ("Close operation", "Close"),
        ("Apply setup", "Apply"),
        ("Reset all: setup", RESET_ALL),
        ("Close setup", "Close"),
    ] {
        // Found once: `get_by_label` fails on two widgets of one name.
        let node = h.get_by_label(name);
        let shown = texts_in(h.output(), node.rect());
        assert_eq!(shown, [text], "{name}");
    }
    let left = h.get_by_label("Close operation").rect();
    let right = h.get_by_label("Apply setup").rect();
    assert!(left.right() < right.left(), "{left:?} {right:?}");
}

/// The footer pinned to the bottom of a long editor stays exactly in place as the inspector
/// scrolls, its end included: before, it moved up by the gap under it once the panel was
/// scrolled all the way down (the owner's testing).
#[test]
fn the_pinned_footer_stays_in_place_when_scrolled_to_the_end() {
    let mut h = pocket_job();
    click(&mut h, "Operation pocket");
    h.set_size(egui::vec2(1400.0, 500.0));
    h.run_steps(10);
    let name_at_top = h.get_by_label("Operation name").rect().top();
    let close = |h: &Harness<'_, Shell>| h.get_by_label("Close operation").rect();
    let at_top = close(&h);
    let wheel = || egui::Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: egui::vec2(0.0, -200.0),
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Unknown,
        modifiers: egui::Modifiers::NONE,
    };
    // Over the inspector's fields, above the footer.
    let anchor = at_top.center() - egui::vec2(0.0, 120.0);
    let mut seen = vec![at_top.top()];
    for _ in 0..30 {
        h.hover_at(anchor);
        h.event(wheel());
        h.step();
        seen.push(close(&h).top());
    }
    h.run_steps(10);
    seen.push(close(&h).top());
    assert!(
        seen.iter().all(|y| (y - at_top.top()).abs() < 0.5),
        "the footer moved while scrolling: {seen:?}"
    );
    // It was pinned: the inspector scrolled (its first field went out of view).
    let name = h.get_by_label("Operation name").rect().top();
    assert!(
        name < name_at_top - 100.0,
        "the inspector did not scroll: {name_at_top} → {name}"
    );
}

/// Which buttons a footer shows (the owner's testing): *Apply* while the form holds unsaved
/// changes, a new item's *Add* always; *Reset all* while there are changes or the geometry is
/// being chosen (it ends that); *Close* wherever the editor has one; while *Close*'s prompt is
/// open, none.
#[test]
fn the_footer_shows_apply_and_reset_all_only_with_something_to_do() {
    // (changed, choosing, prompting, new, closable) → (apply, reset, close)
    type Case = ((bool, bool, bool, bool, bool), (bool, bool, bool));
    let cases: [Case; 9] = [
        // An existing item's editor.
        ((false, false, false, false, true), (false, false, true)),
        ((true, false, false, false, true), (true, true, true)),
        ((false, true, false, false, true), (false, true, true)),
        ((true, false, true, false, true), (false, false, false)),
        // A new item's.
        ((false, false, false, true, true), (true, false, true)),
        ((true, false, false, true, true), (true, true, true)),
        // The job's own editor: nothing to close to.
        ((false, false, false, false, false), (false, false, false)),
        ((true, false, false, false, false), (true, true, false)),
        ((false, true, false, false, false), (false, true, false)),
    ];
    for ((changed, choosing, prompting, new, closable), want) in cases {
        let state = FooterState {
            changed,
            elsewhere: 0,
            locating: false,
            choosing,
            prompting,
        };
        let buttons = FooterButtons {
            apply: if new {
                "Add the operation"
            } else {
                "Apply operation"
            },
            close: if new {
                "Close new operation"
            } else {
                "Close operation"
            },
            closable,
            new,
        };
        let drawn = buttons.clone();
        let mut h = crate::harness::egui_kittest::Harness::builder()
            .with_size(egui::vec2(600.0, 200.0))
            .build_ui(move |ui| {
                crate::theme::apply(ui.ctx());
                let top = ui.cursor().top();
                footer_ui(ui, "op:a", top, state, &drawn);
            });
        h.run();
        let got = (
            h.query_by_label(buttons.apply).is_some(),
            h.query_by_label(&reset_label(buttons.close)).is_some(),
            h.query_by_label(buttons.close).is_some(),
        );
        assert_eq!(got, want, "{state:?} {buttons:?}");
    }
}
