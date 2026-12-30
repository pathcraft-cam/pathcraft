//! Tests of the tool library window (M2i.5), driven as a user drives it: the tree and the
//! list, a tool's form with *Apply* and *Reset*, the feeds table, *Add*, *Duplicate* and
//! *Delete*, and what happens to edits that are not applied.

use super::edit;
use super::edit::MY_TOOLS;
use super::edit::NEW_TOOL;
use super::files_tests::Fixture;
use super::files_tests::ids;
use super::files_tests::lib_tool;
use super::files_tests::library_text;
use super::window::KINDS;
use super::*;
use crate::harness::NodeT;
use crate::harness::Queryable;
use crate::harness::Script;
use egui::ViewportCommand;

/// A library tool of `kind` with its kind's own values.
fn kind_tool(id: &str, kind: &str, d: f64) -> Value {
    let mut t = lib_tool(id, None, d);
    let cutter = match kind {
        "bull" => json!({ "kind": kind, "d": d, "r": d / 6.0 }),
        "vbit" | "chamfer" => json!({ "kind": kind, "d": d, "angle": 90.0, "tip_d": 0.0 }),
        "engraver" => json!({ "kind": kind, "d": d, "angle": 30.0, "tip_flat": 0.2 }),
        _ => json!({ "kind": kind, "d": d }),
    };
    t["tool"]["cutter"] = cutter;
    t["tool"]["name"] = json!(format!("{d} mm {kind}"));
    t
}

/// A library of two flat end mills, a ball end mill and a V-bit, and the window open on it.
fn fixture() -> Fixture {
    let start = library_text(&[
        lib_tool("flat6", Some(2), 6.0),
        lib_tool("flat3", Some(1), 3.0),
        kind_tool("ball4", "ball", 4.0),
        kind_tool("vee", "vbit", 10.0),
    ]);
    Fixture::new(Some(&start), &[])
}

fn row(id: &str) -> String {
    format!("{TOOL_ROW}{id}")
}

/// The ids of the list's rows, from the top.
fn listed(f: &Fixture) -> Vec<String> {
    let mut rows: Vec<(f32, String)> = f
        .tools()
        .iter()
        .filter_map(|t| t["id"].as_str())
        .filter_map(|id| {
            let label = row(id);
            let top = f.h.query_by_label(&label)?.rect().top();
            Some((top, id.to_owned()))
        })
        .collect();
    rows.sort_by(|a, b| a.0.total_cmp(&b.0));
    rows.into_iter().map(|(_, id)| id).collect()
}

fn type_into(f: &mut Fixture, label: &str, text: &str) {
    Script::new(&mut f.h).type_into(label, text);
}

fn value(f: &Fixture, label: &str) -> Option<String> {
    f.h.get_by_label(label).value()
}

fn tool<'a>(tools: &'a [Value], id: &str) -> &'a Value {
    tools.iter().find(|t| t["id"] == id).unwrap()
}

fn close_pathcraft(f: &mut Fixture) -> Vec<ViewportCommand> {
    if let Some(v) = f.h.input_mut().viewports.get_mut(&egui::ViewportId::ROOT) {
        v.events.push(egui::ViewportEvent::Close);
    }
    f.h.step();
    let commands = commands(f);
    f.h.run();
    commands
}

fn commands(f: &Fixture) -> Vec<ViewportCommand> {
    f.h.output()
        .viewport_output
        .get(&egui::ViewportId::ROOT)
        .map(|v| v.commands.clone())
        .unwrap_or_default()
}

#[test]
fn the_tree_shows_the_library_its_kinds_and_counts_and_filters_the_list() {
    let mut f = fixture();
    let state = f.h.state().library_window().cloned().unwrap();
    assert_eq!(state.node, window::Node::library(MY_TOOLS));
    assert_eq!(f.h.state().libraries().len(), 1);
    f.h.get_by_label("Show My tools (4)");
    f.h.get_by_label("Show My tools, Ball end mills (1)");
    f.h.get_by_label("Show My tools, V-bits (1)");
    assert_eq!(listed(&f), ["ball4", "flat3", "flat6", "vee"]);
    f.click("Show My tools, Flat end mills (2)");
    assert_eq!(listed(&f), ["flat3", "flat6"]);
    f.click("Show My tools, V-bits (1)");
    assert_eq!(listed(&f), ["vee"]);
    f.click("Show My tools (4)");
    assert_eq!(listed(&f).len(), 4);
    // Selecting a node runs nothing.
    assert!(!f.ran().iter().any(|c| c == "tools.check"));
}

