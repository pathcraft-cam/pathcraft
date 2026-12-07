//! Renders the PathCraft shell offscreen to PNGs, without a window or a display:
//!
//! ```sh
//! cargo run -p pathcraft --example snapshot --features snapshot -- shell.png
//! cargo run -p pathcraft --example snapshot --features snapshot -- shell.png calculated
//! cargo run -p pathcraft --example snapshot --features snapshot -- --all out/
//! cargo run -p pathcraft --example snapshot --features snapshot -- --size 800x600 --all out/
//! ```
//!
//! The first form draws the start screen, the second one named screen; `--all` writes every
//! screen into a directory as `<screen>.png`. The screens are [`SCREENS`], each group with a
//! comment naming what it shows and the package that added it. They are scripted through the
//! headless harness
//! (`pathcraft_ui_egui::harness`), the way the UI tests drive the shell. `--size WxH` draws them
//! in a window of that size (1280x800 when it is not given), to look at the layout's guard
//! rails at 800x600 and 1920x1080.
//!
//! The shell is drawn by egui's wgpu renderer into a texture, the 3D view by its own renderer.
//! It needs a wgpu adapter: a GPU, or a software one such as Mesa's lavapipe (Vulkan) or
//! llvmpipe (OpenGL); egui_kittest prefers a CPU adapter when there is one. Without an
//! adapter the example ends with an error naming the problem. The running app's own frames
//! are captured by the control channel's `ui.screenshot` (docs/control-protocol.md).
#![forbid(unsafe_code)]
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::unreachable,
    clippy::todo,
    clippy::unimplemented
)]

use eframe::egui::Key;
use eframe::egui::Modifiers;
use eframe::egui_wgpu;
use egui_kittest::Harness;
use pathcraft_engine::commands::render::Image;
use pathcraft_engine::commands::render::encode_png;
use pathcraft_ui_egui::Shell;
use pathcraft_ui_egui::harness::MemHost;
use pathcraft_ui_egui::harness::Queryable;
use pathcraft_ui_egui::harness::SIZE;
use pathcraft_ui_egui::harness::Script;
use pathcraft_ui_egui::harness::TALL;
use std::process::ExitCode;

const POCKET_DXF: &[u8] = include_bytes!("../../../corpus/07-pocket-rect/part.dxf");
/// Two pockets of one drawing of two contours, by curve index (M2d.1's screens).
const NESTED_JOB: &[u8] = include_bytes!("../../../corpus/12-nested-pockets/job.json");
const NESTED_DXF: &[u8] = include_bytes!("../../../corpus/12-nested-pockets/part.dxf");
const NESTED_PATH: &str = "/w/nested/job.json";
/// An 80 × 50 mm plate profiled outside (M2d.2's band).
const PROFILE_JOB: &[u8] = include_bytes!("../../../corpus/06-profile-plate/job.json");
const PROFILE_DXF: &[u8] = include_bytes!("../../../corpus/06-profile-plate/part.dxf");
const PROFILE_PATH: &str = "/w/profile/job.json";
const BLOCK_STL: &[u8] = include_bytes!("../../../corpus/01-block/part.stl");
const PART_PATH: &str = "/w/plate.dxf";
const BLOCK_PATH: &str = "/w/block.stl";
const STEP_PATH: &str = "/w/bracket.step";
/// A file named `.stl` that is no STL (24 bytes, too short for the binary header).
const BROKEN_PATH: &str = "/w/broken.stl";
/// The library file the import's screen picks (M2d.7).
const THEIR_TOOLS: &str = "/w/their-tools.json";
const BROKEN_STL: &[u8] = b"this is not an STL file\n";

