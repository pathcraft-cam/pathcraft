//! M2f.3 (D62): the job tree's first row is the Job, selected while no other node is: a click
//! on it, into empty space (the job tree, the 3D view) or Escape in the tree selects it, and
//! the inspector shows the job's own editor and nothing of the job as a whole; the name field
//! renames the job in one `job.edit`.

use crate::Selection;
use crate::Shell;
use crate::harness::Harness;
use crate::harness::MemHost;
use crate::harness::Queryable;
use crate::harness::Script;
use crate::harness::TALL;
use crate::harness::click_tree_space;
use crate::harness::empty_view_pos;
use crate::harness::harness_sized;
use crate::harness::shell_with;
use crate::job_tree::JOB;
use egui::Key;
use egui::Modifiers;

const POCKET_DXF: &[u8] = include_bytes!("../../../../../corpus/07-pocket-rect/part.dxf");
const PART_PATH: &str = crate::abs!("/w/plate.dxf");

fn host() -> MemHost {
    let mut host = MemHost::default();
    host.files.insert(PART_PATH.to_owned(), POCKET_DXF.to_vec());
    host
}

fn new_job() -> Harness<'static, Shell> {
    let mut h = harness_sized(shell_with(host()), TALL);
    Script::new(&mut h).click("New job");
    h
}

/// The corpus 07 pocket job built through the UI, not calculated; its pocket selected.
fn pocket() -> Harness<'static, Shell> {
    let mut h = harness_sized(shell_with(host()), TALL);
    crate::harness::build_pocket_job(&mut Script::new(&mut h), PART_PATH).unwrap();
    h
}

/// The Job is selected, its row marked, and the inspector shows the job's own editor alone:
/// no overview of the machine, the parts, the setups, the programs or the next step (they
/// are rows of the tree, D62).
fn shows_job(h: &Harness<'_, Shell>) {
    assert_eq!(h.state().selection(), &Selection::None);
    assert_eq!(h.state().selected_node().as_deref(), Some(JOB));
    let rows = h.state().tree_rows();
    assert_eq!(rows.first().map(|r| r.label.as_str()), Some(JOB));
    h.get_by_label("Job name");
    // Nothing to apply or reset: its footer shows its line alone (no Close either).
    h.get_by_label(crate::editors::SAVED);
    assert!(h.query_by_label(crate::editors::APPLY_JOB).is_none());
    assert!(h.query_by_label("Reset all: job").is_none());
    let inspector = h.state().regions().inspector;
    for gone in [
        "Machine: ",
        "Parts",
        "Program: ",
        "Next: ",
        "Nothing missing",
    ] {
        assert!(
            h.query_all_by_label_contains(gone)
                .all(|n| !inspector.contains_rect(n.rect())),
            "{gone} in the Job's inspector"
        );
    }
}

/// The commands run since the `n`th, without the reads of what changed.
fn ran_since(h: &Harness<'_, Shell>, n: usize) -> Vec<String> {
    h.state().log()[n..]
        .iter()
        .map(|r| r.id.clone())
        .filter(|id| !crate::actions::READS.contains(&id.as_str()))
        .collect()
}

#[test]
fn the_job_is_the_first_row_and_selects_the_job() {
    let mut h = pocket();
    let rows = h.state().tree_rows();
    let job = rows.first().unwrap();
    assert_eq!(job.label, JOB);
    assert!(job.heading);
    assert_eq!(job.node, Selection::None);
    assert!(
        crate::job_tree::bin_of(&job.node).is_none(),
        "the job has no bin"
    );
    assert_eq!(h.state().selection(), &Selection::Op("pocket".into()));
    let n = h.state().log().len();
    Script::new(&mut h).click(JOB);
    shows_job(&h);
    assert_eq!(ran_since(&h, n), Vec::<String>::new(), "it runs nothing");
    // The active setup stays: the 3D view keeps showing it.
    assert_eq!(h.state().selected_setup(), Some("top"));
    // Named, the row shows the name.
    let mut s = Script::new(&mut h);
    s.type_into("Job name", "bracket");
    s.click(crate::editors::APPLY_JOB);
    assert_eq!(s.shell().tree_rows()[0].value, "bracket");
}