#[test]
fn the_list_is_searched_and_sorted() {
    let mut f = fixture();
    type_into(&mut f, edit::SEARCH, "FLAT");
    assert_eq!(listed(&f), ["flat3", "flat6"]);
    type_into(&mut f, edit::SEARCH, "flat 6");
    assert_eq!(listed(&f), ["flat6"]);
    type_into(&mut f, edit::SEARCH, "drill");
    assert_eq!(listed(&f), Vec::<String>::new());
    f.h.get_by_label("No tool here matches the search.");
    type_into(&mut f, edit::SEARCH, "");
    assert_eq!(listed(&f), ["ball4", "flat3", "flat6", "vee"]);
    // A heading sorts by its column; a second click reverses.
    f.click("Sort by Ø");
    assert_eq!(listed(&f), ["flat3", "ball4", "flat6", "vee"]);
    f.click("Sort by Ø");
    assert_eq!(listed(&f), ["vee", "flat6", "ball4", "flat3"]);
    f.click("Sort by T");
    assert_eq!(listed(&f), ["flat3", "flat6", "ball4", "vee"]);
    f.click("Sort by Kind");
    assert_eq!(listed(&f), ["ball4", "flat3", "flat6", "vee"]);
    f.click("Sort by Description");
    f.click("Sort by Name");
    f.click("Sort by Name");
    assert_eq!(listed(&f), ["vee", "flat6", "flat3", "ball4"]);
}

#[test]
fn a_tools_values_are_edited_and_applied_through_the_check() {
    let mut f = fixture();
    f.click(&row("flat3"));
    f.h.get_by_label(&format!("{SHOWN}flat3"));
    // Every value is a field.
    for (label, text) in [
        ("Tool name", "flat3"),
        ("Tool number (T)", "1"),
        ("Tool description", "3 mm flat"),
        ("Folder", ""),
        ("Notes", ""),
        ("Cutter diameter (mm)", "3"),
        ("Flute length (mm)", "12"),
        ("Shank diameter (mm)", "3"),
        ("Stickout (mm)", "20"),
        ("Gauge length (mm)", "60"),
        ("Flutes", "2"),
    ] {
        assert_eq!(value(&f, label).as_deref(), Some(text), "{label}");
    }
    // Nothing to apply yet.
    assert!(f.h.get_by_label(edit::APPLY).accesskit_node().is_disabled());
    let before = f.tools();
    type_into(&mut f, "Flute length (mm)", "15");
    type_into(&mut f, "Tool description", "3 mm, long");
    // Not applied: the library is as it was, and the row says so.
    assert_eq!(f.tools(), before);
    assert!(f.h.state().library_edited(MY_TOOLS, "flat3"));
    assert!(
        value(&f, &row("flat3"))
            .unwrap()
            .ends_with("edits not applied")
    );
    // The drawing follows the form.
    f.h.get_by_label("Dimension: Flute length 15 mm");
    let n = f.ran().len();
    f.click(edit::APPLY);
    assert_eq!(f.ran()[n..], ["tools.check", "tools.check"]);
    let tools = f.tools();
    assert_eq!(tool(&tools, "flat3")["tool"]["flute_length"], 15.0);
    assert_eq!(tool(&tools, "flat3")["tool"]["name"], "3 mm, long");
    assert_eq!(tool(&tools, "flat6"), tool(&before, "flat6"));
    let stored: Value = serde_json::from_slice(&f.stored().unwrap()).unwrap();
    assert_eq!(stored["tools"], json!(tools));
    assert!(!f.h.state().library_edited(MY_TOOLS, "flat3"));
    assert!(f.codes().contains(&code::LIBRARY_SAVED.to_owned()));
    // Renamed: the library holds it under the new name, which is shown.
    type_into(&mut f, "Tool name", "flat3-long");
    f.click(edit::APPLY);
    assert_eq!(ids(&f.tools()), ["flat6", "flat3-long", "ball4", "vee"]);
    assert_eq!(f.h.state().library_window_tool(), Some("flat3-long"));
}