/// The screens, by name.
const SCREENS: &[&str] = &[
    "start",
    // The 3D view's empty states and what exists before a program (M2b.10): a new job, its
    // part without a setup, the setup's stock and origin without an operation.
    "new-job",
    "part-no-setup",
    "setup-no-ops",
    "pocket-editor",
    "setup",
    "tool-library",
    // The user's tool library (M2b.25): a demo tool with its presets and Add to job, in the
    // library's window (M2d.8).
    "library-tool",
    "calculated",
    "verification-failed",
    "invalid-input",
    // Each editor (M2b.4): the new operations of the other kinds, the part, the pocket's
    // Advanced section, and values the job validator marks before anything is sent.
    "facing-editor",
    "profile-editor",
    "drill-editor",
    "part-editor",
    "pocket-advanced",
    "invalid-values",
    // The ribbon's tabs over the calculated job (M2b.2), and the program bar under the 3D view
    // (M2g.10) with its verdict, Simulate and Export G-code…. The bar's other states are on
    // `setup-no-ops` (no operation), `pocket-editor` (not calculated), `out-of-date` (to verify),
    // `verification-failed` (Export locked) and `tree-two-setups` (Calculate setup and
    // Calculate all).
    "job-tab",
    "geometry-tab",
    "picked-contour",
    "picked-segment",
    // The layout's guard rails (M2b.8): the state of review C28 (an 800 × 450 mm STEP part, a
    // setup without operations) and the program bar after an export.
    "step-setup",
    "exported",
    // Messages in plain words (M2b.11): a part that cannot be read, dropped on the start
    // screen (no job is left behind); the owner's `.stp` case as a request the job format
    // cannot read; a failed verification; an operation added with its required fields empty.
    "import-failed",
    "params-error",
    "verification-failed-messages",
    "missing-fields",
    // Readable verification (M2b.12): a pass with warnings, a leftover among them, in the
    // warning colour (the clean pass is `calculated`, the failure `verification-failed`).
    "verified-with-warnings",
    // Choices in words and the origin corner picker (M2b.15): the setup's origin, and a new
    // setup before its origin is chosen.
    "setup-origin",
    "new-setup",
    // The basics (M2b.14): New job over the unsaved pocket job asks first; an undo names its
    // step in a note over the 3D view, the pointer still on Undo (its tooltip names the next
    // step and the keys).
    "unsaved-prompt",
    "undone",
    // Placement (M2b.16): the drawing where its file puts it (on the stock's bottom corner)
    // with the Geometry tab's Place group, the same after "Centre on the stock top", a part sticking out of
    // its stock, and the C28 stock larger than the machine's travel, with their notices.
    "placement",
    "placed",
    "part-outside",
    "stock-over-travel",
    // Failed verification in the view (M2b.13): Locate on the failing program's first finding
    // (playback paused at its step, the tool there; `verification-failed` shows the program
    // dimmed with its findings marked), and a calculated toolpath an edit made stale.
    "failed-locate",
    "out-of-date",
    // The job tree (M2b.17): the machine's node, and the calculated setup's program node.
    "machine",
    "program",
    // Editor ergonomics (M2b.20): the pocket's editor with unsaved changes, a stepover left at
    // 1.5 marked by the check on leaving it, both units shown, the footer in view.
    "editor-changed",
    // The keyboard (M2b.24): the job tree's row reached with Tab and moved to with the arrow
    // keys, its focus ring; a button of the ribbon reached with Tab.
    "keyboard-tree",
    "keyboard-ribbon",
    // Export feedback (M2b.23; `exported` shows the toast): the uncalculated job with
    // the lock reason in the program node (D62: no Calculate beside it; the program bar's
    // Calculate all below the 3D view, M2g.10),
    // and the "Program out of date – recalculate?" prompt (D61).
    "export-locked",
    "recalculate",
    // The slim ribbon (M2b.19): the Toolpaths tab of the calculated job (no Calculate group:
    // calculating is the program bar's, M2g.10). Its buttons are all it holds (M2c.9).
    "toolpaths-tab",
    // The simulation bar (M2b.22): the pocket and a profile around the plate, played back to a
    // step of the profile, the timeline split by the two operations.
    "playback",
    // Preview readability (M2b.21): the same two operations calculated, the profile alone
    // (chosen from its row's menu in the job tree).
    "operation-alone",
    // The view cube (M2g.11 to M2g.13): the calculated pocket job, the pointer on the cube's
    // top front edge with its tooltip; and the cube's menu open.
    "view-cube",
    "view-cube-menu",
    // Collapsible panels (M2b.9): the calculated job with the bottom panel collapsed to its
    // tabs, and with every panel collapsed.
    "bottom-collapsed",
    "panels-collapsed",
    // The job tree, step 2 (M2b.18): a new job, without tools, its placeholder for the part
    // (the next step) selected, which shows the Geometry tab; the pocket job before its
    // calculation, the placeholder for it selected; a calculation that fails in one of two
    // operations, marked on that operation; a new pocket's Tool choice open, the job's tool
    // and then those of the tool library (the owner on #140).
    "tree-placeholders",
    "tree-calculate",
    "tree-failed-operation",
    "op-library-tool",
    // Preferences (M2c.4): the dialog over the pocket job, the tooltips after a long delay, a
    // default machine and a default material with its kind chosen, not yet applied.
    "preferences",
    // The placement picker (M2c.8): the drawing put on the stock's back right corner and at
    // its half height, both filled on the picker, the pointer on the middle of the front with
    // its tooltip.
    "placement-picker",
    // The job tree's structure (M2c.6): the top-level nodes as headings; the calculated pocket
    // job's setup with its properties folded (showing the stock) and its operations' group
    // selected, its name and count in the inspector (M2f.4); the properties unfolded, the stock selected; and a
    // setup without operations whose folded Operations group carries the next step.
    "tree-structure",
    "tree-properties",
    "tree-folded-group",
    // The run order in the job tree (M2c.7): the pocket job with a facing pass after the
    // pocket, the facing selected, the pointer on its bin with the bin's tooltip; and
    // the facing's row dragged above the pocket, the line showing where it goes.
    "tree-bin",
    "tree-drag",
    // An operation switched off from the job tree (M2d.4): the pocket job with a facing pass,
    // calculated, then the facing switched off with its eye: its row dimmed with the eye
    // struck, its toolpath hidden in the 3D view, the setup out of date; the facing selected,
    // its editor saying where the switch is.
    "tree-switched-off",
    // The stock by its size (M2c.3): the pocket's stock as its sizes and where the part sits
    // in it (no corners shown), and a new setup's stock as the part plus a margin.
    "stock-size",
    "stock-margins",
    // The Job (M2c.11, M2f.3): the calculated pocket job after a click into the job tree's
    // empty space, the Job selected and the inspector showing the job's own editor (its name).
    "job-overview",
    // One setup stays quiet (M2c.10): the calculated pocket job of one setup, its properties
    // unfolded and the pocket selected, the setup's properties, operations and program
    // headings of the job; and the same job with a second setup, flip, selected: each setup a
    // heading with its groups under it.
    "tree-one-setup",
    "tree-two-setups",
    // Geometry selection (M2d.1), on the corpus job of two pockets of one drawing: the outer
    // pocket's editor with its chosen contours summed up and Select geometry; the selection
    // mode, its banner over the canvas, the rectangle removed and the circle added by clicks,
    // the keyboard's current contour on the rectangle.
    "geometry-summary",
    "geometry-mode",
    // Library files (M2d.7): the tool library's window with Import library… and Export
    // library…; an import whose file has a tool of the library's id with other values (the
    // demo flat3 without a T number) and a new one, the prompt asking what to do.
    "tools-overview",
    "tools-import-clash",
    // Changed values marked where they are (M2d.5): the pocket's editor with two changed
    // fields, the bottom and the step down, each with its dot and tint, the pointer on the
    // step down with its tooltip naming the saved value; the heading unmarked, the footer
    // saying "Unsaved changes".
    "changed-fields",
    // Library tools beside the job's (M2d.8): the pocket job's tree with its own flat6 (not in
    // the library), the demo flat6.35 copied in (linked) and the demo flat3 copied in and
    // renamed in the job (changed), flat3 selected with Update library tool and Reset from
    // library in its inspector; and the library window over that job, flat6.35 shown with
    // "In this job as T2 flat6.35: linked".
    "tree-tool-links",
    "library-window",
    // The cut region while choosing (M2d.2): the outer pocket of the nested job with the
    // circle added, the rectangle shaded less the island in the accent; the plate's outside
    // profile, the band the tool sweeps around it in blue.
    "geometry-region",
    "geometry-region-profile",
    // Feeds and speeds against the library (M2d.9): the pocket with the demo flat6.35 copied
    // into the job, its feeds (the corpus job's) not the tool's library preset for aluminium,
    // Load from library and Save to library under them with the note naming what differs.
    "feeds-library",
    // Short editor buttons (M2d.6): the pocket's editor with a changed step down, its footer
    // showing Apply and Cancel, the pointer on the bin of the pocket's row (M2f.2) with its
    // tooltip naming the button, the key and the command.
    "editor-footer",
    // A quieter ribbon and inspector (M2d.3, the owner's UI review 3): the calculated pocket
    // job's Job tab with no note beside New job, the pointer on it with its tooltip naming the
    // machine a new job is for; the Geometry tab's Import group with its one button (no Show
    // parts, no list of formats under it), the pointer on Import part… with the formats in its tooltip; and the
    // pocket's editor without a line of hint under its fields, the pointer on the Tool field's
    // label with what the field is for at the start of its tooltip.
    "ribbon-quiet",
    "ribbon-quiet-geometry",
    "inspector-quiet",
    // The selection filter in the geometry mode (M2c.12, the owner's chips of 2026-12-06): a new
    // drill on the nested job choosing its geometry, the banner's Circles chip switched off;
    // and both chips on, the pointer on Circles with its tooltip.
    "selection-filter",
    "selection-filter-choosing",
    // Inch display (M2c.5): the Preferences dialog with Inches chosen for the display units,
    // not yet applied; and the pocket job shown in inches: the pocket's editor with its
    // lengths in in and its feeds in in/min (the step down changed to 1/16 in, marked with
    // the saved value in inches), the job tree's values and the status bar's units and boxes
    // in inches.
    "prefs-units",
    "inch-display",
];

