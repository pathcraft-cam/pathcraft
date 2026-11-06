//! UI tests of M2b.13 (review UX-6, findings M4 and V4): a program that failed verification
//! drawn dimmed with its findings marked, *Locate* into playback at the finding's step, and a
//! toolpath an edit made stale drawn dimmed until it is calculated again.

use crate::Shell;
use crate::bottom_tests::block_files;
use crate::bottom_tests::block_job;
use crate::bottom_tests::click;
use crate::bottom_tests::open;
use crate::bottom_tests::ui;
use crate::empty_state::Next;
use crate::findings::Finding;
use crate::findings::Level;
use crate::harness::Harness;
use crate::harness::NodeT;
use crate::harness::Queryable;
use crate::messages::Scope;
use crate::view3d::ViewState;
use crate::view3d::buffers;
use crate::view3d::failed::FindingMark;
use crate::view3d::failed::dim;
use crate::view3d::playback::CLASS_SIM_FEED;
use pathcraft_engine::Location;
use pathcraft_engine::Severity;
use pathcraft_engine::preview::MoveClass;
use serde_json::json;

/// The toolpath segments of the scene the view shows (the preview, not a failing program).
fn preview_segments(h: &Harness<'_, Shell>) -> usize {
    match h.state().view().state() {
        ViewState::Ready(l) => l.segments,
        other => panic!("no scene: {other:?}"),
    }
}

/// The commands run since `from` in the shell's log, by id.
fn ran_since(h: &Harness<'_, Shell>, from: usize) -> Vec<String> {
    h.state().log()[from..]
        .iter()
        .map(|r| r.id.clone())
        .collect()
}

/// A clamp in the facing passes' way: the oracle fails the program (`fixture_contact`).
fn add_clamp(h: &mut Harness<'_, Shell>) {
    let clamp = json!([{ "name": "clamp", "shape": { "box": { "min": [102, 20, 0], "max": [112, 40, 25] } } }]);
    let added = h.state_mut().edit(
        "job.edit",
        json!({ "patch": [{ "op": "add", "path": "/setups/0/fixtures", "value": clamp }] }),
    );
    assert!(added.is_some(), "{:?}", h.state().problem_lines());
    h.run();
}

/// The marks the view should draw: every blocking or warning finding with a point.
fn expected_marks(h: &Harness<'_, Shell>) -> Vec<FindingMark> {
    h.state()
        .verify_report()
        .unwrap()
        .findings
        .iter()
        .filter(|f| f.level != Level::Info)
        .filter_map(|f| {
            Some(FindingMark {
                at: f.point?,
                blocking: f.level == Level::Block,
            })
        })
        .collect()
}

/// The first finding of the Verify tab's first group, with its index.
fn first_finding(h: &Harness<'_, Shell>) -> (usize, Finding) {
    let r = h.state().verify_report().unwrap();
    let i = r.groups()[0].listed[0];
    (i, r.findings[i].clone())
}

/// After a failing calculation the view holds the failing program, dimmed, with a mark at each
/// finding's point, and never the older passing program `view.scene` still returns (V4).
#[test]
fn a_failing_calculation_is_drawn_dimmed_with_its_findings_marked() {
    let files = block_files();
    let mut h = ui(&files);
    open(&mut h, block_job(100.0, false));
    click(&mut h, "Calculate all");
    assert!(h.state().verdict("top").unwrap().passed());
    assert!(preview_segments(&h) > 0);
    assert!(h.state().view().failed().is_none());
    assert!(!h.state().view().dimmed());

    add_clamp(&mut h);
    let from = h.state().log().len();
    click(&mut h, "Calculate all");
    // job.run fails; sim.render_png reports on the failing program, sim.stock reads its path.
    let ran = ran_since(&h, from);
    let at = ran.iter().position(|id| id == "job.run").unwrap();
    assert_eq!(ran[at..at + 3], ["job.run", "sim.render_png", "sim.stock"]);
    assert!(!h.state().verdict("top").unwrap().passed());

    // The passing program the session still holds is not shown (V4) ...
    let scene = h.state().log().iter().rev().find(|r| r.id == "view.scene");
    assert!(scene.is_some());
    assert_eq!(preview_segments(&h), 0);
    // ... the failing one is, dimmed.
    let v = h.state().view();
    let failed = v.failed().unwrap();
    assert!(!failed.data.pass);
    assert_eq!(failed.data.setup, "top");
    assert!(failed.data.steps() > 0);
    assert!(v.has_path() && v.dimmed());
    let feed = CLASS_SIM_FEED as usize;
    assert_eq!(v.line_palette()[feed], dim(buffers::palette()[feed]));
    assert_ne!(v.line_palette()[feed], buffers::palette()[feed]);
    // A mark at each finding's point, in its severity's colour.
    let marks = expected_marks(&h);
    assert!(marks.iter().any(|m| m.blocking));
    assert_eq!(h.state().view().marks(), marks.as_slice());
    // The canvas says what it is and what to do.
    assert_eq!(h.state().next_step(), Some(Next::Findings));
    h.get_by_label("The program did not pass verification");
    h.get_by_label_contains("Program that failed verification, drawn dimmed: ");
    // The strip names the operation failed, not out of date (M4).
    h.get_by_label_contains(
        "Job status: 1 of 1 operations failed · last result: the program failed",
    );
    // It can be played back.
    assert!(!h.get_by_label("Simulate").accesskit_node().is_disabled());

    // Calculated again without the clamp, it passes: the failing program and its marks go.
    h.state_mut().edit(
        "job.edit",
        json!({ "patch": [{ "op": "remove", "path": "/setups/0/fixtures" }] }),
    );
    h.run();
    click(&mut h, "Calculate all");
    assert!(h.state().view().failed().is_none());
    assert!(h.state().view().marks().is_empty());
    assert!(preview_segments(&h) > 0);
    assert!(!h.state().view().dimmed());
    assert_eq!(h.state().next_step(), None);
}

