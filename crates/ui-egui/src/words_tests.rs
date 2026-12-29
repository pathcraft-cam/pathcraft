//! M2b.15: choices in words. The editors and lists show the format's values in words, the
//! origin is picked on a drawing of the stock, the tool axis reads in words, contours are
//! numbered from 1 and parts show their file name; what the commands write stays the format's.

use crate::Shell;
use crate::harness::Harness;
use crate::harness::MemHost;
use crate::harness::NodeT;
use crate::harness::Queryable;
use crate::harness::Script;
use crate::harness::TALL;
use crate::harness::harness_sized;
use crate::harness::shell_with;
use egui::accesskit::Toggled;
use serde_json::Value;
use serde_json::json;

const POCKET_DXF: &[u8] = include_bytes!("../../../corpus/07-pocket-rect/part.dxf");
const PART_PATH: &str = crate::abs!("/w/plate.dxf");

fn pocket_job() -> Harness<'static, Shell> {
    let mut host = MemHost::default();
    host.files.insert(PART_PATH.to_owned(), POCKET_DXF.to_vec());
    let mut h = harness_sized(shell_with(host), TALL);
    crate::harness::build_pocket_job(&mut Script::new(&mut h), PART_PATH).unwrap();
    h
}

fn click(h: &mut Harness<'_, Shell>, label: &str) {
    Script::new(h).click(label);
}

fn type_into(h: &mut Harness<'_, Shell>, label: &str, text: &str) {
    Script::new(h).type_into(label, text);
}

fn choose(h: &mut Harness<'_, Shell>, label: &str, option: &str) {
    Script::new(h).choose(label, option);
}

/// What the widget labelled `label` shows as its value (a combo box's choice).
fn value(h: &Harness<'_, Shell>, label: &str) -> Option<String> {
    h.get_by_label(label).value()
}

fn job(h: &Harness<'_, Shell>) -> Value {
    h.state().job().cloned().unwrap_or(Value::Null)
}

/// The commands that change the job, as many as the shell sent.
fn edits_sent(h: &Harness<'_, Shell>) -> usize {
    h.state()
        .log()
        .iter()
        .filter(|r| ["job.edit", "op.update", "op.add"].contains(&r.id.as_str()))
        .count()
}

/// Whether the corner picker's spot labelled `label` is the one marked.
fn marked(h: &Harness<'_, Shell>, label: &str) -> bool {
    h.get_by_label(label).accesskit_node().toggled() == Some(Toggled::True)
}

/// The picker stands in for the three min/max choices and writes the same values: a corner is
/// `stock_corner` with its sides, the middle of the top `stock_top_center`.
#[test]
fn the_origin_corner_picker_writes_the_formats_values() {
    let mut h = pocket_job();
    // The origin's node (in the setup's properties, folded at the start: M2c.6) shows it in
    // words, and opens the setup's editor.
    click(&mut h, "Unfold Properties of top");
    assert_eq!(
        h.get_by_label("Origin of top").value().as_deref(),
        Some("Origin, top front left corner · G54")
    );
    click(&mut h, "Origin of top");
    // The pocket job's origin, the top front left corner, is marked; the choices are gone.
    assert_eq!(
        value(&h, "Coordinate origin").as_deref(),
        Some("Stock corner")
    );
    assert!(marked(&h, "Origin: top front left corner"));
    assert!(!marked(&h, "Origin: bottom back right corner"));
    assert_eq!(h.get_all_by_label_contains("Origin: ").count(), 9);
    for gone in ["Corner X", "Corner Y", "Corner Z"] {
        assert!(h.query_by_label(gone).is_none(), "{gone} is still shown");
    }
    assert!(h.query_by_label("Top front left corner").is_some());

    // Another corner: one job.edit with the format's values.
    let sent = edits_sent(&h);
    click(&mut h, "Origin: bottom back right corner");
    assert!(marked(&h, "Origin: bottom back right corner"));
    assert!(!marked(&h, "Origin: top front left corner"));
    click(&mut h, crate::editors::APPLY_PROPERTIES);
    assert_eq!(edits_sent(&h), sent + 1, "{:?}", h.state().problem_lines());
    assert_eq!(
        job(&h)["setups"][0]["wcs"]["origin"],
        json!({ "stock_corner": { "x": "max", "y": "max", "z": "bottom" } })
    );

    // The middle of the top: the unit variant.
    click(&mut h, "Origin: top centre");
    assert_eq!(
        value(&h, "Coordinate origin").as_deref(),
        Some("Stock top centre")
    );
    click(&mut h, crate::editors::APPLY_PROPERTIES);
    assert_eq!(
        job(&h)["setups"][0]["wcs"]["origin"],
        json!("stock_top_center")
    );
    assert!(marked(&h, "Origin: top centre"));

    // A point on a part has no picture: its fields are shown instead.
    choose(&mut h, "Coordinate origin", "Point on a part");
    assert!(h.query_by_label("Origin: top centre").is_none());
    assert!(h.query_by_label("Origin part").is_some());
}