/// After the window took its drawing size: the 3D view's picks (M2b.6), which need the canvas
/// where it is drawn, and the keyboard's screens (M2b.24), whose focus is scrolled into view
/// there. `picked-contour`: the drawing's contour picked while the pocket is
/// edited, the pointer over it; `picked-segment`: a cut segment of the calculated job picked,
/// its line in the G-code tab, the pointer over it. The setup screens scroll the origin's
/// corner picker into view. `tree-bin` hovers the facing's bin in the job tree, `tree-drag`
/// holds the facing's row dragged above it (M2c.7). `changed-fields` hovers the changed step
/// down, for its tooltip (M2d.5); `editor-footer` the bin on the pocket's row (M2f.2);
/// `feeds-library` scrolls the feeds' library buttons into view (M2d.9); the quiet ribbon's
/// screens hover a ribbon button, `inspector-quiet` the Tool field's label (M2d.3). The selection filter's
/// screens open its popover over the canvas (M2c.12).
fn pick(s: &mut Script<'_, '_>, name: &str) -> Result<(), String> {
    match name {
        "placement-picker" => {
            let front = pathcraft_ui_egui::placement::FRONT;
            s.h.get_by_label(front).scroll_to_me();
            s.h.run();
            s.h.get_by_label(front).hover();
            s.h.run();
        }
        "keyboard-tree" => {
            s.click("Operation pocket");
            let row = pathcraft_ui_egui::job_tree::row_id("Operation pocket");
            tab_until(s, |s| s.h.ctx.memory(|m| m.has_focus(row)))?;
            s.key("Up", Modifiers::NONE, Key::ArrowUp);
        }
        "keyboard-ribbon" => {
            let ribbon = s.shell().regions().ribbon;
            let row_top = ribbon.top() + pathcraft_ui_egui::theme::size::TAB_ROW;
            tab_until(s, |s| {
                let focused = s.h.ctx.memory(|m| m.focused());
                focused
                    .and_then(|id| s.h.ctx.read_response(id))
                    .is_some_and(|r| ribbon.contains_rect(r.rect) && r.rect.top() > row_top)
            })?;
            s.key("Tab", Modifiers::NONE, Key::Tab);
        }
        "picked-contour" => {
            s.click("Operation pocket");
            let pos = pathcraft_ui_egui::harness::contour_pos(s.shell(), "plate", 0)
                .ok_or("the drawing's contour is not on the canvas")?;
            s.click_at("3D view", pos, Modifiers::NONE);
            let pos = pathcraft_ui_egui::harness::contour_pos(s.shell(), "plate", 0)
                .ok_or("the drawing's contour is not on the canvas")?;
            s.hover_at("3D view", pos);
        }
        "picked-segment" => {
            let cut = pathcraft_engine::preview::MoveClass::Cut;
            let (_, pos) = pathcraft_ui_egui::harness::pickable_segment(s.h, cut)
                .ok_or("no cut segment to pick")?;
            s.click_at("3D view", pos, Modifiers::NONE);
            let (_, pos) = pathcraft_ui_egui::harness::pickable_segment(s.h, cut)
                .ok_or("no cut segment to pick")?;
            s.hover_at("3D view", pos);
        }
        "tree-bin" => {
            let bin = s.h.get_by_label("Remove operation face").rect().center();
            s.hover_at("job tree", bin);
        }
        "tree-drag" => {
            let to = s.tree_drop_point("Operation pocket", false);
            s.hold("Operation face", to);
        }
        // The contours where the window has drawn them.
        "geometry-mode" => {
            for curve in [0, 1] {
                let pos = pathcraft_ui_egui::harness::contour_pos(s.shell(), "plate", curve)
                    .ok_or("the drawing's contour is not on the canvas")?;
                s.click_at("3D view", pos, Modifiers::NONE);
            }
            s.key("next contour", Modifiers::NONE, Key::ArrowDown);
            let away = pathcraft_ui_egui::harness::empty_view_pos(s.shell()).ok_or("no canvas")?;
            s.hover_at("3D view", away);
            s.h.get_by_label(pathcraft_ui_egui::geometry_mode::SELECT_GEOMETRY)
                .scroll_to_me();
            s.h.run();
        }
        "geometry-region" | "geometry-region-profile" => {
            if name == "geometry-region" {
                let pos = pathcraft_ui_egui::harness::contour_pos(s.shell(), "plate", 1)
                    .ok_or("the drawing's contour is not on the canvas")?;
                s.click_at("3D view", pos, Modifiers::NONE);
            }
            let away = pathcraft_ui_egui::harness::empty_view_pos(s.shell()).ok_or("no canvas")?;
            s.hover_at("3D view", away);
        }
        "geometry-summary" => {
            s.h.get_by_label(pathcraft_ui_egui::geometry_mode::SELECT_GEOMETRY)
                .scroll_to_me();
            s.h.run();
        }
        // The click lands below the tree's rows, where the window has drawn them.
        "job-overview" => pathcraft_ui_egui::harness::click_tree_space(s),
        // The step down in view, its tooltip shown.
        "changed-fields" => {
            s.h.get_by_label("Step down (mm)").scroll_to_me();
            s.h.run();
            s.h.get_by_label("Step down (mm)").hover();
            s.h.run();
        }
        // The feeds' library buttons in view (M2d.9).
        "feeds-library" => {
            s.h.get_by_label("Load feeds from library").scroll_to_me();
            s.h.run();
        }
        // The drill's banner chips where the window has drawn them.
        "selection-filter" => {
            s.click(pathcraft_ui_egui::view3d::filter::PickKind::Circle.name());
        }
        "selection-filter-choosing" => {
            s.h.get_by_label(pathcraft_ui_egui::view3d::filter::PickKind::Circle.name())
                .hover();
            s.h.run();
        }
        // The pointer on the operation row's bin (M2f.2: the job tree deletes), its tooltip
        // shown.
        "editor-footer" => {
            s.h.get_by_label("Remove operation pocket").hover();
            s.h.run();
        }
        // The pointer on a ribbon button, its tooltip saying what the note beside it said
        // (M2d.3).
        "ribbon-quiet" | "ribbon-quiet-geometry" => {
            let button = match name {
                "ribbon-quiet" => "New job",
                _ => "Import part…",
            };
            s.h.get_by_label(button).hover();
            s.h.run();
        }
        // The pointer on the Tool field's label, its tooltip starting with its hint (M2d.3).
        "inspector-quiet" => {
            let field = s.h.get_by_label("Tool").rect();
            let left = s.shell().regions().inspector.left();
            let pos = eframe::egui::pos2(left + 24.0, field.center().y);
            s.hover_at("the Tool field's label", pos);
        }
        // The marked stepover in view, the footer below it.
        "editor-changed" => {
            s.h.get_by_label("Stepover (× Ø)").scroll_to_me();
            s.h.run();
        }
        "view-cube" => {
            s.h.get_by_label("Top front").hover();
            s.h.run();
        }
        "view-cube-menu" => s.click(pathcraft_ui_egui::view3d::VIEW_OPTIONS),
        // Playback at a step of the second operation, at the drawing size.
        "playback" => {
            s.click("Simulate");
            // Halfway through the profile's steps.
            let k = s
                .shell()
                .view()
                .playback()
                .and_then(|p| {
                    let t = &p.timeline;
                    let o = t.labels.iter().position(|l| l.starts_with("outline"))?;
                    let s = t.spans.iter().find(|s| s.op == Some(o))?;
                    Some(s.from + (s.to - s.from) / 2)
                })
                .ok_or("the playback has no span of the profile")?;
            if let Some(p) = s.h.state_mut().view_mut().playback_mut() {
                p.player.seek(k);
            }
            s.wait(20);
        }
        // Locate on the first finding, on the canvas at its drawing size.
        "failed-locate" => {
            s.click("Verify");
            s.click_first("Locate");
        }
        // The stock's fields in view.
        "stock-size" => {
            s.h.get_by_label("Part in stock Z").scroll_to_me();
            s.h.run();
        }
        "stock-margins" => {
            s.h.get_by_label("Margin (mm)").scroll_to_me();
            s.h.run();
        }
        // The pocket's lengths and feeds in inches in view (M2c.5).
        "inch-display" => {
            s.h.get_by_label("Plunge feed (in/min)").scroll_to_me();
            s.h.run();
        }
        // The origin's corner picker in view.
        "setup-origin" | "new-setup" => {
            s.h.get_by_label("Origin: top centre").scroll_to_me();
            s.h.run();
        }
        _ => {}
    }
    Ok(())
}