#[test]
fn a_value_the_library_refuses_is_marked_and_nothing_is_stored() {
    let mut f = fixture();
    f.click(&row("flat3"));
    let before = f.tools();
    let stored = f.stored();
    // A stickout shorter than the flutes: the format's check refuses the tool.
    type_into(&mut f, "Stickout (mm)", "5");
    f.click(edit::APPLY);
    assert_eq!(f.tools(), before);
    assert_eq!(f.stored(), stored);
    // Beside its field (and in the Messages tab).
    assert!(
        f.h.query_all_by_label_contains("is shorter than flute_length")
            .next()
            .is_some()
    );
    assert!(f.h.state().library_edited(MY_TOOLS, "flat3"));
    // A value that does not read is the form's to refuse, before any check.
    let n = f.ran().len();
    type_into(&mut f, "Stickout (mm)", "long");
    f.click(edit::APPLY);
    assert_eq!(f.ran().len(), n);
    assert_eq!(f.tools(), before);
    assert!(
        f.h.query_all_by_label_contains("not a number: long")
            .next()
            .is_some()
    );
    // A name another tool has.
    type_into(&mut f, "Stickout (mm)", "20");
    type_into(&mut f, "Tool name", "flat6");
    f.click(edit::APPLY);
    assert_eq!(f.tools(), before);
    // Reset puts the form back and runs nothing.
    let n = f.ran().len();
    f.click(edit::RESET_EDIT);
    assert_eq!(f.ran().len(), n);
    assert_eq!(value(&f, "Tool name").as_deref(), Some("flat3"));
    assert_eq!(value(&f, "Stickout (mm)").as_deref(), Some("20"));
    assert!(!f.h.state().library_edited(MY_TOOLS, "flat3"));
    assert_eq!(f.tools(), before);
}

#[test]
fn the_feeds_per_material_are_a_table_applied_with_the_tool() {
    let mut f = fixture();
    f.click(&row("flat6"));
    f.h.get_by_label("None: the feeds are typed in each operation.");
    f.click("Add preset");
    let cell = |label: &str| crate::editors::preset_cell_label(label, 1);
    for (label, text) in [
        ("Preset spindle (rpm)", "18000"),
        ("Preset cut feed (mm/min)", "900"),
        ("Preset plunge feed (mm/min)", "300"),
        ("Preset step down (mm)", "2"),
        ("Preset stepover (mm)", "2.4"),
    ] {
        type_into(&mut f, &cell(label), text);
    }
    assert!(f.tools().iter().all(|t| t.get("presets").is_none()));
    f.click(edit::APPLY);
    let tools = f.tools();
    let presets = tool(&tools, "flat6")["presets"].as_array().unwrap().clone();
    assert_eq!(presets.len(), 1, "{presets:?}");
    assert_eq!(presets[0]["rpm"], 18000.0);
    assert_eq!(presets[0]["cut"], 900.0);
    assert_eq!(presets[0]["step_over"], 2.4);
    // A cell that does not read is listed under the table by its row; nothing is stored.
    type_into(&mut f, &cell("Preset cut feed (mm/min)"), "fast");
    f.click(edit::APPLY);
    assert_eq!(f.tools(), tools);
    f.h.get_by_label_contains("Preset 1, Preset cut feed: not a number: fast");
    type_into(&mut f, &cell("Preset cut feed (mm/min)"), "1000");
    f.click(edit::APPLY);
    assert_eq!(tool(&f.tools(), "flat6")["presets"][0]["cut"], 1000.0);
    // A row removed.
    f.click("Remove preset 1");
    f.click(edit::APPLY);
    assert!(tool(&f.tools(), "flat6").get("presets").is_none());
}

