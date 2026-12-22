//! M2h.9 (the owner, 2026-12-11): *Align with stock* in the part's inspector puts the part's
//! anchor (D87) on the same point of the stock's box, one `part.transform` and one undo step;
//! the ribbon's *Align* only opens the inspector there; the Geometry tab has no *Place* group.

use crate::Shell;
use crate::align::ALIGN;
use crate::align::ALIGN_WITH_STOCK;
use crate::anchor::FILE_ZERO;
use crate::anchor::GRID;
use crate::anchor::LEVELS;
use crate::harness::Harness;
use crate::harness::MemHost;
use crate::harness::NodeT;
use crate::harness::Queryable;
use crate::harness::Script;
use crate::harness::TALL;
use crate::harness::harness_sized;
use crate::harness::shell_with;
use crate::messages::code;
use crate::view3d::ViewState;
use crate::view3d::scene::Bounds;
use serde_json::Value;

const PLATE_DXF: &[u8] = include_bytes!("../../../corpus/07-pocket-rect/part.dxf");
const POCKET_JOB: &str = include_str!("../../../corpus/07-pocket-rect/job.json");
const BLOCK_STL: &[u8] = include_bytes!("../../../corpus/01-block/part.stl");
const PLATE: &str = crate::abs!("/w/plate.dxf");
const BLOCK: &str = crate::abs!("/w/block.stl");

fn host() -> MemHost {
    let mut host = MemHost::default();
    host.files.insert(PLATE.into(), PLATE_DXF.to_vec());
    host.files.insert(BLOCK.into(), BLOCK_STL.to_vec());
    host
}

/// The new setup's stock with the part on its left, front and bottom sides (M2c.3).
fn at_part_corner(s: &mut Script<'_, '_>) {
    s.choose("Part in stock X", "Left side");
    s.choose("Part in stock Y", "Front side");
    s.choose("Part in stock Z", "Bottom face");
}

/// A new job with the part at `path` where its file puts it, and setup `top`: a box stock of
/// size `max` with the part on its left, front and bottom sides. The part is selected, its
/// inspector open.
fn job_with(path: &str, max: [u32; 3]) -> Harness<'static, Shell> {
    let mut h = harness_sized(shell_with(host()), TALL);
    let mut s = Script::new(&mut h);
    s.click("New job");
    s.click("Geometry");
    s.pick_file("Import part…", path);
    s.click("Job");
    s.click("Add setup");
    crate::harness::fill_new_setup(&mut s, "top", max);
    at_part_corner(&mut s);
    s.click(crate::editors::ADD_PROPERTIES);
    assert_eq!(s.shell().selected_setup(), Some("top"));
    select_part(&mut s);
    h
}

fn select_part(s: &mut Script<'_, '_>) {
    let id = s.shell().job().unwrap()["parts"][0]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    s.click(&format!("Part {id}"));
}

fn transform(shell: &Shell) -> [[f64; 4]; 3] {
    crate::placement::transform_of(&shell.job().unwrap()["parts"][0]).unwrap()
}

fn moved(t: [[f64; 4]; 3]) -> [f64; 3] {
    [t[0][3], t[1][3], t[2][3]]
}

fn ran(s: &Script<'_, '_>) -> Vec<String> {
    let step = s.steps.last().map(|st| st.log.clone()).unwrap_or_default();
    s.shell().log()[step].iter().map(|r| r.id.clone()).collect()
}

fn undo_steps(shell: &Shell) -> usize {
    shell.ws.job.as_ref().map_or(0, |j| j.undo.len())
}

fn disabled(h: &Harness<'_, Shell>, label: &str) -> bool {
    h.get_by_label(label).accesskit_node().is_disabled()
}

/// The accessibility description of the button labelled `label`: what its tooltip says.
fn description(h: &Harness<'_, Shell>, label: &str) -> String {
    h.get_by_label(label)
        .accesskit_node()
        .description()
        .unwrap_or_default()
}

fn part_box(shell: &Shell) -> Bounds {
    let ViewState::Ready(l) = shell.view.state() else {
        panic!("no scene")
    };
    l.parts[0].bounds
}

fn b(min: [f64; 3], max: [f64; 3]) -> Bounds {
    Bounds { min, max }
}

