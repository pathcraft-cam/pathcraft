//! M2.8: every UI action maps to a registry id, and no command is UI-only (the M2 exit
//! criterion). A script works every action of [`crate::actions::ACTIONS`] through the headless
//! harness by label; a recording `Dispatch` under the shell sees every command the shell runs.

use crate::BottomTab;
use crate::Dispatch;

use crate::RibbonTab;
use crate::Shell;
use crate::actions::ACTIONS;
use crate::actions::DROPS;
use crate::actions::FOLLOW;
use crate::actions::GESTURES;
use crate::actions::LOCAL;
use crate::actions::LOCAL_PREFIXES;
use crate::actions::ON_LEAVE;
use crate::actions::OPENERS;
use crate::actions::PLAYBACK;
use crate::actions::READS;
use crate::actions::ROWS;
use crate::actions::START;
use crate::files::Example;
use crate::files::FileKind;
use crate::files::RecentFiles;
use crate::harness::EngineDispatch;
use crate::harness::FakeDialog;
use crate::harness::FakeFolders;
use crate::harness::Harness;
use crate::harness::MemSettings;
use crate::harness::Script;
use crate::harness::SharedHost;
use crate::harness::TALL;
use crate::harness::harness_sized;
use crate::harness::library;
use pathcraft_engine::CommandError;
use pathcraft_engine::Registry;
use serde_json::Value;
use serde_json::json;
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::rc::Rc;

const POCKET_DXF: &[u8] = include_bytes!("../../../corpus/07-pocket-rect/part.dxf");
const BLOCK_STL: &[u8] = include_bytes!("../../../corpus/01-block/part.stl");
const POCKET_JOB: &[u8] = include_bytes!("../../../corpus/07-pocket-rect/job.json");
const PART_PATH: &str = crate::abs!("/w/plate.dxf");
/// A flat-bottom V-carving (corpus 32) for the inlay action (M5.40).
const INLAY_JOB: &[u8] = include_bytes!("../../../corpus/32-vcarve-flat-drawing/job.json");
const INLAY_DXF: &[u8] = include_bytes!("../../../corpus/32-vcarve-flat-drawing/part.dxf");
const INLAY_STL: &[u8] = include_bytes!("../../../corpus/32-vcarve-flat-drawing/part.stl");
const INLAY_JOB_PATH: &str = crate::abs!("/w/inlay/job.json");
const BLOCK_PATH: &str = crate::abs!("/w/block.stl");
/// An example of the start screen (M2b.5): the corpus job with its drawing beside it.
const EXAMPLE_JOB: &str = crate::abs!("/w/examples/07-pocket-rect/job.json");
const EXAMPLE_PART: &str = crate::abs!("/w/examples/07-pocket-rect/part.dxf");

/// The send host of the sessions (M2k.1): the cache folder in memory, and a start that starts
/// nothing (`send_tests` starts a stand-in sender).
struct NoteSend;

impl crate::send::SendHost for NoteSend {
    fn folder(&mut self) -> Result<String, String> {
        Ok(crate::abs!("/cache").to_owned())
    }

    fn start(&mut self, _program: &str, _args: &[String]) -> Result<(), String> {
        Ok(())
    }
}

/// One command as the engine saw it: id, params and result.
type Call = (String, Value, Result<Value, CommandError>);

/// The registry under the shell, recording every command it is asked to run, so the test sees
/// what reaches the engine independently of the shell's own log.
struct Recorder {
    inner: EngineDispatch,
    seen: Rc<RefCell<Vec<Call>>>,
}

impl Dispatch for Recorder {
    fn invoke(&mut self, id: &str, params: Value) -> Result<Value, CommandError> {
        let r = self.inner.invoke(id, params.clone());
        self.seen
            .borrow_mut()
            .push((id.to_owned(), params, r.clone()));
        r
    }
}

/// The job of [`crate::crossings_tests`]: a profile of a region of a drawing whose shapes
/// overlap.
static SIGN_JOB: std::sync::LazyLock<Vec<u8>> =
    std::sync::LazyLock::new(crate::crossings_tests::sign_job);

/// The example's pocket job on a machine with a laser head (M2m.3), its machine inline, beside
/// the example's drawing.
const LASER_JOB_PATH: &str = crate::abs!("/w/examples/07-pocket-rect/laser.json");
static LASER_JOB: std::sync::LazyLock<Vec<u8>> = std::sync::LazyLock::new(|| {
    let mut job: Value = serde_json::from_slice(POCKET_JOB).unwrap();
    let machine: Value = serde_json::from_str(include_str!(
        "../../../machines/generic-grbl-dc-laser-400x400.json"
    ))
    .unwrap();
    job["machine"] = json!({ "inline": machine });
    // Its spindle turns at most 12000 rpm.
    job["setups"][0]["operations"][0]["feeds"]["rpm"] = json!(12000);
    serde_json::to_vec(&job).unwrap()
});

fn input_files() -> SharedHost {
    SharedHost::with(&[
        (PART_PATH, POCKET_DXF),
        (BLOCK_PATH, BLOCK_STL),
        (EXAMPLE_JOB, POCKET_JOB),
        (EXAMPLE_PART, POCKET_DXF),
        (
            crate::crossings_tests::SIGN_PATH,
            crate::crossings_tests::SIGN_SVG.as_bytes(),
        ),
        (crate::crossings_tests::SIGN_JOB_PATH, &SIGN_JOB),
        (LASER_JOB_PATH, &LASER_JOB),
        (INLAY_JOB_PATH, INLAY_JOB),
        (crate::abs!("/w/inlay/part.dxf"), INLAY_DXF),
        (crate::abs!("/w/inlay/part.stl"), INLAY_STL),
    ])
}

/// The pocket's cut feed changed through its editor: the setup's program is out of date.
fn edit_feed(s: &mut Script<'_, '_>, feed: &str) {
    s.click("Operation pocket");
    s.type_into("Cut feed (mm/min)", feed);
    s.click("Apply operation");
}