#[test]
fn a_new_tool_of_every_kind_starts_from_add() {
    let mut f = fixture();
    for (kind, _) in KINDS {
        f.click(edit::ADD);
        f.click(&edit::new_kind_label(kind));
        assert_eq!(f.h.state().library_window_tool(), Some(NEW_TOOL), "{kind}");
        f.h.get_by_label(&format!("{SHOWN}a new tool"));
        f.h.get_by_label(&format!(
            "Not in the library {MY_TOOLS} yet: Apply adds it."
        ));
        assert_eq!(
            value(&f, "Cutter").as_deref(),
            crate::labels::CUTTER.get(kind),
            "{kind}"
        );
        // In no library until it is applied, and no drawing until its values are typed.
        assert_eq!(f.tools().len(), 4, "{kind}");
        f.h.get_by_label("No drawing: Cutter diameter is not filled in");
        f.click(edit::RESET_EDIT);
        assert_eq!(f.h.state().library_window_tool(), None, "{kind}");
        assert!(f.h.state().library_unapplied().is_empty(), "{kind}");
    }
    // One of them filled in and applied.
    f.click(edit::ADD);
    f.click(&edit::new_kind_label("flat"));
    for (label, text) in [
        ("Tool name", "flat8"),
        ("Cutter diameter (mm)", "8"),
        ("Flute length (mm)", "20"),
        ("Shank diameter (mm)", "8"),
        ("Stickout (mm)", "30"),
        ("Gauge length (mm)", "70"),
        ("Flutes", "3"),
    ] {
        type_into(&mut f, label, text);
    }
    f.h.get_by_label("Dimension: Cutter diameter 8 mm");
    f.click(edit::APPLY);
    assert_eq!(ids(&f.tools()), ["flat6", "flat3", "ball4", "vee", "flat8"]);
    let tools = f.tools();
    let new = tool(&tools, "flat8");
    assert_eq!(new["tool"]["cutter"], json!({ "kind": "flat", "d": 8.0 }));
    // No T number was typed: a library tool needs none.
    assert!(new["tool"].get("number").is_none());
    assert_eq!(f.h.state().library_window_tool(), Some("flat8"));
    f.h.get_by_label("Show My tools, Flat end mills (3)");
}

#[test]
fn duplicate_stores_a_copy_under_a_free_name() {
    let mut f = fixture();
    f.click(&row("flat3"));
    let n = f.ran().len();
    f.click(edit::DUPLICATE);
    assert_eq!(f.ran()[n..], ["tools.check"]);
    assert_eq!(
        ids(&f.tools()),
        ["flat6", "flat3", "ball4", "vee", "flat3-2"]
    );
    let tools = f.tools();
    assert_eq!(
        tool(&tools, "flat3-2")["tool"],
        tool(&tools, "flat3")["tool"]
    );
    assert_eq!(f.h.state().library_window_tool(), Some("flat3-2"));
    f.click(edit::DUPLICATE);
    assert_eq!(f.h.state().library_window_tool(), Some("flat3-2-2"));
}

#[test]
fn delete_asks_first_and_names_the_tool_and_its_library() {
    let mut f = fixture();
    f.click(&row("ball4"));
    let before = f.tools();
    let n = f.ran().len();
    f.click(edit::DELETE);
    assert_eq!(
        f.h.state().library_delete_prompt(),
        Some((MY_TOOLS, "ball4"))
    );
    f.h.get_by_label("Delete ball4 from the tool library My tools?");
    assert_eq!(f.ran().len(), n);
    f.click(edit::CANCEL_DELETE);
    assert_eq!(f.tools(), before);
    assert_eq!(f.h.state().library_delete_prompt(), None);
    f.click(edit::DELETE);
    f.click(edit::CONFIRM_DELETE);
    assert_eq!(ids(&f.tools()), ["flat6", "flat3", "vee"]);
    assert_eq!(f.ran()[n..], ["tools.check"]);
    assert_eq!(f.h.state().library_window_tool(), None);
    // Without a tool shown, the buttons that need one are disabled.
    for label in [edit::DELETE, edit::DUPLICATE, "Add to job"] {
        assert!(
            f.h.get_by_label(label).accesskit_node().is_disabled(),
            "{label}"
        );
    }
}

