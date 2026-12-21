//! M2g.10: the program bar, as the owner approved it in M2g.9 (#351). One row at the foot of
//! the 3D view's column, between the canvas and the bottom panel, for the selected setup's
//! program: its state on the left, and on the right only the actions that state allows, under
//! the registry actions' names, the next step in the accent. The controls it replaces are gone:
//! the ribbon's strip and Export tab, the Toolpaths tab's Calculate group, *Simulate* in the 3D
//! view's row, the status bar's export slot.

use crate::BottomTab;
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
use crate::program_bar::CALCULATE_ALL;
use crate::program_bar::CALCULATE_SETUP;
use crate::program_bar::EXPORT;
use crate::view3d::SIMULATE;

const POCKET_DXF: &[u8] = include_bytes!("../../../corpus/07-pocket-rect/part.dxf");
const PART_PATH: &str = crate::abs!("/w/plate.dxf");

/// A shell with the pocket's drawing and a file dialog, in a tall window.
fn ui() -> Harness<'static, Shell> {
    let mut host = MemHost::default();
    host.files.insert(PART_PATH.to_owned(), POCKET_DXF.to_vec());
    let dialog = Box::new(crate::harness::FakeDialog::default());
    harness_sized(shell_with(host).with_dialog(dialog), TALL)
}

/// The bar's actions: label, and whether it is enabled.
fn actions(h: &Harness<'_, Shell>) -> Vec<(&'static str, bool)> {
    let bar = h.state().program_bar().unwrap();
    bar.actions
        .iter()
        .map(|(l, why)| (*l, why.is_ok()))
        .collect()
}

/// The bar's buttons as drawn, left to right, each inside the bar.
fn drawn(h: &Harness<'_, Shell>) -> Vec<String> {
    let bar = h.state().regions().program_bar;
    let mut b: Vec<(String, f32)> = h
        .query_all_by_role(egui::accesskit::Role::Button)
        .filter(|n| bar.contains_rect(n.rect()))
        .filter_map(|n| Some((n.accesskit_node().label()?, n.rect().left())))
        .filter(|(l, _)| crate::actions::home(l).is_some())
        .collect();
    b.sort_by(|a, b| a.1.total_cmp(&b.1));
    b.into_iter().map(|(l, _)| l).collect()
}

/// The commands the last step ran.
fn ran(s: &Script<'_, '_>) -> Vec<String> {
    let step = s.steps.last().map(|st| st.log.clone()).unwrap_or_default();
    s.shell().log()[step].iter().map(|r| r.id.clone()).collect()
}

