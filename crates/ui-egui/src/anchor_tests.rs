//! M2g.15 (D87): the part's anchor in its inspector. The picker changes the anchor in one
//! `job.edit` without moving the part; *Position* reads and types the anchor's place; *Rotate,
//! scale, mirror* turns the part about it; a drawing has no levels; the picker waits for
//! unapplied fields.

use crate::Shell;
use crate::anchor::FILE_ZERO;
use crate::anchor::GRID;
use crate::anchor::LEVELS;
use crate::anchor::PAGE;
use crate::harness::Harness;
use crate::harness::MemHost;
use crate::harness::NodeT;
use crate::harness::Queryable;
use crate::harness::Script;
use crate::harness::TALL;
use crate::harness::harness_sized;
use crate::harness::shell_with;
use serde_json::json;

const BLOCK_STL: &[u8] = include_bytes!("../../../corpus/01-block/part.stl");
const PLATE_DXF: &[u8] = include_bytes!("../../../corpus/07-pocket-rect/part.dxf");
/// The ruler's marks (M2m.13): 190.7 mm of ticks on a 200 × 28 mm page.
const MARKS_SVG: &[u8] = b"<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"200mm\" \
    height=\"28mm\" viewBox=\"0 0 200 28\"><rect x=\"4.65\" y=\"2\" width=\"190.7\" \
    height=\"26\"/></svg>";

/// A new job with the 100 × 60 × 20 mm block (or the 60 × 40 plate drawing) imported, selected.
fn job_with(path: &str) -> Harness<'static, Shell> {
    let mut host = MemHost::default();
    host.files
        .insert(crate::abs!("/w/block.stl").into(), BLOCK_STL.to_vec());
    host.files
        .insert(crate::abs!("/w/plate.dxf").into(), PLATE_DXF.to_vec());
    host.files
        .insert(crate::abs!("/w/marks.svg").into(), MARKS_SVG.to_vec());
    let mut h = harness_sized(shell_with(host), TALL);
    let mut s = Script::new(&mut h);
    s.click("New job");
    s.click("Geometry");
    s.pick_file("Import part…", path);
    let id = s.shell().job().unwrap()["parts"][0]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    s.click(&format!("Part {id}"));
    h
}

fn part(h: &Harness<'_, Shell>) -> serde_json::Value {
    h.state().job().unwrap()["parts"][0].clone()
}

fn transform(h: &Harness<'_, Shell>) -> [[f64; 4]; 3] {
    crate::placement::transform_of(&part(h)).unwrap()
}

fn position(h: &Harness<'_, Shell>) -> [String; 3] {
    ["x", "y", "z"].map(|a| {
        h.get_by_label(&format!("Position (mm) {a}"))
            .value()
            .unwrap_or_default()
    })
}

fn toggled(h: &Harness<'_, Shell>, label: &str) -> bool {
    h.get_by_label(label).accesskit_node().toggled() == Some(egui::accesskit::Toggled::True)
}

/// The picker sets the anchor in one undo step and never moves the part; *Position* then reads
/// where the anchor is.
#[test]
fn the_anchor_changes_how_the_position_reads_not_the_part() {
    let mut h = job_with(crate::abs!("/w/block.stl"));
    assert!(toggled(&h, FILE_ZERO));
    assert_eq!(position(&h), ["0", "0", "0"]);
    let before = transform(&h);
    let mut s = Script::new(&mut h);
    s.click(LEVELS[2]);
    // From file zero, a level takes the centre of the grid.
    assert_eq!(
        part(s.h)["anchor"],
        json!({ "box": { "x": "mid", "y": "mid", "z": "max" } })
    );
    assert_eq!(transform(s.h), before);
    let ran: Vec<String> = s.shell().log()[s.steps.last().unwrap().log.clone()]
        .iter()
        .map(|r| r.id.clone())
        .collect();
    assert_eq!(ran.first().map(String::as_str), Some("job.edit"), "{ran:?}");
    assert!(toggled(s.h, LEVELS[2]) && toggled(s.h, GRID[1][1]));
    assert_eq!(position(s.h), ["50", "30", "20"]);
    // The 3D view marks the anchor of the selected part.
    assert!(s.shell().view.anchor_mark_at().is_some());
    // A grid cell keeps the level.
    s.click(GRID[0][2]);
    assert_eq!(
        part(s.h)["anchor"],
        json!({ "box": { "x": "max", "y": "min", "z": "max" } })
    );
    assert_eq!(position(s.h), ["100", "0", "20"]);
    // An undo takes the anchor back; File zero clears it.
    s.click("Job");
    s.click("Undo");
    assert_eq!(position(s.h), ["50", "30", "20"]);
    s.click(FILE_ZERO);
    assert!(part(s.h).get("anchor").is_none());
    assert_eq!(transform(s.h), before);
}