/// Works every action of the table at least once (and each `on_failure` command), in an order
/// a user could: the pocket job, the tool library, the machine, the setup, operations, a
/// calculation that fails verification, passing ones, export, save and open, then the file
/// dialogs, the recent files and drops with a job open (M2b.5). The start screen's actions
/// need no job open, so each runs in a session of its own ([`START_SCREEN`]).
fn every_action(s: &mut Script<'_, '_>, dialog: &FakeDialog) {
    crate::harness::build_pocket_job(s, PART_PATH).unwrap();
    // The job tree's placeholder for the calculation (M2b.18): it shows the program and the
    // Toolpaths tab, and runs nothing.
    s.click("To do: calculate top");
    s.click("Operation pocket");

    // 3D selection (M2b.6): the drawing's contour picked in the view (a click on the canvas,
    // which runs nothing); Clear picks runs nothing.
    let pos = crate::harness::contour_pos(s.shell(), "plate", 0).unwrap();
    s.hover_at("hover in the 3D view", pos);
    s.click_at("click in the 3D view", pos, egui::Modifiers::NONE);
    s.click(crate::selection::CLEAR_PICKS);
    // The pocket's geometry chosen in the selection mode (M2d.1), which runs nothing: Select
    // geometry, the drawing's one contour removed by a click and added again by the keyboard,
    // a click beside it that does nothing, Cancel; again, removed and added by clicks, Done;
    // the editor's Apply sends what Done put into its form (here: what it had, all of the
    // drawing, so nothing).
    {
        use crate::geometry_mode::*;
        s.click(SELECT_GEOMETRY);
        let pos = crate::harness::contour_pos(s.shell(), "plate", 0).unwrap();
        s.click_at("click a contour in the 3D view", pos, egui::Modifiers::NONE);
        assert_eq!(
            s.shell().geometry_mode().unwrap().chosen,
            Vec::<usize>::new()
        );
        let empty = crate::harness::empty_view_pos(s.shell()).unwrap();
        s.click_at("click beside the contours", empty, egui::Modifiers::NONE);
        s.key("next contour", egui::Modifiers::NONE, egui::Key::ArrowDown);
        s.key("add the contour", egui::Modifiers::NONE, egui::Key::Space);
        assert_eq!(s.shell().geometry_mode().unwrap().chosen, [0]);
        s.click(CANCEL);
        s.click(SELECT_GEOMETRY);
        s.click_at("click a contour in the 3D view", pos, egui::Modifiers::NONE);
        s.click_at("click a contour in the 3D view", pos, egui::Modifiers::NONE);
        s.click(DONE);
        assert!(s.shell().geometry_mode().is_none());
        // The contour chosen is the one it had: nothing to apply, so no Apply.
        assert!(crate::harness::Queryable::query_by_label(&*s.h, "Apply operation").is_none());
    }

    // *Align with stock* (M2h.9): the drawing anchored at its front left, the Geometry tab's
    // *Align* opens its inspector there, and the button puts it in the 80 × 60 × 15 mm stock's
    // front left corner; anchored at its centre, back to (10, 10, 15) where the pocket job has
    // it, and the anchor back to file zero.
    s.click("Part plate");
    s.click(crate::anchor::GRID[0][0]);
    s.click("Geometry");
    s.click(crate::align::ALIGN);
    s.click(crate::align::ALIGN_WITH_STOCK);
    s.click(crate::anchor::GRID[1][1]);
    s.click(crate::align::ALIGN_WITH_STOCK);
    s.click(crate::anchor::FILE_ZERO);

    // The job's tools in the job tree (M2b.17): the tool described and renamed, a second tool added and
    // removed (Delete in its editor's footer, M2d.6), a third one started and cancelled.
    s.click("Job");
    s.click(crate::job_tree::TOOLS);
    s.click("Tool flat6");
    s.type_into("Tool description", "6 mm flat end mill");
    s.click("Apply tool");
    // Renamed and back (M2c.1): its operations follow, through `job.references`.
    s.type_into("Tool name", "endmill6");
    s.click("Apply tool");
    s.type_into("Tool name", "flat6");
    s.click("Apply tool");
    s.click("Add tool");
    for (label, text) in [
        ("Tool name", "spare"),
        ("Tool description", "3 mm flat"),
        ("Cutter diameter (mm)", "3"),
        ("Flute length (mm)", "12"),
        ("Shank diameter (mm)", "3"),
        ("Stickout (mm)", "20"),
        ("Gauge length (mm)", "60"),
        ("Flutes", "2"),
    ] {
        s.type_into(label, text);
    }
    s.click("Add the tool");
    s.click("Tool spare");
    s.click("Remove tool spare");
    s.click("Add tool");
    s.click(crate::editors::CLOSE_NEW_TOOL);
    // The user's library (M2b.25) in its window (M2d.8): a demo tool copied into the job and
    // removed from the library; the job's copy, not in the library then, saved back; an
    // operation's feeds loaded from and saved to its preset (changing the library tool), the
    // job tool reset from the library and undone, then updated into the library after the
    // prompt's Cancel; the job's own tool saved to the library.
    {
        use crate::tool_library::*;
        s.click(OPEN);
        s.click("Library tool flat6.35");
        s.click("Add to job");
        s.click(edit::DELETE);
        s.click(edit::CONFIRM_DELETE);
        s.click(CLOSE);
        s.click("Tool flat6.35");
        s.click("Save to library");
        // The pocket with the library's tool (M2d.9): its feeds differ from the tool's library
        // preset for aluminium; loaded and applied, then a cut feed of its own saved to the
        // library after the prompt's Cancel (the job unchanged, its pending edit cancelled);
        // the two applies undone.
        {
            use crate::editors::*;
            s.click("Operation pocket");
            s.choose("Tool", "flat6.35");
            s.click("Apply operation");
            s.click(LOAD_FEEDS);
            s.click("Apply operation");
            s.type_into("Cut feed (mm/min)", "1700");
            // Leaving the field checks it (`job.validate`), before the prompt opens.
            s.key("leave the cut feed", egui::Modifiers::NONE, egui::Key::Tab);
            s.click(SAVE_FEEDS);
            s.click(CANCEL_SAVE_FEEDS);
            s.click(SAVE_FEEDS);
            s.click(CONFIRM_SAVE_FEEDS);
            s.click("Reset all: operation");
            s.click("Job");
            s.click("Undo");
            s.click("Undo");
            s.click("Tool flat6.35");
        }
        let mine = || Link::From {
            library: "My tools".to_owned(),
        };
        // The feeds saved to the library came into the job with the refresh that follows a
        // library's change; that refresh was undone with the applies, so the copy differs
        // from its library tool until the next refresh (M2i.7).
        assert_eq!(
            s.shell().tool_link("flat6.35"),
            Some(Link::NotRefreshed {
                library: "My tools".to_owned()
            })
        );
        // A tool of the job's own saved to the library is from it afterwards; *Detach from
        // library* makes it the job's alone again (M2i.7).
        s.click("Tool flat6");
        s.click("Save to library");
        assert_eq!(s.shell().tool_link("flat6"), Some(mine()));
        s.click(DETACH);
        assert_eq!(s.shell().tool_link("flat6"), Some(Link::NotInLibrary));
    }
    // Library files (M2d.7), in the window opened from the Job tab: the library exported;
    // imported with a tool removed (merged at once); with a tool's T number cleared or
    // changed, imported again: the prompt's answers, each with a new tool where it needs one
    // to store anything, and its Cancel. Then the window from the new tool editor.
    {
        use crate::tool_library::*;
        s.click("Job");
        // Nothing selected: the window is not modal (M2i.5), and a job tool's editor beside
        // it has fields of the same names.
        crate::harness::click_tree_space(s);
        s.click(OPEN);
        dialog.pick(crate::abs!("/w/tools.json"));
        s.click(EXPORT);
        s.click("Library tool ball6.35");
        s.click(edit::DELETE);
        s.click(edit::CONFIRM_DELETE);
        dialog.pick(crate::abs!("/w/tools.json"));
        s.click(IMPORT);
        s.click("Library tool flat3");
        s.type_into("Tool number (T)", "");
        s.click(edit::APPLY);
        dialog.pick(crate::abs!("/w/tools.json"));
        s.click(IMPORT);
        s.click(TAKE_THEIRS);
        s.click("Library tool flat3");
        s.type_into("Tool number (T)", "9");
        s.click(edit::APPLY);
        // The window's own actions (M2i.5): the tool duplicated; an edit of the copy left
        // unapplied, which closing PathCraft asks about: kept open once, then applied.
        s.click(edit::DUPLICATE);
        s.type_into("Tool description", "a spare");
        let close = |s: &mut Script<'_, '_>| {
            if let Some(v) = s.h.input_mut().viewports.get_mut(&egui::ViewportId::ROOT) {
                v.events.push(egui::ViewportEvent::Close);
            }
            s.wait(2);
        };
        close(s);
        s.click(edit::STAY_OPEN);
        close(s);
        s.click(edit::APPLY_EDITS);
        s.click("Library tool ball6.35");
        s.click(edit::DELETE);
        s.click(edit::CONFIRM_DELETE);
        dialog.pick(crate::abs!("/w/tools.json"));
        s.click(IMPORT);
        s.click(KEEP_MINE);
        dialog.pick(crate::abs!("/w/tools.json"));
        s.click(IMPORT);
        s.click(KEEP_BOTH);
        dialog.pick(crate::abs!("/w/tools.json"));
        s.click(IMPORT);
        s.click(crate::basics::CANCEL);
        s.click(CLOSE);
        s.click("Add tool");
        s.click(FROM_LIBRARY);
        s.click(CLOSE);
        s.click(crate::editors::CLOSE_NEW_TOOL);
    }

    // The machine: another one from the library, undone, redone and undone.
    s.click(crate::job_tree::MACHINE);
    s.choose("Machine", "generic-linuxcnc-400x300");
    s.click("Job");
    s.click("Undo");
    s.click("Redo");
    s.click("Undo");

    // The machine editors (M2n.1): the job's library machine put into the job, renamed and
    // applied, and saved to the machine library under that id of its own; a rotary axis added
    // to its form and taken away, which runs nothing. The machine library's window: the
    // user's machine shown, renamed and applied; duplicated and reset; a new machine started
    // and dropped; the window closed. The job's two edits undone.
    {
        use crate::machine_library::*;
        s.click(crate::job_tree::MACHINE);
        s.click(EDIT_IN_JOB);
        s.type_into("Machine id", "shop-router");
        s.click(APPLY_INLINE);
        s.click(SAVE_TO_LIBRARY);
        s.click(&format!("{ADD_ROTARY}A"));
        s.click(&format!("{REMOVE_AXIS}A"));
        s.click(OPEN);
        s.click(&format!("{ROW}shop-router"));
        s.type_into("Machine name", "Shop router");
        s.click(APPLY);
        s.click(DUPLICATE);
        s.click(RESET);
        s.click(NEW);
        s.click(RESET);
        s.click(CLOSE);
        s.click("Job");
        s.click("Undo");
        s.click("Undo");
    }

    // The setup's clearance, changed and undone (its node opens the setup's editor at the
    // clearance); a second setup, added and removed.
    s.click("Clearance of top");
    s.type_into("Safe Z (mm)", "30");
    s.click(crate::editors::APPLY_PROPERTIES);
    s.click("Undo");
    s.click("Add setup");
    crate::harness::fill_new_setup(s, "extra", [10, 10, 10]);
    s.click("Add the setup");
    // Removed with the bin on its row (M2f.2).
    s.click("Setup extra");
    s.click("Remove setup extra");

    // A facing pass: added with a tool of the library (M2b.18: the tool copied with it in one
    // job.edit) and undone; added with the job's tool, moved, changed, changed to the library
    // tool and removed.
    let facing_feeds = |s: &mut Script<'_, '_>| {
        for (label, text) in [
            ("Spindle (rpm)", "18000"),
            ("Cut feed (mm/min)", "1200"),
            ("Plunge feed (mm/min)", "300"),
        ] {
            s.type_into(label, text);
        }
    };
    const FLAT3: &str = "flat3 (from your tool library, demo)";
    s.click("Toolpaths");
    s.click("Add facing");
    s.choose("Tool", FLAT3);
    facing_feeds(s);
    s.click("Add the operation");
    s.click("Job");
    s.click("Undo");
    s.click("Toolpaths");
    s.click("Add facing");
    facing_feeds(s);
    s.click("Add the operation");
    // The run order in the job tree (M2c.7): the keys, and the facing's row dragged before the
    // pocket and back after it.
    s.key(
        crate::job_tree::MOVE_UP,
        egui::Modifiers::ALT,
        egui::Key::ArrowUp,
    );
    s.key(
        crate::job_tree::MOVE_DOWN,
        egui::Modifiers::ALT,
        egui::Key::ArrowDown,
    );
    let first = s.tree_drop_point("Operation pocket", false);
    s.drag(crate::job_tree::DRAG_OP, "Operation facing", first);
    let last = s.tree_drop_point("Operation pocket", true);
    s.drag(crate::job_tree::DRAG_OP, "Operation facing", last);
    s.type_into("Cut feed (mm/min)", "1100");
    s.click("Apply operation");
    s.choose("Tool", FLAT3);
    s.click("Apply operation");
    // Its In program switch (M2d.4, M2g.2): switched off, and on again with P on the selected
    // operation; its eye hides it in the 3D view and shows it again with H, running nothing.
    s.click("Switch off operation facing");
    s.key(
        crate::job_tree::SWITCH_ON_OP,
        egui::Modifiers::NONE,
        egui::Key::P,
    );
    s.click("Hide operation facing");
    s.key(
        crate::job_tree::SHOW_OP,
        egui::Modifiers::NONE,
        egui::Key::H,
    );
    // The bin on its row; undone, then the Delete key on its selected row.
    s.click("Remove operation facing");
    s.click("Job");
    s.click("Undo");
    s.click("Operation facing");
    s.key(
        crate::job_tree::REMOVE_OP,
        egui::Modifiers::NONE,
        egui::Key::Delete,
    );

    // Verification fails: the pocket verified against the 100 × 60 × 20 mm block, which it
    // cuts into. Both Calculate actions then ask sim.render_png for the findings' points.
    s.click("Operation pocket");
    s.choose("Geometry part", "plate");
    s.click("Apply operation");
    s.click("Geometry");
    s.pick_file("Import part…", BLOCK_PATH);
    // A second setup with a facing pass: the program bar's Calculate setup shows only while
    // the job has more than one setup (M2b.19; with one, Calculate all is the same action).
    s.click("Job");
    s.click("Add setup");
    crate::harness::fill_new_setup(s, "second", [20, 20, 10]);
    s.click("Add the setup");
    s.click("Toolpaths");
    s.click("Add facing");
    for (label, text) in [
        ("Operation name", "face2"),
        ("Bottom (mm)", "-0.5"),
        ("Spindle (rpm)", "18000"),
        ("Cut feed (mm/min)", "1200"),
        ("Plunge feed (mm/min)", "300"),
    ] {
        s.type_into(label, text);
    }
    s.click("Add the operation");
    // Copies of an operation (M2l.16), each undone: the Operation group's *Duplicate
    // operation*, Ctrl+D on the selected operation, and *Copy to setup…*'s prompt, cancelled
    // once, then its setup's button.
    {
        use crate::Selection;
        use crate::op_copy::*;
        s.click("Operation pocket");
        s.click("Toolpaths");
        s.click(DUPLICATE);
        assert_eq!(s.shell().selection(), &Selection::Op("pocket-copy".into()));
        s.key(DUPLICATE, egui::Modifiers::COMMAND, egui::Key::D);
        assert_eq!(
            s.shell().selection(),
            &Selection::Op("pocket-copy-copy".into())
        );
        s.click("Job");
        s.click("Undo");
        s.click("Undo");
        s.click("Operation pocket");
        s.click("Toolpaths");
        s.click(COPY_TO_SETUP);
        s.click(CANCEL);
        s.click(COPY_TO_SETUP);
        s.click(&format!("{COPY_INTO}second"));
        let j = s.shell().job().cloned().unwrap();
        assert_eq!(j["setups"][1]["operations"][1]["id"], "pocket-copy");
        s.click("Job");
        s.click("Undo");
    }
    // With two parts in the job, a setup names the one it is verified against (an Advanced
    // field).
    s.click("Setup second");
    if crate::harness::Queryable::query_by_label(&*s.h, "Verify against part").is_none() {
        s.click("Advanced setup fields");
    }
    s.choose("Verify against part", "block");
    s.click("Apply setup");
    s.click("Setup top");
    s.choose("Verify against part", "block");
    s.click("Apply setup");
    // Nothing calculated yet: the program bar's Calculate setup (the status bar has no
    // button, D62; M2g.10).
    s.click("Calculate setup");
    // An edit leaves the failing program out of date: the bar calculates the setup again,
    // and its verdict points to the findings (no command).
    edit_feed(s, "990");
    s.click("Calculate setup");
    let verdict = s.shell().program_bar().map(|b| b.state).unwrap_or_default();
    assert!(
        verdict.starts_with(crate::program_bar::VERIFICATION_FAILED),
        "{verdict}"
    );
    s.click(&verdict);
    // Out of date again: the bar's Calculate all.
    edit_feed(s, "980");
    s.click("Calculate all");
    // Out of date again: Export asks first (D61); *Recalculate* fails verification and exports
    // nothing.
    edit_feed(s, "970");
    s.click("Export G-code…");
    s.click(crate::export::RECALCULATE);
    s.click("Calculate all");
    // Locate on a finding opens playback of the failing program at its step (M2b.13), with
    // the oracle's stocks there; the same from a message at a finding's point.
    s.click("Verify");
    s.click_first("Locate");
    s.click("Close playback");
    let point = s
        .shell()
        .verify_report()
        .and_then(|r| r.findings.iter().find_map(|f| f.point));
    let setup = s.shell().selected_setup().map(str::to_owned);
    if let (Some(at), Some(setup)) = (point, setup) {
        let shell = s.h.state_mut();
        shell.begin(crate::messages::Scope::Calc(setup));
        shell.msgs.push(
            pathcraft_engine::Severity::Error,
            "gouge",
            "the cutter reaches into the part",
            Some(pathcraft_engine::Location::Point { at }),
            Some("job.run"),
        );
    }
    s.click("Messages");
    s.click(crate::messages::SHOW_PLACE);
    s.click("Close playback");
    // The failure is in the Messages tab (and its toast); clearing it runs nothing.
    s.click("Messages");
    s.click("Clear messages");
    // Judged against its fixed model with gouges, the setup offers its drawing (M2l.13): one
    // `job.edit` removes its `verify_part`.
    s.click("Verify");
    s.click(crate::bottom_panel::JUDGE_AGAINST_DRAWING);
    // That, the three feed edits and the setup's verification against the block, undone.
    s.click("Job");
    for _ in 0..5 {
        s.click("Undo");
    }
    s.click("Setup second");
    s.click("Remove setup second");
    // The Arrange group (M2e.6) on the block: each turn and mirror one `part.transform`; Lay
    // flat's mode, a click beside the block that runs nothing, Escape, Cancel, and a click on a
    // face that turns it down; Move / turn's (M2e.7). The block is deleted after.
    s.click("Part block");
    // The block's anchor (D87, M2g.15): each cell, level and File zero one `job.edit`; the
    // part's editor reads where the anchor is with `part.pose`.
    // The levels from the top down first, so each one changes the anchor.
    let levels = crate::anchor::LEVELS.into_iter().rev();
    for label in levels.chain(crate::anchor::GRID.into_iter().flatten()) {
        s.click(label);
    }
    s.click(crate::anchor::FILE_ZERO);
    // *Replace file…* (M2n.3) with the file the part reads already: one `part.replace`.
    s.pick_file(crate::replace_file::REPLACE_FILE, BLOCK_PATH);
    s.click("Geometry");
    for label in crate::arrange::STEPS {
        s.click(label);
    }
    s.click(crate::arrange::LAY_FLAT);
    let empty = crate::harness::empty_view_pos(s.shell()).unwrap();
    s.click_at("click beside the block", empty, egui::Modifiers::NONE);
    s.key("Escape", egui::Modifiers::NONE, egui::Key::Escape);
    s.click(crate::arrange::LAY_FLAT);
    s.click(crate::lay_flat::CANCEL);
    s.click(crate::arrange::LAY_FLAT);
    let face = [
        [0.0, 0.0, 1.0],
        [0.0, 0.0, -1.0],
        [1.0, 0.0, 0.0],
        [0.0, -1.0, 0.0],
    ]
    .into_iter()
    .find_map(|n| crate::harness::face_pos(s.h.state_mut(), "block", n))
    .unwrap();
    s.click_at(crate::lay_flat::CLICK_FACE, face, egui::Modifiers::NONE);
    // Lay flat again, by a row of the banner's list (M2h.8): one `part.transform`.
    s.click(crate::arrange::LAY_FLAT);
    let row =
        s.h.state_mut()
            .lay_flat_rows()
            .first()
            .map(|r| r.0.clone())
            .unwrap();
    s.click(&row);
    // Move / turn (M2e.7): the mode; a drag of the X arrow, which runs nothing; Done, one
    // `part.transform`; Escape and Cancel, which run nothing.
    s.click(crate::move_turn::MOVE_TURN);
    let [from, tip] = s.shell().view().handles().unwrap().arrows[0].unwrap();
    let at = from.lerp(tip, 0.5);
    let dir = (tip - from).normalized();
    s.drag_canvas(
        crate::move_turn::DRAG_MOVE,
        &[at, at + dir * 75.0, at + dir * 150.0],
        egui::Modifiers::NONE,
    );
    s.click(crate::move_turn::DONE);
    s.click(crate::move_turn::MOVE_TURN);
    s.key("Escape", egui::Modifiers::NONE, egui::Key::Escape);
    s.click(crate::move_turn::MOVE_TURN);
    s.click(crate::move_turn::CANCEL);
    s.click("Part block");
    s.click("Remove part block");
    // The Nest group (M5.20): the nesting editor, closed with nothing sent; opened again, its
    // Nest, one `job.nest`, which Undo takes back.
    s.click(crate::nest::NEST);
    s.click(crate::nest::CLOSE);
    s.click(crate::nest::NEST);
    s.click(crate::nest::APPLY);
    s.click("Job");
    s.click("Undo");

    // Passing calculations, the view, export.
    s.click("Calculate all");
    // The view reloads by itself (no *Reload view*, M2b.21); an operation's row shows it alone
    // in the 3D view, or all of them again: a mask, no command.
    s.open_menu("Operation pocket");
    s.click(crate::view3d::SHOW_ONLY_OP);
    s.open_menu("Operation pocket");
    s.click(crate::view3d::SHOW_ALL_OPS);
    // The setup's program node (M2b.17): its G-code and findings in the bottom panel.
    s.click("Program of top");
    s.click(crate::editors::SHOW_GCODE);
    s.click(crate::editors::SHOW_REPORT);

    // Simulate, the program bar's (M2g.10).
    s.click(crate::view3d::SIMULATE);
    s.click("Close playback");
    s.click("Job");

    // Playback (M2.6): Simulate (at step 0, M2b.22), the end with the stock following it
    // (`sim.advance`, M2e.2), a step back and on, the start, playing a few frames.
    s.click("Simulate");
    s.click("End");
    s.wait(3);
    s.click("Back");
    s.click(crate::view3d::playback::FORWARD);
    s.click("Start");
    s.click_frames("Play", 3);
    s.click_frames("Pause", 2);
    s.click("End");
    s.click("Simulated stock");
    s.click("Simulated stock");
    s.click("Close playback");

    dialog.pick(crate::abs!("/w/out.nc"));
    s.click("Export G-code…");
    // The toast names the file written; *Show folder* asks the file manager (M2b.23).
    s.click(crate::export::SHOW_FOLDER);
    // A name without an extension gets .nc.
    dialog.pick(crate::abs!("/w/out2"));
    s.click("Export G-code…");
    s.click(crate::export::DISMISS);
    // D61: an edit leaves the program out of date and Export asks first: *Cancel* exports
    // nothing; *Recalculate* calculates the setup, then exports the new program through the
    // dialog.
    edit_feed(s, "1100");
    s.click("Export G-code…");
    s.click(crate::export::CANCEL);
    dialog.pick(crate::abs!("/w/out4.nc"));
    s.click("Export G-code…");
    s.click(crate::export::RECALCULATE);
    // Send to machine (M2k.1, D148): the program written to the cache folder as Export
    // writes it, then the sender started (the session's host notes it, starting nothing).
    s.click("Job");
    s.click(crate::send::SEND);

    // Save as, Save, Open: the native dialogs pick the paths (M2b.5).
    s.click("Job");
    dialog.pick(crate::abs!("/w/job.json"));
    s.click("Save as…");
    s.click("Save");
    dialog.pick(crate::abs!("/w/job.json"));
    s.click("Open…");
    dialog.pick(crate::abs!("/w/job2"));
    s.click("Save as…");
    dialog.pick(crate::abs!("/w/job.json"));
    s.click("Open…");
    // The recent files, from the Job tab's menu: the job opens at once while nothing is
    // unsaved.
    s.click("Open recent");
    s.click(&format!(
        "Recent job: job.json in {}/w",
        crate::harness::DRIVE
    ));
    s.click("Geometry");
    dialog.pick(PART_PATH);
    s.click("Import part…");
    // Over the unsaved import the recent job waits on the prompt (M2b.14), whose Don't save
    // discards the import; then the drawing is imported into the job again.
    s.click("Job");
    s.click("Open recent");
    s.click(&format!(
        "Recent job: job.json in {}/w",
        crate::harness::DRIVE
    ));
    s.click(crate::basics::DONT_SAVE);
    // Dropped onto the window: a job file opens at once while nothing is unsaved.
    s.drop_files("Drop a job file", &[crate::abs!("/w/job.json")]);
    s.click("Open recent");
    s.click(&format!(
        "Recent part: plate.dxf in {}/w",
        crate::harness::DRIVE
    ));
    // Over unsaved edits a dropped job file waits on the prompt with the parts dropped with
    // it; Don't save opens the job and imports the part into it.
    s.drop_files("Drop a job file", &[crate::abs!("/w/job.json"), BLOCK_PATH]);
    s.click(crate::basics::DONT_SAVE);
    // Save changes saves the job to its file, then starts the new job.
    s.click("New job");
    s.click(crate::basics::SAVE_CHANGES);
    // A part dropped without a job file is imported into the open job; Don't save before a
    // new job discards it.
    s.drop_files("Drop a part file", &[BLOCK_PATH]);
    s.click("New job");
    s.click(crate::basics::DONT_SAVE);
    // Save changes for a job without a file asks where (Save as…), then opens the dropped
    // job and imports the dropped part into it.
    s.drop_files("Drop a part file", &[PART_PATH]);
    dialog.pick(crate::abs!("/w/job3.json"));
    s.drop_files("Drop a job file", &[crate::abs!("/w/job.json"), PART_PATH]);
    s.click(crate::basics::SAVE_CHANGES);

    // The bottom panel's other tabs, for their buttons; they run nothing.
    s.click("Calculate all");
    s.click("G-code");
    s.click("Commands");
    s.click("Verify");

    // *Close job* (M2i.1): over the unsaved import it waits on the prompt, whose Save changes
    // saves the job to its file and closes it; a saved job closes at once; Don't save closes
    // one with an unsaved import, its edits dropped.
    s.click("Job");
    s.click(crate::ribbon::CLOSE_JOB);
    s.click(crate::basics::SAVE_CHANGES);
    dialog.pick(crate::abs!("/w/job.json"));
    s.click("Open…");
    s.click(crate::ribbon::CLOSE_JOB);
    dialog.pick(crate::abs!("/w/job.json"));
    s.click("Open…");
    s.drop_files("Drop a part file", &[BLOCK_PATH]);
    s.click("Job");
    s.click(crate::ribbon::CLOSE_JOB);
    s.click(crate::basics::DONT_SAVE);
    // An inlay (M5.40): a flat-bottom carving's *Make an inlay plug…* opens the inlay form,
    // whose *Close* sends nothing; opened again, *Add the plug* checks the job and sends one
    // `job.edit`.
    dialog.pick(INLAY_JOB_PATH);
    s.click("Open…");
    s.click("Operation carve");
    s.click(crate::inlay::MAKE_PLUG);
    s.click(crate::editors::inlay_form::CLOSE);
    s.click("Operation carve");
    s.click(crate::inlay::MAKE_PLUG);
    s.type_into("Glue gap (mm)", "0.5");
    s.type_into("Plug depth (mm)", "4");
    s.type_into("Margin (mm)", "12");
    s.click(crate::editors::inlay_form::ADD);
    s.click(crate::inlay::SHOW_POCKET);
    s.click("Undo");
    // A job open again, which the replay below compares with the shell's.
    s.click(crate::ribbon::CLOSE_JOB);
    dialog.pick(crate::abs!("/w/job.json"));
    s.click("Open…");
}

