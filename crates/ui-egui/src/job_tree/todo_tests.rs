//! The job tree, step 2 (M2b.18): placeholder rows for what the job still needs, in the order
//! of the work (the part first; a tool is no step, the owner on #140), the next one marked,
//! rows that only navigate, and a failed calculation shown on the operations whose lines hold
//! its blocking findings.

use super::*;
use crate::RibbonTab;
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
use crate::workspace::OpStatus;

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

/// The corpus 07 pocket job built through the UI up to `stage`.
fn job_at(stage: PocketStage) -> Harness<'static, Shell> {
    let mut h = harness_sized(shell_with(host()), TALL);
    build_pocket_job_to(&mut Script::new(&mut h), PART_PATH, stage).unwrap();
    h
}

fn new_job() -> Harness<'static, Shell> {
    let mut h = harness_sized(shell_with(host()), TALL);
    Script::new(&mut h).click("New job");
    h
}

fn click(h: &mut Harness<'_, Shell>, label: &str) {
    Script::new(h).click(label);
}

fn labels(h: &Harness<'_, Shell>) -> Vec<String> {
    h.state().tree_rows().into_iter().map(|r| r.label).collect()
}

fn todos(h: &Harness<'_, Shell>) -> Vec<String> {
    h.state().todos().iter().map(|i| i.todo.label()).collect()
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

fn row(h: &Harness<'_, Shell>, label: &str) -> Row {
    h.state()
        .tree_row(label)
        .unwrap_or_else(|| panic!("no row {label}: {:?}", labels(h)))
}

/// What the shell ran since `n`, other than reading the job and the view back.
fn ran_since(h: &Harness<'_, Shell>, n: usize) -> Vec<String> {
    h.state()
        .log()
        .get(n..)
        .unwrap_or_default()
        .iter()
        .map(|r| r.id.clone())
        .filter(|id| !crate::actions::READS.contains(&id.as_str()))
        .collect()
}

/// Every placeholder is in the tree where its thing will be, and the first is the next step,
/// marked on its row and nowhere else.
fn check_next(h: &Harness<'_, Shell>) {
    let items = h.state().todos();
    let rows = h.state().tree_rows();
    for i in &items {
        let r = row(h, &i.todo.label());
        assert!(r.is_todo() && is_tree_label(&r.label), "{}", r.label);
    }
    match items.first() {
        Some(first) => {
            assert_eq!(next(h), [first.todo.label()]);
            let r = row(h, &first.todo.label());
            assert_eq!(r.name, first.hint());
            assert_eq!(r.next.as_deref(), Some(first.hint().as_str()));
            assert!(r.name.starts_with("Next: "), "{}", r.name);
            // Its accessibility value says it too.
            assert_eq!(h.get_by_label(&r.label).value(), Some(r.text()));
        }
        None => assert!(next(h).is_empty(), "{:?}", next(h)),
    }
    // The others read as what to do, not as the next step.
    for r in rows.iter().filter(|r| r.is_todo() && r.next.is_none()) {
        assert!(!r.name.starts_with("Next"), "{}", r.name);
    }
}

/// The placeholders come and go as the job fills, in the order of the work: none without a
/// job; a new job, without tools, asks for a part (the next step) and a setup, and for no
/// tool; with its tool the same; then a setup, an operation, the calculation; a calculated job
/// has none.
#[test]
fn placeholders_come_and_go_as_the_job_fills() {
    let h = harness_sized(shell_with(host()), TALL);
    assert!(h.state().todos().is_empty() && h.state().tree_rows().is_empty());

    let h = new_job();
    assert!(
        h.state().job().unwrap()["tools"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        todos(&h),
        ["To do: import a part", "To do: choose the stock and origin"]
    );
    // Each in its place: the part under Parts, the setup where the setups go; nothing under
    // Tools (the user's library is no node of the tree, M2d.8).
    assert_eq!(
        labels(&h),
        [
            JOB,
            MACHINE,
            TOOLS,
            PARTS,
            "To do: import a part",
            "To do: choose the stock and origin",
        ]
    );
    let depths: Vec<u8> = h.state().tree_rows().iter().map(|r| r.depth).collect();
    assert_eq!(depths, [0, 0, 0, 0, 1, 0]);
    assert_eq!(
        row(&h, "To do: import a part").text(),
        "Next: import a part, STL, 3MF, STEP, DXF or SVG"
    );
    assert_eq!(
        row(&h, "To do: choose the stock and origin").text(),
        "Choose the stock and origin, the stock's size and material, and the coordinate origin"
    );
    check_next(&h);

    for (stage, want) in [
        (
            PocketStage::Job,
            &["To do: import a part", "To do: choose the stock and origin"][..],
        ),
        (
            PocketStage::Part,
            &["To do: choose the stock and origin"][..],
        ),
        (PocketStage::Setup, &["To do: add an operation to top"][..]),
        (PocketStage::Operation, &["To do: calculate top"][..]),
    ] {
        let h = job_at(stage);
        assert_eq!(todos(&h), want, "{stage:?}");
        check_next(&h);
        if stage == PocketStage::Setup {
            // Under the setup's operations, before its program.
            let rows = labels(&h);
            let at = rows
                .iter()
                .position(|l| l == "To do: add an operation to top")
                .unwrap();
            assert_eq!(rows[at + 1], "Program of top");
            // In the operations (M2c.6), a heading of the job while the setup is quiet
            // (M2c.10).
            assert_eq!(rows[at - 1], "Operations of top");
            assert_eq!(row(&h, &rows[at]).depth, 1);
        }
        if stage == PocketStage::Operation {
            // Under the program, which says why.
            let rows = labels(&h);
            assert_eq!(
                rows.last().map(String::as_str),
                Some("To do: calculate top")
            );
            let r = row(&h, "To do: calculate top");
            assert_eq!(r.depth, 1);
            assert_eq!(r.text(), "Next: calculate, generate, post and verify");
            let mut h = h;
            click(&mut h, "Calculate all");
            assert!(todos(&h).is_empty(), "{:?}", todos(&h));
            check_next(&h);
            // An edit puts the calculation back, out of date.
            click(&mut h, "Clearance of top");
            Script::new(&mut h).type_into("Safe Z (mm)", "30");
            click(&mut h, crate::editors::APPLY_PROPERTIES);
            assert_eq!(todos(&h), ["To do: calculate top"]);
            assert_eq!(
                row(&h, "To do: calculate top").text(),
                "Next: calculate, the job changed since"
            );
            check_next(&h);
        }
    }
}

/// A job whose machine the machine library lacks asks for one first; its node says so.
#[test]
fn a_machine_not_in_the_library_is_asked_for_first() {
    let mut h = new_job();
    h.state_mut().ws.machines.clear();
    h.run();
    assert_eq!(todos(&h)[0], "To do: choose the machine");
    let rows = labels(&h);
    assert_eq!(rows[..3], [JOB, MACHINE, "To do: choose the machine"]);
    assert_eq!(
        row(&h, MACHINE).status.map(|s| s.text),
        Some("not in the library".to_owned())
    );
    assert_eq!(
        row(&h, "To do: choose the machine").text(),
        "Next: choose the machine, generic-grbl-300x300 is not in the machine library"
    );
    check_next(&h);
    // It shows the machine's choice.
    click(&mut h, "To do: choose the machine");
    h.get_by_label("Inspector: Machine and controller");
    h.get_by_label("Machine");
}

/// Exactly one row is the next step: where a fold hides the placeholder, the folded node
/// carries the mark; where the new item's editor is open, the new item's row does.
#[test]
fn exactly_one_row_is_the_next_step() {
    // The ribbon's Add setup opens the new setup's editor: its row stands in the
    // placeholder's place, and is the next step.
    let mut h = job_at(PocketStage::Part);
    assert_eq!(next(&h), ["To do: choose the stock and origin"]);
    click(&mut h, "Job");
    click(&mut h, "Add setup");
    let rows = labels(&h);
    assert!(
        !rows.contains(&"To do: choose the stock and origin".to_owned()),
        "{rows:?}"
    );
    assert_eq!(rows.last().map(String::as_str), Some(NEW_SETUP));
    assert_eq!(next(&h), [NEW_SETUP]);
    click(&mut h, crate::editors::CLOSE_NEW_PROPERTIES);
    assert_eq!(next(&h), ["To do: choose the stock and origin"]);
    // A new tool's editor stands for nothing: a tool is no step.
    click(&mut h, "Add tool");
    assert_eq!(next(&h), ["To do: choose the stock and origin"]);

    // The new operation's row, under its setup.
    let mut h = job_at(PocketStage::Setup);
    click(&mut h, "Toolpaths");
    click(&mut h, "Add pocket");
    assert_eq!(next(&h), [NEW_OPERATION]);

    // A folded setup (one of two, M2c.10): its row carries its program's status and the
    // next step.
    let mut h = job_at(PocketStage::Operation);
    click(&mut h, "Job");
    click(&mut h, "Add setup");
    crate::harness::fill_new_setup(&mut Script::new(&mut h), "flip", [20, 20, 10]);
    click(&mut h, "Add the setup");
    click(&mut h, &format!("{FOLD}Setup top"));
    let r = row(&h, "Setup top");
    assert_eq!(next(&h), ["Setup top"]);
    assert_eq!(r.status.map(|s| s.text), Some("not calculated".to_owned()));
    assert_eq!(r.next.as_deref(), Some("Next: calculate"));
}

/// A placeholder only navigates: it selects where its step is done (an editor in the
/// inspector, the ribbon tab for it) and runs no command; it is one selectable row of the
/// tree, as the keyboard walks it. Once its step is done the node in its place is selected.
#[test]
fn a_placeholder_only_navigates() {
    let mut h = new_job();
    let n = h.state().log().len();
    click(&mut h, "To do: import a part");
    assert_eq!(h.state().ribbon_tab(), RibbonTab::Geometry);
    assert_eq!(h.state().selection(), &Selection::Todo(Todo::Part));
    h.get_by_label("Inspector: Parts of the job");
    h.get_by_label("Import part…");
    click(&mut h, "To do: choose the stock and origin");
    h.get_by_label("Inspector: Properties");
    // One selected row each time: the placeholder's.
    let sel = h.state().selection().clone();
    let selected: Vec<String> = h
        .state()
        .tree_rows()
        .into_iter()
        .filter(|r| r.node == sel)
        .map(|r| r.label)
        .collect();
    assert_eq!(selected, ["To do: choose the stock and origin"]);
    assert_eq!(
        h.get_by_label("To do: choose the stock and origin")
            .accesskit_node()
            .toggled(),
        Some(egui::accesskit::Toggled::True)
    );
    assert!(ran_since(&h, n).is_empty(), "{:?}", ran_since(&h, n));
    // The setup added from its editor is selected in its place.
    crate::harness::fill_new_setup(&mut Script::new(&mut h), "top", [80, 60, 15]);
    click(&mut h, crate::editors::ADD_PROPERTIES);
    // The quiet setup's node gives way to its properties (M2c.10).
    assert_eq!(
        h.state().selection(),
        &Selection::Group("top".into(), crate::workspace::SetupGroup::Properties)
    );

    let mut h = job_at(PocketStage::Setup);
    click(&mut h, "Job");
    let n = h.state().log().len();
    click(&mut h, "To do: add an operation to top");
    assert_eq!(h.state().ribbon_tab(), RibbonTab::Toolpaths);
    assert_eq!(h.state().selected_setup(), Some("top"));
    h.get_by_label("Inspector: Operations");
    h.get_by_label("Add pocket");
    assert!(ran_since(&h, n).is_empty(), "{:?}", ran_since(&h, n));

    let mut h = job_at(PocketStage::Operation);
    click(&mut h, "Job");
    let n = h.state().log().len();
    click(&mut h, "To do: calculate top");
    // The program bar calculates it (M2g.10): no ribbon tab is shown for it.
    assert_eq!(h.state().ribbon_tab(), RibbonTab::Job);
    h.get_by_label("Inspector: Program");
    // The program's inspector calculates nothing (D62, M2f.4): the program bar does.
    assert!(h.query_by_label("Calculate program").is_none());
    assert!(ran_since(&h, n).is_empty(), "{:?}", ran_since(&h, n));
    // Calculated, the program is selected in its place.
    click(&mut h, "Calculate all");
    assert_eq!(h.state().selection(), &Selection::Program("top".into()));
}

/// A failed calculation shows on the operation whose lines hold its blocking findings: a
/// profile cutting into a block that the pocket stays clear of fails, the pocket is not
/// verified, the program has the verdict and the strip counts them apart.
#[test]
fn a_failed_calculation_marks_the_failing_operation() {
    let mut h = job_at(PocketStage::Operation);
    {
        let mut s = Script::new(&mut h);
        s.choose("Geometry part", "plate");
        s.click("Apply operation");
        // A profile around the outside of the drawing (x 10 to 70 mm): its 6 mm cutter
        // reaches x 76 mm.
        s.click("Add profile");
        for (label, text) in [
            ("Operation name", "outline"),
            ("Spindle (rpm)", "18000"),
            ("Cut feed (mm/min)", "1000"),
            ("Plunge feed (mm/min)", "300"),
            ("Bottom (mm)", "-4"),
        ] {
            s.type_into(label, text);
        }
        s.choose("Side", "Outside");
        s.choose("Geometry part", "plate");
        s.click("Add the operation");
        // The finished part: the 100 mm block, moved to start at x 75 mm, where only the
        // profile reaches.
        s.click("Geometry");
        s.pick_file("Import part…", BLOCK_PATH);
        s.type_into("Position (mm) x", "75");
        s.click("Apply part");
        s.click("Properties of top");
        s.click("Advanced setup fields");
        s.choose("Verify against part", "block");
        s.click(crate::editors::APPLY_PROPERTIES);
        s.click("Calculate all");
    }
    let state = h.state();
    let failed = state.verdict("top");
    assert!(
        matches!(failed, Some(crate::findings::Verdict::Failed(n)) if n > 0),
        "{failed:?}"
    );
    assert!(
        matches!(state.op_status("outline"), Some(OpStatus::Failed(_))),
        "{:?}",
        state.op_status("outline")
    );
    assert!(
        matches!(state.op_status("pocket"), Some(OpStatus::NotVerified(_))),
        "{:?}",
        state.op_status("pocket")
    );
    // The row names its findings by kind, as the Verify tab groups them.
    let blocking = state.op_blocking("outline");
    assert!(!blocking.is_empty());
    let outline = row(&h, "Operation outline").status.unwrap();
    assert!(outline.text.starts_with("failed: "), "{}", outline.text);
    assert_eq!(outline.color, theme::color::ERROR);
    if let [(code, n)] = blocking.as_slice() {
        let title = crate::findings::kind_title(code).to_lowercase();
        assert_eq!(outline.text, format!("failed: {title} ({n})"));
    }
    let pocket = row(&h, "Operation pocket").status.unwrap();
    assert_eq!(pocket.text, "not verified");
    assert_eq!(pocket.color, theme::color::HINT);
    assert_eq!(
        row(&h, "Program of top").status.map(|s| s.text),
        failed.map(|v| v.words())
    );
    assert!(
        h.state()
            .job_status()
            .starts_with("Job status: 1 of 2 operations failed, 1 not verified"),
        "{}",
        h.state().job_status()
    );
    // Why the pocket is not verified, in its row's tooltip under the status (M2d.3; the
    // inspector shows no status, the owner's testing).
    h.get_by_label("Operation pocket").hover();
    h.run();
    h.get_by_label_contains(&format!(
        "Status: not verified\n{}",
        crate::job_tree::OP_NOT_VERIFIED
    ));
    click(&mut h, "Operation pocket");
    assert!(h.query_by_label_contains("Status: ").is_none());
    // The program bar still points to the findings (M2g.10).
    let bar = h.state().program_bar().unwrap();
    assert!(
        bar.state
            .starts_with(crate::program_bar::VERIFICATION_FAILED),
        "{bar:?}"
    );
    assert_eq!(bar.link, Some(crate::BottomTab::Verify));
}

/// The marking reads the findings' operations: a failure that names no operation stays on
/// every operation, one that names some marks only those.
#[test]
fn a_failure_naming_no_operation_stays_on_all() {
    use crate::findings::Finding;
    use crate::findings::Level;
    let mut h = job_at(PocketStage::Operation);
    click(&mut h, "Calculate all");
    let finding = |op: Option<&str>| Finding {
        level: Level::Block,
        code: "gouge".into(),
        message: "the cutter reaches into the part".into(),
        oracle: true,
        op: op.map(str::to_owned),
        point: None,
        gcode: None,
        file: None,
        place: None,
    };
    let fail = |h: &mut Harness<'_, Shell>, f: Finding| {
        let calc = h.state_mut().ws.calcs.get_mut("top").unwrap();
        calc.outcome = Err((
            pathcraft_engine::commands::run::VERIFICATION_FAILED.into(),
            "verification failed".into(),
        ));
        calc.report.findings = vec![f];
    };
    // Of the whole program: on the pocket, as before.
    fail(&mut h, finding(None));
    assert!(matches!(
        h.state().op_status("pocket"),
        Some(OpStatus::Failed(_))
    ));
    assert_eq!(
        row(&h, "Operation pocket").status.map(|s| s.text),
        Some("failed: verification_failed".to_owned())
    );
    // Of another operation: the pocket is not the failure.
    fail(&mut h, finding(Some("other")));
    assert!(matches!(
        h.state().op_status("pocket"),
        Some(OpStatus::NotVerified(_))
    ));
    // Of the pocket: by its kind.
    fail(&mut h, finding(Some("pocket")));
    assert_eq!(
        row(&h, "Operation pocket").status.map(|s| s.text),
        Some("failed: gouge into the part (1)".to_owned())
    );
}

/// A job without tools lacks nothing but its work (the owner on #140): its next step is the
/// part; with the part, a setup and an operation whose tool comes from the tool library, the
/// next step is the calculation, and no placeholder ever asked for a tool.
#[test]
fn a_job_without_tools_starts_with_the_part() {
    let mut h = new_job();
    assert_eq!(next(&h), ["To do: import a part"]);
    assert_eq!(
        row(&h, "To do: import a part").text(),
        "Next: import a part, STL, 3MF, STEP, DXF or SVG"
    );
    check_next(&h);
    let mut seen = Vec::new();
    {
        let mut s = Script::new(&mut h);
        s.click("Geometry");
        s.pick_file("Import part…", PART_PATH);
        seen.extend(todos(s.h));
        s.click("Job");
        s.click("Add setup");
        crate::harness::fill_new_setup(&mut s, "top", [80, 60, 15]);
        s.click(crate::editors::ADD_PROPERTIES);
        seen.extend(todos(s.h));
        s.click("Toolpaths");
        s.click("Add pocket");
        s.choose("Tool", "flat3 (from your tool library, demo)");
        for (label, text) in [
            ("Operation name", "pocket"),
            ("Spindle (rpm)", "18000"),
            ("Cut feed (mm/min)", "600"),
            ("Plunge feed (mm/min)", "200"),
            ("Bottom (mm)", "-2"),
        ] {
            s.type_into(label, text);
        }
        s.click("Add the operation");
    }
    assert_eq!(
        h.state().job().unwrap()["tools"][0]["id"],
        "flat3",
        "{:?}",
        h.state().problem_lines()
    );
    assert_eq!(todos(&h), ["To do: calculate top"]);
    assert_eq!(next(&h), ["To do: calculate top"]);
    check_next(&h);
    assert!(seen.iter().all(|t| !t.contains("tool")), "{seen:?}");
}

/// A placeholder shows where its step is done in the inspector, so a collapsed inspector opens
/// (as for a new item's editor, M2b.9).
#[test]
fn a_placeholder_opens_a_collapsed_inspector() {
    use crate::panels::Pane;
    let mut h = job_at(PocketStage::Setup);
    click(&mut h, "Job");
    click(&mut h, crate::panels::COLLAPSE_INSPECTOR);
    assert!(h.state().is_collapsed(Pane::Inspector));
    click(&mut h, "To do: add an operation to top");
    assert!(!h.state().is_collapsed(Pane::Inspector));
    h.get_by_label("Inspector: Operations");
}

/// The calculate step points to the one button that calculates (M2g.10: the program bar's
/// *Calculate all*), never to a button that is gone.
#[test]
fn the_calculate_step_names_a_button_that_exists() {
    let h = job_at(PocketStage::Operation);
    let items = h.state().todos();
    let calc = items
        .iter()
        .find(|i| i.todo.label() == "To do: calculate top")
        .unwrap();
    assert!(calc.place.starts_with("Calculate all"), "{}", calc.place);
    assert!(!calc.place.contains("Calculate program"), "{}", calc.place);
    assert!(calc.place.contains("program bar"), "{}", calc.place);
    assert_eq!(
        crate::actions::home("Calculate all"),
        Some(crate::actions::Area::ProgramBar)
    );
}