/// The state table of the proposal, through the UI: no operation, not calculated, verified,
/// to verify; each state with its words and only its actions, the next step in the accent.
#[test]
fn the_bar_shows_the_state_and_only_the_actions_it_allows() {
    let mut h = ui();
    // No job, no setup: no bar.
    assert!(h.state().program_bar().is_none());
    let mut s = Script::new(&mut h);
    build_pocket_job_to(&mut s, PART_PATH, PocketStage::Setup).unwrap();
    let bar = s.shell().program_bar().unwrap();
    assert_eq!(bar.title, "Program");
    assert_eq!(bar.state, "Not calculated: no operation yet");
    assert_eq!(bar.link, None);
    assert_eq!(actions(s.h), [(CALCULATE_ALL, false)]);
    s.h.get_by_label(CALCULATE_ALL).hover();
    s.h.run();
    s.h.get_by_label("Add an operation first (Toolpaths tab)");

    let mut h = ui();
    let mut s = Script::new(&mut h);
    build_pocket_job_to(&mut s, PART_PATH, PocketStage::Operation).unwrap();
    s.h.get_by_label("Not calculated: 1 operation");
    assert_eq!(actions(s.h), [(CALCULATE_ALL, true)]);
    assert_eq!(drawn(s.h), [CALCULATE_ALL]);
    assert_eq!(crate::ribbon::drawn_primaries(&s.h.ctx), [CALCULATE_ALL]);

    s.click(CALCULATE_ALL);
    assert_eq!(ran(&s), ["job.run", "view.scene"]);
    let bar = s.shell().program_bar().unwrap();
    assert_eq!(bar.state, "Verified: passed");
    assert_eq!(bar.link, Some(BottomTab::Verify));
    assert_eq!(bar.color, crate::theme::color::OK);
    assert_eq!(actions(s.h), [(SIMULATE, true), (EXPORT, true)]);
    assert_eq!(drawn(s.h), [SIMULATE, EXPORT]);
    assert_eq!(crate::ribbon::drawn_primaries(&s.h.ctx), [EXPORT]);

    // The verdict is a link to the Verify tab and runs no command.
    s.click("Messages");
    s.click("Verified: passed");
    assert!(ran(&s).is_empty());
    assert_eq!(s.shell().bottom_tab(), BottomTab::Verify);

    // A feed changes no plan (M2g.3): to verify, in its own words; Calculate in the accent,
    // and Export, which asks to recalculate first (D61).
    s.click("Operation pocket");
    s.type_into("Cut feed (mm/min)", "900");
    s.click("Apply operation");
    s.h.get_by_label("To verify: post and verify it again");
    assert_eq!(actions(s.h), [(CALCULATE_ALL, true), (EXPORT, true)]);
    assert_eq!(crate::ribbon::drawn_primaries(&s.h.ctx), [CALCULATE_ALL]);

    // A step-down changes the plan: out of date, naming the operation.
    s.type_into("Step down (mm)", "1");
    s.click("Apply operation");
    s.h.get_by_label("Out of date: pocket changed since the calculation");
    assert_eq!(actions(s.h), [(CALCULATE_ALL, true), (EXPORT, true)]);

    // Simulate opens the 3D view's playback; the bar stays, with the playback bar above it.
    s.click(CALCULATE_ALL);
    s.click(SIMULATE);
    assert_eq!(ran(&s).first().map(String::as_str), Some("sim.stock"));
    assert!(s.shell().view().playback().is_some());
    assert_eq!(drawn(s.h), [SIMULATE, EXPORT]);
    let close = s.h.get_by_label("Close playback").rect();
    assert!(close.bottom() <= s.shell().regions().program_bar.top() + 0.5);
}

/// With two setups the bar is the selected setup's program, named, with *Calculate setup* and
/// *Calculate all* beside it (one name per action, M2b.19).
#[test]
fn with_two_setups_the_bar_names_the_program_and_calculates_one_or_all() {
    let mut h = ui();
    let mut s = Script::new(&mut h);
    build_pocket_job_to(&mut s, PART_PATH, PocketStage::Operation).unwrap();
    s.click("Job");
    s.click("Add setup");
    crate::harness::fill_new_setup(&mut s, "flip", [80, 60, 15]);
    s.click("Add the setup");
    s.click("Setup flip");
    let bar = s.shell().program_bar().unwrap();
    assert_eq!(bar.title, "Program of setup flip");
    assert_eq!(bar.state, "Not calculated: no operation yet");
    assert_eq!(
        actions(s.h),
        [(CALCULATE_ALL, true), (CALCULATE_SETUP, false)]
    );
    // Another setup is out of date: Calculate all in the accent.
    assert_eq!(crate::ribbon::drawn_primaries(&s.h.ctx), [CALCULATE_ALL]);

    s.click("Setup top");
    s.h.get_by_label("Program of setup top");
    assert_eq!(
        actions(s.h),
        [(CALCULATE_ALL, true), (CALCULATE_SETUP, true)]
    );
    assert_eq!(crate::ribbon::drawn_primaries(&s.h.ctx), [CALCULATE_SETUP]);
    s.click(CALCULATE_SETUP);
    assert_eq!(ran(&s), ["job.run", "view.scene"]);
    let run = s
        .shell()
        .log()
        .iter()
        .rev()
        .find(|r| r.id == "job.run")
        .unwrap();
    assert_eq!(run.params["setup"], "top");
    assert_eq!(
        actions(s.h),
        [(CALCULATE_ALL, true), (SIMULATE, true), (EXPORT, true)]
    );
}

