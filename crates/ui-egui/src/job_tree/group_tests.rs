//! The job tree's structure (M2c.6, the owner's review 2): the top-level nodes as headings, a
//! setup's properties in one group that starts folded, its operations in a section of their
//! own with the program after them; the groups fold, select, are walked by the keyboard, mark
//! the next step they hide, and unfold for a node selected inside them. The setup level shows
//! with two setups (M2c.10: one is quiet, `quiet_tests.rs`), so the jobs here have a second,
//! `flip`, after `top`.

use super::*;
use crate::Shell;
use crate::harness::Harness;
use crate::harness::MemHost;
use crate::harness::NodeT;
use crate::harness::PocketStage;
use crate::harness::Queryable;
use crate::harness::Script;
use crate::harness::TALL;
use crate::harness::build_pocket_job_to;
use crate::harness::harness_sized;
use crate::harness::shell_with;
use crate::workspace::SetupGroup;
use egui::Key;
use egui::Modifiers;

const POCKET_DXF: &[u8] = include_bytes!("../../../../corpus/07-pocket-rect/part.dxf");
const PART_PATH: &str = crate::abs!("/w/plate.dxf");
const PROPS: &str = "Properties of top";
const OPS: &str = "Operations of top";

/// The corpus 07 pocket job built through the UI up to `stage`; from its setup on, with a
/// second setup `flip` (no operations), and the machine selected.
fn job_at(stage: PocketStage) -> Harness<'static, Shell> {
    let mut host = MemHost::default();
    host.files.insert(PART_PATH.to_owned(), POCKET_DXF.to_vec());
    let mut h = harness_sized(shell_with(host), TALL);
    let mut s = Script::new(&mut h);
    build_pocket_job_to(&mut s, PART_PATH, stage).unwrap();
    if stage >= PocketStage::Setup {
        s.click("Job");
        s.click("Add setup");
        crate::harness::fill_new_setup(&mut s, "flip", [20, 20, 10]);
        s.click("Add the setup");
        s.click(MACHINE);
    }
    drop(s);
    h
}

fn pocket() -> Harness<'static, Shell> {
    job_at(PocketStage::Operation)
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

fn has(h: &Harness<'_, Shell>, label: &str) -> bool {
    labels(h).iter().any(|l| l == label)
}

/// The rows marked as the next step.
fn next(h: &Harness<'_, Shell>) -> Vec<String> {
    h.state()
        .tree_rows()
        .into_iter()
        .filter(|r| r.next.is_some())
        .map(|r| r.label)
        .collect()
}

fn key(h: &mut Harness<'_, Shell>, k: Key) {
    Script::new(h).key("key", Modifiers::NONE, k);
}

fn focused_label(h: &Harness<'_, Shell>) -> String {
    use crate::harness::egui_kittest::kittest::by;
    h.query_all(by().predicate(|n| n.is_focused()))
        .next()
        .and_then(|n| n.accesskit_node().label())
        .unwrap_or_default()
}

/// The top-level nodes are headings (a flag of the row, drawn in the title size with a gap
/// and a line above each but the first); nothing under them is, nor a placeholder; a new
/// setup's row is one while its editor is open. Their labels are those of their nodes.
#[test]
fn the_top_level_nodes_are_headings() {
    let h = pocket();
    let headings: Vec<String> = h
        .state()
        .tree_rows()
        .into_iter()
        .filter(|r| r.heading)
        .map(|r| r.label)
        .collect();
    assert_eq!(
        headings,
        [JOB, MACHINE, TOOLS, PARTS, "Setup top", "Setup flip"]
    );
    for r in h.state().tree_rows() {
        assert_eq!(r.heading, r.depth == 0 && !r.is_todo(), "{}", r.label);
    }
    // A new job: the placeholder for a setup is at the top level, and no heading.
    let mut h = job_at(PocketStage::Job);
    assert!(!row(&h, &Todo::Setup.label()).heading);
    click(&mut h, "Job");
    click(&mut h, "Add setup");
    assert!(row(&h, NEW_SETUP).heading);
    // Drawn: each heading but the first has the gap above it.
    let h = pocket();
    let rows = h.state().tree_rows();
    for w in rows.windows(2) {
        let [above, r] = w else { continue };
        let gap =
            h.get_by_label(&r.label).rect().top() - h.get_by_label(&above.label).rect().bottom();
        if r.depth == 0 {
            assert!(gap >= HEADING_GAP, "{}: {gap}", r.label);
        } else {
            assert!(gap < HEADING_GAP, "{}: {gap}", r.label);
        }
    }
}

