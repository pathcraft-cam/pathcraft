//! The job tree (M2b.17): its rows in shop order with their values and statuses, every node
//! selected by its label with its editor in the inspector, the tree as the setup selector, the
//! rows that run no command and are never wrapped.

use super::*;
use crate::Shell;
use crate::harness::Harness;
use crate::harness::MemHost;
use crate::harness::NodeT;
use crate::harness::Queryable;
use crate::harness::Script;
use crate::harness::TALL;
use crate::harness::harness_sized;
use crate::harness::shell_with;
use serde_json::json;

const POCKET_DXF: &[u8] = include_bytes!("../../../../corpus/07-pocket-rect/part.dxf");
const BLOCK_STL: &[u8] = include_bytes!("../../../../corpus/01-block/part.stl");
const PART_PATH: &str = crate::abs!("/w/plate.dxf");
const BLOCK_PATH: &str = crate::abs!("/w/block.stl");

fn host() -> MemHost {
    let mut host = MemHost::default();
    host.files.insert(PART_PATH.to_owned(), POCKET_DXF.to_vec());
    host.files.insert(BLOCK_PATH.to_owned(), BLOCK_STL.to_vec());
    host
}

/// The corpus 07 pocket job built through the UI, not calculated.
fn pocket_job_at(size: [f32; 2]) -> Harness<'static, Shell> {
    let mut h = harness_sized(shell_with(host()), size);
    crate::harness::build_pocket_job(&mut Script::new(&mut h), PART_PATH).unwrap();
    h
}

fn pocket_job() -> Harness<'static, Shell> {
    pocket_job_at(TALL)
}

fn click(h: &mut Harness<'_, Shell>, label: &str) {
    Script::new(h).click(label);
}

fn labels(h: &Harness<'_, Shell>) -> Vec<String> {
    h.state().tree_rows().into_iter().map(|r| r.label).collect()
}

fn row(h: &Harness<'_, Shell>, label: &str) -> Row {
    h.state()
        .tree_row(label)
        .unwrap_or_else(|| panic!("no row {label}: {:?}", labels(h)))
}

#[test]
fn without_a_job_there_is_no_tree() {
    let h = harness_sized(shell_with(host()), TALL);
    assert!(h.state().tree_rows().is_empty());
    h.get_by_label("No job open: create or open one in the Job tab");
}

/// The rows in the shop's order (D56), each with its value and, for operations and the
/// program, its status; every label is a tree label and appears once.
#[test]
fn the_tree_shows_the_job_in_shop_order() {
    let mut h = pocket_job();
    assert_eq!(
        labels(&h),
        [
            JOB,
            MACHINE,
            TOOLS,
            // The job's tools by the library each comes from (M2i.8).
            NOT_IN_A_LIBRARY,
            "Tool flat6",
            PARTS,
            "Part plate",
            // The one setup is quiet (M2c.10): its properties, folded, and its operations,
            // each a group (M2c.6), headings of the job.
            "Properties of top",
            "Operations of top",
            "Operation pocket",
            "Program of top",
            // Not calculated yet: the placeholder for it, the next step (M2b.18).
            "To do: calculate top",
        ]
    );
    let texts: Vec<String> = h.state().tree_rows().iter().map(Row::text).collect();
    assert_eq!(
        texts,
        [
            // The Job (M2f.3): its name, else its file's.
            "Job, 07-pocket-rect",
            "Machine, generic-grbl-300x300",
            "Tools, 1 tool",
            // The corpus job's flat6 is the job's own.
            "Not in a library, 1 tool",
            "T1 flat6, 6 mm flat",
            "Parts, 1 part",
            "plate, DXF drawing · mm",
            "Properties, Aluminium · box 80 × 60 × 15 mm",
            "Operations, 1 operation",
            "pocket, to -4 mm · T1, out of date",
            "Program, not calculated",
            "Next: calculate, generate, post and verify",
        ]
    );
    // The depths: the headings at the top level (the quiet setup's groups and program among
    // them), their nodes under them.
    let depths: Vec<u8> = h.state().tree_rows().iter().map(|r| r.depth).collect();
    assert_eq!(depths, [0, 0, 0, 1, 2, 0, 1, 0, 0, 1, 0, 1]);
    // Unfolded, the setup's properties with their values.
    click(&mut h, &format!("{UNFOLD}Properties of top"));
    let texts: Vec<String> = h
        .state()
        .tree_rows()
        .iter()
        .filter(|r| matches!(r.node, Selection::SetupItem(..)))
        .map(Row::text)
        .collect();
    assert_eq!(
        texts,
        [
            "Stock, Aluminium · box 80 × 60 × 15 mm",
            "Origin, top front left corner · G54",
            "Workholding, On the table",
            "Clearance, default safe height",
        ]
    );
    // The setup is the active one, without a row of its own; the tools are unfolded.
    assert_eq!(h.state().selected_setup(), Some("top"));
    assert!(h.state().tree_row("Setup top").is_none());
    assert_eq!(row(&h, TOOLS).folded, Some(false));
    // Each row is in the accessibility tree by its label, its text as its value.
    for r in h.state().tree_rows() {
        assert!(is_tree_label(&r.label), "{}", r.label);
        assert_eq!(h.get_by_label(&r.label).value(), Some(r.text()));
    }
    // Every node's label is its row's.
    for r in h.state().tree_rows() {
        assert_eq!(label(&r.node).as_deref(), Some(r.label.as_str()));
    }
}

