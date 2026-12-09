//! Crossing curves in the shell (issue 467), on the issue's synthetic drawing (a plate with two
//! rectangles in it that overlap): the error's card says what is wrong in the app's numbers
//! and sends nobody to a field; *Show in 3D view* draws the curves and marks every place; the
//! outer contour offered in place of the region changes the job only after the prompt is
//! confirmed, as one undo step.

use crate::Shell;
use crate::crossings::CHANGE;
use crate::crossings::KEEP;
use crate::crossings::QUESTION;
use crate::crossings::Reselect;
use crate::crossings::SELECT_OUTER;
use crate::crossings::in_app_numbers;
use crate::harness::Harness;
use crate::harness::MemHost;
use crate::harness::Queryable;
use crate::harness::Script;
use crate::harness::TALL;
use crate::harness::harness_sized;
use crate::harness::shell_with;
use crate::messages::Message;
use crate::messages::SHOW_FIELD;
use crate::messages::SHOW_PLACE;
use crate::messages::Target;
use crate::view3d::shown::ShownCurves;
use pathcraft_engine::Severity;
use serde_json::Value;
use serde_json::json;

pub(crate) const SIGN_SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="50mm" viewBox="0 0 100 50">
  <path d="M 2 2 H 98 V 48 H 2 Z" fill="none" stroke="#000"/>
  <path d="M 20 15 H 45 V 35 H 20 Z" fill="#000"/>
  <path d="M 40 20 H 70 V 30 H 40 Z" fill="#000"/>
</svg>
"##;
pub(crate) const SIGN_PATH: &str = "/w/sign.svg";
pub(crate) const SIGN_JOB_PATH: &str = "/w/sign.json";

/// A profile of the plate's region (region 0 of the drawing) on a stock 5 mm larger all round.
pub(crate) fn sign_job() -> Vec<u8> {
    serde_json::to_vec_pretty(&sign_job_value()).unwrap_or_default()
}

fn sign_job_value() -> Value {
    json!({
        "schema": "pathcraft.job/1",
        "meta": { "name": "sign" },
        "machine": { "ref": { "id": "generic-grbl-300x300" } },
        "tools": [{
            "id": "flat6",
            "tool": {
                "number": 1, "name": "6 mm flat", "cutter": { "kind": "flat", "d": 6 },
                "flute_length": 20, "shank_d": 6, "stickout": 30, "gauge_length": 70,
                "flutes": 2, "center_cutting": true
            }
        }],
        "parts": [{ "id": "sign", "source": {
            "path": SIGN_PATH, "sha256": pathcraft_engine::sha256::hex(SIGN_SVG.as_bytes()),
            "format": "svg" } }],
        "setups": [{
            "id": "top",
            "stock": { "shape": { "box": { "min": [-5, -5, 0], "max": [105, 55, 6] } }, "material": "aluminium" },
            "wcs": { "register": "G54", "origin": { "stock_corner": { "x": "min", "y": "min", "z": "top" } } },
            "operations": [{
                "id": "outline", "tool": "flat6", "kind": { "profile": {} },
                "geometry": { "select": { "regions": [0] } },
                "heights": { "bottom": -3.0, "step_down": 1.5 },
                "feeds": { "rpm": 18000, "cut": 1200, "plunge": 300 }
            }]
        }]
    })
}

/// The sign job open and calculated: the calculation fails with `crossing_curves`.
fn failed() -> Harness<'static, Shell> {
    failed_job(sign_job())
}

fn failed_job(job: Vec<u8>) -> Harness<'static, Shell> {
    let mut host = MemHost::default();
    host.files
        .insert(SIGN_PATH.to_owned(), SIGN_SVG.as_bytes().to_vec());
    host.files.insert(SIGN_JOB_PATH.to_owned(), job);
    let mut h = harness_sized(shell_with(host), TALL);
    Script::new(&mut h).pick_file("Open a job…", SIGN_JOB_PATH);
    click(&mut h, "Calculate all");
    h
}