/// A setup's properties are one group that starts folded, its row showing the stock;
/// unfolded, the four of them under it; the operations are a group of their own with their
/// count, and the program follows both at the setup's level. Folding runs nothing.
#[test]
fn a_setups_properties_and_operations_are_groups() {
    let mut h = pocket();
    let props = row(&h, PROPS);
    assert_eq!(
        props.node,
        Selection::Group("top".into(), SetupGroup::Properties)
    );
    assert_eq!(props.folded, Some(true));
    assert_eq!(props.depth, 1);
    assert_eq!(props.text(), "Properties, Aluminium · box 80 × 60 × 15 mm");
    assert!(!has(&h, "Stock of top"));
    let ops = row(&h, OPS);
    assert_eq!(
        ops.node,
        Selection::Group("top".into(), SetupGroup::Operations)
    );
    assert_eq!((ops.folded, ops.depth), (Some(false), 1));
    assert_eq!(ops.text(), "Operations, 1 operation");
    let n = h.state().log().len();

    click(&mut h, &format!("{UNFOLD}{PROPS}"));
    let rows = h.state().tree_rows();
    let from = rows.iter().position(|r| r.label == "Setup top").unwrap();
    let to = rows.iter().position(|r| r.label == "Setup flip").unwrap();
    let setup: Vec<(String, u8)> = rows[from..to]
        .iter()
        .map(|r| (r.label.clone(), r.depth))
        .collect();
    let want: Vec<(String, u8)> = [
        ("Setup top", 0),
        (PROPS, 1),
        ("Stock of top", 2),
        ("Origin of top", 2),
        ("Workholding of top", 2),
        ("Clearance of top", 2),
        (OPS, 1),
        ("Operation pocket", 2),
        ("Program of top", 1),
        ("To do: calculate top", 2),
    ]
    .iter()
    .map(|(l, d)| ((*l).to_owned(), *d))
    .collect();
    assert_eq!(setup, want);
    // Unfolded, the group's row shows no value: its rows do.
    assert_eq!(row(&h, PROPS).text(), "Properties");

    // The operations fold away; the program stays in view.
    click(&mut h, &format!("{FOLD}{OPS}"));
    assert!(!has(&h, "Operation pocket"));
    assert!(has(&h, "Program of top"));
    assert_eq!(row(&h, OPS).folded, Some(true));
    click(&mut h, &format!("{UNFOLD}{OPS}"));
    assert!(has(&h, "Operation pocket"));
    click(&mut h, &format!("{FOLD}{PROPS}"));
    assert!(!has(&h, "Stock of top"));
    assert_eq!(h.state().log().len(), n, "folding ran a command");
    // Every group label and its fold buttons are tree labels (they only select or fold).
    for l in [PROPS, OPS] {
        assert!(is_tree_label(l));
        assert!(is_tree_label(&format!("{FOLD}{l}")));
        assert!(is_tree_label(&format!("{UNFOLD}{l}")));
    }
    assert_eq!(properties_group("Clearance of top").as_deref(), Some(PROPS));
    assert_eq!(properties_group("Operation pocket"), None);
}