/// A button whose label is built from data: a row of a list (tools, parts, operations: they
/// select), a G-code line or file tab, or a collapsible group of findings or messages.
fn is_row(label: &str) -> bool {
    let gcode_line = label
        .trim_start()
        .split_once("  ")
        .is_some_and(|(n, _)| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
    let gcode_file = label.starts_with('T') && label.ends_with(" lines)");
    let group = ["Info (", "Notes (", "Earlier ("]
        .iter()
        .any(|g| label.starts_with(g));
    label.contains(" · ") || gcode_line || gcode_file || group
}

/// What one session of the script did: the steps, the buttons shown, the shell's log, what
/// reached the engine, the files at the end and the job the shell shows.
struct Session {
    start: usize,
    steps: Vec<crate::harness::Step>,
    buttons: BTreeSet<String>,
    log: Vec<crate::CommandRecord>,
    seen: Vec<Call>,
    files: BTreeMap<String, Vec<u8>>,
    job: Option<Value>,
    /// The folders the file manager was asked to show (M2b.23).
    folders: Vec<String>,
}

/// Runs `script` on a fresh shell over the recording engine, the input files, a fake dialog
/// and a settings store holding `recent`.
fn session(recent: &RecentFiles, script: impl FnOnce(&mut Script<'_, '_>, &FakeDialog)) -> Session {
    session_with(recent, None, script)
}

/// [`session`] with an autosave store (M2i.10).
fn session_with(
    recent: &RecentFiles,
    autosave: Option<crate::harness::MemAutosave>,
    script: impl FnOnce(&mut Script<'_, '_>, &FakeDialog),
) -> Session {
    let files = input_files();
    let seen = Rc::new(RefCell::new(Vec::new()));
    let recorder = Recorder {
        inner: EngineDispatch::over(Box::new(files.clone()), library()),
        seen: Rc::clone(&seen),
    };
    let dialog = FakeDialog::default();
    let folders = FakeFolders::default();
    let settings = MemSettings::over(&files);
    // A G-code sender for *Send to machine* (M2k.1).
    settings.store.borrow_mut().insert(
        crate::prefs::PREFS_NAME.into(),
        serde_json::to_vec(&json!({
            "schema": crate::prefs::PREFS_SCHEMA,
            "sender": "sender {file}",
        }))
        .unwrap_or_default(),
    );
    if !recent.entries().is_empty() {
        settings
            .store
            .borrow_mut()
            .insert(crate::files::RECENT_NAME.into(), recent.to_bytes());
    }
    let example = Example {
        name: "07-pocket-rect".into(),
        job: EXAMPLE_JOB.into(),
        notes: String::new(),
        ..Example::default()
    };
    let shell = Shell::new(Box::new(recorder))
        .with_dialog(Box::new(dialog.clone()))
        .with_settings(Box::new(settings))
        .with_file_manager(Box::new(folders.clone()))
        .with_send_host(Box::new(NoteSend))
        .with_examples(vec![example], None);
    let shell = match autosave {
        Some(a) => shell.with_autosave(Box::new(a)),
        None => shell,
    };
    let mut h: Harness<'_, Shell> = harness_sized(shell, TALL);
    let start = h.state().log().len();
    let mut s = Script::new(&mut h);
    script(&mut s, &dialog);
    let steps = s.steps;
    let buttons = s.buttons;
    let log = h.state().log().to_vec();
    let seen: Vec<Call> = seen.borrow().clone();
    Session {
        start,
        steps,
        buttons,
        log,
        seen,
        files: files.files(),
        job: h.state().job().cloned(),
        folders: folders.shown.borrow().clone(),
    }
}

/// The start screen's actions (M2b.5), each in a session of its own because each opens a job
/// and the screen shows only while none is open: a new job, a job from the dialog, a part from
/// the dialog (into a new job), an example, a part dropped without a job, a recent part, and the
/// 3D view's empty states of a new job, which need one without a part (M2b.10).
type StartScript = fn(&mut Script<'_, '_>, &FakeDialog);
const START_SCREEN: [StartScript; 11] = [
    // A step on the start screen first, so that its buttons are among those seen (the main
    // script's first step is a click on New job, which leaves it).
    |s, _| {
        s.wait(1);
        s.click("Start a new job");
    },
    |s, d| {
        d.pick(EXAMPLE_JOB);
        s.click("Open a job…");
    },
    // A drawing imported, its anchor on its page and back to its box (M2m.13): the sign's SVG
    // names its page.
    |s, d| {
        d.pick(crate::crossings_tests::SIGN_PATH);
        s.click("Import a part…");
        let id = s.shell().job().unwrap()["parts"][0]["id"]
            .as_str()
            .unwrap()
            .to_owned();
        s.click(&format!("Part {id}"));
        s.click(crate::anchor::PAGE);
        s.click(crate::anchor::PAGE);
    },
    |s, _| s.click("Example: 07-pocket-rect"),
    |s, _| s.drop_files("Drop a part file", &[PART_PATH]),
    |s, _| {
        s.click(&format!(
            "Recent part: plate.dxf in {}/w",
            crate::harness::DRIVE
        ))
    },
    // The 3D view's empty states of a new job (M2b.10): the part from the dialog, a setup,
    // the way to the operations.
    |s, d| {
        s.click("Start a new job");
        d.pick(PART_PATH);
        s.click(crate::empty_state::IMPORT);
        s.click(crate::empty_state::ADD_SETUP);
        crate::harness::fill_new_setup(s, "top", [80, 60, 15]);
        s.click(crate::editors::ADD_PROPERTIES);
        s.click(crate::empty_state::CHOOSE_OPERATION);
    },
    // The job tree's placeholders of a new job (M2b.18): each shows where its step is done,
    // and runs nothing; the machine's, with the machine library missing from the shell.
    |s, _| {
        s.click("Start a new job");
        s.h.state_mut().ws.machines.clear();
        s.h.run();
        for todo in [
            "To do: choose the machine",
            "To do: import a part",
            "To do: choose the stock and origin",
        ] {
            s.click(todo);
        }
        crate::harness::fill_new_setup(s, "top", [80, 60, 15]);
        s.click(crate::editors::ADD_PROPERTIES);
        s.click("To do: add an operation to top");
    },
    // The job's lasers (M2m.3), on a machine with a laser head: *Add tool* offers *Add laser head*,
    // whose editor is closed, then copies a laser of the tool library into the job; the copy
    // is edited; a laser of the user's own is added and removed.
    |s, d| {
        use crate::editors::lasers::*;
        d.pick(LASER_JOB_PATH);
        s.click("Open a job…");
        if let Some(l) = s.h.state_mut().libraries.first_mut() {
            l.lasers.push(json!({ "id": "diode",
                "laser": { "name": "5 W diode", "spot_d": 0.2, "focus_distance": 20 } }));
        }
        let library = s.h.state().libraries.first().map(|l| l.name.clone());
        s.click("Job");
        s.click("Add tool");
        s.click(ADD_LASER);
        s.click(CLOSE_NEW_LASER);
        s.click("Add tool");
        s.click(ADD_LASER);
        s.click(&copy_label("diode", &library.unwrap_or_default()));
        s.click("Advanced laser fields");
        s.type_into("Highest power (× full)", "0.9");
        s.click(APPLY_LASER);
        s.click("Close laser");
        s.click("Add tool");
        s.click(ADD_LASER);
        for (label, text) in [
            ("Laser name", "co2"),
            ("Spot diameter (mm)", "0.3"),
            ("Focus distance (mm)", "15"),
        ] {
            s.type_into(label, text);
        }
        s.click(ADD_THE_LASER);
        s.click("Remove laser co2");
    },
    // A drawing whose shapes overlap (issue 467): the calculation is refused, the message
    // shows the curves in the 3D view (no command), offers the outer contour, and the prompt
    // changes the selection with one job.edit only when confirmed.
    |s, d| {
        d.pick(crate::crossings_tests::SIGN_JOB_PATH);
        s.click("Open a job…");
        s.click("Calculate all");
        s.click("Messages");
        s.click_first(crate::messages::SHOW_PLACE);
        s.click(crate::crossings::SELECT_OUTER);
        s.click(crate::crossings::KEEP);
        s.click(crate::crossings::SELECT_OUTER);
        s.click(crate::crossings::CHANGE);
    },
    // The Preferences (M2c.4): the dialog cancelled, then the default machine and the folders
    // chosen and cleared and applied, which runs nothing; the new job is for that machine,
    // through its usual job.new.
    |s, d| {
        s.click(crate::prefs::PREFERENCES);
        s.click(crate::prefs::CANCEL);
        s.click(crate::prefs::PREFERENCES);
        // The Tool libraries group's *Add library* runs tools.check on the new library's file.
        s.click(&crate::prefs::groups::group_label(
            crate::prefs::groups::Group::ToolLibraries,
        ));
        s.type_into(crate::prefs::groups::NEW_LIBRARY, "Bench");
        s.click(crate::prefs::groups::ADD_LIBRARY);
        s.click(&crate::prefs::groups::group_label(
            crate::prefs::groups::Group::Machines,
        ));
        s.choose(crate::prefs::MACHINE, PREFS_MACHINE);
        s.click(&crate::prefs::groups::group_label(
            crate::prefs::groups::Group::Files,
        ));
        d.pick(crate::abs!("/w"));
        s.click(crate::prefs::CHOOSE_JOBS);
        s.click(crate::prefs::CLEAR_JOBS);
        d.pick(crate::abs!("/w"));
        s.click(crate::prefs::CHOOSE_PARTS);
        s.click(crate::prefs::CLEAR_PARTS);
        s.click(crate::prefs::APPLY);
        s.click("Start a new job");
    },
];

/// Three autosave files of the example job left by PathCraft sessions that crashed (M2i.10),
/// for the recovery prompt's buttons.
fn left_after_crash() -> crate::harness::MemAutosave {
    let store = crate::harness::MemAutosave::new();
    let job: Value = serde_json::from_slice(POCKET_JOB).unwrap();
    for (i, id) in ["a.json", "b.json", "c.json"].into_iter().enumerate() {
        let snap = crate::autosave::Snapshot {
            job: job.clone(),
            path: Some(EXAMPLE_JOB.into()),
        };
        store
            .files
            .borrow_mut()
            .insert(id.into(), snap.to_bytes(i as u64).unwrap());
    }
    store.next_session()
}

/// The default machine the Preferences session chooses ([`START_SCREEN`]).
const PREFS_MACHINE: &str = "generic-linuxcnc-400x300";

/// The M2 exit criterion "every UI action maps to a registry id; no command is UI-only", over
/// the main script and the start screen's sessions ([`check_session`] for each):
///
/// * every button the shell showed is in the table, opens an editor, or is listed as running
///   nothing (`crate::actions`): the table is the complete list;
/// * every action of the table, every row kind, every drop and every gesture (the job tree's
///   drag and keys, M2c.7) ran, and each ran every command the table names for it (but
///   `to_open`, which runs only when it opens a playback).
#[test]
fn every_ui_action_maps_to_a_registry_id() {
    let mut sessions = vec![session(&RecentFiles::default(), every_action)];
    let mut recent = RecentFiles::default();
    recent.add(PART_PATH, FileKind::Part);
    for script in START_SCREEN {
        sessions.push(session(&recent, script));
    }
    // The recovery prompt (M2i.10), second, so the start screen's last sessions stay last.
    sessions.insert(
        1,
        session_with(&RecentFiles::default(), Some(left_after_crash()), |s, _| {
            s.wait(1);
            s.click(crate::autosave::DISCARD);
            s.click(crate::autosave::LATER);
            s.click(crate::autosave::RECOVER);
        }),
    );
    let mut ran: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    let mut buttons: BTreeSet<String> = BTreeSet::new();
    for (i, run) in sessions.iter().enumerate() {
        check_session(run, i == 0, &mut ran);
        buttons.extend(run.buttons.iter().cloned());
    }
    let labels: BTreeSet<&str> = sessions
        .iter()
        .flat_map(|r| r.steps.iter().map(|s| s.label.as_str()))
        .collect();

    // Every button on screen during the script is an action of the table, opens an editor, or
    // runs nothing (a tab, a row, the view's and the panel's own buttons): a new button fails
    // here until it is listed in `crate::actions`.
    let tabs: Vec<&str> = (RibbonTab::ALL.iter().map(|t| t.label()))
        .chain(BottomTab::ALL.iter().map(|t| t.label()))
        .collect();
    for b in &buttons {
        let known = crate::actions::action(b).is_some()
            || OPENERS.iter().any(|(o, _)| o == b)
            || LOCAL.contains(&b.as_str())
            || crate::actions::VIEW_CUBE.contains(&b.as_str())
            || LOCAL_PREFIXES.iter().any(|p| b.starts_with(p))
            || PLAYBACK.contains(&b.as_str())
            || tabs.contains(&b.as_str())
            || crate::job_tree::is_tree_label(b)
            || is_row(b);
        assert!(known, "the button {b:?} is in no list of crate::actions");
    }
    // The playback bar's buttons were all on screen (its checkbox is no button).
    for p in PLAYBACK.iter().filter(|p| **p != "Simulated stock") {
        assert!(buttons.contains(*p), "{p}");
    }
    for a in ACTIONS {
        assert!(
            buttons.contains(a.label) || a.label == "Machine",
            "{}",
            a.label
        );
    }
    for a in ROWS {
        assert!(
            buttons.iter().any(|b| b.starts_with(a.label)),
            "no {} row",
            a.label
        );
    }
    for a in DROPS.iter().chain(GESTURES) {
        assert!(labels.contains(a.label), "never {}", a.label);
    }
    for a in ACTIONS.iter().chain(ROWS).chain(DROPS).chain(GESTURES) {
        let got = ran.get(a.label).cloned().unwrap_or_default();
        let all = a
            .commands
            .iter()
            .chain(a.on_failure)
            .chain(a.with_library_tool);
        for id in all {
            assert!(got.contains(id), "{} never ran {id}: {got:?}", a.label);
        }
    }

    // The main session reached both outcomes of a calculation and wrote its files.
    let main = &sessions[0];
    let codes: BTreeSet<&str> = main
        .log
        .iter()
        .filter_map(|r| r.error.as_ref().map(|e| e.0.as_str()))
        .collect();
    let errors: Vec<_> = main.log.iter().filter_map(|r| r.error.as_ref()).collect();
    assert_eq!(codes, BTreeSet::from(["verification_failed"]), "{errors:?}");
    // A recalculation that failed verification wrote nothing (D61); *Show folder* showed the
    // folder of the files written, and ran no command (M2b.23).
    assert!(!main.files.contains_key(crate::abs!("/w/failed.nc")));
    assert_eq!(main.folders, [crate::abs!("/w")]);
    for f in [
        crate::abs!("/w/out.nc"),
        crate::abs!("/w/out2.nc"),
        crate::abs!("/w/out4.nc"),
        crate::abs!("/w/job.json"),
        crate::abs!("/w/job2.pcjob.json"),
        crate::abs!("/w/job3.json"),
        crate::abs!("/w/tools.json"),
    ] {
        assert!(main.files.contains_key(f), "{f}");
    }
    // Send to machine wrote its file to the cache folder (M2k.1).
    assert!(
        main.files
            .keys()
            .any(|f| f.starts_with(crate::abs!("/cache")) && f.ends_with(".nc")),
        "{:?}",
        main.files.keys().collect::<Vec<_>>()
    );
    // Each start screen session ended with a job open and no error, but the one before the
    // last, whose calculation is refused for its drawing's crossing curves (issue 467).
    let crossing = sessions.len() - 2;
    for (i, run) in sessions.iter().enumerate().skip(1) {
        assert!(run.job.is_some(), "start screen session {i}");
        let errors: Vec<&str> = (run.log.iter())
            .filter_map(|r| r.error.as_ref().map(|e| e.0.as_str()))
            .collect();
        if i == crossing {
            assert_eq!(errors, ["crossing_curves"], "session {i}");
        } else {
            assert!(errors.is_empty(), "session {i}: {errors:?}");
        }
    }
    // The Preferences' session (M2c.4): its new job is for the default machine it chose.
    let prefs = sessions.last().unwrap();
    let new: Vec<&Value> = prefs
        .log
        .iter()
        .filter(|r| r.id == "job.new")
        .map(|r| &r.params)
        .collect();
    assert_eq!(new.len(), 1, "{new:?}");
    assert_eq!(new[0]["machine"], PREFS_MACHINE);
}

/// The checks of one session (`main`: the long script, with the playback and its follows):
///
/// * each step ran what its action names (plus the reads of what changed), and every other
///   step (tabs, fields, editors opened) only reads, or, while a playback is open, the stock
///   for the step it shows (`sim.stock` without the path); the only other commands are the
///   start-up ones;
/// * every command reaches the engine through the shell's `Dispatch`, and the shell logs each
///   one (its Commands tab) exactly as the engine saw it: there is no path around the log;
/// * every id is a registry id (`command.list`);
/// * replaying the logged commands in a fresh engine gives every result again (the job, the
///   programs, the reports, the errors) and writes the same files: what the UI did, the CLI
///   (`pathcraft-cli call`) or MCP does with the same commands.
fn check_session<'a>(
    run: &'a Session,
    main: bool,
    ran: &mut BTreeMap<&'static str, BTreeSet<&'a str>>,
) {
    let Session {
        start,
        steps,
        log,
        seen,
        files: written,
        job: shown,
        ..
    } = run;
    let start = *start;
    // The registry's ids, as the shell asked for them on its first frame.
    let registry: BTreeSet<String> = Registry::new().entries().map(|e| e.id.to_owned()).collect();
    assert_eq!(seen[0].0, "command.list");
    let listed: BTreeSet<String> = seen[0].2.as_ref().unwrap()["value"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["id"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(listed, registry);

    // The table names only registry commands.
    for a in ACTIONS {
        let all = a
            .commands
            .iter()
            .chain(a.on_failure)
            .chain(a.with_library_tool)
            .chain(a.to_open);
        for id in all {
            assert!(
                registry.contains(*id),
                "{}: {id} is no registry id",
                a.label
            );
        }
    }
    for id in READS.iter().chain(START.iter()).chain([
        &crate::actions::REFERENCES,
        &crate::actions::CUT_REGION,
        &crate::anchor::POSE,
        &crate::machine_library::DIALECTS,
        &crate::machine_library::GET,
        &crate::machine_library::CHECK,
    ]) {
        assert!(registry.contains(*id), "{id}");
    }

    // Before the first step: the start-up commands only.
    let ids: Vec<&str> = log[..start].iter().map(|r| r.id.as_str()).collect();
    assert_eq!(ids, START);

    // Each step ran what its action names, every other step only reads; the steps cover the
    // whole log after the start.
    // While a playback is open, the stock follows the step shown (`FOLLOW`, without the path).
    let mut follows = 0;
    let mut next = start;
    for step in steps {
        assert_eq!(step.log.start, next, "a command ran between steps");
        next = step.log.end;
        let action = crate::actions::action(&step.label);
        let records = &log[step.log.clone()];

        for r in records {
            let id = r.id.as_str();
            let named = action.is_some_and(|a| {
                a.commands.contains(&id)
                    || a.on_failure.contains(&id)
                    || a.with_library_tool.contains(&id)
                    || a.to_open.contains(&id)
            });
            let follow = id == FOLLOW;
            if follow && action.is_none() {
                follows += 1;
            }
            // Leaving an editor's field checks its values (M2b.20): the validator on an inline
            // job, which changes nothing.
            let on_leave = (id == ON_LEAVE && r.params.get("job").is_some())
                // So does leaving a field of a library tool (M2n.4): the library's check on an
                // inline library, which stores nothing.
                || (id == crate::tool_library::edit::ON_LEAVE
                    && r.params.get("library").is_some());
            // A changed Name reads the fields naming the item (M2c.1), changing nothing.
            let references = id == crate::actions::REFERENCES;
            // Choosing an operation's contours reads the area it would cut (M2d.2), changing
            // nothing.
            let cut_region = id == crate::actions::CUT_REGION;
            // A part's editor reads where its anchor is (M2g.15), changing nothing.
            let pose = id == crate::anchor::POSE;
            // A job opened or a library changed refreshes the job's linked tools (M2i.7).
            let refresh = id == crate::actions::REFRESH;
            // A machine editor reads the dialects on offer and the library machine it shows,
            // and checks its form when a field is left (M2n.1), changing nothing.
            let machine = [
                crate::machine_library::DIALECTS,
                crate::machine_library::GET,
                crate::machine_library::CHECK,
            ]
            .contains(&id);
            assert!(
                READS.contains(&id)
                    || named
                    || refresh
                    || follow
                    || on_leave
                    || references
                    || cut_region
                    || pose
                    || machine,
                "step {:?} ran {id}",
                step.label
            );
        }
        match action {
            Some(a) => ran
                .entry(a.label)
                .or_default()
                .extend(records.iter().map(|r| r.id.as_str())),
            None => {
                if OPENERS.iter().any(|(o, _)| *o == step.label) {
                    assert!(records.is_empty(), "{} runs nothing", step.label);
                }
            }
        }
    }
    assert_eq!(next, log.len(), "a command ran after the last step");
    if main {
        assert!(follows > 0, "the stock never followed the playback");
    }

    // Every command reached the engine through the Dispatch, logged exactly as it was run; a
    // run of playback's calls (`COLLAPSED`) is one entry with the last call and the count.
    let mut calls = seen.iter();
    let mut last_of = Vec::new();
    for r in log {
        assert!(r.count >= 1);
        assert!(
            r.count == 1 || crate::COLLAPSED.contains(&r.id.as_str()),
            "{}",
            r.cli_line()
        );
        let group: Vec<_> = calls.by_ref().take(r.count).collect();
        assert_eq!(group.len(), r.count, "{}", r.cli_line());
        let (head, last) = group.split_at(r.count - 1);
        for (id, _, result) in head {
            assert_eq!(id, &r.id);
            assert!(result.is_ok(), "{}", r.cli_line());
        }
        let (id, params, result) = last[0];
        assert_eq!((&r.id, &r.params), (id, params));
        let error = result
            .as_ref()
            .err()
            .map(|e| (e.code.clone(), e.message.clone()));
        assert_eq!(r.error, error);
        last_of.push(result);
    }
    assert!(calls.next().is_none(), "a command ran without an entry");
    assert!(log.iter().all(|r| registry.contains(&r.id)));

    // Replayed in a fresh engine, the logged commands give every result and file again: an
    // entry for a run of calls replays its last call, which gives the same result alone.
    let fresh_files = input_files();
    let mut fresh = EngineDispatch::over(Box::new(fresh_files.clone()), library());
    for (r, result) in log.iter().zip(last_of) {
        let again = fresh.invoke(&r.id, r.params.clone());
        assert_eq!(&again, result, "{}", r.cli_line());
    }
    assert_eq!(&fresh_files.files(), written);
    let job = fresh.invoke("job.get", json!({})).unwrap()["value"]["job"].clone();
    assert_eq!(shown.as_ref(), Some(&job));
}
