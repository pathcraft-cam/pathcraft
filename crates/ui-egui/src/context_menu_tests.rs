//! M2f.5 (D62): a right click on a job tree row or in the 3D view opens its node's menu, a
//! secondary route: every entry is an action with a home button elsewhere, under that button's
//! name, running that button's commands.

use crate::Selection;
use crate::Shell;
use crate::harness::Harness;
use crate::harness::MemHost;
use crate::harness::Queryable;
use crate::harness::Script;
use crate::harness::TALL;
use crate::harness::harness_sized;
use crate::harness::shell_with;
use crate::job_tree;

const POCKET_DXF: &[u8] = include_bytes!("../../../corpus/07-pocket-rect/part.dxf");
const PART_PATH: &str = crate::abs!("/w/plate.dxf");

/// The corpus 07 pocket job built through the UI, not calculated.
fn pocket() -> Harness<'static, Shell> {
    let mut host = MemHost::default();
    host.files.insert(PART_PATH.to_owned(), POCKET_DXF.to_vec());
    let mut h = harness_sized(shell_with(host), TALL);
    crate::harness::build_pocket_job(&mut Script::new(&mut h), PART_PATH).unwrap();
    h
}

/// Opens the menu of the row labelled `row` with a right click.
fn open_menu(h: &mut Harness<'_, Shell>, row: &str) {
    h.get_by_label(row).click_secondary();
    h.run();
}

/// Clicks the open menu's entry `label`: of the widgets of that name, the widest (a row's bin
/// and eye carry the same name, drawn as small icons).
fn choose(h: &mut Harness<'_, Shell>, label: &str) {
    h.query_all_by_label(label)
        .max_by(|a, b| a.rect().width().total_cmp(&b.rect().width()))
        .unwrap_or_else(|| panic!("no menu entry {label}"))
        .click();
    h.run();
}

/// The commands run since the `n`th, without the reads of what changed.
fn ran_since(h: &Harness<'_, Shell>, n: usize) -> Vec<String> {
    h.state().log()[n..]
        .iter()
        .map(|r| r.id.clone())
        .filter(|id| !crate::actions::READS.contains(&id.as_str()))
        .collect()
}

/// Every node's menu holds only actions with a home button: a registry action of the table or
/// a host-local one, under its button's name.
#[test]
fn every_entry_is_an_action_with_a_home() {
    let h = pocket();
    let shell = h.state();
    let nodes = [
        Selection::None,
        Selection::Op("pocket".into()),
        Selection::Tool("flat6".into()),
        Selection::Part("plate".into()),
        Selection::Tools,
        Selection::Parts,
        Selection::Group("top".into(), crate::workspace::SetupGroup::Operations),
        Selection::Program("top".into()),
    ];
    for node in nodes {
        let entries = shell.menu_entries(&node);
        assert!(!entries.is_empty(), "{node:?} has no menu");
        for e in entries {
            let homed = crate::actions::classified(&e.label);
            assert!(homed, "{node:?}: {} has no home button", e.label);
        }
    }
    // No menu on the machine, a setup's properties or a placeholder.
    for node in [
        Selection::Machine,
        Selection::Group("top".into(), crate::workspace::SetupGroup::Properties),
        Selection::Todo(job_tree::Todo::Calculate("top".into())),
    ] {
        assert!(shell.menu_entries(&node).is_empty(), "{node:?}");
    }
}

/// An operation's menu: the bin, the eye, the In program switch and the run order run what
/// the tree's own controls run (the eye nothing, M2g.2); the view's Operations shown is offered once the toolpath is drawn.
#[test]
fn an_operations_menu_runs_the_trees_actions() {
    let mut h = pocket();
    let row = "Operation pocket";
    let labels: Vec<String> = h
        .state()
        .menu_entries(&Selection::Op("pocket".into()))
        .into_iter()
        .map(|e| e.label)
        .collect();
    assert_eq!(
        labels,
        [
            "Remove operation pocket",
            "Hide operation pocket",
            "Switch off operation pocket",
            job_tree::MOVE_UP,
            job_tree::MOVE_DOWN,
            crate::op_copy::DUPLICATE,
            crate::view3d::SHOW_ONLY_OP,
            crate::view3d::SHOW_ALL_OPS,
        ]
    );
    // The only operation: it moves nowhere, and no toolpath is drawn yet; it can be duplicated.
    let entries = h.state().menu_entries(&Selection::Op("pocket".into()));
    for e in &entries[3..] {
        let on = e.label == crate::op_copy::DUPLICATE;
        assert_eq!(e.disabled.is_none(), on, "{}", e.label);
    }

    open_menu(&mut h, row);
    let n = h.state().log().len();
    choose(&mut h, "Hide operation pocket");
    assert_eq!(ran_since(&h, n), [] as [&str; 0]);
    assert_eq!(h.state().view().ops_hidden(), ["pocket"]);
    open_menu(&mut h, row);
    choose(&mut h, "Show operation pocket");
    assert!(h.state().view().ops_hidden().is_empty());
    open_menu(&mut h, row);
    let n = h.state().log().len();
    choose(&mut h, "Switch off operation pocket");
    assert_eq!(ran_since(&h, n), ["op.update"]);
    assert_eq!(
        h.state().job().unwrap()["setups"][0]["operations"][0]["enabled"],
        false
    );
    open_menu(&mut h, row);
    choose(&mut h, "Switch on operation pocket");
    open_menu(&mut h, row);
    let n = h.state().log().len();
    choose(&mut h, "Remove operation pocket");
    assert_eq!(ran_since(&h, n), ["op.remove"]);
    assert!(h.state().tree_row(row).is_none());
}