/// A group row selects like a node and runs nothing: the properties show the setup's
/// editor, the operations their name and count (M2f.4); either makes its setup the
/// active one, and Delete removes nothing.
#[test]
fn a_group_row_selects_and_shows_its_inspector() {
    let mut h = pocket();
    let n = h.state().log().len();
    click(&mut h, PROPS);
    assert_eq!(
        h.state().selection(),
        &Selection::Group("top".into(), SetupGroup::Properties)
    );
    assert_eq!(h.state().selected_node().as_deref(), Some(PROPS));
    assert_eq!(
        h.get_by_label(PROPS).accesskit_node().toggled(),
        Some(egui::accesskit::Toggled::True)
    );
    h.get_by_label("Inspector: Setup top");
    h.get_by_label("Close setup");
    // Selecting it does not unfold it: the chevron does.
    assert_eq!(row(&h, PROPS).folded, Some(true));
    click(&mut h, OPS);
    assert_eq!(
        h.state().selection(),
        &Selection::Group("top".into(), SetupGroup::Operations)
    );
    h.get_by_label("Inspector: Operations of setup top");
    // Its name and count, not a list of its rows (D62, M2f.4).
    h.get_by_label("1 operation");
    assert!(h.query_by_label("pocket · Pocket · out of date").is_none());
    assert_eq!(h.state().selected_setup(), Some("top"));
    let ran: Vec<&str> = h.state().log()[n..]
        .iter()
        .map(|r| r.id.as_str())
        .filter(|id| !crate::actions::READS.contains(id))
        .collect();
    assert!(ran.is_empty(), "{ran:?}");
    // Delete on a group removes nothing.
    h.state_mut().delete_selected();
    h.run();
    assert!(has(&h, "Operation pocket"));
    assert!(has(&h, "Setup top"));
}

/// A node selected while a fold hides it (as Locate, a pick in the 3D view or the bottom
/// panel selects it) unfolds the rows above it; the user's own fold of a selected node's
/// group stays.
#[test]
fn a_node_selected_inside_a_folded_group_unfolds_it() {
    let mut h = pocket();
    click(&mut h, MACHINE);
    click(&mut h, &format!("{FOLD}{OPS}"));
    h.state_mut().select(Selection::Op("pocket".into()));
    h.run();
    assert_eq!(row(&h, OPS).folded, Some(false));
    assert!(has(&h, "Operation pocket"));
    // A property: its group unfolds.
    h.state_mut()
        .select(Selection::SetupItem("top".into(), SetupItem::Origin));
    h.run();
    assert!(has(&h, "Origin of top"));
    // Inside a folded setup and a folded group: both unfold.
    click(&mut h, &format!("{FOLD}{PROPS}"));
    click(&mut h, &format!("{FOLD}Setup top"));
    h.state_mut()
        .select(Selection::SetupItem("top".into(), SetupItem::Clearance));
    h.run();
    assert_eq!(row(&h, "Setup top").folded, Some(false));
    assert!(has(&h, "Clearance of top"));
    // The program, inside the folded setup.
    click(&mut h, &format!("{FOLD}Setup top"));
    h.state_mut().select(Selection::Program("top".into()));
    h.run();
    assert!(has(&h, "Program of top"));
    // The selected operation's group folded by the user stays folded.
    click(&mut h, "Operation pocket");
    click(&mut h, &format!("{FOLD}{OPS}"));
    h.run();
    assert_eq!(row(&h, OPS).folded, Some(true));
    assert_eq!(h.state().selection(), &Selection::Op("pocket".into()));
    // A new operation's editor in the folded group: its row shows.
    click(&mut h, "Toolpaths");
    click(&mut h, "Add facing");
    assert!(has(&h, NEW_OPERATION));
    assert_eq!(row(&h, OPS).folded, Some(false));
}

/// A placeholder hidden by a folded group marks the group's row as the next step; with the
/// setup folded too, the setup's row.
#[test]
fn a_placeholder_inside_a_folded_group_marks_the_group() {
    let mut h = job_at(PocketStage::Setup);
    assert_eq!(next(&h), ["To do: add an operation to top"]);
    // Under the operations, before the program.
    let rows = labels(&h);
    let at = rows
        .iter()
        .position(|l| l == "To do: add an operation to top")
        .unwrap();
    assert_eq!(rows[at - 1], OPS);
    assert_eq!(rows[at + 1], "Program of top");
    assert_eq!(row(&h, OPS).text(), "Operations, 0 operations");
    click(&mut h, &format!("{FOLD}{OPS}"));
    assert!(!has(&h, "To do: add an operation to top"));
    assert_eq!(next(&h), [OPS]);
    let g = row(&h, OPS);
    assert_eq!(g.next.as_deref(), Some("Next: add an operation"));
    assert_eq!(g.text(), "Operations, 0 operations, Next: add an operation");
    assert_eq!(h.get_by_label(OPS).value(), Some(g.text()));
    click(&mut h, &format!("{FOLD}Setup top"));
    assert_eq!(next(&h), ["Setup top"]);
    click(&mut h, &format!("{UNFOLD}Setup top"));
    click(&mut h, &format!("{UNFOLD}{OPS}"));
    assert_eq!(next(&h), ["To do: add an operation to top"]);
}

