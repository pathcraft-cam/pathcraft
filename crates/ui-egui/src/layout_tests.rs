//! M2b.8: the layout guard rails (UX-1 of the UI/UX review). In windows of 800 × 600 (the
//! least the app allows), 1280 × 800 and 1920 × 1080, scripted the way a user works, the 3D
//! view keeps at least its least size after every step, the ribbon and the status bar keep
//! their fixed heights, the status bar stays one line, and the view cube's square stays in the
//! canvas (M2g.13). The same holds with the panels
//! collapsed (M2b.9), each at its collapsed size.

use crate::Shell;
use crate::harness::Harness;
use crate::harness::MemHost;
use crate::harness::Script;
use crate::harness::harness_sized;
use crate::harness::shell_with;
use crate::panels::BOTTOM_COLLAPSED;
use crate::panels::COLLAPSE_BOTTOM;
use crate::panels::COLLAPSE_INSPECTOR;
use crate::panels::COLLAPSE_TREE;
use crate::panels::EXPAND_BOTTOM;
use crate::panels::EXPAND_INSPECTOR;
use crate::panels::EXPAND_TREE;
use crate::panels::Pane;
use crate::panels::STRIP;

const POCKET_DXF: &[u8] = include_bytes!("../../../corpus/07-pocket-rect/part.dxf");
const PART_PATH: &str = crate::abs!("/w/plate.dxf");
const STEP_PATH: &str = crate::abs!("/w/bracket.step");
const OUTPUT: &str = crate::abs!("/w/out/07-pocket-rect-with-a-long-name.nc");

/// The window sizes the guard rails hold at, in points.
const SIZES: [[f32; 2]; 3] = [[800.0, 600.0], [1280.0, 800.0], [1920.0, 1080.0]];

/// The files the scripts read: the pocket's drawing (corpus 07) and an 800 × 450 × 30 mm STEP
/// block, as large as the part of review C28, generated in code.
fn host() -> MemHost {
    let mut host = MemHost::default();
    host.files.insert(PART_PATH.to_owned(), POCKET_DXF.to_vec());
    let step = pathcraft_import::step::box_file([800.0, 450.0, 30.0], false);
    host.files.insert(STEP_PATH.to_owned(), step.into_bytes());
    host
}

/// What every step must leave: the 3D view and its canvas at least their least size, the
/// ribbon and the status bar at their fixed heights.
fn guard(h: &Harness<'_, Shell>, step: &str) -> Result<(), String> {
    let window = h.ctx.content_rect().size();
    let r = h.state().regions();
    let canvas = h.state().view().canvas();
    if std::env::var_os("PATHCRAFT_LAYOUT_PRINT").is_some() {
        eprintln!(
            "{window:?} {step}: ribbon {:.0} status {:.0} bottom {:.0} left {:.0} inspector {:.0} view {:?} canvas {:?}",
            r.ribbon.height(),
            r.status_bar.height(),
            r.bottom.height(),
            r.left.width(),
            r.inspector.width(),
            r.view.size(),
            canvas.map(|c| c.size())
        );
    }
    let min = crate::theme::size::view_min(window);
    let mut problems = Vec::new();
    if r.view.width() < min.x || r.view.height() < min.y {
        problems.push(format!(
            "the 3D view is {:?}, less than {min:?}",
            r.view.size()
        ));
    }
    if let Some(c) = canvas {
        let least = crate::theme::size::canvas_min(window);
        if c.width() < least.x || c.height() < least.y {
            problems.push(format!("the canvas is {:?}, less than {least:?}", c.size()));
        }
    }
    // The view cube's square inside the canvas, at most two fifths of its smaller side
    // (M2g.11, M2g.13).
    if let (Some(c), Some(_)) = (canvas, h.state().view().corner_triad()) {
        let cube = crate::view3d::triad_rect(c);
        if !c.contains_rect(cube) || cube.width() > crate::view3d::view_cube::SQUARE {
            problems.push(format!(
                "the view cube's square {cube:?} in the canvas {c:?}"
            ));
        }
    }
    let ribbon = crate::theme::size::RIBBON_PANEL;
    if (r.ribbon.height() - ribbon).abs() > 0.5 {
        problems.push(format!(
            "the ribbon is {} high, not {ribbon}",
            r.ribbon.height()
        ));
    }
    let status = crate::theme::size::STATUS_BAR;
    if (r.status_bar.height() - status).abs() > 0.5 {
        problems.push(format!(
            "the status bar is {} high, not {status}",
            r.status_bar.height()
        ));
    }
    // A collapsed panel is its strip or its row of tabs (M2b.9).
    for (pane, size, collapsed) in [
        (Pane::Tree, r.left.width(), STRIP),
        (Pane::Inspector, r.inspector.width(), STRIP),
        (Pane::Bottom, r.bottom.height(), BOTTOM_COLLAPSED),
    ] {
        if h.state().is_collapsed(pane) && (size - collapsed).abs() > 0.5 {
            problems.push(format!(
                "the collapsed {pane:?} is {size} across, not {collapsed}"
            ));
        }
    }
    if problems.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "{}×{} after {step}: {}",
            window.x,
            window.y,
            problems.join("; ")
        ))
    }
}

