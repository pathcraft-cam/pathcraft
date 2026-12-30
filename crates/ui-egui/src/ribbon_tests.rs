//! M2b.2: the ribbon in labelled groups. Each tab shows its groups by name, in order, their
//! names in one line; the tab's entry point is its leftmost button and a large one; every
//! button of the ribbon says in its tooltip what it does and which commands it runs (or that it
//! runs none), from the same table the action test checks (`crate::actions`). M2b.8: the
//! ribbon keeps one height, its groups in one row; below 1100 px its buttons show icons alone.
//! M2b.19: the ribbon is slim: dialog buttons, one name per action, one button in the accent
//! per state, tooltips in plain words first, and no "Verify a file" until the app has it.
//! M2c.9: it holds buttons only, no field, drop-down or checkbox; the machine of a new job is
//! changed on the Machine node, a part's units in its inspector, and no path is typed.
//! M2d.3: no notes under or beside its buttons (what they said is in the tooltips), and no
//! button that only selects a node of the job tree. M2g.10: no strip, no Export tab and no
//! Calculate group; the program's actions are the program bar's (`program_bar_tests.rs`).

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
const PART_PATH: &str = crate::abs!("/w/plate.dxf");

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

/// The number of setups of the open job.
fn setups(h: &Harness<'_, Shell>) -> usize {
    h.state()
        .job()
        .and_then(|j| j["setups"].as_array())
        .map_or(0, Vec::len)
}

/// The ribbon's band: under the row of tabs, above the panels.
fn band(h: &Harness<'_, Shell>) -> Rect {
    let tabs = h.get_by_role_and_label(Role::Button, "Job").rect();
    let panels = h.get_by_label("Job tree").rect();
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
    // The run order is the job tree's (M2c.7): no Order group, no buttons for it, with an
    // operation selected too. Calculating is the program bar's (M2g.10): no Calculate group.
    assert!(!groups(RibbonTab::Toolpaths).contains(&"Order"));
    assert!(!groups(RibbonTab::Toolpaths).contains(&"Calculate"));
    Script::new(&mut h).click("Operation pocket");
    open_tab(&mut h, RibbonTab::Toolpaths);
    for label in ["Order", "Move up", "Move down", "Remove operation"] {
        assert!(h.query_by_label(label).is_none(), "{label}");
    }
    // The tabs are Job, Geometry and Toolpaths: exporting is the program bar's (M2g.10), and
    // verifying a file from elsewhere a CLI command until the app has it (M2b.19).
    let tabs: Vec<&str> = RibbonTab::ALL.iter().map(|t| t.label()).collect();
    assert_eq!(tabs, ["Job", "Geometry", "Toolpaths"]);
    assert!(h.query_by_label("Verify a file").is_none());
    assert!(h.query_by_label_contains("pathcraft-cli verify").is_none());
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
    // The ribbon's buttons, all of them seen: every group.
    for label in [
        "New job",
        "Open…",
        "Open recent",
        "Save",
        "Save as…",
        "Undo",
        "Redo",
        "Add setup",
        "Add tool",
        crate::tool_library::OPEN,
        "Import part…",
        "Add facing",
        "Add profile",
        "Add pocket",
        "Add drill",
    ] {
        assert!(seen.contains(label), "{label}: {seen:?}");
    }
    // The program's actions are the program bar's (M2g.10).
    for label in crate::program_bar::ACTIONS {
        assert!(!seen.contains(label), "{label}: {seen:?}");
    }
    // Only opening a tab of the bottom panel is no tool (D62, M2f.1): the Program node links
    // to its Verify tab, the ribbon does not.
    assert!(!seen.contains(crate::editors::SHOW_REPORT), "{seen:?}");
}

