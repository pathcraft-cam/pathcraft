//! M2d.6, short editor buttons (UI review 3): the footer shows *Apply*, *Cancel* and *Delete*
//! (a new item's *Add* and *Cancel*) while their accessibility names stay specific ("Apply
//! operation", "Delete setup"), so that editors drawn together and the tests keep them apart;
//! an existing item's *Delete* runs what its other remove actions run, one undo step.

use super::*;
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

/// Every editor's footer shows one word per button and names each button specifically: an
/// existing item's *Apply*, *Cancel* and *Delete*, a new item's *Add* and *Cancel* and no
/// *Delete*, the job's own editor *Apply* and *Cancel* and no *Delete*.
#[test]
fn the_footer_shows_short_texts_under_specific_names() {
    let mut h = pocket_job();
    type Case<'a> = (&'a [&'a str], &'a str, &'a str, Option<&'a str>);
    let cases: [Case<'_>; 7] = [
        (
            &["Operation pocket"],
            "Apply operation",
            "Cancel operation",
            Some("Delete operation"),
        ),
        // The job's one setup is quiet (M2c.10): its properties, without Delete.
        (
            &["Properties of top"],
            crate::editors::APPLY_PROPERTIES,
            "Cancel properties",
            None,
        ),
        (
            &["Part plate"],
            "Apply part",
            "Cancel part",
            Some("Delete part"),
        ),
        (
            &["Tool flat6"],
            "Apply tool",
            "Cancel tool",
            Some("Delete tool"),
        ),
        (
            &["Toolpaths", "Add pocket"],
            "Add the operation",
            "Cancel new operation",
            None,
        ),
        (
            &["Job", "Add setup"],
            "Add the setup",
            "Cancel new setup",
            None,
        ),
        (
            &["Job", "Add tool"],
            "Add the tool",
            crate::editors::CANCEL_NEW_TOOL,
            None,
        ),
    ];
    for (open, apply, cancel, delete) in cases {
        for label in open {
            click(&mut h, label);
        }
        let first = |name: &str| short_text(name).to_owned();
        assert_eq!(shown_text(&h, apply), [first(apply)], "{apply}");
        assert_eq!(shown_text(&h, cancel), [first(cancel)], "{cancel}");
        match delete {
            Some(d) => {
                assert_eq!(shown_text(&h, d), ["Delete"], "{d}");
                // Apart from Apply: at the footer's other end, on its line.
                let (a, d) = (h.get_by_label(apply).rect(), h.get_by_label(d).rect());
                let c = h.get_by_label(cancel).rect();
                assert!(d.left() > c.right() + 20.0, "{d:?} beside {c:?}");
                assert!((d.center().y - a.center().y).abs() < 1.0, "{d:?} {a:?}");
            }
            None => assert!(
                h.query_by_label_contains("Delete").is_none(),
                "a new item's editor has no Delete ({apply})"
            ),
        }
        // A new item's editor closes with its Cancel.
        if delete.is_none() {
            click(&mut h, cancel);
        }
    }
    assert_eq!(short_text("Apply operation"), "Apply");
    assert_eq!(short_text("Add the operation"), "Add");
    assert_eq!(short_text("Cancel new tool"), "Cancel");
    // The job's own editor (nothing selected, M2c.9): the job is not deleted.
    let mut s = Script::new(&mut h);
    crate::harness::click_tree_space(&mut s);
    assert_eq!(shown_text(&h, crate::editors::APPLY_JOB), ["Apply"]);
    assert!(h.query_by_label_contains("Delete").is_none());
}

const BLOCK_STL: &[u8] = include_bytes!("../../../../../corpus/01-block/part.stl");
const BLOCK_PATH: &str = "/w/block.stl";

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
    // A second setup, which its editor deletes (the job's one is quiet, M2c.10).
    click(&mut h, "Add setup");
    crate::harness::fill_new_setup(&mut Script::new(&mut h), "flip", [80, 60, 15]);
    click(&mut h, "Add the setup");
    let job = h.state().job().cloned().unwrap();
    assert_eq!(job["parts"].as_array().map(Vec::len), Some(2));
    assert_eq!(job["tools"].as_array().map(Vec::len), Some(2));
    assert_eq!(job["setups"].as_array().map(Vec::len), Some(2));
    h
}