fn click(h: &mut Harness<'_, Shell>, label: &str) {
    Script::new(h).click(label);
}

fn of_code(h: &Harness<'_, Shell>, code: &str) -> Vec<Message> {
    let found: Vec<Message> = (h.state().messages().current().iter())
        .filter(|m| m.code == code)
        .cloned()
        .collect();
    assert!(
        !found.is_empty(),
        "no {code}: {:?}",
        h.state().problem_lines()
    );
    found
}

fn select(h: &Harness<'_, Shell>) -> Value {
    h.state()
        .job()
        .map(|j| j["setups"][0]["operations"][0]["geometry"]["select"].clone())
        .unwrap_or_default()
}

fn edits(h: &Harness<'_, Shell>) -> usize {
    h.state()
        .log()
        .iter()
        .filter(|r| r.id == "job.edit")
        .map(|r| r.count)
        .sum()
}

fn undo_len(h: &Harness<'_, Shell>) -> usize {
    h.state().ws.job.as_ref().map_or(0, |j| j.undo.len())
}

/// The two places of the drawing where curves 1 and 2 cross, in the setup's workpiece frame.
const PLACES: [[f64; 3]; 2] = [[50.0, 25.0, -6.0], [50.0, 35.0, -6.0]];

#[test]
fn the_error_is_explained_as_a_drawing_to_correct_in_the_apps_numbers() {
    let h = failed();
    let all = of_code(&h, "crossing_curves");
    // The error and its two places; the outer contour offered with them is a note.
    assert_eq!(all.len(), 3, "{:?}", h.state().problem_lines());
    let error = &all[0];
    assert_eq!((error.severity, error.part_of), (Severity::Error, None));
    assert_eq!(error.headline(), "Shapes in the drawing overlap");
    // The job counts curves 1 and 2; the app shows them as contours 2 and 3, with the place
    // in both frames, how many there are, and what selected them.
    let cause = error.cause();
    assert!(
        cause.contains("ontours 2 and 3 cross or touch at (50, 25) in the program's coordinates, (45, 20) in the drawing (Y up)")
            && cause.contains("2 places")
            && cause.contains("the operation selects regions"),
        "{cause}"
    );
    let action = error.action().unwrap_or_default();
    assert!(
        action.contains("Path > Union") && !action.contains("field"),
        "{action}"
    );
    // Nothing is lost: the details keep the message as reported, with the job's numbers.
    assert!(
        error
            .details()
            .iter()
            .any(|l| l.contains("curves 1 and 2 cross")),
        "{:?}",
        error.details()
    );
    for (place, at) in all[1..].iter().zip(PLACES) {
        assert_eq!(place.part_of, Some(error.seq));
        assert_eq!(
            h.state().message_target(place.seq),
            Some(Target::Curves(ShownCurves {
                part: Some("sign".into()),
                curves: vec![1, 2],
                points: vec![at]
            }))
        );
    }
    let offer = &of_code(&h, "select_outer_curves")[0];
    assert_eq!(
        (offer.severity, offer.part_of),
        (Severity::Info, Some(error.seq))
    );
    let cause = offer.cause();
    assert!(
        cause.contains("contours 1 in place of regions 1") && cause.contains("2 contours inside"),
        "{cause}"
    );
}