#[test]
fn edits_that_are_not_applied_stay_with_their_tool_and_the_window_says_so() {
    let mut f = fixture();
    f.click(&row("flat3"));
    type_into(&mut f, "Flute length (mm)", "15");
    // Another tool shown, then back: the edit is there.
    f.click(&row("flat6"));
    assert_eq!(value(&f, "Flute length (mm)").as_deref(), Some("12"));
    f.click(&row("flat3"));
    assert_eq!(value(&f, "Flute length (mm)").as_deref(), Some("15"));
    // The window closed: the Messages tab says what is kept, and it is.
    f.click(CLOSE);
    assert!(!f.h.state().library_window_open());
    let said = f.h.state().messages().current().iter().any(|m| {
        m.text
            .starts_with("Edits of library tools are not applied yet (flat3)")
    });
    assert!(said, "{:?}", f.codes());
    assert_eq!(
        f.h.state().library_unapplied(),
        [(MY_TOOLS.to_owned(), "flat3".to_owned())]
    );
    f.click(OPEN);
    f.click(&row("flat3"));
    assert_eq!(value(&f, "Flute length (mm)").as_deref(), Some("15"));
    assert_eq!(tool(&f.tools(), "flat3")["tool"]["flute_length"], 12.0);
}

#[test]
fn closing_pathcraft_with_library_edits_asks_first() {
    // Kept open.
    let mut f = fixture();
    f.click(&row("flat3"));
    type_into(&mut f, "Flute length (mm)", "15");
    let cmds = close_pathcraft(&mut f);
    assert!(cmds.contains(&ViewportCommand::CancelClose), "{cmds:?}");
    assert!(f.h.state().library_leave_prompt());
    f.h.get_by_label_contains("edits of library tools that are not applied: flat3.");
    f.click(edit::STAY_OPEN);
    assert!(!f.h.state().library_leave_prompt());
    assert!(!commands(&f).contains(&ViewportCommand::Close));
    assert!(f.h.state().library_edited(MY_TOOLS, "flat3"));

    // Dropped: the close goes on, the library as it was.
    let before = f.tools();
    close_pathcraft(&mut f);
    f.h.get_by_label(edit::DROP_EDITS).click();
    f.h.step();
    assert!(commands(&f).contains(&ViewportCommand::Close));
    f.h.run();
    assert!(f.h.state().library_unapplied().is_empty());
    assert_eq!(f.tools(), before);
    // Nothing to ask about any more: the next close is not cancelled.
    let cmds = close_pathcraft(&mut f);
    assert!(!cmds.contains(&ViewportCommand::CancelClose), "{cmds:?}");

    // Applied: stored, then the close goes on.
    let mut f = fixture();
    f.click(&row("flat3"));
    type_into(&mut f, "Flute length (mm)", "15");
    close_pathcraft(&mut f);
    f.h.get_by_label(edit::APPLY_EDITS).click();
    f.h.step();
    assert!(commands(&f).contains(&ViewportCommand::Close));
    f.h.run();
    assert_eq!(tool(&f.tools(), "flat3")["tool"]["flute_length"], 15.0);
    assert!(f.h.state().library_unapplied().is_empty());

    // An edit the library refuses: PathCraft stays open with the tool shown.
    let mut f = fixture();
    f.click(&row("flat3"));
    type_into(&mut f, "Stickout (mm)", "5");
    f.click(&row("flat6"));
    f.click(CLOSE);
    close_pathcraft(&mut f);
    f.h.get_by_label(edit::APPLY_EDITS).click();
    f.h.step();
    assert!(!commands(&f).contains(&ViewportCommand::Close));
    f.h.run();
    assert!(f.h.state().library_window_open());
    assert_eq!(f.h.state().library_window_tool(), Some("flat3"));
    assert_eq!(tool(&f.tools(), "flat3")["tool"]["stickout"], 20.0);
    assert!(f.h.state().library_edited(MY_TOOLS, "flat3"));
}

#[test]
fn a_tool_changed_under_an_edited_form_drops_the_edits_with_a_notice() {
    let mut theirs = lib_tool("flat3", Some(1), 3.0);
    theirs["tool"]["flute_length"] = json!(9.0);
    let file = library_text(&[theirs]);
    let start = library_text(&[lib_tool("flat3", Some(1), 3.0)]);
    let mut f = Fixture::new(Some(&start), &[(crate::abs!("/w/theirs.json"), &file)]);
    f.click(&row("flat3"));
    type_into(&mut f, "Stickout (mm)", "25");
    f.import(crate::abs!("/w/theirs.json"));
    f.click(TAKE_THEIRS);
    assert_eq!(value(&f, "Flute length (mm)").as_deref(), Some("9"));
    assert_eq!(value(&f, "Stickout (mm)").as_deref(), Some("20"));
    let notices = f.h.state().notices().to_vec();
    assert!(
        notices
            .iter()
            .any(|n| n
                .contains("the edits of library tool flat3 that were not applied were dropped")),
        "{notices:?}"
    );
}