/// The program's and the operation's statuses follow the calculation: verified, out of date
/// after an edit, failed after a calculation that fails verification.
#[test]
fn the_tree_shows_each_nodes_status() {
    let mut h = pocket_job();
    click(&mut h, "Calculate all");
    assert_eq!(
        row(&h, "Operation pocket").status.map(|s| s.text),
        Some("verified".to_owned())
    );
    // The program's status is the verdict in the Verify tab's words (M2b.12).
    let program = row(&h, "Program of top");
    let words = crate::findings::Verdict::of(Ok(()), &h.state().ws.calcs["top"].report).words();
    assert_eq!(
        program.status.as_ref().map(|s| s.text.as_str()),
        Some(words.as_str())
    );
    assert!(words.starts_with("passed"), "{words}");
    // Its value counts the program's lines.
    let lines: usize = h
        .state()
        .program_files("top")
        .iter()
        .map(|(_, t)| t.lines().count())
        .sum();
    assert_eq!(program.value, format!("{lines} lines"));

    // An edit: both out of date.
    click(&mut h, "Clearance of top");
    Script::new(&mut h).type_into("Safe Z (mm)", "30");
    click(&mut h, crate::editors::APPLY_PROPERTIES);
    assert_eq!(row(&h, "Clearance of top").value, "safe Z 30 mm");
    for l in ["Operation pocket", "Program of top"] {
        assert_eq!(
            row(&h, l).status.map(|s| s.text),
            Some("out of date".to_owned()),
            "{l}"
        );
    }

    // Verified against the block it cuts into: the calculation fails, on the operation and
    // the program.
    // The pocket names its drawing first, as a second part needs.
    click(&mut h, "Operation pocket");
    Script::new(&mut h).choose("Geometry part", "plate");
    click(&mut h, "Apply operation");
    click(&mut h, "Geometry");
    Script::new(&mut h).pick_file("Import part…", BLOCK_PATH);
    click(&mut h, "Properties of top");
    Script::new(&mut h).choose("Verify against part", "block");
    click(&mut h, crate::editors::APPLY_PROPERTIES);
    click(&mut h, "Calculate all");
    // On the operation, by the kind of its blocking findings (M2b.18).
    let failed = row(&h, "Operation pocket").status.map(|s| s.text);
    assert!(
        failed
            .as_deref()
            .is_some_and(|t| t.starts_with("failed: gouge into the part (")),
        "{failed:?}"
    );
    let ProgramState::Judged(verdict) = h.state().program_state("top") else {
        panic!("not judged: {:?}", h.state().program_state("top"));
    };
    assert!(
        matches!(verdict, crate::findings::Verdict::Failed(n) if n > 0),
        "{verdict:?}"
    );
    assert_eq!(
        row(&h, "Program of top").status.map(|s| s.text),
        Some(verdict.words())
    );
}

