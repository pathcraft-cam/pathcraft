//! One setup stays quiet (M2c.10, the owner's review 2, point 2): a job of one setup looks like
//! a job without the setup concept. Its properties, operations and program are headings of the
//! job, nothing but the Job tab's *Add setup* and *Remove setup* says "setup", and a new job's
//! first setup is chosen as the job's stock and origin. A second setup brings the setup level
//! back (M2c.6), and removing it returns the quiet view; the run order is dragged and moved by
//! the keys in both.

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
use serde_json::json;

const POCKET_DXF: &[u8] = include_bytes!("../../../../corpus/07-pocket-rect/part.dxf");
const PART_PATH: &str = "/w/plate.dxf";
const PROPS: &str = "Properties of top";
const OPS: &str = "Operations of top";
const PROGRAM: &str = "Program of top";

/// The labels a quiet job may show with "setup" in them: the Job tab's Setups group, where a
/// second setup is added (and the one is removed), and the editor's collapsed section of its
/// rare fields, whose visible text is "Advanced".
const ALLOWED: &[&str] = &[
    "Setups",
    "Add setup",
    "Remove setup",
    "Advanced setup fields",
];

/// The corpus 07 pocket job built through the UI up to `stage`.
fn job_at(stage: PocketStage) -> Harness<'static, Shell> {
    let mut host = MemHost::default();
    host.files.insert(PART_PATH.to_owned(), POCKET_DXF.to_vec());
    let mut h = harness_sized(shell_with(host), TALL);
    build_pocket_job_to(&mut Script::new(&mut h), PART_PATH, stage).unwrap();
    h
}

/// The pocket job with two facing passes after the pocket: one setup, quiet.
fn three_ops() -> Harness<'static, Shell> {
    let mut h = job_at(PocketStage::Operation);
    let mut s = Script::new(&mut h);
    for id in ["a", "b"] {
        s.click("Toolpaths");
        s.click("Add facing");
        for (label, text) in [
            ("Operation name", id),
            ("Spindle (rpm)", "18000"),
            ("Cut feed (mm/min)", "1200"),
            ("Plunge feed (mm/min)", "300"),
        ] {
            s.type_into(label, text);
        }
        s.click("Add the operation");
    }
    drop(s);
    assert_eq!(order(&h), ["pocket", "a", "b"]);
    h
}

/// A second setup `flip` added to the job (a 20 × 20 × 10 mm box).
fn add_second(h: &mut Harness<'_, Shell>) {
    let mut s = Script::new(h);
    s.click("Job");
    s.click("Add setup");
    crate::harness::fill_new_setup(&mut s, "flip", [20, 20, 10]);
    s.click("Add the setup");
}

fn click(h: &mut Harness<'_, Shell>, label: &str) {
    Script::new(h).click(label);
}

fn labels(h: &Harness<'_, Shell>) -> Vec<String> {
    h.state().tree_rows().into_iter().map(|r| r.label).collect()
}

fn headings(h: &Harness<'_, Shell>) -> Vec<String> {
    let rows = h.state().tree_rows();
    rows.into_iter()
        .filter(|r| r.heading)
        .map(|r| r.label)
        .collect()
}

fn row(h: &Harness<'_, Shell>, label: &str) -> Row {
    h.state()
        .tree_row(label)
        .unwrap_or_else(|| panic!("no row {label}: {:?}", labels(h)))
}

/// The operations of the first setup, in run order.
fn order(h: &Harness<'_, Shell>) -> Vec<String> {
    h.state().job().unwrap()["setups"][0]["operations"]
        .as_array()
        .unwrap()
        .iter()
        .map(|o| o["id"].as_str().unwrap().to_owned())
        .collect()
}

/// The commands run since `from`, without the reads.
fn ran(h: &Harness<'_, Shell>, from: usize) -> Vec<(String, serde_json::Value)> {
    h.state().log()[from..]
        .iter()
        .filter(|r| !crate::actions::READS.contains(&r.id.as_str()))
        .map(|r| (r.id.clone(), r.params.clone()))
        .collect()
}

fn moved(op: &str, index: usize) -> Vec<(String, serde_json::Value)> {
    vec![("op.move".to_owned(), json!({ "id": op, "index": index }))]
}

fn says_setup(text: &str) -> bool {
    text.to_lowercase().contains("setup")
}

