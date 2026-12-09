//! Closed curves of a drawing that overlap (issue 467): `job.run` refuses them as
//! `crossing_curves`, with every place as a diagnostic at its curves and point (the workpiece
//! frame's, and in words the drawing's too), and offers the outer curve of a selected region
//! whose numbering they do not touch. The drawing is the issue's synthetic one: a plate with
//! two rectangles in it that overlap.

use super::*;
use crate::tests::MemHost;
use serde_json::json;

const MACHINE: &str = include_str!("../../../machines/generic-grbl-300x300.json");
const LASER_MACHINE: &str = include_str!("../../../machines/generic-grbl-dc-laser-400x400.json");

const DRAWING: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="50mm" viewBox="0 0 100 50">
  <path d="M 2 2 H 98 V 48 H 2 Z" fill="none" stroke="#000"/>
  <path d="M 20 15 H 45 V 35 H 20 Z" fill="#000"/>
  <path d="M 40 20 H 70 V 30 H 40 Z" fill="#000"/>
</svg>
"##;

/// A profile of the drawing with the selection `select`, on a stock 5 mm larger all round
/// (the program's origin at its corner, so the drawing's (45, 30) is the program's (50, 35)).
fn job(select: Value, transform: Option<Value>) -> Value {
    commands::job::example_job_with(|v| {
        v["parts"] = json!([{ "id": "sign", "source": {
            "path": "sign.svg", "sha256": sha256::hex(DRAWING.as_bytes()), "format": "svg" } }]);
        if let Some(t) = &transform {
            v["parts"][0]["transform"] = t.clone();
        }
        v["setups"][0]["stock"]["shape"] =
            json!({ "box": { "min": [-5, -5, 0], "max": [105, 55, 6] } });
        v["setups"][0]["operations"][0]["kind"] = json!({ "profile": {} });
        v["setups"][0]["operations"][0]["geometry"] = json!({ "select": select });
        v["setups"][0]["operations"][0]["heights"] = json!({ "bottom": -3.0, "step_down": 1.5 });
    })
}

fn run(job: &Value, machine: &str) -> Result<Value, CommandError> {
    let host = MemHost::default();
    for (p, b) in [
        ("j/sign.svg", DRAWING.as_bytes().to_vec()),
        ("j/job.json", serde_json::to_vec_pretty(job).unwrap()),
    ] {
        host.0.borrow_mut().insert(p.to_owned(), b);
    }
    let m = Machine::from_json(machine).unwrap();
    let mut ctx = Ctx::new(Box::new(host.clone()), BTreeMap::from([(m.id.clone(), m)]));
    let r = Registry::new().invoke(&mut ctx, "job.run", json!({ "path": "j/job.json" }));
    if r.is_err() {
        assert!(
            host.0.borrow().keys().all(|k| k.starts_with("j/")),
            "nothing is written"
        );
    }
    r
}

fn curves_of(d: &Diagnostic) -> (Option<&str>, &[u32], Option<[f64; 3]>) {
    match &d.location {
        Some(Location::Curves { part, curves, at }) => (part.as_deref(), curves, *at),
        other => panic!("{other:?}"),
    }
}

#[test]
fn overlapping_curves_are_refused_with_every_place_in_both_frames() {
    let e = run(&job(json!({ "regions": [0] }), None), MACHINE).unwrap_err();
    assert_eq!(e.code, code::CROSSING_CURVES);
    assert_eq!(
        e.location,
        Some(Location::File {
            path: "j/job.json".into(),
            pointer: Some("/setups/0/operations/0/geometry".into()),
            line: None,
            column: None
        })
    );
    // The program's coordinates and the drawing's, the count, and what selected them.
    assert_eq!(
        e.message,
        "contours 2 and 3 cross or touch at (50, 25) in the program's coordinates, (45, 20) in \
         the drawing (Y up), the first of 2 places where closed curves of the drawing cross or \
         touch; the operation selects regions, which every closed curve of the drawing bounds"
    );
    assert!(explain::is_plain(&e.message));
    // Each place: both curves and the point in the workpiece frame, on the drawing's plane
    // (the job frame's z = 0 is 6 mm below the program's origin on the stock's top).
    let places: Vec<_> = e
        .diagnostics
        .iter()
        .filter(|d| d.code == code::CROSSING_CURVES)
        .collect();
    assert_eq!(places.len(), 2);
    assert!(places.iter().all(|d| d.severity == Severity::Error));
    assert_eq!(
        curves_of(places[0]),
        (Some("sign"), &[1, 2][..], Some([50.0, 25.0, -6.0]))
    );
    assert_eq!(
        curves_of(places[1]),
        (Some("sign"), &[1, 2][..], Some([50.0, 35.0, -6.0]))
    );
    assert_eq!(
        places[1].message,
        "contours 2 and 3 cross or touch at (50, 35) in the program's coordinates, (45, 30) in \
         the drawing (Y up)"
    );
    // The plate's outer curve is offered in place of its region, as an info.
    let fix: Vec<_> = e
        .diagnostics
        .iter()
        .filter(|d| d.code == code::SELECT_OUTER_CURVES)
        .collect();
    assert_eq!(fix.len(), 1);
    assert_eq!(fix[0].severity, Severity::Info);
    assert_eq!(curves_of(fix[0]), (Some("sign"), &[0][..], None));
    assert_eq!(e.diagnostics.len(), 3);
    // What it offers plans and passes verification.
    let v = run(&job(json!({ "curves": [0] }), None), MACHINE).unwrap();
    assert_eq!(v["value"]["report"]["pass"], json!(true), "{v:#}");
}