/// The review's case: the 60 × 40 drawing of corpus 07 lands on the 80 × 60 × 15 stock's
/// bottom corner. Anchored at a point of its box, *Align with stock* puts that point on the
/// same point of the stock's box, its plane on the stock's top (a drawing has no levels); each
/// is one `part.transform`, one undo step. Its centre gives the corpus job's place exactly.
#[test]
fn align_puts_a_drawings_anchor_on_the_same_point_of_the_stock() {
    let mut h = job_with(PLATE, [80, 60, 15]);
    let mut s = Script::new(&mut h);
    assert_eq!(moved(transform(s.shell())), [0.0, 0.0, 0.0]);
    // Anchored at file zero, there is no point of the box to go to: it says so.
    assert!(disabled(s.h, ALIGN_WITH_STOCK));
    let why = s.shell().align_target().err().unwrap_or_default();
    assert!(why.contains("file zero"), "{why}");
    // The workpiece frame's zero is the stock's top front left corner: the stock's box is
    // [0, 0, −15] to [80, 60, 0] there, and the part's move in the job frame is the frame's
    // plus 15 in Z.
    let cases = [
        (GRID[1][1], [10.0, 10.0, 15.0]),
        (GRID[0][0], [0.0, 0.0, 15.0]),
        (GRID[2][2], [20.0, 20.0, 15.0]),
        (GRID[0][1], [10.0, 0.0, 15.0]),
        (GRID[1][2], [20.0, 10.0, 15.0]),
    ];
    for (anchor, at) in cases {
        s.click(anchor);
        let before = (transform(s.shell()), undo_steps(s.shell()));
        assert!(!disabled(s.h, ALIGN_WITH_STOCK), "{anchor}");
        s.click(ALIGN_WITH_STOCK);
        assert_eq!(
            ran(&s),
            ["part.transform", "job.get", "view.scene"],
            "{anchor}"
        );
        assert_eq!(moved(transform(s.shell())), at, "{anchor}");
        assert_eq!(undo_steps(s.shell()), before.1 + 1, "{anchor}");
        // One undo step: an undo puts it back; a redo aligns it again.
        s.click("Job");
        s.click("Undo");
        assert_eq!(transform(s.shell()), before.0, "{anchor}");
        s.click("Redo");
        assert_eq!(moved(transform(s.shell())), at, "{anchor}");
        select_part(&mut s);
    }
    // Already there: nothing is sent, and the Messages tab says so.
    s.click(ALIGN_WITH_STOCK);
    assert!(ran(&s).is_empty());
    assert!(
        s.shell()
            .msgs
            .current()
            .iter()
            .any(|m| m.code == code::NOTHING_CHANGED && m.text.contains("already on the stock"))
    );
    // By its centre: the corpus job's transform exactly, the plane on the stock's top.
    s.click(GRID[1][1]);
    s.click(ALIGN_WITH_STOCK);
    let corpus: Value = serde_json::from_str(POCKET_JOB).unwrap();
    assert_eq!(
        transform(s.shell()),
        crate::placement::transform_of(&corpus["parts"][0]).unwrap()
    );
    assert_eq!(part_box(s.shell()), b([10.0, 10.0, 0.0], [70.0, 50.0, 0.0]));
    // The tooltip says where in words.
    let about = description(s.h, ALIGN_WITH_STOCK);
    assert!(about.contains("centre, on the top"), "{about}");
    assert!(about.contains("part.transform"), "{about}");
}

/// A mesh part: its anchor's level picks the stock's bottom, half height or top, and a part
/// turned 90° about Z keeps its rotation, the anchor still on the stock's point.
#[test]
fn align_keeps_a_turned_mesh_parts_rotation() {
    let mut h = job_with(BLOCK, [120, 120, 30]);
    let mut s = Script::new(&mut h);
    s.click("Advanced part fields");
    for (cell, v) in [
        ("1 column 1", "0"),
        ("1 column 2", "-1"),
        ("2 column 1", "1"),
        ("2 column 2", "0"),
    ] {
        s.type_into(&format!("Rotate, scale, mirror row {cell}"), v);
    }
    // While the editor holds values not applied, it waits and says why.
    s.click(GRID[1][1]);
    assert!(disabled(s.h, ALIGN_WITH_STOCK));
    s.click("Apply part");
    // The 100 × 60 × 20 mm block, turned: 60 along X, 100 along Y.
    let before = part_box(s.shell());
    assert_eq!(
        (before.max[0] - before.min[0], before.max[1] - before.min[1]),
        (60.0, 100.0)
    );
    // Its centre at the top of its box: centred on the stock's top.
    s.click(LEVELS[2]);
    s.click(ALIGN_WITH_STOCK);
    let t = transform(s.shell());
    assert_eq!(
        [t[0][0], t[0][1], t[1][0], t[1][1]],
        [0.0, -1.0, 1.0, 0.0],
        "{t:?}"
    );
    assert_eq!(
        part_box(s.shell()),
        b([30.0, 10.0, -20.0], [90.0, 110.0, 0.0])
    );
    // At its bottom: on the stock's bottom.
    s.click(LEVELS[0]);
    s.click(ALIGN_WITH_STOCK);
    assert_eq!(
        part_box(s.shell()),
        b([30.0, 10.0, -30.0], [90.0, 110.0, -10.0])
    );
    // Half height on half height.
    s.click(LEVELS[1]);
    s.click(ALIGN_WITH_STOCK);
    assert_eq!(
        part_box(s.shell()),
        b([30.0, 10.0, -25.0], [90.0, 110.0, -5.0])
    );
}