/// The tooltip names the action, says what it does in plain words first and the command it
/// runs last (M2b.19, review R5; D60 keeps it); a disabled button's also says why it is
/// disabled. The start screen's buttons have the same tooltips.
#[test]
fn the_tooltip_names_the_action_its_command_and_why_it_is_disabled() {
    let mut h = harness(shell());
    // Top to bottom: the words, then the command.
    let order = |h: &Harness<'_, Shell>, words: &str, command: &str| {
        let w = h.get_by_label_contains(words).rect();
        let c = h.get_by_label(command).rect();
        assert!(w.bottom() <= c.top() + 0.5, "{words} {w:?} {command} {c:?}");
    };
    h.get_by_label("New job").hover();
    h.run();
    order(
        &h,
        "Starts an empty job for the first machine of the library (or the preferences'",
        "Runs job.new",
    );
    // With a machine library: the machine a new job is for, after the words and before the
    // command (M2d.3: a note beside the button before).
    let mut lib = harness_sized(shell_with(MemHost::default()), TALL);
    let first = lib.state().ws.new_machine.clone();
    assert!(!first.is_empty());
    lib.get_by_label("New job").hover();
    lib.run();
    order(
        &lib,
        &format!("{}{first}", crate::ribbon::NEW_JOB_FOR),
        "Runs job.new",
    );

    h.get_by_label("Save").hover();
    h.run();
    h.get_by_label("Open a job first");
    order(&h, "Saves the job to its file", "Runs job.save");
    order(&h, "Open a job first", "Runs job.save");

    h.get_by_label("Start a new job").hover();
    h.run();
    order(
        &h,
        "Starts an empty job for the first machine of the library (or the preferences'",
        "Runs job.new",
    );
}

/// The ribbon's button labelled `label`: in the ribbon's region, where the same name may also
/// be on a panel (one action, one name: Simulate).
fn in_ribbon<'a>(
    h: &'a Harness<'_, Shell>,
    label: &'a str,
) -> crate::harness::egui_kittest::Node<'a> {
    let ribbon = h.state().regions().ribbon;
    h.query_all_by_label(label)
        .find(|n| ribbon.contains_rect(n.rect()))
        .unwrap_or_else(|| panic!("no {label} in the ribbon"))
}

/// The buttons that run no command open a window (the tool library's, the preferences'): none
/// only selects a node of the job tree (M2d.3) or only opens a tab of the bottom panel (D62,
/// M2f.1); Simulate is the program bar's, under its name (M2g.10).
#[test]
fn the_ribbon_opens_the_library_and_plays_back() {
    let mut h = calculated();
    let before = h.state().log().len();
    let selected = h.state().selection().clone();
    // The tool library opens in its window (M2d.8), the job tree as it was.
    open_tab(&mut h, RibbonTab::Job);
    assert!(h.query_by_label("Library tool flat6.35").is_none());
    h.get_by_label(crate::tool_library::OPEN).click();
    h.run();
    assert!(h.state().library_window_open());
    assert_eq!(h.state().selection(), &selected);
    h.get_by_label("Library tool flat6.35");
    h.get_by_label(crate::tool_library::CLOSE).click();
    h.run();
    assert!(!h.state().library_window_open());

    assert_eq!(h.state().log().len(), before, "a button ran a command");
    // Simulate is the program bar's alone (D62, M2g.10): no ribbon tab plays back.
    assert!(
        h.query_all_by_label(crate::view3d::SIMULATE).all(|n| h
            .state()
            .regions()
            .program_bar
            .contains_rect(n.rect()))
    );
    assert!(h.state().view().playback().is_none());
    h.get_by_label(crate::view3d::SIMULATE).click();
    h.run();
    let ran: Vec<&str> = h.state().log()[before..]
        .iter()
        .map(|r| r.id.as_str())
        .collect();
    assert_eq!(ran.first(), Some(&"sim.stock"), "{ran:?}");
    assert!(h.state().view().playback().is_some());
}

/// The pocket job of corpus 07 calculated, in a window of `size`.
fn calculated_at(size: [f32; 2]) -> Harness<'static, Shell> {
    let mut h = calculated();
    h.set_size(egui::Vec2::from(size));
    h.run();
    h
}