/// Every text of the job tree's rows (name, value, status, tooltip, next step) and every
/// accessibility label, value and description on screen that says "setup", but those of
/// [`ALLOWED`].
fn setup_words(h: &Harness<'_, Shell>) -> Vec<String> {
    use crate::harness::egui_kittest::kittest::by;
    let mut out = Vec::new();
    for r in h.state().tree_rows() {
        let status = r.status.as_ref().map(|s| s.text.clone());
        for t in [
            Some(r.label.clone()),
            Some(r.text()),
            r.tooltip.clone(),
            status,
        ]
        .into_iter()
        .flatten()
        {
            if says_setup(&t) {
                out.push(format!("row {}: {t}", r.label));
            }
        }
    }
    for n in h.query_all(by().predicate(|_| true)) {
        let n = n.accesskit_node();
        for t in [n.label(), n.value(), n.description()]
            .into_iter()
            .flatten()
        {
            // The Setups group's buttons say in their tooltips, which are their descriptions
            // (M2d.3), what a setup is and what removing one does.
            let setups_group = ["Add setup", "Remove setup"]
                .iter()
                .any(|b| crate::ribbon::what(b) == Some(t.as_str()));
            if says_setup(&t) && !ALLOWED.contains(&t.as_str()) && !setups_group {
                out.push(t);
            }
        }
    }
    out
}

/// A job of one setup has no setup level: its properties, its operations and its program are
/// headings of the job beside the machine, the tools and the parts, their rows one level up,
/// and no row has the setup's own node.
#[test]
fn one_setup_shows_no_setup_level() {
    let mut h = job_at(PocketStage::Operation);
    assert!(h.state().quiet_setup());
    assert_eq!(headings(&h), [MACHINE, TOOLS, PARTS, PROPS, OPS, PROGRAM]);
    assert!(!labels(&h).iter().any(|l| l.starts_with("Setup ")));
    for (label, depth) in [(PROPS, 0), (OPS, 0), ("Operation pocket", 1), (PROGRAM, 0)] {
        assert_eq!(row(&h, label).depth, depth, "{label}");
    }
    // The properties still start folded, showing the stock; unfolded, their four items.
    assert_eq!(row(&h, PROPS).folded, Some(true));
    click(&mut h, &format!("{UNFOLD}{PROPS}"));
    for item in [
        "Stock of top",
        "Origin of top",
        "Workholding of top",
        "Clearance of top",
    ] {
        assert_eq!(row(&h, item).depth, 1, "{item}");
    }
    // The setup is still in the job: only its display is quiet, its tool axis untouched.
    let job = h.state().job().unwrap().clone();
    assert_eq!(job["setups"].as_array().map(Vec::len), Some(1));
    assert_eq!(job["setups"][0]["id"], "top");
}

/// Nothing a quiet job shows says "setup": not the tree's rows, not the inspector of each of
/// its nodes, the job's overview, the 3D view's empty state, the bottom panel or the status
/// bar, before and after a calculation and an export; only the Job tab's Setups group does,
/// where a second setup is added.
#[test]
fn one_setup_says_setup_nowhere_but_add_setup() {
    let mut h = job_at(PocketStage::Operation);
    assert_eq!(setup_words(&h), Vec::<String>::new());
    click(&mut h, &format!("{UNFOLD}{PROPS}"));
    for node in [
        MACHINE,
        PROPS,
        "Stock of top",
        "Clearance of top",
        OPS,
        "Operation pocket",
        PROGRAM,
        "To do: calculate top",
    ] {
        click(&mut h, node);
        assert_eq!(setup_words(&h), Vec::<String>::new(), "{node}");
    }
    // The quiet setup's editor asks no name, says what it edits, and has no Delete.
    click(&mut h, PROPS);
    assert!(h.query_by_label("Setup name").is_none());
    h.get_by_label(crate::editors::APPLY_PROPERTIES);
    assert!(h.query_by_label("Delete setup").is_none());
    // The overview (nothing selected): the stock and the program, not the setups.
    click(&mut h, SPACE);
    h.get_by_label_contains("Stock: Aluminium");
    h.get_by_label("Program: not calculated");
    assert_eq!(setup_words(&h), Vec::<String>::new());
    // Calculated and exported: the Verify tab, the G-code tab, the status bar and the toast.
    click(&mut h, "Calculate all");
    for tab in ["Verify", "G-code"] {
        click(&mut h, tab);
        assert_eq!(setup_words(&h), Vec::<String>::new(), "{tab}");
    }
    click(&mut h, "Simulation");
    h.get_by_label("Program verified");
    assert_eq!(setup_words(&h), Vec::<String>::new());
    // The Job tab's Setups group is where a second setup comes from.
    click(&mut h, "Job");
    h.get_by_label("Add setup");
    assert_eq!(setup_words(&h), Vec::<String>::new());
}