/// Every node selects by its label (and runs no command); the inspector shows its editor. The
/// one setup is quiet (M2c.10): its editor is the job's properties, its other inspectors name
/// no setup.
#[test]
fn every_node_opens_its_editor_in_the_inspector() {
    let mut h = pocket_job();
    let n = h.state().log().len();
    for (row_label, node, heading) in [
        (MACHINE, Selection::Machine, "Machine and controller"),
        (TOOLS, Selection::Tools, "Tools of the job"),
        ("Tool flat6", Selection::Tool("flat6".into()), "Tool flat6"),
        (PARTS, Selection::Parts, "Parts of the job"),
        ("Part plate", Selection::Part("plate".into()), "Part plate"),
        (
            "Properties of top",
            Selection::Group("top".into(), crate::workspace::SetupGroup::Properties),
            "Properties",
        ),
        (
            "Operations of top",
            Selection::Group("top".into(), crate::workspace::SetupGroup::Operations),
            "Operations",
        ),
        (
            "Stock of top",
            Selection::SetupItem("top".into(), SetupItem::Stock),
            "Properties",
        ),
        (
            "Origin of top",
            Selection::SetupItem("top".into(), SetupItem::Origin),
            "Properties",
        ),
        (
            "Workholding of top",
            Selection::SetupItem("top".into(), SetupItem::Workholding),
            "Properties",
        ),
        (
            "Clearance of top",
            Selection::SetupItem("top".into(), SetupItem::Clearance),
            "Properties",
        ),
        (
            "Operation pocket",
            Selection::Op("pocket".into()),
            "Operation pocket · Pocket",
        ),
        (
            "Program of top",
            Selection::Program("top".into()),
            "Program",
        ),
    ] {
        // A setup's property: the script unfolds its group first (it starts folded, M2c.6).
        click(&mut h, row_label);
        assert_eq!(h.state().selection(), &node, "{row_label}");
        assert_eq!(h.state().selected_node().as_deref(), Some(row_label));
        assert_eq!(
            h.get_by_label(row_label).accesskit_node().toggled(),
            Some(egui::accesskit::Toggled::True),
            "{row_label}"
        );
        h.get_by_label(&format!("Inspector: {heading}"));
    }
    // Selecting runs nothing: every edit stays an editor's command.
    assert_eq!(h.state().log().len(), n, "a row ran a command");
    // The nodes with an editor show it.
    click(&mut h, MACHINE);
    h.get_by_label("Machine");
    click(&mut h, "Tool flat6");
    h.get_by_label("Close tool");
    click(&mut h, "Part plate");
    h.get_by_label("Close part");
    click(&mut h, "Properties of top");
    h.get_by_label("Close properties");
    click(&mut h, "Program of top");
    h.get_by_label("Export is locked: the program is not calculated yet");
}

/// A setup's item node scrolls its editor to the item's field and opens Advanced for it,
/// without marking or focusing the field; the setup's editor applies from there.
#[test]
fn a_setup_items_node_reveals_its_field() {
    let mut h = pocket_job();
    click(&mut h, "Properties of top");
    assert!(
        h.query_by_label("Safe Z (mm)").is_none(),
        "Advanced is folded"
    );
    click(&mut h, "Clearance of top");
    h.get_by_label("Safe Z (mm)");
    assert!(!h.get_by_label("Safe Z (mm)").is_focused());
    assert!(!h.ctx.text_edit_focused());
    // No mark beside it.
    assert!(h.query_by_label_contains("⚠").is_none());
    let n = h.state().log().len();
    Script::new(&mut h).type_into("Safe Z (mm)", "30");
    click(&mut h, crate::editors::APPLY_PROPERTIES);
    let ran: Vec<&str> = h.state().log()[n..].iter().map(|r| r.id.as_str()).collect();
    assert_eq!(ran[..2], ["job.validate", "job.edit"]);
}

/// The tree is the setup selector (D56): a setup's node, an item of it, its program or one of
/// its operations makes it the active setup, which its row marks; new operations go there.
#[test]
fn selecting_a_setups_node_makes_it_active() {
    let mut h = pocket_job();
    click(&mut h, "Job");
    click(&mut h, "Add setup");
    crate::harness::fill_new_setup(&mut Script::new(&mut h), "flip", [80, 60, 15]);
    click(&mut h, "Add the setup");
    assert_eq!(h.state().selected_setup(), Some("flip"));
    assert_eq!(h.state().selection(), &Selection::Setup("flip".into()));
    for (node, setup) in [
        ("Operation pocket", "top"),
        ("Program of flip", "flip"),
        ("Stock of top", "top"),
        ("Setup flip", "flip"),
    ] {
        click(&mut h, node);
        assert_eq!(h.state().selected_setup(), Some(setup), "{node}");
        let active: Vec<String> = h
            .state()
            .tree_rows()
            .into_iter()
            .filter(|r| r.active)
            .map(|r| r.label)
            .collect();
        assert_eq!(active, [format!("Setup {setup}")], "{node}");
    }
    // A new operation goes into the active setup, and shows there while its editor is open.
    click(&mut h, "Toolpaths");
    click(&mut h, "Add facing");
    let rows = labels(&h);
    let at = rows.iter().position(|l| l == NEW_OPERATION).unwrap();
    assert_eq!(rows[at + 1], "Program of flip");
    h.get_by_label("Inspector: New operation · Facing · setup flip");
    click(&mut h, "Close new operation");
    assert!(!labels(&h).contains(&NEW_OPERATION.to_owned()));
}