/// The creators of the ribbon on the rows they create in, and the program bar's actions on a
/// program (M2g.10): each does what its button does.
#[test]
fn headings_and_programs_offer_the_ribbons_tools() {
    let mut h = pocket();
    // The Operations heading: the Toolpaths tab's Add buttons.
    open_menu(&mut h, "Operations of top");
    choose(&mut h, "Add drill");
    assert_eq!(h.state().selection(), &Selection::NewOp("drill".into()));
    Script::new(&mut h).click("Close new operation");
    // The Tools heading: Add tool opens the new tool's editor.
    open_menu(&mut h, job_tree::TOOLS);
    choose(&mut h, "Add tool");
    assert_eq!(h.state().selection(), &Selection::NewTool);
    Script::new(&mut h).click(crate::editors::CLOSE_NEW_TOOL);
    // The Job: Add setup.
    open_menu(&mut h, job_tree::JOB);
    choose(&mut h, "Add setup");
    assert_eq!(h.state().selection(), &Selection::NewSetup);
    Script::new(&mut h).click("Close new setup");
    // The program: the program bar's actions in its state, under their names. Calculate all
    // (one setup) before a calculation; then Simulate and Export G-code….
    let labels = |h: &Harness<'_, Shell>| -> Vec<String> {
        let entries = h.state().menu_entries(&Selection::Program("top".into()));
        entries.into_iter().map(|e| e.label).collect()
    };
    assert_eq!(
        labels(&h),
        [
            "Calculate all",
            crate::editors::SHOW_GCODE,
            crate::editors::SHOW_REPORT
        ]
    );
    open_menu(&mut h, "Program of top");
    let n = h.state().log().len();
    choose(&mut h, "Calculate all");
    assert!(ran_since(&h, n).contains(&"job.run".to_owned()));
    assert_eq!(
        labels(&h),
        [
            crate::view3d::SIMULATE,
            "Export G-code…",
            crate::editors::SHOW_GCODE,
            crate::editors::SHOW_REPORT
        ]
    );
    open_menu(&mut h, "Program of top");
    let n = h.state().log().len();
    choose(&mut h, crate::view3d::SIMULATE);
    assert_eq!(ran_since(&h, n), ["sim.stock"]);
    assert!(h.state().view().playback().is_some());
}

/// A right click in the 3D view's empty space selects the Job, as a click does, and opens its
/// menu.
#[test]
fn a_right_click_in_the_view_selects_and_opens_the_menu() {
    let mut h = pocket();
    Script::new(&mut h).click("Calculate all");
    let corner = crate::harness::empty_view_pos(h.state()).unwrap();
    h.hover_at(corner);
    h.run();
    for pressed in [true, false] {
        h.event(egui::Event::PointerButton {
            pos: corner,
            button: egui::PointerButton::Secondary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
        h.run();
    }
    assert_eq!(h.state().selection(), &Selection::None);
    choose(&mut h, "Add setup");
    assert_eq!(h.state().selection(), &Selection::NewSetup);
}

/// M2l.16: an operation's menu offers the Toolpaths tab's *Duplicate operation* and *Copy to
/// setup…*: the first adds the copy after it (one `op.add`); the second, offered once the job
/// has a second setup, opens the prompt. *Duplicate operation* is disabled with the reason while
/// no operation is selected.
#[test]
fn an_operations_menu_duplicates_and_copies_it() {
    use crate::op_copy::*;
    let mut h = pocket();
    let entries = h.state().menu_entries(&Selection::Op("pocket".into()));
    let of = |label: &str| entries.iter().find(|e| e.label == label).cloned().unwrap();
    assert_eq!(of(DUPLICATE).disabled, None);
    // One setup: no copy to another (M2c.10), in the menu or the ribbon.
    assert!(!entries.iter().any(|e| e.label == COPY_TO_SETUP));
    let n = h.state().log().len();
    open_menu(&mut h, "Operation pocket");
    choose(&mut h, DUPLICATE);
    assert_eq!(ran_since(&h, n), ["op.add"]);
    assert_eq!(h.state().selection(), &Selection::Op("pocket-copy".into()));
    let j = h.state().job().cloned().unwrap();
    assert_eq!(j["setups"][0]["operations"][1]["id"], "pocket-copy");
    // Nothing selected: the buttons say why.
    h.state_mut().ws.selection = Selection::None;
    h.run();
    let mut s = Script::new(&mut h);
    s.click("Toolpaths");
    assert_eq!(
        s.shell().op_copy_source(),
        Err("Select an operation in the job tree first".to_owned())
    );
    assert!(s.h.query_by_label(COPY_TO_SETUP).is_none());
    assert!(
        crate::harness::NodeT::accesskit_node(&s.h.get_by_label(DUPLICATE)).is_disabled(),
        "{DUPLICATE}"
    );
    // A second setup: the menu's Copy to setup… opens the prompt.
    s.click("Job");
    s.click("Add setup");
    crate::harness::fill_new_setup(&mut s, "second", [10, 10, 10]);
    s.click("Add the setup");
    drop(s);
    open_menu(&mut h, "Operation pocket");
    choose(&mut h, COPY_TO_SETUP);
    assert_eq!(h.state().ws.copy_op.as_deref(), Some("pocket"));
    let n = h.state().log().len();
    h.get_by_label(&format!("{COPY_INTO}second")).click();
    h.run();
    assert_eq!(ran_since(&h, n), ["op.add"]);
    let j = h.state().job().cloned().unwrap();
    assert_eq!(j["setups"][1]["operations"][0]["id"], "pocket-copy-2");
}