/// M2b.8: the ribbon is one height on every tab, without a job and with a calculated one, in
/// every window from the least the app allows (800 × 600) up; the groups of every tab stand in
/// one row inside the window, never wrapped. Below 1100 px the buttons show their icons alone
/// (a button with an icon is narrower than any with its text), and the tooltip names the
/// action; from 1100 px on they show their texts where the tab's groups fit with them, which
/// every tab's do (the Job tab's since its fields went, M2c.9).
#[test]
fn the_ribbon_keeps_its_height_and_shows_icons_alone_below_1100_px() {
    // The window, and the tabs whose buttons show their texts in it.
    // Whether the buttons show their texts: none below 1100 px, every tab's from 1250 px. The
    // Job tab, with its Preferences group (M2c.4), may need either in between (it fits without
    // a job, not with a calculated one). The Toolpaths tab's Add buttons show the kind alone
    // under their icons, so that its fourteen fit from 1100 px (M2l.2).
    let texts_at = |size: [f32; 2], tab: RibbonTab| match size[0] {
        w if w < theme::size::RIBBON_COMPACT => Some(false),
        w if w < 1250.0 && tab == RibbonTab::Job => None,
        _ => Some(true),
    };
    for size in [
        [800.0, 600.0],
        [1099.0, 700.0],
        [1100.0, 700.0],
        [1250.0, 700.0],
        [1280.0, 800.0],
        [1920.0, 1080.0],
    ] {
        for mut h in [harness_sized(shell(), size), calculated_at(size)] {
            let job = h.state().job().is_some();
            for tab in RibbonTab::ALL {
                open_tab(&mut h, tab);
                let at = format!("{size:?}, {tab:?}, job {job}");
                let ribbon = h.state().regions().ribbon;
                assert!(
                    (ribbon.height() - theme::size::RIBBON_PANEL).abs() < 0.5,
                    "{at}: {ribbon:?}"
                );
                let names: Vec<Rect> = groups(tab)
                    .iter()
                    .map(|name| {
                        h.query_all_by_label(name)
                            .filter(|n| n.accesskit_node().role() == Role::Label)
                            .map(|n| n.rect())
                            .find(|r| ribbon.contains_rect(*r))
                            .unwrap_or_else(|| panic!("{at}: no group {name}"))
                    })
                    .collect();
                for r in &names {
                    assert!(r.right() <= size[0], "{at}: a group runs off at {r:?}");
                    assert!((r.top() - names[0].top()).abs() < 0.5, "{at}: {names:?}");
                }
                let texts = texts_at(size, tab);
                for (label, rect) in buttons(&h, true) {
                    if crate::ribbon::action_icon(&label).is_none() {
                        continue;
                    }
                    let Some(texts) = texts else { continue };
                    if texts {
                        assert!(
                            rect.width() > 50.0,
                            "{at}: {label} hides its text: {rect:?}"
                        );
                    } else {
                        assert!(
                            rect.width() < 50.0,
                            "{at}: {label} shows its text: {rect:?}"
                        );
                    }
                }
            }
        }
    }
    // An icon alone names its action in its tooltip.
    let mut h = harness_sized(shell(), [800.0, 600.0]);
    open_tab(&mut h, RibbonTab::Job);
    h.get_by_role_and_label(Role::Button, "Undo").hover();
    h.run();
    assert_eq!(
        h.query_all_by_label("Undo").count(),
        2,
        "the button and its tooltip"
    );
    h.get_by_label_contains("Takes back the last edit");
    h.get_by_label("Nothing to undo");
}

/// The job's status is the status bar's (D62, M2f.1), one line cut with the whole text in its
/// tooltip, never in the ribbon; the ribbon keeps its place whatever the export wrote.
#[test]
fn the_job_status_is_in_the_status_bar_not_the_ribbon() {
    let mut h = calculated();
    let regions = h.state().regions();
    let status = h.state().job_status();
    let node = h.get_by_label(&status);
    assert!(
        regions.status_bar.contains_rect(node.rect()),
        "{:?} {:?}",
        node.rect(),
        regions.status_bar
    );
    assert!(!regions.ribbon.intersects(node.rect()), "{:?}", node.rect());
    let wrote = "Wrote the program: /a/very/long/path/to/the/workshop/share/for/the/small/router/\
                 in/the/back/room/07-pocket-rect.nc (T1, 169 lines)";
    h.state_mut().panel.last_export = Some(Ok(wrote.to_owned()));
    h.run();
    assert!(
        h.query_all_by_label(wrote)
            .all(|n| !regions.ribbon.intersects(n.rect())),
        "the export's result is not the ribbon's"
    );
    assert_eq!(
        h.state().regions().ribbon,
        regions.ribbon,
        "the ribbon kept its place"
    );
}