/// The rows of items being added: a new tool and a new setup show while their editors are
/// open, and the added item is selected after.
#[test]
fn new_items_show_in_the_tree_while_their_editor_is_open() {
    let mut h = pocket_job();
    click(&mut h, "Job");
    click(&mut h, "Add tool");
    assert_eq!(h.state().selection(), &Selection::NewTool);
    let rows = labels(&h);
    let at = rows.iter().position(|l| l == NEW_TOOL).unwrap();
    assert_eq!(rows[at - 1], "Tool flat6");
    click(&mut h, crate::editors::CLOSE_NEW_TOOL);
    assert_eq!(h.state().selection(), &Selection::Tools);
    click(&mut h, "Add setup");
    assert_eq!(labels(&h).last().map(String::as_str), Some(NEW_SETUP));
    click(&mut h, "Close new setup");
    assert!(!labels(&h).contains(&NEW_SETUP.to_owned()));
}

/// The tools fold and unfold with their chevron, the other nodes too; the user's tool library
/// is no node of the tree (M2d.8). Folding runs nothing.
#[test]
fn nodes_fold_and_unfold() {
    let mut h = pocket_job();
    click(&mut h, "Job");
    let n = h.state().log().len();
    assert!(!labels(&h).iter().any(|l| l.starts_with("Library tool ")));
    click(&mut h, &format!("{FOLD}{TOOLS}"));
    assert!(!labels(&h).contains(&"Tool flat6".to_owned()));
    click(&mut h, &format!("{UNFOLD}{TOOLS}"));
    assert!(labels(&h).contains(&"Tool flat6".to_owned()));
    // The operations fold away their rows, the selection stays.
    click(&mut h, "Operation pocket");
    click(&mut h, &format!("{FOLD}Operations of top"));
    assert!(!labels(&h).contains(&"Operation pocket".to_owned()));
    assert_eq!(h.state().selection(), &Selection::Op("pocket".into()));
    click(&mut h, &format!("{UNFOLD}Operations of top"));
    assert!(labels(&h).contains(&"Operation pocket".to_owned()));
    assert_eq!(h.state().log().len(), n, "folding ran a command");
}

/// A node removed from the job leaves the tree and the selection; an undo brings it back.
#[test]
fn a_removed_node_leaves_the_tree() {
    let mut h = pocket_job();
    click(&mut h, "Operation pocket");
    click(&mut h, "Remove operation pocket");
    assert!(!labels(&h).contains(&"Operation pocket".to_owned()));
    assert_eq!(h.state().selection(), &Selection::None);
    assert_eq!(row(&h, "Program of top").text(), "Program, no operations");
    click(&mut h, "Job");
    click(&mut h, "Undo");
    assert!(labels(&h).contains(&"Operation pocket".to_owned()));
}