#[test]
fn a_click_into_empty_tree_space_selects_the_job() {
    let mut h = pocket();
    let n = h.state().log().len();
    click_tree_space(&mut Script::new(&mut h));
    shows_job(&h);
    assert_eq!(ran_since(&h, n), Vec::<String>::new(), "it runs nothing");
    // A row still selects its node.
    Script::new(&mut h).click("Properties of top");
    assert_eq!(
        h.state().selection(),
        &Selection::Group("top".into(), crate::workspace::SetupGroup::Properties)
    );
    // A new item's editor stays until its Add or Cancel.
    let mut s = Script::new(&mut h);
    s.click("Job");
    s.click("Add setup");
    assert_eq!(s.shell().selection(), &Selection::NewSetup);
    click_tree_space(&mut s);
    assert_eq!(s.shell().selection(), &Selection::NewSetup);
}

#[test]
fn escape_in_the_tree_selects_the_job_and_leaves_it() {
    let mut h = pocket();
    Script::new(&mut h).click("Part plate");
    h.state_mut().ws.tree_take_focus = true;
    h.run();
    let row = crate::job_tree::row_id("Part plate");
    assert!(h.ctx.memory(|m| m.has_focus(row)));
    Script::new(&mut h).key("Escape", Modifiers::NONE, Key::Escape);
    shows_job(&h);
    assert!(h.ctx.memory(|m| m.focused()).is_none());
}

#[test]
fn an_empty_click_in_the_3d_view_selects_the_job() {
    let mut h = pocket();
    let mut s = Script::new(&mut h);
    s.click("Calculate all");
    s.click("Operation pocket");
    let corner = empty_view_pos(s.shell()).unwrap();
    assert_eq!(s.h.state_mut().view_mut().pick_at(corner), None);
    // A drag from there orbits and selects nothing.
    s.h.hover_at(corner);
    s.h.run();
    let to = corner + egui::vec2(60.0, -60.0);
    for (pos, pressed) in [(corner, true), (to, false)] {
        if !pressed {
            s.h.event(egui::Event::PointerMoved(to));
            s.h.run();
        }
        s.h.event(egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        });
        s.h.run();
    }
    assert_eq!(s.shell().selection(), &Selection::Op("pocket".into()));
    // A Ctrl-click there keeps the selection, as it keeps the picks.
    let corner = empty_view_pos(s.shell()).unwrap();
    s.click_at("3D view", corner, Modifiers::COMMAND);
    assert_eq!(s.shell().selection(), &Selection::Op("pocket".into()));
    // A plain click selects the job.
    let n = s.shell().log().len();
    s.click_at("3D view", corner, Modifiers::NONE);
    shows_job(s.h);
    assert_eq!(ran_since(s.h, n), Vec::<String>::new(), "it runs nothing");
}

#[test]
fn the_name_field_renames_the_job_in_one_job_edit() {
    let mut h = new_job();
    let mut s = Script::new(&mut h);
    s.type_into("Job name", "bracket");
    let n = s.shell().log().len();
    s.click(crate::editors::APPLY_JOB);
    let ran = ran_since(s.h, n);
    assert_eq!(
        ran.iter().filter(|id| *id == "job.edit").count(),
        1,
        "{ran:?}"
    );
    assert!(
        ran.iter()
            .all(|id| id == "job.edit" || id == "job.validate"),
        "{ran:?}"
    );
    let edit = s
        .shell()
        .log()
        .iter()
        .rev()
        .find(|r| r.id == "job.edit")
        .unwrap();
    assert_eq!(edit.error, None);
    assert_eq!(s.shell().job().unwrap()["meta"]["name"], "bracket");
    // The Job stays selected, the name in its field.
    shows_job(s.h);
}