/// A typed position puts the anchor there; a typed rotation turns the part about it.
#[test]
fn position_and_rotation_are_about_the_anchor() {
    let mut h = job_with(crate::abs!("/w/block.stl"));
    let mut s = Script::new(&mut h);
    s.click(LEVELS[2]);
    for (a, v) in [("x", "10"), ("y", "20"), ("z", "0")] {
        s.type_into(&format!("Position (mm) {a}"), v);
    }
    s.click("Apply part");
    // The top centre at (10, 20, 0): the file zero at (−40, −10, −20).
    let t = transform(s.h);
    assert_eq!([t[0][3], t[1][3], t[2][3]], [-40.0, -10.0, -20.0]);
    assert_eq!(position(s.h), ["10", "20", "0"]);
    // A quarter turn about Z typed in: the anchor stays at (10, 20, 0).
    s.click("Advanced part fields");
    for (cell, v) in [
        ("1 column 1", "0"),
        ("1 column 2", "-1"),
        ("2 column 1", "1"),
        ("2 column 2", "0"),
    ] {
        s.type_into(&format!("Rotate, scale, mirror row {cell}"), v);
    }
    // While the fields wait to be applied, the picker waits too.
    assert!(s.h.get_by_label(LEVELS[0]).accesskit_node().is_disabled());
    s.click("Apply part");
    assert_eq!(position(s.h), ["10", "20", "0"]);
    let t = transform(s.h);
    // M a + t = (10, 20, 0) for a = (50, 30, 20) and M the quarter turn.
    assert_eq!([t[0][3], t[1][3], t[2][3]], [40.0, -30.0, -20.0]);
}

/// A drawing is flat: the picker has no levels, and a cell anchors it in its plane.
#[test]
fn a_drawing_has_no_levels() {
    let mut h = job_with(crate::abs!("/w/plate.dxf"));
    assert!(h.query_by_label(LEVELS[0]).is_none());
    let mut s = Script::new(&mut h);
    s.click(GRID[2][2]);
    assert_eq!(
        part(s.h)["anchor"],
        json!({ "box": { "x": "max", "y": "max", "z": "min" } })
    );
    assert!(toggled(s.h, GRID[2][2]));
}

/// A drawing's anchor on its page (M2m.13): *On the page* turns the grid's point from the box
/// to the page and back, keeping the cell, one `job.edit` each; a solid has no such toggle.
#[test]
fn a_drawings_anchor_turns_between_its_box_and_its_page() {
    let h = job_with(crate::abs!("/w/block.stl"));
    assert!(h.query_by_label(PAGE).is_none());
    let mut h = job_with(crate::abs!("/w/marks.svg"));
    let before = transform(&h);
    let mut s = Script::new(&mut h);
    s.click(GRID[0][0]);
    assert_eq!(
        part(s.h)["anchor"],
        json!({ "box": { "x": "min", "y": "min", "z": "min" } })
    );
    assert!(!toggled(s.h, PAGE));
    s.click(PAGE);
    assert_eq!(
        part(s.h)["anchor"],
        json!({ "page": { "x": "min", "y": "min", "z": "min" } })
    );
    assert!(toggled(s.h, PAGE) && toggled(s.h, GRID[0][0]));
    // A cell keeps the page.
    s.click(GRID[2][2]);
    assert_eq!(
        part(s.h)["anchor"],
        json!({ "page": { "x": "max", "y": "max", "z": "min" } })
    );
    // The page's back right corner is (200, 28): the Position says so; the part never moved.
    assert_eq!(position(s.h), ["200", "28", "0"]);
    s.click(PAGE);
    assert_eq!(
        part(s.h)["anchor"],
        json!({ "box": { "x": "max", "y": "max", "z": "min" } })
    );
    assert_eq!(transform(s.h), before);
}

/// *On the page* on a DXF that names no extents (M2m.13, the lead's review): the anchor is set,
/// the inspector says why its place cannot be read, and the toggle turns it back to the box.
#[test]
fn a_drawing_without_a_page_says_so_and_turns_back() {
    let mut h = job_with(crate::abs!("/w/plate.dxf"));
    let before = transform(&h);
    let mut s = Script::new(&mut h);
    s.click(GRID[0][0]);
    s.click(PAGE);
    assert_eq!(
        part(s.h)["anchor"],
        json!({ "page": { "x": "min", "y": "min", "z": "min" } })
    );
    s.h.get_by_label_contains("Where the anchor is cannot be read");
    s.h.get_by_label_contains("names no page");
    s.click(PAGE);
    assert_eq!(
        part(s.h)["anchor"],
        json!({ "box": { "x": "min", "y": "min", "z": "min" } })
    );
    assert!(s.h.query_by_label_contains("names no page").is_none());
    assert_eq!(transform(s.h), before);
}