#[test]
fn a_tools_folder_puts_it_under_its_kind_in_the_tree() {
    let mut f = fixture();
    f.click(&row("flat3"));
    type_into(&mut f, "Folder", "finishing");
    f.click(edit::APPLY);
    let tools = f.tools();
    assert_eq!(tool(&tools, "flat3")["group"], "finishing");
    let stored: Value = serde_json::from_slice(&f.stored().unwrap()).unwrap();
    assert_eq!(stored["tools"][1]["group"], "finishing");
    f.click("Show My tools, Flat end mills, finishing (1)");
    assert_eq!(listed(&f), ["flat3"]);
    // A new tool added while a folder of its kind is selected starts in it.
    f.click(edit::ADD);
    f.click(&edit::new_kind_label("flat"));
    assert_eq!(value(&f, "Folder").as_deref(), Some("finishing"));
    f.click(edit::RESET_EDIT);
    // The search finds a tool by its folder.
    f.click("Show My tools (4)");
    type_into(&mut f, edit::SEARCH, "finish");
    assert_eq!(listed(&f), ["flat3"]);
    type_into(&mut f, edit::SEARCH, "");
    // Emptied, the tool is under its kind alone and the folder's row goes.
    f.click(&row("flat3"));
    type_into(&mut f, "Folder", "");
    f.click(edit::APPLY);
    assert!(tool(&f.tools(), "flat3").get("group").is_none());
    assert!(f.h.query_by_label_contains("finishing (").is_none());
}

/// Edits of a tool that changed in the library since cannot be applied: *Apply library edits*
/// at close says so and keeps PathCraft open, the tool shown as the library holds it.
#[test]
fn stale_edits_are_not_applied_at_close_and_pathcraft_stays_open() {
    let mut theirs = lib_tool("flat3", Some(1), 3.0);
    theirs["tool"]["flute_length"] = json!(9.0);
    let file = library_text(&[theirs, lib_tool("flat6", Some(2), 6.0)]);
    let start = library_text(&[
        lib_tool("flat3", Some(1), 3.0),
        lib_tool("flat6", Some(2), 6.0),
    ]);
    let mut f = Fixture::new(Some(&start), &[(crate::abs!("/w/theirs.json"), &file)]);
    f.click(&row("flat3"));
    type_into(&mut f, "Stickout (mm)", "25");
    // Another tool shown, then the file's flat3 taken over mine.
    f.click(&row("flat6"));
    f.import(crate::abs!("/w/theirs.json"));
    f.click(TAKE_THEIRS);
    assert_eq!(tool(&f.tools(), "flat3")["tool"]["flute_length"], 9.0);
    assert_eq!(
        f.h.state().library_unapplied(),
        [(MY_TOOLS.to_owned(), "flat3".to_owned())]
    );
    f.click(CLOSE);
    close_pathcraft(&mut f);
    f.h.get_by_label(edit::APPLY_EDITS).click();
    f.h.step();
    assert!(!commands(&f).contains(&ViewportCommand::Close));
    f.h.run();
    // Nothing of the edit was stored, PathCraft is open, and the Messages tab says why.
    assert_eq!(tool(&f.tools(), "flat3")["tool"]["stickout"], 20.0);
    assert!(f.h.state().library_window_open());
    assert_eq!(f.h.state().library_window_tool(), Some("flat3"));
    let said = f.h.state().messages().current().iter().any(|m| {
        m.text
            .starts_with("The edits of library tool flat3 were not applied and are dropped")
    });
    assert!(said, "{:?}", f.codes());
    assert_eq!(value(&f, "Stickout (mm)").as_deref(), Some("20"));
    assert_eq!(value(&f, "Flute length (mm)").as_deref(), Some("9"));
    // Dropped where it was seen: the next close has nothing to ask.
    assert!(f.h.state().library_unapplied().is_empty());
    let cmds = close_pathcraft(&mut f);
    assert!(!cmds.contains(&ViewportCommand::CancelClose), "{cmds:?}");
}

