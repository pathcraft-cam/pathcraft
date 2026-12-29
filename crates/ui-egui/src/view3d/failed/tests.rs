//! Tests of a failing program in the 3D view (M2b.13): decoding, the dimmed palette, the
//! marks, and playback from the failing program at a line's step, without a GPU.

use super::*;
use crate::view3d::playback_tests::scene_value;
use crate::view3d::playback_tests::sim_value;
use pathcraft_engine::code;

/// The test simulation's value, failed by the oracle, as `sim.stock` returns it.
fn failing(at: usize) -> Result<Value, CommandError> {
    let mut v = sim_value(at);
    v["pass"] = serde_json::json!(false);
    Ok(serde_json::json!({ "value": v, "diagnostics": [] }))
}

fn view() -> View3d {
    let mut v = View3d::new();
    v.load(Ok(scene_value("top")));
    v
}

#[test]
fn dimmed_colours_lie_between_the_colour_and_the_background() {
    let c = [1.0, 0.5, 0.0, 1.0];
    let d = dim(c);
    let bg = buffers::BACKGROUND;
    for i in 0..3 {
        let (lo, hi) = if c[i] < bg[i] {
            (c[i], bg[i])
        } else {
            (bg[i], c[i])
        };
        assert!(lo <= d[i] && d[i] <= hi, "{d:?}");
        assert!((d[i] - bg[i]).abs() < (c[i] - bg[i]).abs() || c[i] == bg[i]);
    }
    assert_eq!(d[3], 1.0);
}

#[test]
fn a_failing_program_decodes_and_errors_say_why() {
    let p = FailedProgram::from_result(&failing(3)).unwrap();
    assert!(!p.data.pass);
    assert_eq!(p.stock.at, 3);
    let e = CommandError::new(code::INVALID_PARAMS, "no stock model");
    let why = FailedProgram::from_result(&Err(e)).unwrap_err();
    assert!(why.contains("no stock model"), "{why}");
    let mut v = sim_value(3);
    v["at"] = serde_json::json!(9);
    let why = FailedProgram::from_result(&Ok(serde_json::json!({ "value": v }))).unwrap_err();
    assert!(why.contains("step 9 of 3"), "{why}");
}

/// The step of a line: just after its first step; a line without a move after the step before
/// it; before the first move, 0.
#[test]
fn a_line_has_its_step() {
    let d = FailedProgram::from_result(&failing(3)).unwrap().data;
    // Steps 1, 2, 3 run lines 8, 9 and 10 of file 0.
    assert_eq!(d.step_of_line(0, 8), 1);
    assert_eq!(d.step_of_line(0, 10), 3);
    assert_eq!(d.step_of_line(0, 3), 0);
    assert_eq!(d.step_of_line(0, 9), 2);
    assert_eq!(d.step_of_line(0, 40), 3);
    assert_eq!(d.step_of_line(1, 1), 3);
}

/// Shown, the failing program's path is drawn dimmed in place of a preview; it plays back
/// from the same data, undimmed, at a step; a scene without a job drops it.
#[test]
fn the_failing_program_is_drawn_dimmed_and_plays_back() {
    let mut v = view();
    assert!(!v.has_path() && !v.dimmed());
    let p = Arc::new(FailedProgram::from_result(&failing(3)).unwrap());
    v.show_failed(Some(Ok(Arc::clone(&p))));
    assert!(v.has_path() && v.dimmed());
    let feed = crate::view3d::playback::sim_class(MoveClass::Cut) as usize;
    let rapid = crate::view3d::playback::sim_class(MoveClass::Rapid) as usize;
    assert_eq!(v.line_palette()[feed], dim(buffers::palette()[feed]));
    assert_eq!(v.line_palette()[rapid], dim(buffers::palette()[rapid]));
    // The move classes of a preview are not dimmed: nothing is out of date.
    let cut = usize::from(MoveClass::Cut.id());
    assert_eq!(v.line_palette()[cut], buffers::palette()[cut]);
    // Both path classes are drawn.
    let mask = v.visible_mask();
    assert!(
        mask & (1 << crate::view3d::playback::sim_class(MoveClass::Cut)) != 0
            && mask & (1 << crate::view3d::playback::sim_class(MoveClass::Rapid)) != 0
    );
    // The same program again keeps its buffers.
    let generation = v.failed.as_ref().unwrap().generation;
    v.show_failed(Some(Ok(Arc::clone(&p))));
    assert_eq!(v.failed.as_ref().unwrap().generation, generation);

    v.set_marks(vec![FindingMark {
        at: [10.0, 0.0, -1.0],
        blocking: true,
    }]);
    assert_eq!(v.marks().len(), 1);

    assert!(v.play_failed());
    assert!(v.seek_playback(2));
    let pb = v.playback().unwrap();
    assert_eq!(pb.player.position(), 2);
    assert!(!pb.player.playing());
    assert!(!v.dimmed(), "a playback is drawn in its colours");
    assert_eq!(v.line_palette()[feed], buffers::palette()[feed]);
    v.clear_playback();
    assert!(v.dimmed());

    // Out of date: the move classes are dimmed too.
    v.set_out_of_date(true);
    assert_eq!(v.line_palette()[cut], dim(buffers::palette()[cut]));

    v.load(Err(CommandError::new(code::NO_OPEN_JOB, "no job")));
    assert!(v.failed().is_none() && v.marks().is_empty() && !v.out_of_date());
    assert!(!v.play_failed());
}

#[test]
fn a_failing_program_that_cannot_be_drawn_says_why() {
    let mut v = view();
    v.show_failed(Some(Err("no_stock_model: nothing to play back".into())));
    assert!(v.failed().is_none());
    assert!(v.failed_error().unwrap().contains("no_stock_model"));
    v.show_failed(None);
    assert!(v.failed_error().is_none());
    // Without a scene there is nothing to draw it in.
    let mut v = View3d::new();
    v.show_failed(Some(Ok(Arc::new(
        FailedProgram::from_result(&failing(3)).unwrap(),
    ))));
    assert!(v.failed().is_none());
}