#[test]
fn show_in_3d_view_draws_both_curves_and_marks_every_place() {
    let mut h = failed();
    let error = of_code(&h, "crossing_curves")[0].clone();
    let all = ShownCurves {
        part: Some("sign".into()),
        curves: vec![1, 2],
        points: PLACES.to_vec(),
    };
    assert_eq!(
        h.state().message_target(error.seq),
        Some(Target::Curves(all.clone()))
    );
    assert_eq!(h.state().view().shown_curves(), None);
    // The error's card has the button; no card of it sends the user to a field.
    click(&mut h, "Messages");
    assert!(h.query_by_label(SHOW_FIELD).is_none());
    assert_eq!(h.get_all_by_label(SHOW_PLACE).count(), 3);
    if let Some(button) = h.get_all_by_label(SHOW_PLACE).next() {
        button.click();
    }
    h.run();
    assert_eq!(h.state().view().shown_curves(), Some(&all));
    // The view is centred on the first place, and both places are on the canvas.
    assert_eq!(h.state().view().marker(), None);
    for p in PLACES {
        assert!(h.state().view().screen_pos(p).is_some(), "{p:?}");
    }
    // One place's own card shows its curves and that place.
    let second = of_code(&h, "crossing_curves")[2].clone();
    assert!(h.state_mut().locate_message(second.seq));
    assert_eq!(
        h.state().view().shown_curves().map(|s| s.points.clone()),
        Some(vec![PLACES[1]])
    );
    // What is not in the scene is not drawn: a curve the drawing does not have, a point that
    // is no number; with nothing left, nothing is shown and the view says so.
    let odd = ShownCurves {
        part: Some("sign".into()),
        curves: vec![2, 99, 2],
        points: vec![[f64::NAN, 0.0, 0.0], PLACES[0]],
    };
    assert!(h.state_mut().show_curves(odd));
    assert_eq!(
        h.state().view().shown_curves(),
        Some(&ShownCurves {
            part: Some("sign".into()),
            curves: vec![2],
            points: vec![PLACES[0]]
        })
    );
    let nothing = ShownCurves {
        part: Some("no-such-part".into()),
        curves: vec![0],
        points: Vec::new(),
    };
    assert!(!h.state_mut().show_curves(nothing));
    // A scene loaded again shows no message's curves: their numbers may count something else.
    h.state_mut().refresh_view();
    h.run();
    assert_eq!(h.state().view().shown_curves(), None);
}

#[test]
fn the_outer_contour_is_selected_only_after_the_prompt_is_confirmed() {
    let mut h = failed();
    let offer = of_code(&h, "select_outer_curves")[0].clone();
    let change = Reselect {
        setup: 0,
        op: 0,
        op_id: "outline".into(),
        kind: "profile".into(),
        regions: vec![0],
        curves: vec![0],
    };
    assert_eq!(
        h.state().message_target(offer.seq),
        Some(Target::Reselect(change.clone()))
    );
    assert_eq!(
        (change.before(), change.after()),
        ("1 region: 1".to_owned(), "1 contour: 1".to_owned())
    );
    let (before, sent, steps) = (select(&h), edits(&h), undo_len(&h));
    assert_eq!(before, json!({ "regions": [0] }));

    // The button opens the prompt: the operation, before and after, what is left out. Nothing
    // has changed yet.
    click(&mut h, "Messages");
    click(&mut h, SELECT_OUTER);
    assert_eq!(h.state().reselect_asked(), Some(&change));
    for text in [
        QUESTION,
        "1 region: 1",
        "1 contour: 1",
        change.consequence(),
    ] {
        assert!(h.query_by_label(text).is_some(), "{text}");
    }
    assert!(
        h.query_by_label("Operation outline · Profile: its geometry changes.")
            .is_some()
    );
    assert_eq!(
        (select(&h), edits(&h), undo_len(&h)),
        (before.clone(), sent, steps)
    );
    // Keeping the selection changes nothing and sends nothing.
    click(&mut h, KEEP);
    assert_eq!(h.state().reselect_asked(), None);
    assert_eq!(
        (select(&h), edits(&h), undo_len(&h)),
        (before.clone(), sent, steps)
    );

    // Confirmed: one job.edit, one undo step, the selection is the outer contour.
    click(&mut h, SELECT_OUTER);
    click(&mut h, CHANGE);
    assert_eq!(h.state().reselect_asked(), None);
    assert_eq!(select(&h), json!({ "curves": [0] }));
    assert_eq!((edits(&h), undo_len(&h)), (sent + 1, steps + 1));
    // The offer is gone with the regions it was about, and applying it again by hand is
    // refused with a message, not sent.
    assert_eq!(h.state().message_target(offer.seq), None);
    assert!(!h.state_mut().reselect(&change));
    assert_eq!(edits(&h), sent + 1);
    assert!(
        h.state()
            .messages()
            .current()
            .iter()
            .any(|m| m.code == "nothing_changed" && m.severity == Severity::Warning)
    );
    // The job calculates: no crossing error is left.
    click(&mut h, "Calculate all");
    assert!(
        h.state()
            .messages()
            .current()
            .iter()
            .all(|m| m.code != "crossing_curves" && m.severity != Severity::Error),
        "{:?}",
        h.state().problem_lines()
    );
    // Undo takes the one step back.
    h.state_mut().undo();
    h.run();
    assert_eq!(select(&h), before);
}