/// Works the shell to screen `name`; an error names the step that went wrong.
fn script(s: &mut Script<'_, '_>, name: &str) -> Result<(), String> {
    if !SCREENS.contains(&name) {
        return Err(format!("no screen {name:?}; the screens: {SCREENS:?}"));
    }
    use pathcraft_ui_egui::harness::PocketStage;
    let stage = match name {
        "start" => return Ok(()),
        "new-job" => {
            s.click("New job");
            return Ok(());
        }
        "import-failed" => {
            s.drop_files("Drop a part file", &[BROKEN_PATH]);
            return Ok(());
        }
        "params-error" => {
            s.click("Start a new job");
            pathcraft_ui_egui::harness::stp_params_error(s.h.state_mut());
            s.h.run();
            s.click("Messages");
            return Ok(());
        }
        "part-no-setup" => PocketStage::Part,
        "setup-no-ops" => PocketStage::Setup,
        "step-setup" => {
            return pathcraft_ui_egui::harness::build_part_setup(s, STEP_PATH);
        }
        "stock-over-travel" => {
            pathcraft_ui_egui::harness::build_part_setup(s, STEP_PATH)?;
            s.click("Messages");
            return Ok(());
        }
        "placement" | "placed" | "part-outside" | "placement-picker" | "op-library-tool"
        | "tree-folded-group" => PocketStage::Setup,
        "geometry-region-profile" => {
            s.pick_file("Open…", PROFILE_PATH);
            s.click("Operation profile");
            s.click(pathcraft_ui_egui::geometry_mode::SELECT_GEOMETRY);
            return Ok(());
        }
        // A new drill uses circles and contours, so its banner has a chip for each.
        "selection-filter" | "selection-filter-choosing" => {
            s.pick_file("Open…", NESTED_PATH);
            s.click("Toolpaths");
            s.click("Add drill");
            s.click(pathcraft_ui_egui::geometry_mode::SELECT_GEOMETRY);
            return Ok(());
        }
        "geometry-summary" | "geometry-mode" | "geometry-region" => {
            s.pick_file("Open…", NESTED_PATH);
            s.click("Operation outer");
            if name != "geometry-summary" {
                s.click(pathcraft_ui_egui::geometry_mode::SELECT_GEOMETRY);
            }
            return Ok(());
        }
        "tree-placeholders" => {
            s.click("New job");
            s.click("To do: import a part");
            return Ok(());
        }
        _ => PocketStage::Operation,
    };
    pathcraft_ui_egui::harness::build_pocket_job_to(s, PART_PATH, stage)?;
    match name {
        "setup" => s.click("Properties of top"),
        "tool-library" => s.click("Tool flat6"),
        "library-tool" => {
            s.click("Job");
            s.click(pathcraft_ui_egui::tool_library::OPEN);
            s.click("Library tool flat6.35");
        }
        "tree-tool-links" | "library-window" => {
            use pathcraft_ui_egui::tool_library::*;
            s.click("Job");
            s.click(OPEN);
            for id in ["flat6.35", "flat3"] {
                s.click(&format!("{TOOL_ROW}{id}"));
                s.click("Add to job");
            }
            s.click(CLOSE);
            s.click("Tool flat3");
            s.type_into("Tool description", "my 3 mm end mill");
            s.click("Apply tool");
            if name == "library-window" {
                s.click(OPEN);
                s.click(&format!("{TOOL_ROW}flat6.35"));
            }
        }
        "feeds-library" => {
            use pathcraft_ui_egui::tool_library::*;
            s.click("Job");
            s.click(OPEN);
            s.click(&format!("{TOOL_ROW}flat6.35"));
            s.click("Add to job");
            s.click(CLOSE);
            s.click("Operation pocket");
            s.choose("Tool", "flat6.35");
            s.click("Apply operation");
        }
        "tools-overview" | "tools-import-clash" => {
            s.click("Job");
            s.click(pathcraft_ui_egui::tool_library::OPEN);
            if name == "tools-import-clash" {
                s.click(pathcraft_ui_egui::tool_library::IMPORT);
            }
        }
        "machine" => s.click("Machine of the job"),
        "op-library-tool" => {
            s.click("Toolpaths");
            s.click("Add pocket");
            s.click("Tool");
        }
        "tree-calculate" => s.click("To do: calculate top"),
        "tree-one-setup" => {
            s.click("Calculate all");
            s.click("Unfold Properties of top");
            s.click("Operation pocket");
        }
        "tree-two-setups" => {
            s.click("Calculate all");
            s.click("Job");
            s.click("Add setup");
            pathcraft_ui_egui::harness::fill_new_setup(s, "flip", [80, 60, 15]);
            s.click("Add the setup");
            s.click("Setup flip");
        }
        "tree-structure" => {
            s.click("Calculate all");
            s.click("Operations of top");
        }
        "tree-properties" => {
            s.click("Unfold Properties of top");
            s.click("Stock of top");
        }
        "tree-folded-group" => {
            s.click("Properties of top");
            s.click("Fold Operations of top");
        }
        "tree-bin" | "tree-drag" | "tree-switched-off" => {
            s.click("Add facing");
            for (label, text) in [
                ("Operation name", "face"),
                ("Spindle (rpm)", "18000"),
                ("Cut feed (mm/min)", "1200"),
                ("Plunge feed (mm/min)", "300"),
            ] {
                s.type_into(label, text);
            }
            s.click("Add the operation");
            if name == "tree-switched-off" {
                s.click("Calculate all");
                s.click("Switch off operation face");
            }
            s.click("Operation face");
        }
        "tree-failed-operation" => {
            // A profile around the drawing's outside, whose cutter reaches x 76 mm, and the
            // pocket inside it; verified against the block moved to start at x 75 mm, which
            // only the profile cuts into.
            s.choose("Geometry part", "plate");
            s.click("Apply operation");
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
            s.click("Geometry");
            s.pick_file("Import part…", BLOCK_PATH);
            s.type_into("Position (mm) x", "75");
            s.click("Apply part");
            s.click("Properties of top");
            s.click("Advanced setup fields");
            s.choose("Verify against part", "block");
            s.click("Apply properties");
            s.click("Calculate all");
            s.click("Operation outline");
        }
        "program" => {
            s.click("Calculate all");
            s.click("Program of top");
        }
        "calculated" | "picked-segment" | "job-overview" | "view-cube" | "view-cube-menu" => {
            s.click("Calculate all")
        }
        "bottom-collapsed" | "panels-collapsed" => {
            use pathcraft_ui_egui::panels;
            s.click("Calculate all");
            s.click(panels::COLLAPSE_BOTTOM);
            if name == "panels-collapsed" {
                s.click(panels::COLLAPSE_TREE);
                s.click(panels::COLLAPSE_INSPECTOR);
            }
        }
        "exported" => {
            s.click("Calculate all");
            s.pick_file("Export G-code…", "/w/out/07-pocket-rect.nc");
        }
        "export-locked" => s.click("Program of top"),
        "recalculate" => {
            s.click("Calculate all");
            s.type_into("Cut feed (mm/min)", "1100");
            s.click("Apply operation");
            s.pick_file("Export G-code…", "/w/out/07-pocket-rect.nc");
        }
        // Each ribbon tab of the calculated job.
        "job-tab" | "geometry-tab" | "toolpaths-tab" | "ribbon-quiet" | "ribbon-quiet-geometry" => {
            s.click("Calculate all");
            let tab = match name {
                "job-tab" | "ribbon-quiet" => "Job",
                "geometry-tab" | "ribbon-quiet-geometry" => "Geometry",
                _ => "Toolpaths",
            };
            s.click(tab);
        }
        "verification-failed"
        | "verification-failed-messages"
        | "verified-with-warnings"
        | "failed-locate" => {
            // The pocket verified against a 100 × 60 × 20 mm block it cuts into. With two parts
            // the pocket names its own. With warnings: the block 10 mm lower, its top 5 mm
            // below the stock's, so the pocket stays above it and leaves the stock above the
            // part's top.
            s.choose("Geometry part", "plate");
            s.click("Apply operation");
            s.click("Geometry");
            s.pick_file("Import part…", BLOCK_PATH);
            let problems = s.shell().problem_lines();
            if !problems.is_empty() {
                return Err(format!("Import part: {problems:?}"));
            }
            if name == "verified-with-warnings" {
                s.click("Part block");
                s.type_into("Position (mm) z", "-10");
                s.click("Apply part");
            }
            s.click("Properties of top");
            s.click("Advanced setup fields");
            s.choose("Verify against part", "block");
            s.click("Apply properties");
            s.click("Calculate all");
            if name == "verification-failed-messages" {
                s.click("Messages");
            }
        }
        "out-of-date" => {
            s.click("Calculate all");
            s.type_into("Cut feed (mm/min)", "1100");
            s.click("Apply operation");
        }
        "missing-fields" => {
            s.click("Toolpaths");
            s.click("Add pocket");
            s.click("Add the operation");
            s.click("Messages");
        }
        "invalid-input" => {
            s.type_into("Cut feed (mm/min)", "fast");
            s.type_into("Step down (mm)", "inf");
            s.click("Apply operation");
            // The fields that cannot be read are listed in the Messages tab (M2b.3).
            s.click("Messages");
        }
        "playback" | "operation-alone" => {
            s.click("Add profile");
            for (label, text) in [
                ("Operation name", "outline"),
                ("Spindle (rpm)", "18000"),
                ("Cut feed (mm/min)", "1000"),
                ("Plunge feed (mm/min)", "300"),
                ("Bottom (mm)", "-4"),
                ("Step down (mm)", "2"),
            ] {
                s.type_into(label, text);
            }
            s.click("Add the operation");
            let problems = s.shell().problem_lines();
            if !problems.is_empty() {
                return Err(format!("Add the operation: {problems:?}"));
            }
            s.click("Calculate all");
            match name {
                // Simulate is the 3D view's (D62, M2f.6).
                "playback" => {}
                _ => {
                    s.open_menu("Operation outline");
                    s.click(pathcraft_ui_egui::view3d::SHOW_ONLY_OP);
                }
            }
        }
        "facing-editor" | "profile-editor" | "drill-editor" => {
            let kind = name.trim_end_matches("-editor");
            s.click("Toolpaths");
            s.click(&format!("Add {kind}"));
        }
        "part-editor" => s.click("Part plate"),
        "pocket-advanced" => s.click("Advanced operation fields"),
        "placement" | "placed" | "part-outside" | "placement-picker" => {
            s.click("Part plate");
            let x = if name == "part-outside" { "50" } else { "0" };
            let z = if name == "part-outside" { "15" } else { "0" };
            for (label, text) in [
                ("Position (mm) x", x),
                ("Position (mm) y", "0"),
                ("Position (mm) z", z),
            ] {
                s.type_into(label, text);
            }
            s.click("Apply part");
            // The presets are the Geometry tab's Place group (M2g.14).
            s.click("Geometry");
            match name {
                "placed" => s.click(pathcraft_ui_egui::placement::CENTRE_ON_TOP),
                "placement-picker" => {
                    s.click(pathcraft_ui_egui::placement::BACK_RIGHT);
                    s.click(pathcraft_ui_egui::placement::MIDDLE);
                }
                "part-outside" => s.click("Messages"),
                _ => {}
            }
        }
        "preferences" => {
            use pathcraft_ui_egui::prefs;
            s.click("Job");
            s.click(prefs::PREFERENCES);
            s.choose(prefs::TOOLTIPS, prefs::Tooltips::Long.text());
            s.choose(prefs::MACHINE, "generic-linuxcnc-400x300");
            s.choose(prefs::MATERIAL, "Wood");
            s.type_into(prefs::MATERIAL_NAME, "MDF");
        }
        "unsaved-prompt" => {
            s.click("Job");
            s.click("New job");
        }
        "undone" => {
            s.click("Job");
            s.click("Undo");
        }
        "setup-origin" => s.click("Origin of top"),
        "stock-size" => s.click("Stock of top"),
        "stock-margins" => {
            s.click("Job");
            s.click("Add setup");
            s.type_into("Setup name", "margins");
            s.choose_combo("Stock", "Part plus margins");
            s.choose("Stock part", "plate");
            s.type_into("Margin (mm)", "2");
        }
        "new-setup" => {
            s.click("Job");
            s.click("Add setup");
        }
        "editor-footer" => {
            s.type_into("Step down (mm)", "1.5");
            s.click("Plunge feed (mm/min)");
        }
        "changed-fields" => {
            s.type_into("Bottom (mm)", "-5");
            s.type_into("Step down (mm)", "1.5");
            s.click("Plunge feed (mm/min)");
        }
        "prefs-units" => {
            use pathcraft_ui_egui::prefs;
            s.click("Job");
            s.click(prefs::PREFERENCES);
            s.choose(prefs::UNITS, "Inches");
        }
        "inch-display" => {
            use pathcraft_ui_egui::prefs;
            s.click("Job");
            s.click(prefs::PREFERENCES);
            s.choose(prefs::UNITS, "Inches");
            s.click(prefs::APPLY);
            s.click("Toolpaths");
            s.click("Operation pocket");
            s.type_into("Step down (in)", "0.0625");
            s.click("Cut feed (in/min)");
        }
        "editor-changed" => {
            s.type_into("Stepover (× Ø)", "1.5");
            s.type_into("Step down (mm)", "1.5");
            s.click("Cut feed (mm/min)");
        }
        "invalid-values" => {
            s.type_into("Stepover (× Ø)", "1.5");
            s.type_into("Cut feed (mm/min)", "9000");
            s.click("Apply operation");
            // The marked fields in view.
            s.h.get_by_label("Stepover (× Ø)").scroll_to_me();
            s.h.run();
        }
        _ => {}
    }
    Ok(())
}