/// *Locate* in the Verify tab opens playback of the failing program paused at the finding's
/// step, with the tool there and the oracle's stock at that step, from what Calculate read:
/// only the stocks are asked for.
#[test]
fn locate_opens_playback_at_the_findings_step() {
    let files = block_files();
    let mut h = ui(&files);
    open(&mut h, block_job(100.0, true));
    click(&mut h, "Calculate all");
    let (_, f) = first_finding(&h);
    let g = f.gcode.unwrap();
    let point = f.point.unwrap();
    click(&mut h, "Verify");
    let from = h.state().log().len();
    h.get_all_by_label("Locate").next().unwrap().scroll_to_me();
    h.run();
    h.get_all_by_label("Locate").next().unwrap().click();
    h.run();

    let v = h.state().view();
    let p = v.playback().expect("Locate opened playback");
    assert!(!p.data.pass);
    assert!(!p.player.playing(), "paused");
    let k = p.player.position();
    assert_eq!(k, p.data.step_of_line(g.file, g.line));
    assert!(k > 0);
    // The step runs the finding's line; the tool is shown there.
    assert_eq!(p.data.line_at(k), Some((g.file, g.line)));
    assert!(p.data.pose_at(k).is_some() && p.data.tool_at(k).is_some());
    // The oracle's stock at that step, asked for at once (no path: the program is the one
    // Calculate read).
    assert_eq!(p.stock.at, k);
    let ran: Vec<_> = h.state().log()[from..].to_vec();
    assert!(!ran.is_empty());
    for r in &ran {
        assert!(
            r.id == "view.scene" || (r.id == "sim.stock" && r.params["include_path"] == false),
            "{} {}",
            r.id,
            r.params
        );
    }
    // The view is centred on the finding and keeps its marks; the playback is not dimmed.
    assert_eq!(v.camera().target, point);
    assert_eq!(v.marker(), Some(point));
    assert!(!v.marks().is_empty());
    assert!(!v.dimmed());
    assert_eq!(h.state().next_step(), None);
    // The playback names the step's line.
    h.get_by_label_contains(&format!("Step {k} of "));
    // The timeline marks the findings at the steps of their lines (M2b.22), the blocking ones
    // among them.
    let marks = &p.timeline.marks;
    let report = h.state().verify_report().unwrap();
    let lines: Vec<_> = report
        .findings
        .iter()
        .filter(|f| f.oracle && f.level != Level::Info)
        .filter_map(|f| {
            f.gcode
                .map(|g| (p.data.step_of_line(g.file, g.line), f.level))
        })
        .collect();
    assert_eq!(marks.len(), lines.len());
    assert!(marks.iter().any(|m| m.blocking));
    assert!(
        marks
            .iter()
            .any(|m| m.at == k && m.blocking == (f.level == Level::Block))
    );
    for (at, level) in lines {
        assert!(
            marks
                .iter()
                .any(|m| m.at == at && m.blocking == (level == Level::Block)),
            "{at}"
        );
    }

    // Closed, the failing program is drawn dimmed again.
    click(&mut h, "Close playback");
    assert!(h.state().view().playback().is_none());
    assert!(h.state().view().dimmed());
}