/// M2b.19 (review R4): one button in the accent per state, the state's next step, on the tab
/// it is on (the program bar's on every tab, M2g.10), none on the others: New job while no job
/// is open, Import part… while the job has no part, Calculate all while something is out of
/// date, Export G-code… once the program is verified. A disabled button is never the accent.
#[test]
fn one_primary_button_per_state() {
    // Every tab of `h`: the buttons drawn in the accent, `primary` on `on` (every tab: None).
    let check = |h: &mut Harness<'_, Shell>, primary: &str, on: Option<RibbonTab>| {
        for tab in RibbonTab::ALL {
            open_tab(h, tab);
            let drawn = crate::ribbon::drawn_primaries(&h.ctx);
            let want: Vec<&str> = if on.is_none_or(|t| t == tab) {
                vec![primary]
            } else {
                vec![]
            };
            assert_eq!(drawn, want, "{tab:?}");
            assert_eq!(h.state().primary(), Some(primary), "{tab:?}");
        }
    };
    // With a file dialog, so that the dialog buttons are enabled.
    let ui = |host: MemHost| {
        let dialog = Box::new(crate::harness::FakeDialog::default());
        harness_sized(shell_with(host).with_dialog(dialog), TALL)
    };
    let mut h = ui(MemHost::default());
    check(&mut h, "New job", Some(RibbonTab::Job));

    let mut s = Script::new(&mut h);
    s.click("Job");
    s.click("New job");
    check(&mut h, "Import part…", Some(RibbonTab::Geometry));

    let mut host = MemHost::default();
    host.files.insert(PART_PATH.to_owned(), POCKET_DXF.to_vec());
    let mut h = ui(host);
    let mut s = Script::new(&mut h);
    crate::harness::build_pocket_job(&mut s, PART_PATH).unwrap();
    check(&mut h, "Calculate all", None);

    let mut s = Script::new(&mut h);
    s.click("Calculate all");
    check(&mut h, "Export G-code…", None);

    // An edit makes the program out of date: Calculate all again.
    let mut s = Script::new(&mut h);
    s.click("Operation pocket");
    s.type_into("Cut feed (mm/min)", "900");
    s.click("Apply operation");
    check(&mut h, "Calculate all", None);

    // Without a machine library New job is disabled, and no button is in the accent.
    let mut h = harness(shell());
    assert_eq!(h.state().primary(), Some("New job"));
    assert!(h.get_by_label("New job").accesskit_node().is_disabled());
    for tab in RibbonTab::ALL {
        open_tab(&mut h, tab);
        assert!(crate::ribbon::drawn_primaries(&h.ctx).is_empty(), "{tab:?}");
    }
}

/// The roles of the widgets a user types into or chooses in, which the ribbon has none of
/// (M2c.9).
const INPUTS: [Role; 7] = [
    Role::TextInput,
    Role::MultilineTextInput,
    Role::ComboBox,
    Role::CheckBox,
    Role::RadioButton,
    Role::Slider,
    Role::SpinButton,
];

/// The input widgets in the ribbon's region (its tabs and the selected tab's groups) on every tab, by role and label, in the state `h` is in.
fn ribbon_inputs(h: &mut Harness<'_, Shell>) -> Vec<String> {
    // Nothing selected: a long editor scrolled down in the inspector keeps the accessibility
    // nodes of its fields above the panel, over the ribbon's region.
    h.state_mut().ws.selection = crate::Selection::None;
    h.run();
    let mut found = Vec::new();
    for tab in RibbonTab::ALL {
        open_tab(h, tab);
        let ribbon = h.state().regions().ribbon;
        assert!(ribbon.height() > 0.0, "{tab:?}: no ribbon region");
        for role in INPUTS {
            for n in h.query_all_by_role(role) {
                if ribbon.intersects(n.rect()) {
                    let label = n.accesskit_node().label().unwrap_or_default();
                    found.push(format!("{tab:?}: {role:?} {label:?}"));
                }
            }
        }
    }
    open_tab(h, RibbonTab::Job);
    found
}