/// What the keys do on the groups (pure: no drawing): Down and Up go across them, Right
/// unfolds a folded group and moves into an unfolded one, Left folds one and moves out of a
/// row in it to it.
#[test]
fn the_tree_keys_cross_the_groups() {
    use TreeKey::*;
    let mut h = pocket();
    let rows = h.state().tree_rows();
    let at = |rows: &[Row], l: &str| rows.iter().position(|r| r.label == l).unwrap();
    let (props, ops) = (at(&rows, PROPS), at(&rows, OPS));
    assert_eq!(tree_move(&rows, props, Down), TreeMove::Select(ops));
    assert_eq!(tree_move(&rows, ops, Up), TreeMove::Select(props));
    assert_eq!(
        tree_move(&rows, props, Right),
        TreeMove::Toggle(PROPS.into())
    );
    assert_eq!(
        tree_move(&rows, props, Left),
        TreeMove::Select(at(&rows, "Setup top"))
    );
    let pocket = at(&rows, "Operation pocket");
    assert_eq!(tree_move(&rows, ops, Right), TreeMove::Select(pocket));
    assert_eq!(tree_move(&rows, pocket, Left), TreeMove::Select(ops));
    assert_eq!(tree_move(&rows, ops, Left), TreeMove::Toggle(OPS.into()));
    // From the program up into the operations, and from a property down to the operations.
    let program = at(&rows, "Program of top");
    assert_eq!(tree_move(&rows, program, Up), TreeMove::Select(pocket));
    assert_eq!(
        tree_move(&rows, program, Left),
        TreeMove::Select(at(&rows, "Setup top"))
    );
    click(&mut h, &format!("{UNFOLD}{PROPS}"));
    let rows = h.state().tree_rows();
    let clearance = at(&rows, "Clearance of top");
    assert_eq!(
        tree_move(&rows, clearance, Down),
        TreeMove::Select(at(&rows, OPS))
    );
    assert_eq!(
        tree_move(&rows, clearance, Left),
        TreeMove::Select(at(&rows, PROPS))
    );
}

/// The keyboard walks the groups like any rows (M2b.24's one Tab stop and arrows): into the
/// properties, through them to the operations and the program, and back out; nothing runs.
#[test]
fn the_keyboard_walks_across_the_groups() {
    let mut h = pocket();
    click(&mut h, "Setup top");
    let mut n = 0;
    while focused_label(&h) != "Setup top" && n < 200 {
        h.key_press(Key::Tab);
        h.run();
        n += 1;
    }
    assert_eq!(focused_label(&h), "Setup top");
    let from = h.state().log().len();
    key(&mut h, Key::ArrowDown);
    assert_eq!(focused_label(&h), PROPS);
    assert_eq!(
        h.state().selection(),
        &Selection::Group("top".into(), SetupGroup::Properties)
    );
    // Right unfolds the properties, Right again moves into them.
    key(&mut h, Key::ArrowRight);
    assert!(has(&h, "Stock of top"));
    key(&mut h, Key::ArrowRight);
    assert_eq!(focused_label(&h), "Stock of top");
    for want in [
        "Origin of top",
        "Workholding of top",
        "Clearance of top",
        OPS,
        "Operation pocket",
        "Program of top",
    ] {
        key(&mut h, Key::ArrowDown);
        assert_eq!(focused_label(&h), want);
    }
    // Back: Left out of the program to the setup, then down into the properties, and Left
    // folds them.
    key(&mut h, Key::ArrowLeft);
    assert_eq!(focused_label(&h), "Setup top");
    key(&mut h, Key::ArrowDown);
    key(&mut h, Key::ArrowLeft);
    assert!(!has(&h, "Stock of top"));
    assert_eq!(focused_label(&h), PROPS);
    // Down across the folded properties to the operations, Enter opens their inspector.
    key(&mut h, Key::ArrowDown);
    assert_eq!(focused_label(&h), OPS);
    key(&mut h, Key::Enter);
    h.get_by_label("Inspector: Operations of setup top");
    assert!(
        h.state().log()[from..]
            .iter()
            .all(|r| crate::actions::READS.contains(&r.id.as_str())),
        "the keys ran a command"
    );
}