/// Presses Tab until `done` holds, at most 200 times.
fn tab_until(s: &mut Script<'_, '_>, done: impl Fn(&Script<'_, '_>) -> bool) -> Result<(), String> {
    for _ in 0..200 {
        if done(s) {
            return Ok(());
        }
        s.key("Tab", Modifiers::NONE, Key::Tab);
    }
    Err("Tab never reached the widget".to_owned())
}

/// A fresh render state with the 3D view's renderer installed.
fn render_state() -> Result<egui_wgpu::RenderState, String> {
    // The render state is built here, not by egui_kittest's default renderer, because that one
    // panics when there is no adapter.
    let setup = egui_kittest::wgpu::default_wgpu_setup();
    let instance = pollster::block_on(setup.new_instance());
    let state = pollster::block_on(egui_wgpu::RenderState::create(
        &egui_wgpu::WgpuConfiguration {
            wgpu_setup: setup,
            ..Default::default()
        },
        &instance,
        None,
        egui_wgpu::RendererOptions::PREDICTABLE,
    ))
    .map_err(|e| {
        format!(
            "no wgpu adapter to render with ({e}); a GPU driver or a software one (Mesa's \
             lavapipe or llvmpipe) is needed"
        )
    })?;
    pathcraft_ui_egui::view3d::gpu::install(&state)?;
    Ok(state)
}