/// M2c.9 (owner review 2, point 12): the ribbon holds buttons only. On every tab and in every
/// state of the job (none open, a new one, with its part, its setup, its operation, calculated,
/// with two setups) it has no text field, drop-down, checkbox, radio button, slider or drag
/// value: a new job's machine is changed on the Machine node, a part's units in its inspector,
/// a job's name in its own inspector, and a file is chosen in the file dialog. The inspector's
/// fields are found by the same query, so the query sees inputs where there are some.
#[test]
fn the_ribbon_holds_buttons_only() {
    use crate::harness::PocketStage;
    let host = || {
        let mut host = MemHost::default();
        host.files.insert(PART_PATH.to_owned(), POCKET_DXF.to_vec());
        host
    };
    let mut h = harness_sized(shell_with(host()), TALL);
    assert_eq!(ribbon_inputs(&mut h), Vec::<String>::new(), "no job");
    Script::new(&mut h).click("New job");
    assert_eq!(ribbon_inputs(&mut h), Vec::<String>::new(), "a new job");
    // The job's name is a field of the inspector (nothing selected).
    let name = h.get_by_role_and_label(Role::TextInput, "Job name").rect();
    assert!(!h.state().regions().ribbon.intersects(name));
    for stage in [
        PocketStage::Job,
        PocketStage::Part,
        PocketStage::Setup,
        PocketStage::Operation,
    ] {
        let mut h = harness_sized(shell_with(host()), TALL);
        let mut s = Script::new(&mut h);
        crate::harness::build_pocket_job_to(&mut s, PART_PATH, stage).unwrap();
        assert_eq!(ribbon_inputs(&mut h), Vec::<String>::new(), "{stage:?}");
        assert!(
            INPUTS
                .iter()
                .any(|r| h.query_all_by_role(*r).next().is_some()),
            "{stage:?}: the inspector has no inputs"
        );
    }
    let mut h = calculated();
    assert_eq!(ribbon_inputs(&mut h), Vec::<String>::new(), "calculated");
    let mut s = Script::new(&mut h);
    s.click("Job");
    s.click("Add setup");
    crate::harness::fill_new_setup(&mut s, "second", [10, 10, 10]);
    s.click("Add the setup");
    assert_eq!(setups(&h), 2);
    assert_eq!(ribbon_inputs(&mut h), Vec::<String>::new(), "two setups");
}

/// M2c.9: New job starts a job for the first machine of the library, which the ribbon names
/// beside the button; the job tree's Machine node changes it with one `job.edit` (one undo
/// step), and the job's own inspector names the job.
#[test]
fn a_new_job_is_for_the_first_machine_and_the_machine_node_changes_it() {
    let mut h = harness_sized(shell_with(MemHost::default()), TALL);
    let first = crate::harness::library()
        .into_keys()
        .next()
        .unwrap_or_default();
    let other = crate::harness::library()
        .into_keys()
        .nth(1)
        .unwrap_or_default();
    assert_eq!(h.state().ws.new_machine, first);
    // The machine is named in New job's tooltip and description, not beside it (M2d.3).
    let note = format!("{}{first}", crate::ribbon::NEW_JOB_FOR);
    assert!(h.query_by_label(&note).is_none(), "a note beside New job");
    let about = crate::harness::description(&h, "New job");
    assert!(about.ends_with(&note), "{about}");
    h.get_by_label("New job").hover();
    h.run();
    h.get_by_label(&note);
    // The pointer away again: the tooltip names New job too.
    h.hover_at(pos2(1.0, 400.0));
    h.run();
    let mut s = Script::new(&mut h);
    s.click("New job");
    let machine = |s: &Script<'_, '_>| {
        s.shell()
            .job()
            .and_then(|j| j["machine"]["ref"]["id"].as_str())
            .map(str::to_owned)
    };
    assert_eq!(machine(&s).as_deref(), Some(first.as_str()));
    assert_eq!(
        s.shell().job().and_then(|j| j["meta"]["name"].as_str()),
        Some("")
    );
    // The job's name, in its inspector (nothing selected).
    s.type_into("Job name", "bracket");
    let from = s.shell().log().len();
    s.click(crate::editors::APPLY_JOB);
    let ran: Vec<&str> = s.shell().log()[from..]
        .iter()
        .map(|r| r.id.as_str())
        .filter(|id| !actions::READS.contains(id))
        .collect();
    assert_eq!(ran, ["job.validate", "job.edit"]);
    assert_eq!(
        s.shell().job().and_then(|j| j["meta"]["name"].as_str()),
        Some("bracket")
    );
    // The machine, on the Machine node.
    s.click("Machine of the job");
    let from = s.shell().log().len();
    s.choose_combo("Machine", &other);
    let ran: Vec<&str> = s.shell().log()[from..]
        .iter()
        .map(|r| r.id.as_str())
        .filter(|id| !actions::READS.contains(id))
        .collect();
    assert_eq!(ran, ["job.edit"]);
    assert_eq!(machine(&s).as_deref(), Some(other.as_str()));
    s.click("Undo");
    assert_eq!(machine(&s).as_deref(), Some(first.as_str()));
}