/// A new job has its setup from the start: the job's stock and origin, the next step after its
/// part, chosen in an editor that says "properties", asks no name and names the setup `top`.
/// The job stays quiet, and its one setup is in the job as the format has it.
#[test]
fn a_new_job_chooses_its_stock_and_origin_as_its_setup() {
    let mut h = job_at(PocketStage::Part);
    assert_eq!(setup_words(&h), Vec::<String>::new());
    let todo = Todo::Setup.label();
    assert_eq!(todo, "To do: choose the stock and origin");
    assert_eq!(
        row(&h, &todo).next.as_deref(),
        Some("Next: choose the stock and origin")
    );
    click(&mut h, &todo);
    assert_eq!(setup_words(&h), Vec::<String>::new());
    assert!(h.query_by_label("Setup name").is_none());
    let mut s = Script::new(&mut h);
    crate::harness::fill_new_setup(&mut s, "ignored", [80, 60, 15]);
    s.click(crate::editors::ADD_PROPERTIES);
    drop(s);
    assert_eq!(h.state().selected_setup(), Some("top"));
    // Not the setup's hidden node: its properties, whose row shows.
    assert_eq!(
        h.state().selection(),
        &Selection::Group("top".into(), SetupGroup::Properties)
    );
    assert!(h.state().quiet_setup());
    assert_eq!(headings(&h), [MACHINE, TOOLS, PARTS, PROPS, OPS, PROGRAM]);
    assert_eq!(setup_words(&h), Vec::<String>::new());
    // One job.edit, its undo step in the job's words.
    assert_eq!(h.state().job().unwrap()["setups"][0]["id"], "top");
    assert_eq!(
        h.state().history_next().0.as_deref(),
        Some("add the properties")
    );
}

/// *Add setup* with one setup opens a new setup's editor beside the setup level: while it is
/// open the tree shows both setups' levels; added, each setup is a heading with its groups
/// under it, the editors and inspectors name their setup, and the export's file name has the
/// setup's name. Cancelled, the job is quiet again.
#[test]
fn a_second_setup_brings_the_setup_level() {
    let mut h = job_at(PocketStage::Operation);
    click(&mut h, "Job");
    click(&mut h, "Add setup");
    assert!(!h.state().quiet_setup());
    assert_eq!(
        headings(&h),
        [MACHINE, TOOLS, PARTS, "Setup top", NEW_SETUP]
    );
    // The second asks its name.
    h.get_by_label("Setup name");
    h.get_by_label("Add the setup");
    click(&mut h, "Cancel new setup");
    assert!(h.state().quiet_setup());
    assert_eq!(headings(&h), [MACHINE, TOOLS, PARTS, PROPS, OPS, PROGRAM]);

    add_second(&mut h);
    assert!(!h.state().quiet_setup());
    assert_eq!(
        headings(&h),
        [MACHINE, TOOLS, PARTS, "Setup top", "Setup flip"]
    );
    for (label, depth) in [(PROPS, 1), (OPS, 1), ("Operation pocket", 2), (PROGRAM, 1)] {
        assert_eq!(row(&h, label).depth, depth, "{label}");
    }
    click(&mut h, PROPS);
    h.get_by_label("Setup name");
    h.get_by_label("Apply setup");
    h.get_by_label("Delete setup");
    click(&mut h, OPS);
    h.get_by_label_contains("Operations of setup top");
}

