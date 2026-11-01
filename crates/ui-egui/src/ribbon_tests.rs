//! M2b.2: the ribbon in labelled groups. Each tab shows its groups by name, in order, their
//! names in one line; the tab's entry point is its leftmost button and a large one; every
//! button of the ribbon says in its tooltip what it does and which commands it runs (or that it
//! runs none), from the same table the action test checks (`crate::actions`).

use crate::BottomTab;
use crate::LeftTab;
use crate::RibbonTab;
use crate::Shell;
use crate::actions;
use crate::harness::Harness;
use crate::harness::MemHost;
use crate::harness::NodeT;
use crate::harness::Queryable;
use crate::harness::SIZE;
use crate::harness::Script;
use crate::harness::TALL;
use crate::harness::harness;
use crate::harness::harness_sized;
use crate::harness::shell;
use crate::harness::shell_with;
use crate::ribbon::KINDS_3D;
use crate::ribbon::OP_KINDS;
use crate::ribbon::entry_point;
use crate::ribbon::groups;
use crate::ribbon::runs;
use crate::ribbon::what;
use crate::theme;
use egui::Rect;
use egui::accesskit::Role;
use egui::pos2;

const POCKET_DXF: &[u8] = include_bytes!("../../../corpus/07-pocket-rect/part.dxf");
const PART_PATH: &str = "/w/plate.dxf";

/// The pocket job of corpus 07 built through the UI and calculated, in a window of the usual
/// size.
fn calculated() -> Harness<'static, Shell> {
    let mut host = MemHost::default();
    host.files.insert(PART_PATH.to_owned(), POCKET_DXF.to_vec());
    let mut h = harness_sized(shell_with(host), TALL);
    let mut s = Script::new(&mut h);
    crate::harness::build_pocket_job(&mut s, PART_PATH).unwrap();
    s.click("Calculate all");
    h.set_size(egui::Vec2::from(SIZE));
    h.run();
    assert!(
        h.state().problem_lines().is_empty(),
        "{:?}",
        h.state().problem_lines()
    );
    h
}

/// The ribbon's band: under the row of tabs, above the panels.
fn band(h: &Harness<'_, Shell>) -> Rect {
    let tabs = h.get_by_role_and_label(Role::Button, "Job").rect();
    let panels = h.get_by_role_and_label(Role::Button, "Setup").rect();
    Rect::from_min_max(pos2(0.0, tabs.bottom()), pos2(f32::INFINITY, panels.top()))
}

/// The buttons in the ribbon's band, left to right: label, rectangle; with `strip`, also those
/// of the strip beside the tabs.
fn buttons(h: &Harness<'_, Shell>, strip: bool) -> Vec<(String, Rect)> {
    let mut band = band(h);
    if strip {
        band.min.y = h.get_by_role_and_label(Role::Button, "Job").rect().top();
    }
    let tabs: Vec<&str> = RibbonTab::ALL.iter().map(|t| t.label()).collect();
    let mut b: Vec<(String, Rect)> = h
        .query_all_by_role(Role::Button)
        .filter(|n| band.contains_rect(n.rect()))
        .filter(|n| {
            !n.accesskit_node()
                .label()
                .is_some_and(|l| tabs.contains(&l.as_str()))
        })
        .filter_map(|n| n.accesskit_node().label().map(|l| (l, n.rect())))
        .collect();
    b.sort_by(|a, b| a.1.left().total_cmp(&b.1.left()));
    b
}

fn open_tab(h: &mut Harness<'_, Shell>, tab: RibbonTab) {
    h.get_by_role_and_label(Role::Button, tab.label()).click();
    h.run();
    assert_eq!(h.state().ribbon_tab(), tab);
}

/// Every tab, without a job and with a calculated one: its groups' names in order and in one
/// line, the entry point leftmost and large, every other button inside the band.
fn check_groups(h: &mut Harness<'_, Shell>) {
    for tab in RibbonTab::ALL {
        open_tab(h, tab);
        let band = band(h);
        let names = groups(tab);
        let rects: Vec<Rect> = names
            .iter()
            .map(|name| {
                let found: Vec<Rect> = h
                    .query_all_by_label(name)
                    .filter(|n| n.accesskit_node().role() == Role::Label)
                    .map(|n| n.rect())
                    .filter(|r| band.contains_rect(*r))
                    .collect();
                assert_eq!(found.len(), 1, "{tab:?}: the group {name}: {found:?}");
                found[0]
            })
            .collect();
        for w in rects.windows(2) {
            assert!(
                w[0].center().x < w[1].center().x,
                "{tab:?}: {names:?} {rects:?}"
            );
            assert!(
                (w[0].top() - w[1].top()).abs() < 0.5,
                "{tab:?}: the names are not in one line: {names:?} {rects:?}"
            );
        }
        let b = buttons(h, false);
        let (first, rect) = b
            .first()
            .unwrap_or_else(|| panic!("{tab:?} has no buttons"));
        assert_eq!(first, entry_point(tab), "{tab:?}: {b:?}");
        assert!(
            rect.height() >= theme::size::RIBBON - 0.5,
            "{tab:?}: {first} is not large: {rect:?}"
        );
        // The buttons sit above the groups' names.
        for (label, r) in &b {
            assert!(r.bottom() <= rects[0].top() + 0.5, "{tab:?}: {label} {r:?}");
        }
    }
}