/// The Messages tab's *Show in 3D view* on a message at a finding's point locates that finding
/// as *Locate* does: playback at its step.
#[test]
fn show_in_3d_view_opens_playback_at_the_findings_step() {
    let files = block_files();
    let mut h = ui(&files);
    open(&mut h, block_job(100.0, true));
    click(&mut h, "Calculate all");
    let (_, f) = first_finding(&h);
    let g = f.gcode.unwrap();
    h.state_mut().begin(Scope::Calc("top".into()));
    h.state_mut().msgs.push(
        Severity::Error,
        "fixture_contact",
        "the tool hits a clamp",
        Some(Location::Point {
            at: f.point.unwrap(),
        }),
        Some("job.run"),
    );
    click(&mut h, "Messages");
    click(&mut h, crate::messages::SHOW_PLACE);
    let p = h.state().view().playback().expect("playback");
    assert_eq!(p.player.position(), p.data.step_of_line(g.file, g.line));
    assert!(!p.player.playing());
}

/// *Locate* on a warning of a program that passed starts playback as Simulate does
/// (`sim.stock` with the path); a finding of the whole program is shown at the final stock.
#[test]
fn locate_plays_back_a_passing_program_too() {
    let files = block_files();
    let mut h = ui(&files);
    // The stock 10 mm longer than the part: facing leaves the strip beside it (a warning).
    open(&mut h, block_job(110.0, false));
    click(&mut h, "Calculate all");
    assert!(h.state().view().failed().is_none());
    assert!(
        h.state().view().marks().is_empty(),
        "marks are a failing program's"
    );
    let r = h.state().verify_report().unwrap();
    let i = r
        .findings
        .iter()
        .position(|f| f.oracle && f.level == Level::Warning && f.point.is_some())
        .expect("a located warning");
    let f = r.findings[i].clone();
    let from = h.state().log().len();
    assert!(h.state_mut().locate(i));
    h.run();
    let ran = ran_since(&h, from);
    assert_eq!(ran.first().map(String::as_str), Some("sim.stock"));
    assert_ne!(h.state().log()[from].params["include_path"], false);
    let p = h.state().view().playback().expect("playback");
    let k = match f.gcode {
        Some(g) => p.data.step_of_line(g.file, g.line),
        None => p.data.steps(),
    };
    assert_eq!(p.player.position(), k);
    assert!(!p.player.playing());
}

/// An edit dims the toolpath shown, with a note on the canvas to calculate; an undo back to
/// the calculated job, or calculating again, clears it. A failing program made stale stays
/// drawn dimmed, its marks gone with the findings.
#[test]
fn an_edit_dims_the_path_until_it_is_calculated_again() {
    let files = block_files();
    let mut h = ui(&files);
    open(&mut h, block_job(100.0, false));
    click(&mut h, "Calculate all");
    assert!(!h.state().view().dimmed());

    let changed = h.state_mut().edit(
        "op.update",
        json!({ "id": "op-1", "changes": { "feeds": { "cut": 1000 } } }),
    );
    assert!(changed.is_some(), "{:?}", h.state().problem_lines());
    h.run();
    let v = h.state().view();
    assert!(preview_segments(&h) > 0, "the toolpath stays drawn");
    assert!(v.out_of_date() && v.dimmed());
    let cut = usize::from(MoveClass::Cut.id());
    assert_eq!(v.line_palette()[cut], dim(buffers::palette()[cut]));
    assert_eq!(h.state().next_step(), Some(Next::OutOfDate));
    h.get_by_label("Out of date: the job changed since this calculation");

    // Undone, the job is the calculated one again.
    click(&mut h, "Job");
    click(&mut h, "Undo");
    assert!(!h.state().view().dimmed());
    assert_eq!(h.state().next_step(), None);

    // A failing program, then an edit: still drawn, dimmed, without marks.
    add_clamp(&mut h);
    click(&mut h, "Calculate all");
    assert!(!h.state().view().marks().is_empty());
    let changed = h.state_mut().edit(
        "op.update",
        json!({ "id": "op-1", "changes": { "feeds": { "cut": 1000 } } }),
    );
    assert!(changed.is_some());
    h.run();
    let v = h.state().view();
    assert!(v.failed().is_some() && v.out_of_date() && v.dimmed());
    assert!(v.marks().is_empty());
    assert_eq!(h.state().next_step(), Some(Next::OutOfDate));
    // The note's button calculates the setup, as the ribbon's Calculate setup does.
    click(&mut h, crate::empty_state::CALCULATE);
    let v = h.state().view();
    assert!(!v.out_of_date());
    assert!(v.failed().is_some(), "it still fails: the clamp is there");
    assert!(!v.marks().is_empty());
    assert_eq!(h.state().next_step(), Some(Next::Findings));
}