/// Removing the second setup returns the quiet view; a selected setup node that the quiet view
/// hides gives way to its properties (the same editor), and nothing selected points at a row
/// that is gone.
#[test]
fn removing_the_second_setup_returns_quiet() {
    let mut h = job_at(PocketStage::Operation);
    add_second(&mut h);
    // Removed with the Job tab's Remove setup (the active setup, flip).
    click(&mut h, "Setup flip");
    click(&mut h, "Job");
    click(&mut h, "Remove setup");
    assert!(h.state().quiet_setup());
    assert_eq!(headings(&h), [MACHINE, TOOLS, PARTS, PROPS, OPS, PROGRAM]);
    assert_eq!(setup_words(&h), Vec::<String>::new());
    let shown = |h: &Harness<'_, Shell>| match h.state().selection() {
        Selection::None => true,
        s => h.state().tree_rows().iter().any(|r| r.node == *s),
    };
    assert!(shown(&h));

    // Undone, both again; the first setup's own node selected, then the second taken back:
    // the selection moves to the properties of top, whose row shows, with the same editor.
    Script::new(&mut h).key("Undo", Modifiers::COMMAND, Key::Z);
    assert!(!h.state().quiet_setup());
    click(&mut h, "Setup top");
    h.get_by_label("Apply setup");
    Script::new(&mut h).key("Undo", Modifiers::COMMAND, Key::Z);
    assert!(h.state().quiet_setup());
    assert_eq!(
        h.state().selection(),
        &Selection::Group("top".into(), SetupGroup::Properties)
    );
    assert!(shown(&h));
    h.get_by_label(crate::editors::APPLY_PROPERTIES);
    // The undo's note names the step taken back, the second setup's addition, in its words.
    let words: Vec<String> = setup_words(&h)
        .into_iter()
        .filter(|t| t != "Undid: add setup flip")
        .collect();
    assert_eq!(words, Vec::<String>::new());
    // Selected from elsewhere (the setup's node, as an older selection or an agent might),
    // the properties are selected in its place.
    h.state_mut().select(Selection::Setup("top".into()));
    assert_eq!(
        h.state().selection(),
        &Selection::Group("top".into(), SetupGroup::Properties)
    );
}

/// The run order works the same in the quiet view as in the setup level (M2c.7, whose tests
/// run with two setups): a row dragged among the operations runs one `op.move`, *Alt+Up* and
/// *Alt+Down* move the selected one, and the arrow keys walk the rows, Left going up to the
/// operations' heading.
#[test]
fn the_run_order_and_the_keys_work_in_the_quiet_view() {
    let mut h = three_ops();
    assert!(h.state().quiet_setup());
    // Dragged: b before the pocket.
    let to = Script::new(&mut h).tree_drop_point("Operation pocket", false);
    let from = h.state().log().len();
    Script::new(&mut h).drag(DRAG_OP, "Operation b", to);
    assert_eq!(ran(&h, from), moved("b", 0));
    assert_eq!(order(&h), ["b", "pocket", "a"]);
    Script::new(&mut h).key("Undo", Modifiers::COMMAND, Key::Z);
    assert_eq!(order(&h), ["pocket", "a", "b"]);
    // Dropped onto the program's heading: nothing.
    let to = Script::new(&mut h).tree_drop_point(PROGRAM, true);
    let from = h.state().log().len();
    Script::new(&mut h).drag(DRAG_OP, "Operation a", to);
    assert_eq!(ran(&h, from), []);
    // The keys.
    click(&mut h, "Operation a");
    let from = h.state().log().len();
    Script::new(&mut h).key(MOVE_DOWN, Modifiers::ALT, Key::ArrowDown);
    assert_eq!(ran(&h, from), moved("a", 2));
    assert_eq!(order(&h), ["pocket", "b", "a"]);
    // Walking the rows: up from an operation to the one before it, Left to the heading.
    click(&mut h, "Operation a");
    h.state_mut().ws.tree_take_focus = true;
    h.run();
    Script::new(&mut h).key("Up", Modifiers::NONE, Key::ArrowUp);
    assert_eq!(h.state().selection(), &Selection::Op("b".into()));
    Script::new(&mut h).key("Left", Modifiers::NONE, Key::ArrowLeft);
    assert_eq!(
        h.state().selection(),
        &Selection::Group("top".into(), SetupGroup::Operations)
    );
    // The same with two setups: the drag and the keys, the setup level back.
    add_second(&mut h);
    click(&mut h, "Operation b");
    let from = h.state().log().len();
    Script::new(&mut h).key(MOVE_DOWN, Modifiers::ALT, Key::ArrowDown);
    assert_eq!(ran(&h, from), moved("b", 2));
    let to = Script::new(&mut h).tree_drop_point("Operation pocket", false);
    let from = h.state().log().len();
    Script::new(&mut h).drag(DRAG_OP, "Operation a", to);
    assert_eq!(ran(&h, from), moved("a", 0));
    assert_eq!(order(&h), ["a", "pocket", "b"]);
}

/// The export's file name names the setup only once there are two: the job's name alone with
/// one, the job's and the setup's with two.
#[test]
fn the_export_file_name_has_the_setup_only_with_two() {
    let mut h = job_at(PocketStage::Operation);
    click(&mut h, "Calculate all");
    assert_eq!(
        h.state().export_file_name().as_deref(),
        Some("07-pocket-rect.nc")
    );
    add_second(&mut h);
    click(&mut h, "Operation pocket");
    assert_eq!(
        h.state().export_file_name().as_deref(),
        Some("07-pocket-rect-top.nc")
    );
}