#[test]
fn a_new_tool_that_holds_typed_values_is_not_replaced_by_another() {
    let mut f = fixture();
    f.click(edit::ADD);
    f.click(&edit::new_kind_label("flat"));
    // Nothing typed yet: it counts as no edit, and another kind takes its place.
    assert!(f.h.state().library_unapplied().is_empty());
    assert_eq!(f.h.state().library_new_blocked(), None);
    f.click(edit::ADD);
    f.click(&edit::new_kind_label("ball"));
    assert_eq!(value(&f, "Cutter").as_deref(), Some("Ball end mill"));
    // Typed into: the kinds are disabled, saying why, and the tool stays as typed.
    type_into(&mut f, "Tool name", "ball8");
    assert_eq!(
        f.h.state().library_unapplied(),
        [(MY_TOOLS.to_owned(), NEW_TOOL.to_owned())]
    );
    f.click(edit::ADD);
    for (kind, _) in KINDS {
        let label = edit::new_kind_label(kind);
        assert!(
            f.h.get_by_label(&label).accesskit_node().is_disabled(),
            "{kind}"
        );
    }
    assert!(f.h.state().library_new_blocked().is_some());
    // Asked for all the same (not through the disabled button): refused, the tool kept.
    f.h.state_mut().new_library_tool("vbit");
    f.h.run();
    assert_eq!(value(&f, "Tool name").as_deref(), Some("ball8"));
    assert_eq!(value(&f, "Cutter").as_deref(), Some("Ball end mill"));
    assert!(f.codes().contains(&code::NOTHING_CHANGED.to_owned()));
    // Reset drops it, and a kind starts a new one again.
    f.click(edit::RESET_EDIT);
    assert!(
        !f.h.get_by_label(&edit::new_kind_label("vbit"))
            .accesskit_node()
            .is_disabled()
    );
}

/// The new tool heads the list only under a node that holds it and a search that matches it.
#[test]
fn the_new_tool_is_listed_where_it_belongs() {
    let mut f = fixture();
    let new = format!("{TOOL_ROW}(new)");
    f.click(edit::ADD);
    f.click(&edit::new_kind_label("ball"));
    f.h.get_by_label(&new);
    f.click("Show My tools, Flat end mills (2)");
    assert!(f.h.query_by_label(&new).is_none());
    f.click("Show My tools, Ball end mills (1)");
    f.h.get_by_label(&new);
    f.click("Show My tools (4)");
    type_into(&mut f, edit::SEARCH, "flat");
    assert!(f.h.query_by_label(&new).is_none());
    type_into(&mut f, edit::SEARCH, "ball");
    f.h.get_by_label(&new);
}

/// The window is not modal: the job behind it keeps its keys.
#[test]
fn the_jobs_shortcuts_work_behind_the_window() {
    let mut f = fixture();
    // A job edit to take back.
    f.click(&row("flat3"));
    f.click("Add to job");
    let tools = |f: &Fixture| {
        f.h.state().job().unwrap()["tools"]
            .as_array()
            .unwrap()
            .len()
    };
    assert_eq!(tools(&f), 2);
    assert!(f.h.state().library_window_open());
    // Nothing focused: Ctrl+Z undoes it with the window open.
    crate::harness::click_tree_space(&mut Script::new(&mut f.h));
    f.h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    f.h.run();
    assert_eq!(tools(&f), 1);
    assert!(f.h.state().library_window_open());
    // While the window's delete prompt is open, the keys wait.
    f.h.key_press_modifiers(
        egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
        egui::Key::Z,
    );
    f.h.run();
    assert_eq!(tools(&f), 2);
    f.click(&row("flat6"));
    f.click(edit::DELETE);
    f.h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    f.h.run();
    assert_eq!(tools(&f), 2);
    f.click(edit::CANCEL_DELETE);
}