/// A library file for the import's screen (M2d.7): the demo flat3 without its T number, and
/// a tool the demo library does not have.
fn their_tools() -> String {
    let mut lib = pathcraft_job::demo_library();
    lib.tools.truncate(1);
    let mut new = lib.tools[0].clone();
    lib.tools[0].tool.number = None;
    new.id = "flat3-long".to_owned();
    new.tool.name = "3 mm flat end mill, long reach".to_owned();
    new.tool.stickout = 35.0;
    new.tool.gauge_length = 75.0;
    new.demo = false;
    new.notes.clear();
    lib.tools.push(new);
    lib.to_json()
}

fn render(name: &str, out: &str, size: [f32; 2]) -> Result<(), String> {
    let state = render_state()?;
    let info = state.adapter.get_info();
    eprintln!(
        "snapshot: rendering {name} with {} ({:?})",
        info.name, info.backend
    );
    let renderer = egui_kittest::wgpu::WgpuTestRenderer::from_render_state(state);
    let mut host = MemHost::default();
    host.files.insert(PART_PATH.to_owned(), POCKET_DXF.to_vec());
    host.files.insert(BLOCK_PATH.to_owned(), BLOCK_STL.to_vec());
    let step = pathcraft_import::step::box_file([800.0, 450.0, 30.0], false);
    host.files.insert(STEP_PATH.to_owned(), step.into_bytes());
    host.files
        .insert(BROKEN_PATH.to_owned(), BROKEN_STL.to_vec());
    host.files
        .insert(THEIR_TOOLS.to_owned(), their_tools().into_bytes());
    host.files
        .insert(NESTED_PATH.to_owned(), NESTED_JOB.to_vec());
    host.files
        .insert("/w/nested/part.dxf".to_owned(), NESTED_DXF.to_vec());
    host.files
        .insert(PROFILE_PATH.to_owned(), PROFILE_JOB.to_vec());
    host.files
        .insert("/w/profile/part.dxf".to_owned(), PROFILE_DXF.to_vec());
    let mut shell = pathcraft_ui_egui::harness::shell_with(host).with_gpu_view();
    // The import's screen picks the library file through a dialog (M2d.7).
    if name == "tools-import-clash" {
        let dialog = pathcraft_ui_egui::harness::FakeDialog::default();
        dialog.pick(THEIR_TOOLS);
        shell = shell.with_dialog(Box::new(dialog));
    }
    // The tool library's screens with a settings store, as the app has, where the library is
    // kept (M2b.25); empty, so the demo tools show.
    // The preferences' screen with one too (M2c.4), where the preferences are kept, and the
    // feeds against the library (M2d.9), whose Save to library keeps it.
    if name.contains("tool")
        || name.contains("library")
        || matches!(name, "preferences" | "prefs-units" | "inch-display")
    {
        shell = shell.with_settings(Box::new(pathcraft_ui_egui::harness::MemSettings::default()));
    }
    // A file manager, as the app has, for the export toast's Show folder (M2b.23).
    shell = shell.with_file_manager(Box::new(pathcraft_ui_egui::harness::FakeFolders::default()));
    // Scripted in a tall window, as the UI tests are, so that long editors and their choices
    // fit; drawn at the harness's usual size.
    let mut h = Harness::builder()
        .with_size(TALL)
        .with_theme(eframe::egui::Theme::Dark)
        .renderer(renderer)
        .build_ui_state(
            |ui: &mut eframe::egui::Ui, shell: &mut Shell| shell.ui(ui),
            shell,
        );
    pathcraft_ui_egui::apply_style(&h.ctx);
    h.run();
    let mut s = Script::new(&mut h);
    script(&mut s, name)?;
    h.set_size(eframe::egui::Vec2::from(size));
    h.run();
    let mut s = Script::new(&mut h);
    pick(&mut s, name)?;
    let img = h.render()?;
    let rgb: Vec<u8> = img
        .as_raw()
        .as_chunks::<4>()
        .0
        .iter()
        .flat_map(|p| p.iter().take(3).copied())
        .collect();
    let png = encode_png(&Image {
        width: img.width(),
        height: img.height(),
        rgb,
    })?;
    std::fs::write(out, png).map_err(|e| format!("{out}: {e}"))?;
    eprintln!("snapshot: wrote {out} ({} × {})", img.width(), img.height());
    Ok(())
}