/// A new setup offers the picker, starting from the current setup's corner (M2m.15); a click
/// chooses another.
#[test]
fn a_new_setup_picks_its_origin_on_the_drawing() {
    let mut h = pocket_job();
    click(&mut h, "Job");
    click(&mut h, "Add setup");
    assert_eq!(
        value(&h, "Coordinate origin").as_deref(),
        Some("Stock corner")
    );
    assert!(marked(&h, "Origin: top front left corner"));
    click(&mut h, "Origin: top back right corner");
    assert_eq!(
        value(&h, "Coordinate origin").as_deref(),
        Some("Stock corner")
    );
    type_into(&mut h, "Setup name", "flip");
    for axis in ["x", "y", "z"] {
        type_into(&mut h, &format!("Stock size (mm) {axis}"), "10");
    }
    choose(&mut h, "Material", "Circuit board (PCB)");
    click(&mut h, "Add the setup");
    let s = &job(&h)["setups"][1];
    assert_eq!(s["id"], "flip", "{:?}", h.state().problem_lines());
    assert_eq!(
        s["wcs"]["origin"],
        json!({ "stock_corner": { "x": "max", "y": "max", "z": "top" } })
    );
    assert_eq!(s["stock"]["material"], "pcb");
    assert_eq!(s["wcs"]["register"], "G54");
}

/// Choices show words and write the format's values; the operation's heading, its row and
/// the tool axis read in words.
#[test]
fn choices_show_words_and_write_the_formats_values() {
    let mut h = pocket_job();
    click(&mut h, "Operation pocket");
    assert!(
        h.query_by_label("Inspector: Operation pocket · Pocket")
            .is_some()
    );
    assert!(h.query_by_label("Tool axis: Vertical (+Z)").is_some());
    assert!(h.query_by_label_contains("\"fixed\"").is_none());
    assert_eq!(value(&h, "Entry").as_deref(), Some("Helix"));
    assert_eq!(value(&h, "Pattern").as_deref(), Some("Offset rings"));
    choose(&mut h, "Pattern", "Zigzag");
    click(&mut h, "Advanced operation fields");
    choose(&mut h, "Direction", "Conventional");
    choose(&mut h, "Retract", "Full (to the safe height)");
    click(&mut h, "Apply operation");
    let op = &job(&h)["setups"][0]["operations"][0];
    assert_eq!(op["kind"]["pocket"]["pattern"], "zigzag");
    assert_eq!(op["kind"]["pocket"]["direction"], "conventional");
    assert_eq!(op["linking"]["retract"], "full");
    assert_eq!(value(&h, "Pattern").as_deref(), Some("Zigzag"));
    // The command carries the format's values, not the words.
    let last = h.state().log().iter().rev().find(|r| r.id == "op.update");
    let params = last.map(|r| r.params.to_string()).unwrap_or_default();
    assert!(params.contains("\"zigzag\""), "{params}");
    assert!(!params.contains("Zigzag"), "{params}");
}

/// Contours are numbered from 1 in the editor; the job counts them from 0.
#[test]
fn contours_are_numbered_from_one_and_written_from_zero() {
    let mut h = pocket_job();
    click(&mut h, "Operation pocket");
    // Contours with none chosen (M2d.1): an error beside the summary, nothing sent.
    choose(&mut h, "Selection", "Contours");
    assert!(h.query_by_label("No contours").is_some());
    let sent = edits_sent(&h);
    click(&mut h, "Apply operation");
    assert_eq!(edits_sent(&h), sent);
    assert!(
        h.query_by_label("⚠ none chosen: choose them in the 3D view")
            .is_some(),
        "{:?}",
        h.state().problem_lines()
    );
    // Chosen in the 3D view: Contour 1 there, 1 in the editor, 0 in the job.
    crate::harness::choose_contours(&mut Script::new(&mut h), "plate", &[0]).unwrap();
    assert!(h.query_by_label("1 contour: 1").is_some());
    click(&mut h, "Apply operation");
    let op = &job(&h)["setups"][0]["operations"][0];
    assert_eq!(
        op["geometry"]["select"],
        json!({ "curves": [0] }),
        "{:?}",
        h.state().problem_lines()
    );
}

/// A part shows its format in words and its file's name, the whole path on hovering it.
#[test]
fn a_part_shows_its_file_name_not_its_path() {
    let mut h = pocket_job();
    // The tree's row: the format in words, the file's name and path on hovering it.
    assert_eq!(
        h.get_by_label("Part plate").value().as_deref(),
        Some("plate, DXF drawing · mm")
    );
    click(&mut h, "Part plate");
    assert!(h.query_by_label("DXF drawing · plate.dxf").is_some());
    assert!(h.query_by_label_contains(PART_PATH).is_none());
    assert_eq!(
        value(&h, "Units in file").as_deref(),
        Some("Millimetres (mm)")
    );
}