/// A library of the format's most tools: a frame lays out the rows in view, and the list is
/// filtered and sorted when something changes, not every frame.
#[test]
fn a_library_of_a_thousand_tools_lays_out_the_rows_in_view_only() {
    let many: Vec<Value> = (0..pathcraft_job::MAX_LIBRARY_TOOLS)
        .map(|i| lib_tool(&format!("t{i:04}"), None, 1.0 + (i % 40) as f64 / 4.0))
        .collect();
    let mut f = Fixture::new(Some(&library_text(&many)), &[]);
    assert_eq!(f.tools().len(), 1000);
    f.h.get_by_label("Show My tools (1000)");
    let rows = |f: &Fixture| f.h.query_all_by_label_contains(TOOL_ROW).count();
    let in_view = rows(&f);
    assert!((5..80).contains(&in_view), "{in_view} rows laid out");
    // Frames that change nothing work the listing out no more.
    let built = f.h.state().tool_library().listings;
    f.h.run_steps(20);
    assert_eq!(f.h.state().tool_library().listings, built);
    // A search and a sort each work it out once, and the rows stay those in view.
    type_into(&mut f, edit::SEARCH, "t09");
    assert_eq!(listed(&f).first().map(String::as_str), Some("t0900"));
    assert!(rows(&f) < 80);
    type_into(&mut f, edit::SEARCH, "");
    f.click("Sort by Name");
    assert_eq!(listed(&f).first().map(String::as_str), Some("t0999"));
    let after = f.h.state().tool_library().listings;
    assert!(after > built && after <= built + 12, "{built} to {after}");
    f.h.run_steps(20);
    assert_eq!(f.h.state().tool_library().listings, after);
    // No form is kept for a tool that was only looked at.
    for id in ["t0999", "t0998", "t0997"] {
        f.click(&row(id));
    }
    assert!(f.h.state().library_unapplied().is_empty());
    assert!(f.h.state().library_forms_kept() <= 1);
}

/// The holder of a library tool is edited as a job tool's is (M2n.4): its sections are fields
/// under Advanced, stored with the tool on Apply; one the tool format refuses is marked beside
/// its field when the field is left, by the library's own check, and nothing is stored.
#[test]
fn a_library_tools_holder_is_edited_and_checked_on_leaving_a_field() {
    let mut f = fixture();
    f.click(&row("flat3"));
    let before = f.tools();
    assert!(tool(&before, "flat3")["tool"].get("holder").is_none());
    f.click("Advanced tool fields");
    f.click("Add holder section");
    // Typing checks nothing; leaving a field that leaves others empty marks none of them,
    // and the library's check waits until every field reads.
    let n = f.ran().len();
    let leave = |f: &mut Fixture, label: &str, text: &str| {
        type_into(f, label, text);
        Script::new(&mut f.h).leave();
        f.h.run();
    };
    // Below the stickout (20 mm).
    leave(&mut f, "Section bottom (mm)", "10");
    assert_eq!(f.ran().len(), n);
    assert_eq!(f.h.query_all_by_label_contains("⚠").count(), 0);
    leave(&mut f, "Section top (mm)", "32");
    leave(&mut f, "Bottom diameter (mm)", "16");
    leave(&mut f, "Top diameter (mm)", "16");
    assert_eq!(f.ran()[n..], [edit::ON_LEAVE]);
    f.h.get_by_label_contains("⚠ 10 lies below the previous section or the stickout 20");
    // Nothing is stored, and the Messages tab is left to Apply.
    assert_eq!(f.tools(), before);
    assert!(
        !f.codes()
            .contains(&pathcraft_engine::code::INVALID_VALUE.to_owned())
    );
    // Unchanged values are not checked again.
    Script::new(&mut f.h).leave();
    assert_eq!(f.ran()[n..], [edit::ON_LEAVE]);
    // Put right: the mark goes, and Apply stores the holder with the tool.
    leave(&mut f, "Section bottom (mm)", "20");
    assert_eq!(f.ran()[n..], [edit::ON_LEAVE, edit::ON_LEAVE]);
    assert_eq!(f.h.query_all_by_label_contains("⚠").count(), 0);
    f.click(edit::APPLY);
    let tools = f.tools();
    assert_eq!(
        tool(&tools, "flat3")["tool"]["holder"],
        json!([{ "z0": 20.0, "z1": 32.0, "d0": 16.0, "d1": 16.0 }])
    );
    let stored: Value = serde_json::from_slice(&f.stored().unwrap()).unwrap();
    assert_eq!(stored["tools"], json!(tools));
    // A tool without sections is stored without a holder, as before.
    assert!(tool(&tools, "flat6")["tool"].get("holder").is_none());
    f.click("Remove holder section 1");
    f.click(edit::APPLY);
    assert!(tool(&f.tools(), "flat3")["tool"].get("holder").is_none());
}