/// Rows are one line each, inside the left panel, cut and never wrapped, at the least
/// window the app allows; a long name keeps the row's height.
#[test]
fn rows_are_one_line_at_800_by_600() {
    let mut h = pocket_job_at([800.0, 600.0]);
    // A long tool name.
    click(&mut h, "Tool flat6");
    Script::new(&mut h).type_into(
        "Tool description",
        "a very long tool name that would wrap many times in a narrow panel",
    );
    click(&mut h, "Apply tool");
    let left = h.state().regions().left;
    for r in h.state().tree_rows() {
        let node = h.get_by_label(&r.label);
        let rect = node.rect();
        assert!(
            (rect.height() - ROW_HEIGHT).abs() < 0.5,
            "{}: {rect:?}",
            r.label
        );
        assert!(
            rect.left() >= left.left() - 0.5 && rect.right() <= left.right() + 0.5,
            "{}: {rect:?} outside {left:?}",
            r.label
        );
    }
    // With the setup's properties unfolded the tree is taller than the panel: a node selected
    // from elsewhere (here the program, as the Verify tab's Locate selects it) scrolls into
    // view.
    click(&mut h, &format!("{UNFOLD}Properties of top"));
    click(&mut h, MACHINE);
    h.state_mut().select(Selection::Program("top".into()));
    h.run();
    let rect = h.get_by_label("Program of top").rect();
    assert!(
        rect.top() >= left.top() && rect.bottom() <= left.bottom(),
        "{rect:?} outside {left:?}"
    );
}

#[test]
fn texts_name_the_stock_origin_workholding_and_clearance() {
    let stock = |s: serde_json::Value| stock_text(&s, crate::units::Units::Mm);
    assert_eq!(
        stock(
            json!({ "shape": { "box": { "min": [0, 0, -2], "max": [100, 50.5, 10] } },
                      "material": "wood" })
        ),
        "Wood · box 100 × 50.5 × 12 mm"
    );
    assert_eq!(
        stock(json!({ "shape": { "from_part": { "part": "plate", "offset": 2 } } })),
        "box around plate + 2 mm"
    );
    assert_eq!(
        stock(
            json!({ "shape": { "cylinder": { "axis": [1, 0, 0], "center": [0, 0, 0],
                      "radius": 20, "length": 80 } }, "material": "plastic" })
        ),
        "Plastic · cylinder Ø 40 × 80 mm"
    );
    assert_eq!(
        stock(json!({ "shape": { "box": {} }, "material": { "wood": { "kind": "oak" } } })),
        "wood (oak) · box"
    );
    assert_eq!(stock(json!({})), "no stock");
    let origin = |w: serde_json::Value| origin_text(&w);
    assert_eq!(
        origin(json!({ "register": "G55", "origin": { "stock_top_center": {} } })),
        "stock top centre · G55"
    );
    assert_eq!(
        origin(json!({ "origin": { "part_point": { "part": "plate", "point": [0, 0, 0] } } })),
        "point on plate"
    );
    assert_eq!(origin(json!({ "register": "G54" })), "not chosen · G54");
    assert_eq!(
        workholding_text(&json!({ "workholding": { "rotary": { "joint": "A" } } })),
        "On rotary axis A"
    );
    assert_eq!(workholding_text(&json!({})), "On the table");
    assert_eq!(
        clearance_text(
            &json!({ "clearance": { "plane": { "safe_z": 25 } } }),
            crate::units::Units::Mm
        ),
        "safe Z 25 mm"
    );
    assert_eq!(
        clearance_text(
            &json!({ "clearance": { "cylinder": { "clearance_r": 40 } } }),
            crate::units::Units::Mm
        ),
        "Cylinder (about the rotary axis)"
    );
}

/// The shapes the shell painted last frame, in paint order, `Shape::Vec`s flattened.
fn painted(h: &Harness<'_, Shell>) -> Vec<egui::Shape> {
    fn walk(s: &egui::Shape, out: &mut Vec<egui::Shape>) {
        match s {
            egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, out)),
            s => out.push(s.clone()),
        }
    }
    let mut out = Vec::new();
    for c in &h.output().shapes {
        walk(&c.shape, &mut out);
    }
    out
}

/// Whether `s` is a line of the fold chevron inside `fold`.
fn chevron_line(s: &egui::Shape, fold: egui::Rect) -> bool {
    let chevron_color = |c| c == theme::color::HINT || c == theme::color::TEXT;
    match s {
        egui::Shape::Path(p) => {
            matches!(p.stroke.color, egui::epaint::ColorMode::Solid(c) if chevron_color(c))
                && !p.points.is_empty()
                && p.points.iter().all(|q| fold.contains(*q))
        }
        _ => false,
    }
}

