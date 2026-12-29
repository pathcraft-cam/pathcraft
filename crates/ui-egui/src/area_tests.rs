//! M2f.6 (D62): every button stands in its home area. After every step of a walkthrough that
//! visits each kind of node, a button of a placed action ([`crate::actions::home`]) is found in
//! its home only: a row's bin and eye and the run order in the job tree, the ribbon's tools in
//! the ribbon, calculating, simulating and exporting the program in the program bar (M2g.10),
//! the colour key's switches in the 3D view (M2i.2); *Send to machine* in the ribbon and in the
//! Program's inspector (D148, M2k.1);
//! the status bar holds no button; the ribbon holds no state (its texts besides its
//! buttons are its groups' names, `ribbon_tests::the_ribbon_holds_no_notes`). A context menu's
//! entries are actions with a home button (`context_menu_tests`), so no action lives in a menu
//! alone.

use crate::Shell;
use crate::actions::Area;
use crate::harness::Harness;
use crate::harness::MemHost;
use crate::harness::NodeT;
use crate::harness::Queryable;
use crate::harness::Script;
use crate::harness::TALL;
use crate::harness::harness_sized;
use crate::harness::shell_with;

const POCKET_DXF: &[u8] = include_bytes!("../../../corpus/07-pocket-rect/part.dxf");
const PART_PATH: &str = crate::abs!("/w/plate.dxf");
const OUTPUT: &str = crate::abs!("/w/out/07-pocket-rect.nc");

/// Fails with every button found outside its home area in this frame.
fn areas(h: &Harness<'_, Shell>, step: &str) -> Result<(), String> {
    let r = h.state().regions();
    let mut wrong = Vec::new();
    for node in h.query_all_by_role(egui::accesskit::Role::Button) {
        let Some(label) = node.accesskit_node().label() else {
            continue;
        };
        let at = node.rect().center();
        let Some(home) = crate::actions::home(&label) else {
            continue;
        };
        let inside = match home {
            Area::Ribbon => r.ribbon.contains(at),
            Area::Tree => r.left.contains(at),
            Area::ProgramBar => r.program_bar.contains(at),
            Area::View => r.view.contains(at),
        };
        // D148 (M2k.1): *Send to machine* has the Program's inspector as a second place.
        let inside = inside || (label == crate::send::SEND && r.inspector.contains(at));
        if !inside {
            wrong.push(format!("{label}: outside its home {home:?} at {at:?}"));
        }
    }
    if wrong.is_empty() {
        Ok(())
    } else {
        Err(format!("{step}: {}", wrong.join("; ")))
    }
}

/// The pocket job built through the UI, calculated, exported and played back; every ribbon
/// tab; every kind of node selected (the Job, the machine, a tool, the Tools, a part, the Parts,
/// a setup's properties, items and operations, an operation, a program), with a second setup
/// so that setups have rows; the bottom panel's tabs.
fn walkthrough(s: &mut Script<'_, '_>) {
    if let Err(e) = crate::harness::build_pocket_job(s, PART_PATH) {
        panic!("{e}");
    }
    s.click("Calculate all");
    for tab in ["Job", "Geometry", "Toolpaths"] {
        s.click(tab);
    }
    s.pick_file("Export G-code…", OUTPUT);
    s.click_frames(crate::view3d::SIMULATE, 5);
    for tab in ["Messages", "Commands", "G-code", "Verify"] {
        s.click(tab);
    }
    s.click("Job");
    s.click("Add setup");
    crate::harness::fill_new_setup(s, "flip", [80, 60, 15]);
    s.click("Add the setup");
    for node in [
        crate::job_tree::JOB,
        crate::job_tree::MACHINE,
        crate::job_tree::TOOLS,
        "Tool flat6",
        crate::job_tree::PARTS,
        "Part plate",
        "Setup top",
        "Properties of top",
        "Stock of top",
        "Operations of top",
        "Operation pocket",
        "Program of top",
        "Setup flip",
        "Program of flip",
    ] {
        s.click(node);
    }
}

#[test]
fn every_button_stands_in_its_home_area() {
    let mut host = MemHost::default();
    host.files.insert(PART_PATH.to_owned(), POCKET_DXF.to_vec());
    let mut h = harness_sized(shell_with(host), TALL);
    let mut failures = Vec::new();
    if let Err(e) = areas(&h, "start") {
        failures.push(e);
    }
    let mut s = Script::checked(&mut h, areas);
    walkthrough(&mut s);
    failures.extend(s.failures);
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// The status bar does nothing (D62): no button stands in it, with or without a job, calculated
/// or not. The bottom panel is collapsed, so that none of its list's rows hangs behind the bar.
#[test]
fn the_status_bar_holds_no_button() {
    let mut host = MemHost::default();
    host.files.insert(PART_PATH.to_owned(), POCKET_DXF.to_vec());
    let mut h = harness_sized(shell_with(host), TALL);
    let mut s = Script::new(&mut h);
    s.click(crate::panels::COLLAPSE_BOTTOM);
    let none = |h: &Harness<'_, Shell>, step: &str| {
        let bar = h.state().regions().status_bar;
        let found: Vec<String> = h
            .query_all_by_role(egui::accesskit::Role::Button)
            .filter(|n| bar.contains(n.rect().center()))
            .filter_map(|n| n.accesskit_node().label())
            .collect();
        assert!(found.is_empty(), "{step}: {found:?}");
    };
    none(s.h, "no job");
    if let Err(e) = crate::harness::build_pocket_job(&mut s, PART_PATH) {
        panic!("{e}");
    }
    none(s.h, "not calculated");
    s.click("Calculate all");
    none(s.h, "calculated");
}

/// The classification itself: the tree's structure edits, the ribbon's tools and the program
/// bar's actions are placed, an editor's buttons are not.
#[test]
fn the_placed_actions_have_their_homes() {
    use crate::actions::home;
    for label in [
        "Remove operation pocket",
        "Remove tool flat6",
        "Remove part plate",
        "Remove setup flip",
        "Switch off operation pocket",
        crate::job_tree::MOVE_UP,
    ] {
        assert_eq!(home(label), Some(Area::Tree), "{label}");
    }
    for label in [
        "New job",
        "Open recent",
        "Add setup",
        "Add pocket",
        "Import part…",
        crate::tool_library::OPEN,
        // The Arrange group's *Align* (M2h.9); *Align with stock* is the part inspector's own.
        crate::align::ALIGN,
    ] {
        assert_eq!(home(label), Some(Area::Ribbon), "{label}");
    }
    // The program bar's (M2g.10): Simulate's too, though the playback is the 3D view's.
    for label in [
        "Calculate all",
        "Calculate setup",
        crate::view3d::SIMULATE,
        "Export G-code…",
    ] {
        assert_eq!(home(label), Some(Area::ProgramBar), "{label}");
    }
    // The colour key (M2i.2): the switch of the move classes stands in the 3D view.
    for label in [
        "Hide moves Rapid",
        "Show moves Cut",
        crate::view3d::KEY_FOLD,
        crate::view3d::KEY_UNFOLD,
    ] {
        assert_eq!(home(label), Some(Area::View), "{label}");
    }
    for label in [
        "Apply operation",
        crate::align::ALIGN_WITH_STOCK,
        crate::editors::SHOW_REPORT,
        crate::view3d::FIT_ALL,
    ] {
        assert_eq!(home(label), None, "{label}");
    }
}