/// Review C28: a new job, an 800 × 450 mm STEP part imported, and a setup whose stock is the
/// part's box grown by 2 mm, with no operations yet: the status bar's export reason ("setup
/// top has no enabled operations") behind the part's long box.
fn step_setup(s: &mut Script<'_, '_>) {
    if let Err(e) = crate::harness::build_part_setup(s, STEP_PATH) {
        panic!("{e}");
    }
}

/// The review's walkthrough: the pocket job of corpus 07 built through the UI, calculated,
/// every ribbon tab, an export (whose result line made the ribbon two rows tall, review L4),
/// playback, the bottom panel's tabs and the tool library.
fn pocket_walkthrough(s: &mut Script<'_, '_>) {
    if let Err(e) = crate::harness::build_pocket_job(s, PART_PATH) {
        panic!("{e}");
    }
    s.click("Calculate all");
    for tab in ["Job", "Geometry", "Toolpaths"] {
        s.click(tab);
    }
    s.pick_file("Export G-code…", OUTPUT);
    assert!(
        matches!(s.shell().panel.last_export, Some(Ok(_))),
        "{:?}",
        s.shell().panel.last_export
    );
    s.click_frames(crate::view3d::SIMULATE, 5);
    for tab in ["Messages", "Commands", "G-code", "Verify"] {
        s.click(tab);
    }
    // The job tree's nodes, each with its editor in the inspector (M2b.17).
    s.click("Job");
    s.click(crate::tool_library::OPEN);
    s.click("Library tool flat6.35");
    s.click(crate::tool_library::CLOSE);
    s.click("Tool flat6");
    s.click(crate::job_tree::MACHINE);
    s.click("Stock of top");
    s.click("Clearance of top");
    s.click("Program of top");
}

/// M2b.9: the panels collapsed and opened again over the pocket job: each collapsed alone,
/// the job calculated with the bottom panel collapsed, all three collapsed through the ribbon's
/// tabs and a playback, the bottom panel opened by a tab, and each opened again.
fn collapsing(s: &mut Script<'_, '_>) {
    if let Err(e) = crate::harness::build_pocket_job(s, PART_PATH) {
        panic!("{e}");
    }
    s.click(COLLAPSE_TREE);
    s.click(EXPAND_TREE);
    s.click(COLLAPSE_INSPECTOR);
    s.click(EXPAND_INSPECTOR);
    s.click(COLLAPSE_BOTTOM);
    s.click("Calculate all");
    s.click(COLLAPSE_TREE);
    s.click(COLLAPSE_INSPECTOR);
    for tab in ["Job", "Geometry", "Toolpaths"] {
        s.click(tab);
    }
    s.click_frames(crate::view3d::SIMULATE, 5);
    s.click("Messages");
    s.click(COLLAPSE_BOTTOM);
    s.click(EXPAND_INSPECTOR);
    s.click(EXPAND_TREE);
    s.click(EXPAND_BOTTOM);
}