/// Where the bar is: at the foot of the 3D view's column, its full width, between the canvas
/// and the bottom panel, one fixed row; the 3D view keeps its least size (the layout tests check
/// that after every step).
#[test]
fn the_bar_sits_between_the_canvas_and_the_bottom_panel() {
    let mut h = ui();
    let mut s = Script::new(&mut h);
    build_pocket_job_to(&mut s, PART_PATH, PocketStage::Operation).unwrap();
    let r = s.shell().regions();
    let canvas = s.shell().view().canvas().unwrap();
    let bar = r.program_bar;
    assert!(
        (bar.height() - crate::program_bar::HEIGHT).abs() < 0.5,
        "{bar:?}"
    );
    assert!(
        (bar.left() - r.view.left()).abs() < 0.5,
        "{bar:?} {:?}",
        r.view
    );
    assert!(
        (bar.right() - r.view.right()).abs() < 0.5,
        "{bar:?} {:?}",
        r.view
    );
    assert!(canvas.bottom() <= bar.top() + 0.5, "{canvas:?} {bar:?}");
    assert!(
        bar.bottom() <= r.bottom.top() + 0.5,
        "{bar:?} {:?}",
        r.bottom
    );
    assert!(r.left.right() <= bar.left() + 0.5 && bar.right() <= r.inspector.left() + 0.5);
}

/// The controls the bar replaces are gone (M2g.9's proposal): the ribbon's strip and Export
/// tab, the Toolpaths tab's Calculate group, *Simulate* in the 3D view's row, the status bar's
/// export slot, and the empty state's strip over a scene for a program not calculated. Each
/// action has one button, in the bar.
#[test]
fn the_replaced_controls_are_gone() {
    let mut h = ui();
    let mut s = Script::new(&mut h);
    build_pocket_job_to(&mut s, PART_PATH, PocketStage::Operation).unwrap();
    let tabs: Vec<&str> = RibbonTab::ALL.iter().map(|t| t.label()).collect();
    assert_eq!(tabs, ["Job", "Geometry", "Toolpaths"]);
    assert!(s.h.query_by_label("Calculate the toolpath").is_none());
    assert!(s.h.query_by_label("Calculate the program").is_none());
    s.click(CALCULATE_ALL);
    for tab in RibbonTab::ALL {
        s.click(tab.label());
        let bar = s.shell().regions().program_bar;
        for label in [CALCULATE_ALL, CALCULATE_SETUP, SIMULATE, EXPORT] {
            assert!(
                s.h.query_all_by_label(label)
                    .all(|n| bar.contains_rect(n.rect())),
                "{label} outside the bar on {tab:?}"
            );
        }
        assert_eq!(s.h.query_all_by_label(SIMULATE).count(), 1);
        assert_eq!(s.h.query_all_by_label(EXPORT).count(), 1);
    }
    // The status bar holds the job's status, not the export state.
    let export = s.shell().status_items()[6].clone();
    assert!(export.starts_with("Export: "), "{export}");
    assert!(s.h.query_by_label(&export).is_none(), "{export}");
}

/// Space plays back only while the bar offers *Simulate* (no action only on a secondary
/// route): before a calculation it opens nothing.
#[test]
fn space_simulates_only_while_the_bar_offers_it() {
    let mut h = ui();
    let mut s = Script::new(&mut h);
    build_pocket_job_to(&mut s, PART_PATH, PocketStage::Operation).unwrap();
    assert!(!s.shell().simulate_offered());
    s.h.key_press(egui::Key::Space);
    s.h.run();
    assert!(s.shell().view().playback().is_none());
    s.click(CALCULATE_ALL);
    assert!(s.shell().simulate_offered());
    s.click(crate::job_tree::JOB);
    s.h.key_press(egui::Key::Space);
    s.h.run();
    assert!(s.shell().view().playback().is_some());
}
