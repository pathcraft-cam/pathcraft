//! M2b.10 (review UX-3, findings W1 and V2): the 3D view shows what exists (a part without a
//! setup, a setup's stock and origin without an operation), and its empty states say what to
//! do next with the button for it, which runs what its ribbon counterpart runs.

use crate::BottomTab;
use crate::RibbonTab;
use crate::Shell;
use crate::empty_state::Next;
use crate::harness::FakeDialog;
use crate::harness::MemHost;
use crate::harness::PocketStage;
use crate::harness::Queryable;
use crate::harness::Script;
use crate::harness::TALL;
use crate::harness::build_pocket_job_to;
use crate::harness::harness_sized;
use crate::harness::shell_with;
use crate::view3d::ViewState;
use crate::view3d::camera::StandardView;
use crate::view3d::scene::Frame;

const POCKET_DXF: &[u8] = include_bytes!("../../../corpus/07-pocket-rect/part.dxf");
const BLOCK_STL: &[u8] = include_bytes!("../../../corpus/01-block/part.stl");
const PART_PATH: &str = crate::abs!("/w/plate.dxf");
const BLOCK_PATH: &str = crate::abs!("/w/block.stl");

fn host() -> MemHost {
    let mut host = MemHost::default();
    host.files.insert(PART_PATH.into(), POCKET_DXF.to_vec());
    host.files.insert(BLOCK_PATH.into(), BLOCK_STL.to_vec());
    host
}

fn shell_and_dialog() -> (Shell, FakeDialog) {
    let dialog = FakeDialog::default();
    let shell = shell_with(host()).with_dialog(Box::new(dialog.clone()));
    (shell, dialog)
}

/// The commands a step ran, by id.
fn ran(s: &Script<'_, '_>) -> Vec<String> {
    let step = s.steps.last().map(|st| st.log.clone()).unwrap_or_default();
    s.shell().log()[step].iter().map(|r| r.id.clone()).collect()
}

/// The loaded scene, which must be there.
fn loaded(shell: &Shell) -> crate::view3d::Loaded {
    match shell.view().state() {
        ViewState::Ready(l) => (**l).clone(),
        other => panic!("no scene: {other:?}"),
    }
}

/// A new job: an empty canvas that asks for the part; its button is the Geometry tab's
/// *Import part…*, and the part then shows in the job frame without a setup (W1), with the
/// next step, a setup, in place of the red `no_setup`.
#[test]
fn a_part_shows_without_a_setup_and_the_view_asks_for_one() {
    let (shell, dialog) = shell_and_dialog();
    let mut h = harness_sized(shell, TALL);
    let mut s = Script::new(&mut h);
    s.click("New job");
    assert!(matches!(s.shell().view().state(), ViewState::Empty));
    assert_eq!(s.shell().next_step(), Some(Next::ImportPart));
    s.h.get_by_label("Import the part to machine");
    // The button sits on the canvas.
    let canvas = s.shell().view().canvas().unwrap();
    assert!(canvas.contains(s.h.get_by_label("Import the part…").rect().center()));

    dialog.pick(PART_PATH);
    s.click("Import the part…");
    // The ribbon's Import part… runs the same.
    assert_eq!(
        ran(&s),
        ["part.import", "job.edit", "job.get", "view.scene"]
    );
    let l = loaded(s.shell());
    assert_eq!((l.frame, l.drawings, l.stock), (Frame::Job, 1, None));
    assert!(l.part_bounds.is_some());
    assert_eq!(s.shell().next_step(), Some(Next::AddSetup));
    s.h.get_by_label("Choose the stock and origin for the part");
    // No error line, no info lines: the empty state says it.
    assert!(s.h.query_by_label_contains("no_setup").is_none());
    assert!(s.h.query_by_label_contains("info:").is_none());
    assert!(
        s.shell().view().notes().is_empty(),
        "{:?}",
        s.shell().view().notes()
    );
    // The status bar has the part, in the job frame.
    let items = s.shell().status_items();
    assert!(
        items
            .iter()
            .any(|i| i.starts_with("Part: 60") && i.ends_with("in the job frame")),
        "{items:?}"
    );
    // No origin without a setup.
    assert_eq!(s.shell().view().origin_axes(), None);

    // Choose the stock and origin opens the new setup's editor, as the Job tab's Add setup
    // does, and runs nothing: the job's first setup, its properties (M2c.10).
    s.click("Choose the stock and origin");
    assert!(ran(&s).is_empty());
    assert_eq!(s.shell().selection(), &crate::Selection::NewSetup);
    s.h.get_by_label(crate::editors::ADD_PROPERTIES);
}