/// `WxH` in points, both at least 1 and at most 8192.
fn parse_size(text: &str) -> Result<[f32; 2], String> {
    let bad = || format!("--size {text:?}: give it as WxH, for example 800x600");
    let (w, h) = text.split_once('x').ok_or_else(bad)?;
    let w: u16 = w.parse().map_err(|_| bad())?;
    let h: u16 = h.parse().map_err(|_| bad())?;
    if !(1..=8192).contains(&w) || !(1..=8192).contains(&h) {
        return Err(bad());
    }
    Ok([f32::from(w), f32::from(h)])
}

fn run(args: &[String]) -> Result<(), String> {
    let (size, args) = match args {
        [flag, size, rest @ ..] if flag == "--size" => (parse_size(size)?, rest),
        _ => (SIZE, args),
    };
    match args {
        [flag, dir] if flag == "--all" => {
            std::fs::create_dir_all(dir).map_err(|e| format!("{dir}: {e}"))?;
            for name in SCREENS {
                let out = std::path::Path::new(dir).join(format!("{name}.png"));
                render(name, &out.to_string_lossy(), size)?;
            }
            Ok(())
        }
        [out] => render("start", out, size),
        [out, name] => render(name, out, size),
        _ => Err(format!(
            "usage: snapshot [--size WxH] <out.png> [screen] | snapshot [--size WxH] --all \
             <dir>; the screens: {SCREENS:?}"
        )),
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    // wgpu and the drivers below it may panic instead of returning an error, and so does the
    // harness when a scripted widget is missing.
    match std::panic::catch_unwind(|| run(&args)) {
        Ok(Ok(())) => ExitCode::SUCCESS,
        Ok(Err(e)) => {
            eprintln!("snapshot: {e}");
            ExitCode::FAILURE
        }
        Err(_) => {
            eprintln!("snapshot: the renderer failed (see the panic message above)");
            ExitCode::FAILURE
        }
    }
}