/// With two setups it uses the selected one's stock and says which in its tooltip; without a
/// setup, or with a stock made from the part, it says why it cannot.
#[test]
fn align_acts_for_the_selected_setup_and_says_why_not() {
    let mut h = harness_sized(shell_with(host()), TALL);
    let mut s = Script::new(&mut h);
    s.click("New job");
    s.click("Geometry");
    s.pick_file("Import part…", PLATE);
    select_part(&mut s);
    s.click(GRID[1][1]);
    // No setup yet.
    assert!(disabled(s.h, ALIGN_WITH_STOCK));
    let why = s.shell().align_target().err().unwrap_or_default();
    assert!(
        why.starts_with("Choose the stock and origin first"),
        "{why}"
    );
    s.click("Job");
    s.click("Add setup");
    crate::harness::fill_new_setup(&mut s, "top", [80, 60, 15]);
    at_part_corner(&mut s);
    s.click(crate::editors::ADD_PROPERTIES);
    s.click("Add setup");
    crate::harness::fill_new_setup(&mut s, "big", [200, 100, 10]);
    at_part_corner(&mut s);
    s.click("Add the setup");
    assert_eq!(s.shell().selected_setup(), Some("big"));
    select_part(&mut s);
    s.click(ALIGN_WITH_STOCK);
    assert_eq!(moved(transform(s.shell())), [70.0, 30.0, 10.0]);
    // The setup's node in the job tree makes it the active setup (M2b.17).
    s.click("Setup top");
    select_part(&mut s);
    assert_eq!(s.shell().selected_setup(), Some("top"));
    s.click(ALIGN_WITH_STOCK);
    assert_eq!(moved(transform(s.shell())), [10.0, 10.0, 15.0]);
    // Back to file zero: no point of the box.
    s.click(FILE_ZERO);
    assert!(disabled(s.h, ALIGN_WITH_STOCK));
}

/// The Geometry tab has no *Place* group; its *Align* opens the selected part's inspector at
/// *Align with stock*, which takes the focus, and runs nothing; without a part it says why.
#[test]
fn the_ribbons_align_opens_the_inspector_there() {
    let mut h = job_with(PLATE, [80, 60, 15]);
    let mut s = Script::new(&mut h);
    s.click(GRID[1][1]);
    s.click("Geometry");
    assert!(!crate::ribbon::groups(crate::RibbonTab::Geometry).contains(&"Place"));
    assert!(s.h.query_by_label("Centre on the stock top").is_none());
    assert!(s.h.query_by_label("Place: centre").is_none());
    // The inspector collapsed: Align opens it at the button.
    s.h.state_mut()
        .set_collapsed(crate::panels::Pane::Inspector, true);
    s.h.run();
    assert!(s.h.query_by_label(ALIGN_WITH_STOCK).is_none());
    s.click(ALIGN);
    assert!(ran(&s).is_empty());
    assert!(!s.shell().is_collapsed(crate::panels::Pane::Inspector));
    assert!(
        s.h.get_by_label(ALIGN_WITH_STOCK)
            .accesskit_node()
            .is_focused()
    );
    // Without a part selected it says why.
    s.click("Properties of top");
    s.click("Geometry");
    assert!(disabled(s.h, ALIGN));
    let why = s.shell().align_why_not().err().unwrap_or_default();
    assert!(why.starts_with("Select a part first"), "{why}");
}