/// *Delete* in the footer of each kind's editor runs the command and params of the item's
/// other remove action (the bin on an operation's row, the ribbon's *Remove setup*, the
/// Delete key on a part's or a tool's node), one undo step: Undo brings the item back, its
/// editor showing the job's values without the edits dropped with it. Deleting an operation
/// whose contours are being chosen ends that mode.
#[test]
fn delete_removes_each_kind_with_its_command_and_undo_restores_it() {
    let mut h = job_with_spares();
    // (the node, Delete's name, a field to change first, how the other remove action runs:
    // its buttons, or the Delete key when none)
    type Case<'a> = (&'a str, &'a str, &'a str, &'a [&'a str]);
    let cases: [Case<'_>; 4] = [
        (
            "Operation pocket",
            "Delete operation",
            "Step down (mm)",
            &["Remove operation pocket"],
        ),
        (
            "Setup flip",
            "Delete setup",
            "Stock size (mm) x",
            &["Job", "Remove setup"],
        ),
        ("Part block", "Delete part", "Move (mm) x", &[]),
        ("Tool spare", "Delete tool", "Cutter diameter (mm)", &[]),
    ];
    let undo = |h: &mut Harness<'_, Shell>| {
        click(h, "Job");
        click(h, "Undo");
    };
    for (node, delete, field, other) in cases {
        let job = h.state().job().cloned();
        click(&mut h, node);
        type_into(&mut h, field, "7");
        assert_eq!(changed_fields(&h), [field], "{node}");
        let from = h.state().log().len();
        click(&mut h, delete);
        let by_delete = ran(&h, from);
        assert_eq!(by_delete.len(), 1, "{delete}: {by_delete:?}");
        assert_ne!(h.state().job().cloned(), job, "{delete} removed nothing");
        assert!(
            h.state().log().iter().skip(from).all(|r| r.error.is_none()),
            "{delete}"
        );
        assert!(
            h.query_by_label_contains(&format!("Inspector: {node}"))
                .is_none(),
            "{delete} left its editor"
        );
        undo(&mut h);
        assert_eq!(h.state().job().cloned(), job, "Undo after {delete}");
        // Back, its editor shows the job's values: the edit went with the item.
        click(&mut h, node);
        assert!(changed_fields(&h).is_empty(), "{node} after Undo");
        h.get_by_label(SAVED);

        // The other remove action: the same command and params.
        let from = h.state().log().len();
        if other.is_empty() {
            Script::new(&mut h).key("Delete", Modifiers::NONE, Key::Delete);
        }
        for label in other {
            click(&mut h, label);
        }
        assert_eq!(ran(&h, from), by_delete, "{delete} against {other:?}");
        undo(&mut h);
        assert_eq!(h.state().job().cloned(), job, "Undo after {other:?}");
    }
    assert_eq!(
        crate::actions::action("Delete operation").map(|a| a.commands),
        Some(&["op.remove"][..])
    );
    for kind in ["setup", "part", "tool"] {
        assert_eq!(
            crate::actions::action(&delete_label(kind)).map(|a| a.commands),
            Some(&["job.edit"][..])
        );
    }

    // Choosing the pocket's contours (M2d.1) ends with its deletion.
    click(&mut h, "Operation pocket");
    click(&mut h, crate::geometry_mode::SELECT_GEOMETRY);
    assert!(h.state().geometry_mode().is_some());
    click(&mut h, "Delete operation");
    assert!(h.state().geometry_mode().is_none());
    assert!(
        h.state().job().unwrap()["setups"][0]["operations"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    // The Delete button names the bin's key and what it runs.
    undo(&mut h);
    click(&mut h, "Operation pocket");
    h.get_by_label("Delete operation").hover();
    h.run();
    h.get_by_label_contains("Undo brings it back\nShortcut: Delete\nRuns op.remove");
}

/// Two editors drawn side by side keep their buttons apart: each shows "Apply", "Cancel" and
/// "Delete", and each button's accessibility name is its own editor's.
#[test]
fn two_editors_side_by_side_keep_distinct_names() {
    let state = FooterState {
        changed: true,
        elsewhere: 0,
        locating: false,
        choosing: false,
    };
    let footers = [
        FooterButtons {
            apply: "Apply operation",
            close: None,
            delete: Some(delete_label("operation")),
        },
        FooterButtons {
            apply: "Apply setup",
            close: None,
            delete: Some(delete_label("setup")),
        },
    ];
    let mut h = crate::harness::egui_kittest::Harness::builder()
        .with_size(egui::vec2(900.0, 200.0))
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
    let names = [
        "Apply operation",
        "Cancel operation",
        "Delete operation",
        "Apply setup",
        "Cancel setup",
        "Delete setup",
    ];
    for name in names {
        // Found once: `get_by_label` fails on two widgets of one name.
        let node = h.get_by_label(name);
        let shown = texts_in(h.output(), node.rect());
        assert_eq!(shown, [short_text(name)], "{name}");
    }
    let left = h.get_by_label("Delete operation").rect();
    let right = h.get_by_label("Apply setup").rect();
    assert!(left.right() < right.left(), "{left:?} {right:?}");
}