#[test]
fn only_a_region_selection_of_the_open_job_is_offered_another() {
    let mut h = failed();
    let offer = of_code(&h, "select_outer_curves")[0].clone();
    let error = of_code(&h, "crossing_curves")[0].clone();
    assert!(h.state().reselect_of_message(&offer).is_some());
    // Not for the error itself, an offer without curves, or one whose count does not match.
    assert!(h.state().reselect_of_message(&error).is_none());
    for curves in [vec![], vec![0, 3]] {
        let mut odd = offer.clone();
        odd.location = Some(pathcraft_engine::Location::Curves {
            part: None,
            curves,
            at: None,
        });
        assert!(h.state().reselect_of_message(&odd).is_none());
    }
    // Not once the job is closed.
    click(&mut h, "New job");
    assert!(h.state().reselect_of_message(&offer).is_none());
}

#[test]
fn messages_read_in_the_apps_numbers() {
    for (reported, shown) in [
        (
            "curves 1 and 2 cross or touch at (50, 25)",
            "contours 2 and 3 cross or touch at (50, 25)",
        ),
        (
            "curve 0 crosses itself at (3, 4)",
            "contour 1 crosses itself at (3, 4)",
        ),
        (
            "selecting curves 0, 4 in place of regions 0, 1 avoids the crossings: it leaves out the 2 curves inside them",
            "selecting contours 1, 5 in place of regions 1, 2 avoids the crossings: it leaves out the 2 contours inside them",
        ),
        // Only the numbers that directly follow the word: counts and coordinates stay.
        (
            "the first of 2 places where closed curves of the drawing cross",
            "the first of 2 places where closed contours of the drawing cross",
        ),
        ("Curves 7. 3 more", "Contours 8. 3 more"),
        ("no curves at all", "no contours at all"),
        ("curve 18446744073709551615", "contour 18446744073709551615"),
    ] {
        assert_eq!(in_app_numbers(reported), shown);
    }
}

/// With two setups, the curves are shown in the scene of the setup whose calculation failed,
/// whichever is selected: their numbers are that setup's.
#[test]
fn the_curves_are_shown_in_their_setups_scene() {
    let mut job = sign_job_value();
    let mut second = job["setups"][0].clone();
    second["id"] = json!("second");
    second["operations"][0]["id"] = json!("outline-2");
    second["operations"][0]["geometry"] = json!({ "select": { "curves": [0] } });
    if let Some(setups) = job["setups"].as_array_mut() {
        setups.push(second);
    }
    let mut h = failed_job(serde_json::to_vec_pretty(&job).unwrap_or_default());
    let error = of_code(&h, "crossing_curves")[0].clone();
    assert_eq!(error.scope, crate::messages::Scope::Calc("top".into()));
    h.state_mut()
        .select(crate::workspace::Selection::Program("second".into()));
    h.run();
    assert_eq!(h.state().setup.as_deref(), Some("second"));
    assert!(h.state_mut().locate_message(error.seq));
    h.run();
    assert_eq!(h.state().setup.as_deref(), Some("top"));
    assert_eq!(
        h.state().view().shown_curves().map(|s| s.curves.clone()),
        Some(vec![1, 2])
    );
}