/// A selected row keeps its fold chevron (the owner's UI review): the chevron is painted after
/// the row's selection background, which covered it before.
#[test]
fn a_selected_row_keeps_its_fold_chevron() {
    let mut h = pocket_job();
    click(&mut h, "Job");
    click(&mut h, "Operations of top");
    assert_eq!(
        h.state().selection(),
        &Selection::Group("top".into(), crate::workspace::SetupGroup::Operations)
    );
    let fold = h.get_by_label(&format!("{FOLD}Operations of top")).rect();
    let shapes = painted(&h);
    let background = shapes.iter().rposition(|s| {
        matches!(s, egui::Shape::Rect(r)
            if r.fill == theme::color::SELECTION && r.rect.contains_rect(fold))
    });
    let chevron = shapes.iter().rposition(|s| chevron_line(s, fold));
    let (Some(background), Some(chevron)) = (background, chevron) else {
        panic!("background {background:?}, chevron {chevron:?}");
    };
    assert!(
        chevron > background,
        "chevron {chevron} under background {background}"
    );
}

/// The texts painted inside `rect` last frame.
fn texts_in(output: &egui::FullOutput, rect: egui::Rect) -> Vec<String> {
    fn walk(s: &egui::Shape, rect: egui::Rect, out: &mut Vec<String>) {
        match s {
            egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, rect, out)),
            egui::Shape::Text(t) if rect.intersects(t.visual_bounding_rect()) => {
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

/// A row's status is a badge on its icon (the owner's testing): the row paints no status
/// words, so its name and value have the room; the words are in its accessible value and its
/// tooltip.
#[test]
fn a_status_is_a_badge_whose_words_are_read() {
    let mut h = pocket_job();
    click(&mut h, "Calculate all");
    let words = |h: &Harness<'_, Shell>, l: &str| row(h, l).status.map(|s| s.text).unwrap();
    for l in ["Operation pocket", "Program of top"] {
        let status = words(&h, l);
        let node = h.get_by_label(l);
        let painted = texts_in(h.output(), node.rect());
        assert!(
            painted.iter().all(|t| !t.contains(&status)),
            "{l}: {status:?} painted in {painted:?}"
        );
        let value = node.accesskit_node().value().unwrap_or_default();
        assert!(value.contains(&status), "{l}: {value:?} without {status:?}");
    }
    // The tooltip says it.
    h.get_by_label("Operation pocket").hover();
    h.run();
    h.get_by_label_contains("Status: verified");

    // Out of date after an edit: the same, in its words.
    click(&mut h, "Clearance of top");
    Script::new(&mut h).type_into("Safe Z (mm)", "30");
    click(&mut h, crate::editors::APPLY_PROPERTIES);
    let node = h.get_by_label("Operation pocket");
    assert!(
        texts_in(h.output(), node.rect())
            .iter()
            .all(|t| !t.contains("out of date"))
    );
    assert!(
        node.accesskit_node()
            .value()
            .unwrap_or_default()
            .contains("out of date")
    );
}

/// Each operation status has a glyph of its own, so that the badge tells it without its
/// colour (WCAG 1.4.1).
#[test]
fn each_operation_status_has_its_own_glyph() {
    let looks = [
        OpStatus::Verified,
        OpStatus::Failed(String::new()),
        OpStatus::NotVerified(String::new()),
        OpStatus::OutOfDate,
        OpStatus::Disabled,
    ]
    .map(|s| status_look(&s).0);
    for (i, a) in looks.iter().enumerate() {
        for b in &looks[i + 1..] {
            assert_ne!(a, b, "{looks:?}");
        }
    }
}

/// The bins stay while the 3D view is orbited or panned (the owner's testing): only a row
/// dragged to a new place hides them (M2c.7). Any drag hid them before, the view's too.
#[test]
fn the_bins_stay_while_the_view_is_dragged() {
    let mut h = pocket_job();
    let bin = format!("{REMOVE_OP}pocket");
    h.get_by_label(&bin);
    let view = h.state().regions().view;
    let from = view.center();
    h.hover_at(from);
    h.run();
    h.event(egui::Event::PointerButton {
        pos: from,
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: egui::Modifiers::NONE,
    });
    for k in 1..=8 {
        h.hover_at(from + egui::vec2(10.0 * k as f32, 4.0 * k as f32));
        h.step();
    }
    assert!(
        h.ctx.dragged_id().is_some(),
        "the view is not being dragged"
    );
    h.get_by_label(&bin);
    h.event(egui::Event::PointerButton {
        pos: from + egui::vec2(80.0, 32.0),
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: egui::Modifiers::NONE,
    });
    h.run();
    h.get_by_label(&bin);
}