/// A setup without operations shows its stock and its coordinate origin in its workpiece
/// frame (W1: "Stock: none" before); the view asks for an operation and its button opens the
/// Toolpaths tab.
#[test]
fn a_setup_shows_its_stock_and_origin_before_any_operation() {
    let mut h = harness_sized(shell_with(host()), TALL);
    let mut s = Script::new(&mut h);
    build_pocket_job_to(&mut s, PART_PATH, PocketStage::Setup).unwrap();
    let l = loaded(s.shell());
    assert_eq!(l.frame, Frame::Workpiece);
    assert_eq!(l.segments, 0);
    // The 80 × 60 × 15 mm stock with its origin on the top front left corner.
    let stock = l.stock.unwrap();
    assert_eq!(
        (stock.min, stock.max),
        ([0.0, 0.0, -15.0], [80.0, 60.0, 0.0])
    );
    let items = s.shell().status_items();
    assert!(
        items.iter().any(|i| i.starts_with("Stock: 80")),
        "{items:?}"
    );
    assert_eq!(s.shell().next_step(), Some(Next::AddOperation));
    s.h.get_by_label("Add an operation");

    // The origin: X to the right and Y up seen from the top, Z end-on (no arrow); from the
    // front, X to the right and Z up, Y end-on.
    s.h.state_mut()
        .view_mut()
        .camera_mut()
        .set_view(StandardView::Top);
    s.h.run();
    let (o, [x, y, z]) = s.shell().view().origin_axes().unwrap();
    let (x, y) = (x.unwrap() - o, y.unwrap() - o);
    assert!(x.x > 30.0 && x.y.abs() < 1.0, "{x:?}");
    assert!(y.y < -30.0 && y.x.abs() < 1.0, "{y:?}");
    assert_eq!(z, None);
    // The origin is the stock's top front left corner on screen.
    let corner = s.shell().view().screen_pos([0.0, 0.0, 0.0]).unwrap();
    assert!((corner - o).length() < 0.5);
    s.h.state_mut()
        .view_mut()
        .camera_mut()
        .set_view(StandardView::Front);
    s.h.run();
    let (o, [x, y, z]) = s.shell().view().origin_axes().unwrap();
    assert!((x.unwrap() - o).x > 30.0);
    assert_eq!(y, None);
    assert!((z.unwrap() - o).y < -30.0);

    s.click("Choose an operation");
    assert!(ran(&s).is_empty());
    assert_eq!(s.shell().ribbon_tab(), RibbonTab::Toolpaths);
    s.h.get_by_label("Add pocket");
}

/// With an operation not calculated the canvas shows the stock and no strip: the program bar
/// below it says the program is not calculated, with its Calculate (M2g.10). A calculation that
/// fails verification and the dimmed program an undo leaves are the bar's to say too; the
/// canvas asks for nothing.
#[test]
fn the_program_bar_says_what_the_canvas_does_not() {
    let mut h = harness_sized(shell_with(host()), TALL);
    let mut s = Script::new(&mut h);
    build_pocket_job_to(&mut s, PART_PATH, PocketStage::Operation).unwrap();
    assert_eq!(s.shell().next_step(), None);
    assert!(s.h.query_by_label("No toolpath").is_none());
    assert!(s.h.query_by_label("Calculate the toolpath").is_none());
    s.h.get_by_label("Not calculated: 1 operation");

    // Verified against the block it cuts into, the pocket fails verification: the failing
    // program drawn dimmed (M2b.13), and the bar's verdict points to the findings.
    s.choose("Geometry part", "plate");
    s.click("Apply operation");
    s.click("Geometry");
    s.pick_file("Import part…", BLOCK_PATH);
    s.click("Properties of top");
    s.click("Advanced setup fields");
    s.choose("Verify against part", "block");
    s.click(crate::editors::APPLY_PROPERTIES);
    s.click("Calculate all");
    assert_eq!(
        ran(&s),
        ["job.run", "sim.render_png", "sim.stock", "view.scene"]
    );
    assert_eq!(s.shell().next_step(), None);
    assert!(
        s.h.query_by_label("The program did not pass verification")
            .is_none()
    );
    let verdict = s.shell().program_bar().map(|b| b.state).unwrap_or_default();
    assert!(
        verdict.starts_with(crate::program_bar::VERIFICATION_FAILED),
        "{verdict}"
    );
    s.click("Messages");
    s.click(&verdict);
    assert!(ran(&s).is_empty());
    assert_eq!(s.shell().bottom_tab(), BottomTab::Verify);

    // Undone, the job is no longer the one that failed: its program stays drawn, dimmed, and
    // the bar asks to calculate again (M2b.13); calculated, it passes.
    s.click("Job");
    s.click("Undo");
    assert_eq!(s.shell().next_step(), None);
    // Which part the setup is verified against changes no plan (M2g.3): to verify.
    s.h.get_by_label("To verify: post and verify it again");
    s.click("Calculate all");
    assert_eq!(ran(&s), ["job.run", "view.scene"]);
    assert!(loaded(s.shell()).segments > 0);
    s.h.get_by_label("Verified: passed");
}

/// The view's notes leave out what the empty states say, and keep the rest.
#[test]
fn the_view_lists_only_notes_the_empty_states_do_not_say() {
    use serde_json::json;
    let mut v = crate::view3d::View3d::new();
    v.load(Ok(json!({
        "value": { "setup": "", "frame": "job", "wcs_origin": [0.0, 0.0, 0.0], "parts": [] },
        "diagnostics": [
            { "severity": "info", "code": "job_frame", "message": "no setup" },
            { "severity": "info", "code": "no_toolpath", "message": "no toolpath yet" },
            { "severity": "info", "code": "bounding_box", "message": "60 x 40" },
            { "severity": "warning", "code": "units", "message": "inches assumed" }
        ]
    })));
    assert!(matches!(v.state(), ViewState::Empty));
    assert_eq!(v.notes(), ["warning: inches assumed"]);
    assert_eq!(v.origin_axes(), None);
}