#[test]
fn each_tab_shows_its_groups_with_its_entry_point_first() {
    let mut h = harness(shell());
    check_groups(&mut h);
    let mut h = calculated();
    check_groups(&mut h);
    // Add 3D is there exactly when the job format has 3D operation kinds.
    let three_d = OP_KINDS.iter().any(|(k, _)| KINDS_3D.contains(k));
    assert_eq!(groups(RibbonTab::Toolpaths).contains(&"Add 3D"), three_d);
}

/// Every ribbon button, on every tab, without a job and with a calculated one: it says what it
/// does, and its commands are those of the action table (or it is listed as running none).
fn check_help(h: &mut Harness<'_, Shell>, seen: &mut std::collections::BTreeSet<String>) {
    for tab in RibbonTab::ALL {
        open_tab(h, tab);
        for (label, _) in buttons(h, true) {
            assert!(what(&label).is_some(), "{label} does not say what it does");
            let opener = actions::OPENERS.iter().any(|(o, _)| *o == label);
            let local = actions::LOCAL.contains(&label.as_str());
            let runs = runs(&label);
            match actions::action(&label) {
                Some(a) => assert!(
                    runs.contains(&a.commands.join(", then ")),
                    "{label}: {runs}"
                ),
                None if opener => assert!(runs.starts_with("Runs "), "{label}: {runs}"),
                None => {
                    assert!(local, "{label} is in no list of crate::actions");
                    assert_eq!(runs, "Runs no command");
                }
            }
            seen.insert(label);
        }
    }
}

#[test]
fn every_ribbon_button_says_what_it_does_and_which_commands_it_runs() {
    let mut seen = std::collections::BTreeSet::new();
    check_help(&mut harness(shell()), &mut seen);
    check_help(&mut calculated(), &mut seen);
    // The ribbon's buttons, all of them seen: the strip and every group.
    for label in [
        "Calculate all",
        "New job",
        "Open…",
        "Open",
        "Open recent",
        "Save",
        "Save as",
        "Save as…",
        "Undo",
        "Redo",
        "Add setup",
        "Remove setup",
        "Edit tools",
        "Import part…",
        "Import part",
        "Show parts",
        "Add facing",
        "Add profile",
        "Add pocket",
        "Add drill",
        "Move up",
        "Move down",
        "Remove operation",
        "Calculate setup",
        "Play back",
        "Show verify report",
        "Export G-code…",
        "Export G-code",
    ] {
        assert!(seen.contains(label), "{label}: {seen:?}");
    }
}

/// The tooltip names the action, says what it does and which command it runs; a disabled
/// button's also says why it is disabled.
#[test]
fn the_tooltip_names_the_action_its_command_and_why_it_is_disabled() {
    let mut h = harness(shell());
    h.get_by_label("New job").hover();
    h.run();
    h.get_by_label("Runs job.new");
    h.get_by_label_contains("Starts an empty job");

    h.get_by_label("Save").hover();
    h.run();
    h.get_by_label("Runs job.save");
    h.get_by_label("Open a job first");
}

/// The buttons that run no command show a panel's tab; Play back is the 3D view's Simulate.
#[test]
fn the_ribbon_shows_parts_the_report_and_plays_back() {
    let mut h = calculated();
    open_tab(&mut h, RibbonTab::Geometry);
    h.get_by_role_and_label(Role::Button, "Setup").click();
    h.run();
    let before = h.state().log().len();
    h.get_by_label("Show parts").click();
    h.run();
    assert_eq!(h.state().left_tab(), LeftTab::GeometryOps);

    open_tab(&mut h, RibbonTab::Simulation);
    h.get_by_role_and_label(Role::Button, "G-code").click();
    h.run();
    h.get_by_label("Show verify report").click();
    h.run();
    assert_eq!(h.state().bottom_tab(), BottomTab::Verify);
    assert_eq!(h.state().log().len(), before, "a button ran a command");
    h.get_by_label("Setup top verified");

    assert!(h.state().view().playback().is_none());
    h.get_by_label("Play back").click();
    h.run();
    let ran: Vec<&str> = h.state().log()[before..]
        .iter()
        .map(|r| r.id.as_str())
        .collect();
    assert_eq!(ran.first(), Some(&"sim.stock"), "{ran:?}");
    assert!(h.state().view().playback().is_some());
}

/// In the narrowest window the app allows (800 px), a group that does not fit starts the next
/// row whole: every group's name stays inside the window, and the Job tab needs two rows.
#[test]
fn groups_that_do_not_fit_start_the_next_row() {
    let mut h = harness_sized(shell(), [800.0, 500.0]);
    for tab in RibbonTab::ALL {
        open_tab(&mut h, tab);
        let panels = h.get_by_role_and_label(Role::Button, "Setup").rect();
        let mut tops = Vec::new();
        for name in groups(tab) {
            let r = h
                .query_all_by_label(name)
                .filter(|n| n.accesskit_node().role() == Role::Label)
                .map(|n| n.rect())
                .find(|r| r.bottom() <= panels.top())
                .unwrap_or_else(|| panic!("{tab:?}: no group {name}"));
            assert!(r.right() <= 800.0, "{tab:?}: {name} runs off at {r:?}");
            tops.push(r.top());
        }
        if tab == RibbonTab::Job {
            tops.dedup_by(|a, b| (*a - *b).abs() < 0.5);
            assert!(tops.len() >= 2, "{tops:?}");
        }
    }
}

/// Before a calculation there is nothing to play back, and Play back says so.
#[test]
fn play_back_waits_for_a_calculation() {
    let mut h = harness(shell());
    open_tab(&mut h, RibbonTab::Simulation);
    let node = h.get_by_label("Play back");
    assert!(node.accesskit_node().is_disabled());
    node.hover();
    h.run();
    h.get_by_label("Calculate the setup first");
}