/// M2c.9: a part is read in the units its file states and its inspector changes them. An STL
/// states none: it comes in as mm, and choosing inches in the part's inspector (one
/// `job.edit`) reads it again 25.4 times larger. A DXF in inches (`$INSUNITS` 1) comes in as
/// inches, with no question asked.
#[test]
fn a_part_comes_in_its_files_units_and_its_inspector_changes_them() {
    const BLOCK_STL: &[u8] = include_bytes!("../../../corpus/01-block/part.stl");
    let inch_dxf = String::from_utf8_lossy(POCKET_DXF).replacen("\n70\n4\n", "\n70\n1\n", 1);
    assert_ne!(inch_dxf.as_bytes(), POCKET_DXF, "the corpus DXF states mm");
    let mut host = MemHost::default();
    host.files
        .insert(crate::abs!("/w/block.stl").into(), BLOCK_STL.to_vec());
    host.files
        .insert(crate::abs!("/w/inch.dxf").into(), inch_dxf.into_bytes());
    let mut h = harness_sized(shell_with(host), TALL);
    let mut s = Script::new(&mut h);
    s.click("New job");
    s.click("Geometry");
    s.pick_file("Import part…", crate::abs!("/w/block.stl"));
    let units = |s: &Script<'_, '_>, i: usize| {
        s.shell()
            .job()
            .and_then(|j| j["parts"][i]["units_in_file"].as_str())
            .map(str::to_owned)
    };
    assert_eq!(units(&s, 0).as_deref(), Some("mm"));
    assert_eq!(
        s.shell()
            .log()
            .iter()
            .find(|r| r.id == "part.import")
            .map(|r| r.params.clone()),
        Some(serde_json::json!({ "path": crate::abs!("/w/block.stl") })),
        "the file's own units"
    );
    s.h.get_by_label_contains("Part: 100 × 60 × 20 mm");
    // The part's inspector (selected after the import): inches.
    assert_eq!(
        s.shell().selection(),
        &crate::Selection::Part("block".into())
    );
    s.choose("Units in file", "Inches");
    let from = s.shell().log().len();
    s.click("Apply part");
    let ran: Vec<&str> = s.shell().log()[from..]
        .iter()
        .map(|r| r.id.as_str())
        .filter(|id| !actions::READS.contains(id))
        .collect();
    assert_eq!(ran, ["job.validate", "job.edit"]);
    assert_eq!(units(&s, 0).as_deref(), Some("inch"));
    s.h.get_by_label_contains("Part: 2540 × 1524 × 508 mm");
    assert!(
        s.shell().problem_lines().is_empty(),
        "{:?}",
        s.shell().problem_lines()
    );

    // A DXF in inches: inches, from the file.
    s.pick_file("Import part…", crate::abs!("/w/inch.dxf"));
    assert!(
        s.shell().problem_lines().is_empty(),
        "{:?}",
        s.shell().problem_lines()
    );
    assert_eq!(units(&s, 1).as_deref(), Some("inch"));
}

/// The texts that stood under or beside ribbon buttons before M2d.3, now in their tooltips.
const OLD_NOTES: [&str; 11] = [
    "(change it on the Machine node)",
    "STL, 3MF, STEP, DXF, SVG",
    "in the file's units (STL: mm);",
    "a part's units are in its inspector",
    "Move, rotate, scale, mirror: select a part,",
    "then edit its transform in the inspector",
    "The bar at the foot of the 3D view:",
    "the program by operation, play, step,",
    "speed, and the simulated stock",
    "Every program is verified when it is calculated",
    "1 part",
];

/// The texts in the ribbon's band that are no button: group names, and nothing else.
fn band_texts(h: &Harness<'_, Shell>) -> Vec<String> {
    let band = band(h);
    h.query_all_by_role(Role::Label)
        .filter(|n| band.contains(n.rect().center()))
        .filter_map(|n| {
            let n = n.accesskit_node();
            n.label().filter(|l| !l.is_empty()).or_else(|| n.value())
        })
        .collect()
}