/// Review C28 with every panel collapsed.
fn step_setup_collapsed(s: &mut Script<'_, '_>) {
    step_setup(s);
    for label in [COLLAPSE_TREE, COLLAPSE_INSPECTOR, COLLAPSE_BOTTOM] {
        s.click(label);
    }
}

/// Runs `script` in a window of `size` with [`guard`] after every step; every failure is
/// reported.
fn guarded(size: [f32; 2], script: fn(&mut Script<'_, '_>)) {
    let mut h = harness_sized(shell_with(host()), size);
    let mut failures = Vec::new();
    if let Err(e) = guard(&h, "start") {
        failures.push(e);
    }
    let mut s = Script::checked(&mut h, guard);
    script(&mut s);
    failures.extend(s.failures);
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// Review C28 as the regression test: at 1280 × 800 the status bar wrapped the export reason
/// one letter per line and covered the whole workspace.
#[test]
fn a_long_status_never_covers_the_workspace() {
    guarded(SIZES[1], step_setup);
}

#[test]
fn the_3d_view_keeps_its_size_with_a_step_part_in_every_window() {
    for size in SIZES {
        guarded(size, step_setup);
    }
}

#[test]
fn the_3d_view_keeps_its_size_through_the_walkthrough_at_800x600() {
    guarded(SIZES[0], pocket_walkthrough);
}

#[test]
fn the_3d_view_keeps_its_size_through_the_walkthrough_at_1280x800() {
    guarded(SIZES[1], pocket_walkthrough);
}

#[test]
fn the_3d_view_keeps_its_size_through_the_walkthrough_at_1920x1080() {
    guarded(SIZES[2], pocket_walkthrough);
}

#[test]
fn the_3d_view_keeps_its_size_with_collapsed_panels_in_every_window() {
    for size in SIZES {
        guarded(size, collapsing);
        guarded(size, step_setup_collapsed);
    }
}

/// The rect of `node` in the window (a node of a scrolled-away row has none: `None`).
fn node_rect(node: &crate::harness::egui_kittest::Node<'_>) -> Option<egui::Rect> {
    use crate::harness::NodeT;
    let b = node.accesskit_node().bounding_box()?;
    Some(egui::Rect::from_min_max(
        egui::pos2(b.x0 as f32, b.y0 as f32),
        egui::pos2(b.x1 as f32, b.y1 as f32),
    ))
}

/// The fields the inspector shows whole at the moment, top to bottom: the labels of its text
/// fields, choices, check boxes and buttons above the editor's footer (*Add the operation*,
/// *Close new operation*), its own title row's button left out.
fn inspector_fields(h: &Harness<'_, Shell>) -> Vec<String> {
    use crate::harness::NodeT;
    use crate::harness::Queryable;
    use egui::accesskit::Role;
    let inspector = h.state().regions().inspector;
    let footer = h
        .get_by_label("Add the operation")
        .accesskit_node()
        .bounding_box()
        .map_or(inspector.bottom(), |b| b.y0 as f32);
    let mut fields: Vec<(f32, String)> = h
        .root()
        .children_recursive()
        .filter(|n| {
            matches!(
                n.accesskit_node().role(),
                Role::TextInput | Role::ComboBox | Role::CheckBox | Role::Button
            )
        })
        .filter_map(|n| {
            let r = node_rect(&n)?;
            let label = n.accesskit_node().label()?;
            (inspector.contains_rect(r) && r.bottom() <= footer && label != COLLAPSE_INSPECTOR)
                .then_some((r.top(), label))
        })
        .collect();
    fields.sort_by(|a, b| a.0.total_cmp(&b.0));
    fields.into_iter().map(|(_, l)| l).collect()
}

/// M2l.2, the layout at 1280 × 800 (the owner's usability review): a new pocket's editor, with
/// no verification yet, opens at its top (not where the setup's editor was scrolled to) and
/// shows its main section from its name through the clearing's fields, whole and above its
/// footer: the bottom panel is one line high (its tab row and "No verification yet"), and the
/// inspector reaches down to it (with the bottom panel's default height the clearing's fields
/// were below the fold). Every field listed is outside *Advanced*. A text snapshot: a change of
/// the editor or of the layout that shows less fails here.
#[test]
fn a_new_operation_editor_shows_its_main_section_at_1280x800() {
    let mut h = harness_sized(shell_with(host()), SIZES[1]);
    {
        let mut s = crate::harness::Script::new(&mut h);
        if let Err(e) = crate::harness::build_pocket_job_to(
            &mut s,
            PART_PATH,
            crate::harness::PocketStage::Setup,
        ) {
            panic!("{e}");
        }
        s.click("Toolpaths");
        s.click("Add pocket");
    }
    let r = h.state().regions();
    assert!(
        (r.bottom.height() - crate::BOTTOM_MIN).abs() < 0.5,
        "the bottom panel is {} high with one line",
        r.bottom.height()
    );
    assert!(
        (r.inspector.bottom() - r.bottom.top()).abs() < 0.5
            && (r.inspector.top() - r.ribbon.bottom()).abs() < 9.0,
        "the inspector {:?} between the ribbon {:?} and the bottom panel {:?}",
        r.inspector,
        r.ribbon,
        r.bottom
    );
    let shown = inspector_fields(&h);
    let expected = [
        "Operation name",
        "Tool",
        "Geometry part",
        "Selection",
        "Select geometry",
        "Stepover (× Ø)",
        "Pattern",
        "Rest machining",
    ];
    assert_eq!(shown, expected, "the inspector shows {shown:#?}");
    // Each of them in the main section, none under Advanced.
    let ctx = crate::editors::fields::OpContext::default();
    let mut advanced = Vec::new();
    crate::form::walk(
        &crate::editors::fields::op_fields("pocket", &ctx),
        false,
        &mut |f, adv| {
            if adv {
                advanced.push(f.label.clone());
            }
        },
    );
    for label in expected {
        assert!(
            !advanced.iter().any(|a| a == label),
            "{label} is under Advanced"
        );
    }
}

/// M2l.2: until the selected setup has a verification the bottom panel is as high as its tab's
/// content: one line on Verify and G-code (each says one line then), the full height for the
/// Commands list. With the verification it takes its default height on every tab, and an edit
/// that makes the verification stale brings Verify back to one line.
#[test]
fn the_bottom_panel_is_one_line_high_until_there_is_a_verification() {
    for size in SIZES {
        one_line_until_verified(size);
    }
}

fn one_line_until_verified(size: [f32; 2]) {
    use crate::harness::NodeT;
    use crate::harness::Queryable;
    let mut h = harness_sized(shell_with(host()), size);
    let line = crate::BOTTOM_MIN;
    let start = h.state().regions().bottom.height();
    assert!((start - line).abs() < 0.5, "{size:?}: {start}");
    let mut s = crate::harness::Script::new(&mut h);
    if let Err(e) = crate::harness::build_pocket_job(&mut s, PART_PATH) {
        panic!("{e}");
    }
    let tabs = ["Verify", "G-code", "Commands", "Messages"];
    for (tab, one_line) in [("Verify", true), ("G-code", true), ("Commands", false)] {
        s.click(tab);
        let shown = s.shell().regions().bottom.height();
        assert_eq!(
            (shown - line).abs() < 0.5,
            one_line,
            "{size:?}: {tab} before Calculate: {shown}"
        );
    }
    s.click("Verify");
    s.click("Calculate all");
    for tab in tabs {
        s.click(tab);
        let shown = s.shell().regions().bottom.height();
        assert!(
            shown > line + 50.0,
            "{size:?}: {tab} after Calculate: {shown}"
        );
    }
    // The job changed: the verification no longer applies, and its line, which says so,
    // stands whole in the panel.
    s.click("Verify");
    s.click("Operation pocket");
    s.type_into("Step down (mm)", "1");
    s.click("Apply operation");
    assert!(s.shell().verify_report().is_none());
    let bottom = s.shell().regions().bottom;
    assert!(
        (bottom.height() - line).abs() < 0.5,
        "{size:?}: after an edit: {bottom:?}"
    );
    let said = s.h.get_by_label_contains("The job changed since").rect();
    assert!(
        bottom.contains_rect(said),
        "{size:?}: {said:?} in {bottom:?}"
    );
}