#[test]
fn other_selections_of_the_overlapping_curves_offer_no_other_selection() {
    for select in [json!("all"), json!({ "curves": [1, 2] })] {
        let e = run(&job(select, None), MACHINE).unwrap_err();
        assert_eq!(e.code, code::CROSSING_CURVES);
        assert_eq!(e.diagnostics.len(), 2, "{e:?}");
        assert!(
            e.diagnostics
                .iter()
                .all(|d| d.code == code::CROSSING_CURVES)
        );
    }
}

#[test]
fn a_moved_drawing_gives_the_place_in_the_jobs_coordinates() {
    let moved = json!([[1, 0, 0, 10], [0, 1, 0, 0], [0, 0, 1, 0]]);
    let mut j = job(json!({ "regions": [0] }), Some(moved));
    j["setups"][0]["stock"]["shape"] = json!({ "box": { "min": [5, -5, 0], "max": [115, 55, 6] } });
    let e = run(&j, MACHINE).unwrap_err();
    assert!(
        e.message.starts_with(
            "contours 2 and 3 cross or touch at (50, 25) in the program's coordinates, (55, 20) \
             in the job's coordinates,"
        ),
        "{}",
        e.message
    );
}

/// The issue's laser case: a fill of the two shapes fails the same way, located the same.
#[test]
fn a_laser_fill_of_overlapping_curves_is_refused_the_same_way() {
    let mut j = job(json!({ "curves": [1, 2] }), None);
    j["machine"] = json!({ "ref": { "id": "generic-grbl-dc-laser-400x400" } });
    j["tools"] = json!([]);
    j["lasers"] = json!([{ "id": "diode", "laser": { "name": "5 W diode", "spot_d": 0.2, "focus_distance": 20 } }]);
    j["setups"][0]["stock"]["material"] = json!({ "wood": { "kind": "plywood" } });
    j["setups"][0]["operations"] = json!([{
        "id": "fill", "tool": "diode",
        "kind": { "laser_fill": { "power": 0.35, "overscan": 1.5 } },
        "geometry": { "select": { "curves": [1, 2] } },
        "feeds": { "rpm": 0, "cut": 2500, "plunge": 300 }
    }]);
    let e = run(&j, LASER_MACHINE).unwrap_err();
    assert_eq!(e.code, code::CROSSING_CURVES, "{e:?}");
    assert_eq!(e.diagnostics.len(), 2);
    assert_eq!(
        curves_of(&e.diagnostics[0]),
        (Some("sign"), &[1, 2][..], Some([50.0, 25.0, -6.0]))
    );
    // The same two curves burnt as lines are no regions and plan.
    j["setups"][0]["operations"][0]["kind"] = json!({ "laser_line": { "power": 0.6 } });
    let v = run(&j, LASER_MACHINE).unwrap();
    assert_eq!(v["value"]["report"]["pass"], json!(true), "{v:#}");
}

#[test]
fn the_codes_are_explained_as_a_drawing_to_correct() {
    let x = explain::explain(code::CROSSING_CURVES).unwrap();
    assert_eq!(x.title, "Shapes in the drawing overlap");
    assert!(x.action.contains("Path > Union"), "{}", x.action);
    assert!(!x.action.contains("field"), "{}", x.action);
    let fix = explain::explain(code::SELECT_OUTER_CURVES).unwrap();
    assert!(
        fix.meaning.contains("leaves out everything inside"),
        "{}",
        fix.meaning
    );
}

#[test]
fn a_curves_location_reads_and_writes_as_data() {
    let at = Location::Curves {
        part: Some("sign".into()),
        curves: vec![1, 2],
        at: Some([50.0, 25.0, -6.0]),
    };
    let v = serde_json::to_value(&at).unwrap();
    assert_eq!(
        v,
        json!({ "kind": "curves", "part": "sign", "curves": [1, 2], "at": [50.0, 25.0, -6.0] })
    );
    assert_eq!(serde_json::from_value::<Location>(v).unwrap(), at);
    let bare: Location =
        serde_json::from_value(json!({ "kind": "curves", "curves": [0] })).unwrap();
    assert_eq!(
        bare,
        Location::Curves {
            part: None,
            curves: vec![0],
            at: None
        }
    );
}