/// M2d.3 (the owner's UI review 3, point 1): the ribbon holds no notes, and no state of the job
/// (D62, M2f.1). Without a job and with a calculated one, on every tab, the texts in its band
/// are its groups' names; what a note said is in its button's tooltip and description, the
/// job's state in the status bar and the job tree.
#[test]
fn the_ribbon_holds_no_notes() {
    for (job, mut h) in [("no job", harness(shell())), ("calculated", calculated())] {
        for tab in RibbonTab::ALL {
            open_tab(&mut h, tab);
            let names = groups(tab);
            let states: Vec<String> = band_texts(&h)
                .into_iter()
                .filter(|t| !names.contains(&t.as_str()))
                .collect();
            for t in &states {
                assert!(!OLD_NOTES.contains(&t.as_str()), "{job} {tab:?}: {t}");
            }
            assert!(states.is_empty(), "{job} {tab:?}: {states:?}");
        }
    }
    // What the notes said, in the buttons' descriptions (and tooltips, [`hover_ui`]).
    let mut h = calculated();
    open_tab(&mut h, RibbonTab::Job);
    let about = |label: &str| crate::harness::description(&h, label);
    let in_band = |h: &Harness<'_, Shell>, label: &str| {
        in_ribbon(h, label)
            .accesskit_node()
            .description()
            .unwrap_or_default()
    };
    let mut h2 = calculated();
    open_tab(&mut h2, RibbonTab::Geometry);
    let import = in_band(&h2, "Import part…");
    for words in [
        "STL, 3MF, STEP, DXF or SVG",
        "STL in mm",
        "changed in its inspector",
    ] {
        assert!(import.contains(words), "{import}");
    }
    let simulate = crate::harness::description(&h2, crate::view3d::SIMULATE);
    assert!(
        simulate.contains("the playback bar over the canvas"),
        "{simulate}"
    );
    assert!(
        about("New job").contains("Machine node"),
        "{}",
        about("New job")
    );
}

/// M2d.3: no ribbon button only selects a node of the job tree (the tree does that; *Show
/// parts* went). Each enabled button of the calculated job that runs no command, clicked on
/// its own, leaves the selection as it was or opens a new item's editor, never selects a node
/// of the job.
#[test]
fn no_ribbon_button_only_selects_a_node_of_the_job_tree() {
    let mut h = calculated();
    let mut local = Vec::new();
    for tab in RibbonTab::ALL {
        open_tab(&mut h, tab);
        for (label, _) in buttons(&h, false) {
            let enabled = h
                .query_all_by_label(&label)
                .any(|n| !n.accesskit_node().is_disabled());
            if enabled && runs(&label) == "Runs no command" {
                local.push((tab, label));
            }
        }
    }
    assert!(local.len() >= 2, "{local:?}");
    for (tab, label) in local {
        let mut h = calculated();
        open_tab(&mut h, tab);
        let before = h.state().selection().clone();
        in_ribbon(&h, &label).click();
        h.run();
        let after = h.state().selection().clone();
        use crate::Selection as S;
        assert!(
            after == before || matches!(after, S::NewSetup | S::NewTool | S::NewOp(_)),
            "{label} selected {after:?} (was {before:?})"
        );
    }
}

/// M2l.2: every Add button shows a short text, the kind alone, and keeps its full label as its
/// accessibility name; no two show the same text.
#[test]
fn every_add_button_shows_the_kind_alone() {
    let mut seen = std::collections::BTreeSet::new();
    for (_, label) in crate::ribbon::OP_KINDS {
        let short = crate::ribbon::short_label(label)
            .unwrap_or_else(|| panic!("{label} has no short text"));
        assert!(short.len() < label.len(), "{label}: {short}");
        assert!(seen.insert(short), "{short} twice");
    }
    let mut h = calculated_at([1280.0, 800.0]);
    open_tab(&mut h, RibbonTab::Toolpaths);
    // The rotary kinds' group is drawn on a rotary setup only (M7.17, `rotary_turning_tests`).
    for (kind, label) in crate::ribbon::OP_KINDS {
        if crate::ribbon::KINDS_ROTARY.contains(&kind) {
            continue;
        }
        h.get_by_role_and_label(Role::Button, label);
    }
}
