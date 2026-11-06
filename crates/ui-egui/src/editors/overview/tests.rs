//! M2c.11: a click into empty space (the job tree, the 3D view) or Escape in the tree selects
//! nothing, and the inspector shows the job's overview; its lines for a new job, the pocket job
//! before and after Calculate and after an edit, a failed calculation; the next step selects
//! its placeholder; the name field still renames the job in one `job.edit`.

use super::NEXT;
use super::NOTHING_MISSING;
use crate::RibbonTab;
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
use crate::job_tree::Todo;
use egui::Key;
use egui::Modifiers;

const POCKET_DXF: &[u8] = include_bytes!("../../../../../corpus/07-pocket-rect/part.dxf");
const PART_PATH: &str = "/w/plate.dxf";
/// The first machine of the harness's library, which a new job is for (M2c.9).
const MACHINE: &str = "Machine: generic-grbl-300x300 · Generic GRBL router 300x300 · grbl-1.1";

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

fn lines(h: &Harness<'_, Shell>) -> Vec<String> {
    h.state().overview().unwrap().lines()
}

/// The overview is in the inspector: its name field and every line, by label.
fn shows_overview(h: &Harness<'_, Shell>) {
    assert_eq!(h.state().selection(), &Selection::None);
    h.get_by_label("Job name");
    h.get_by_label(crate::editors::APPLY_JOB);
    for line in lines(h) {
        h.get_by_label(&line);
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
fn a_click_into_empty_tree_space_shows_the_overview() {
    let mut h = pocket();
    assert_eq!(h.state().selection(), &Selection::Op("pocket".into()));
    let n = h.state().log().len();
    click_tree_space(&mut Script::new(&mut h));
    shows_overview(&h);
    assert_eq!(ran_since(&h, n), Vec::<String>::new(), "it runs nothing");
    // The active setup stays: the 3D view keeps showing it.
    assert_eq!(h.state().selected_setup(), Some("top"));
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
fn escape_in_the_tree_selects_nothing_and_leaves_it() {
    let mut h = pocket();
    Script::new(&mut h).click("Part plate");
    h.state_mut().ws.tree_take_focus = true;
    h.run();
    let row = crate::job_tree::row_id("Part plate");
    assert!(h.ctx.memory(|m| m.has_focus(row)));
    Script::new(&mut h).key("Escape", Modifiers::NONE, Key::Escape);
    shows_overview(&h);
    assert!(h.ctx.memory(|m| m.focused()).is_none());
}

#[test]
fn an_empty_click_in_the_3d_view_shows_the_overview() {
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
    // A plain click selects nothing.
    let n = s.shell().log().len();
    s.click_at("3D view", corner, Modifiers::NONE);
    shows_overview(s.h);
    assert_eq!(ran_since(s.h, n), Vec::<String>::new(), "it runs nothing");
}

#[test]
fn the_overview_of_a_new_job() {
    let h = new_job();
    assert_eq!(
        lines(&h),
        [
            MACHINE,
            "Parts: none",
            // The job's first setup is its stock and origin (M2c.10).
            "Stock and origin: not chosen yet",
            "Next: import a part"
        ]
    );
    shows_overview(&h);
    // A new job starts without a name.
    let name = &h.state().job().unwrap()["meta"]["name"];
    assert_eq!(name.as_str().unwrap_or_default(), "");
}

#[test]
fn the_overview_of_the_pocket_job_before_and_after_calculate() {
    let mut h = pocket();
    click_tree_space(&mut Script::new(&mut h));
    assert_eq!(
        lines(&h),
        [
            MACHINE,
            "Parts (1): plate",
            // One setup is quiet (M2c.10): its stock and its program.
            "Stock: Aluminium · box 80 × 60 × 15 mm",
            "Program: not calculated",
            "Next: calculate"
        ]
    );
    shows_overview(&h);
    // Calculated: the Verify tab's words, nothing missing.
    Script::new(&mut h).click("Calculate all");
    let verdict = h.state().verdict("top").unwrap();
    assert!(verdict.passed(), "{verdict:?}");
    let words = format!("Program: {}", verdict.words());
    assert!(words.starts_with("Program: passed"), "{words}");
    assert_eq!(
        lines(&h),
        [
            MACHINE,
            "Parts (1): plate",
            "Stock: Aluminium · box 80 × 60 × 15 mm",
            words.as_str(),
            NOTHING_MISSING
        ]
    );
    shows_overview(&h);
    // An edit since: out of date, and the calculation is the next step again.
    let mut s = Script::new(&mut h);
    s.click("Operation pocket");
    s.type_into("Cut feed (mm/min)", "1100");
    s.click("Apply operation");
    click_tree_space(&mut s);
    let l = lines(s.h);
    assert_eq!(l[3..], ["Program: out of date", "Next: calculate"]);
    shows_overview(s.h);
}

#[test]
fn the_overview_of_a_failed_calculation() {
    let mut h = pocket();
    Script::new(&mut h).click("Calculate all");
    // The calculation failed verification with one blocking finding, as the todo tests fail
    // it.
    let calc = h.state_mut().ws.calcs.get_mut("top").unwrap();
    calc.outcome = Err((
        pathcraft_engine::commands::run::VERIFICATION_FAILED.into(),
        "verification failed".into(),
    ));
    calc.report.findings = vec![crate::findings::Finding {
        level: crate::findings::Level::Block,
        code: "gouge".into(),
        message: "the cutter reaches into the part".into(),
        oracle: true,
        op: Some("pocket".into()),
        point: None,
        gcode: None,
        place: None,
    }];
    click_tree_space(&mut Script::new(&mut h));
    let (line, st) = h.state().overview().unwrap().programs[0].clone();
    assert_eq!(line, "Program: failed with 1 blocking finding");
    assert_eq!(st.color, crate::theme::color::ERROR);
    // A judged program is no step: nothing missing, the setup's line says it failed.
    assert_eq!(lines(&h).last().map(String::as_str), Some(NOTHING_MISSING));
    shows_overview(&h);
}

#[test]
fn the_next_step_selects_its_placeholder() {
    let mut h = new_job();
    let n = h.state().log().len();
    let label = format!("{NEXT}import a part");
    Script::new(&mut h).click(&label);
    assert_eq!(h.state().selection(), &Selection::Todo(Todo::Part));
    // As its row: the Geometry tab, where a part is imported; no command.
    assert_eq!(h.state().ribbon_tab(), RibbonTab::Geometry);
    assert_eq!(ran_since(&h, n), Vec::<String>::new());
    h.get_by_label("To do: import a part (STL, 3MF, STEP, DXF or SVG)");
    // The pocket job's next step: its calculation.
    let mut h = pocket();
    let mut s = Script::new(&mut h);
    click_tree_space(&mut s);
    s.click("Next: calculate");
    assert_eq!(
        s.shell().selection(),
        &Selection::Todo(Todo::Calculate("top".into()))
    );
    assert_eq!(s.shell().ribbon_tab(), RibbonTab::Toolpaths);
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
    // The overview stays, the name in its field.
    shows_overview(s.h);
}
