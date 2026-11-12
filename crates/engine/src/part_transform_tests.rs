//! `part.transform` (M2e.5): steps composed onto a part's transform in the job frame or a
//! setup's workpiece frame, exact quarter turns and mirrors, drawings kept level, and the errors.

use crate::Ctx;
use crate::Registry;
use crate::code;
use crate::commands::job::example_job_with;
use crate::sha256;
use crate::tests::box_stl;
use crate::tests::ctx_with;
use crate::tests::dxf_loop;
use pathcraft_geom::Vec3;
use serde_json::Value;
use serde_json::json;

const IDENTITY: [[f64; 4]; 3] = [
    [1.0, 0.0, 0.0, 0.0],
    [0.0, 1.0, 0.0, 0.0],
    [0.0, 0.0, 1.0, 0.0],
];

/// The docs' block job (a 100 × 60 × 20 box from the job frame's zero, stock 100 × 60 × 21,
/// origin at the stock's top front left corner) with a 60 × 30 DXF plate beside it, open in
/// the session; `edit` changes the job first.
fn session(edit: impl Fn(&mut Value)) -> Ctx {
    let stl = box_stl(Vec3::new(0.0, 0.0, 0.0), Vec3::new(100.0, 60.0, 20.0));
    let dxf = dxf_loop(&[(0.0, 0.0), (60.0, 0.0), (60.0, 30.0), (0.0, 30.0)]);
    let job = example_job_with(|v| {
        v["parts"] = json!([
            { "id": "block", "source": { "path": "part.stl", "sha256": sha256::hex(&stl), "format": "stl" } },
            { "id": "plate", "source": { "path": "plate.dxf", "sha256": sha256::hex(&dxf), "format": "dxf" } }
        ]);
        edit(v);
    });
    let mut ctx = ctx_with(&[
        ("j/part.stl", stl),
        ("j/plate.dxf", dxf),
        ("j/job.json", serde_json::to_vec(&job).unwrap()),
    ]);
    Registry::new()
        .invoke(&mut ctx, "job.open", json!({ "path": "j/job.json" }))
        .unwrap();
    ctx
}

fn call(ctx: &mut Ctx, params: Value) -> Result<Value, crate::CommandError> {
    Registry::new().invoke(ctx, "part.transform", params)
}

fn transform(ctx: &mut Ctx, part: usize) -> [[f64; 4]; 3] {
    let v = Registry::new().invoke(ctx, "job.get", json!({})).unwrap();
    match v["value"]["job"]["parts"][part].get("transform") {
        None => IDENTITY,
        Some(t) => serde_json::from_value(t.clone()).unwrap(),
    }
}

fn undo_len(ctx: &mut Ctx) -> usize {
    let v = Registry::new().invoke(ctx, "job.get", json!({})).unwrap();
    v["value"]["undo"].as_array().unwrap().len()
}

#[test]
fn a_quarter_turn_about_the_centre_and_back_is_exact() {
    let mut ctx = session(|_| {});
    let turn = |deg: f64| json!({ "part": "block", "steps": [{ "turn": { "axis": "z", "degrees": deg } }] });
    let v = call(&mut ctx, turn(90.0)).unwrap();
    assert_eq!(v["value"]["changed"], json!(["/parts/0/transform"]));
    // The box's centre (50, 30, 10) stays; X goes to Y.
    assert_eq!(
        transform(&mut ctx, 0),
        [
            [0.0, -1.0, 0.0, 80.0],
            [1.0, 0.0, 0.0, -20.0],
            [0.0, 0.0, 1.0, 0.0]
        ]
    );
    call(&mut ctx, turn(-90.0)).unwrap();
    assert_eq!(transform(&mut ctx, 0), IDENTITY);
    // Each call is one undo step, named by its steps.
    let v = Registry::new()
        .invoke(&mut ctx, "job.get", json!({}))
        .unwrap();
    let undo = v["value"]["undo"].as_array().unwrap();
    assert_eq!(undo.len(), 2);
    assert_eq!(undo[0]["command"], json!("part.transform"));
    assert!(
        undo[0]["summary"]
            .as_str()
            .unwrap()
            .contains("turn -90° about Z"),
        "{undo:?}"
    );
}

#[test]
fn steps_compose_in_order_and_round_trip() {
    let mut ctx = session(|_| {});
    let there = json!({ "part": "block", "steps": [
        { "move": { "by": [12.5, -3.25, 0] } },
        { "turn": { "axis": "x", "degrees": 90, "about": "origin" } },
        { "mirror": { "axis": "y", "about": [1, 2, 3] } },
        { "scale": { "factor": 2, "about": "origin" } }
    ] });
    call(&mut ctx, there).unwrap();
    let t = transform(&mut ctx, 0);
    // Every entry exact: quarter turns, mirrors and powers of two on grid values.
    assert_eq!(
        t,
        [
            [2.0, 0.0, 0.0, 25.0],
            [0.0, 0.0, 2.0, 8.0],
            [0.0, 2.0, 0.0, -6.5]
        ]
    );
    let back = json!({ "part": "block", "steps": [
        { "scale": { "factor": 0.5, "about": "origin" } },
        { "mirror": { "axis": "y", "about": [1, 2, 3] } },
        { "turn": { "axis": "x", "degrees": -90, "about": "origin" } },
        { "move": { "by": [-12.5, 3.25, 0] } }
    ] });
    call(&mut ctx, back).unwrap();
    assert_eq!(transform(&mut ctx, 0), IDENTITY);
}

#[test]
fn a_move_is_rounded_to_the_grid() {
    let mut ctx = session(|_| {});
    call(
        &mut ctx,
        json!({ "part": "block", "steps": [{ "move": { "by": [1.234_56, 0, -0.000_01] } }] }),
    )
    .unwrap();
    let t = transform(&mut ctx, 0);
    assert_eq!([t[0][3], t[1][3], t[2][3]], [1.2346, 0.0, 0.0]);
    assert!(t[2][3].is_sign_positive());
}

#[test]
fn lay_flat_turns_the_face_down_about_the_centre() {
    let mut ctx = session(|_| {});
    call(
        &mut ctx,
        json!({ "part": "block", "steps": [{ "lay_flat": { "face": [1, 0, 0] } }] }),
    )
    .unwrap();
    // The +X face points down; the centre (50, 30, 10) stays.
    assert_eq!(
        transform(&mut ctx, 0),
        [
            [0.0, 0.0, 1.0, 40.0],
            [0.0, 1.0, 0.0, 0.0],
            [-1.0, 0.0, 0.0, 60.0]
        ]
    );
    // A face already down changes nothing and records no step.
    let none = call(
        &mut ctx,
        json!({ "part": "block", "steps": [{ "lay_flat": { "face": [0, 0, -1] } }] }),
    )
    .unwrap();
    assert_eq!(none["value"]["changed"], json!([]));
    assert!(
        none["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .any(|d| d["code"] == json!(code::NO_CHANGE)),
        "{none}"
    );
}

#[test]
fn a_setup_frame_turns_about_its_origin() {
    let mut ctx = session(|_| {});
    // The setup's zero is the stock's top front left corner, (0, 0, 21) in the job frame.
    call(
        &mut ctx,
        json!({ "part": "block", "setup": "top", "steps": [
            { "turn": { "axis": "x", "degrees": 180, "about": "origin" } }
        ] }),
    )
    .unwrap();
    assert_eq!(
        transform(&mut ctx, 0),
        [
            [1.0, 0.0, 0.0, 0.0],
            [0.0, -1.0, 0.0, 0.0],
            [0.0, 0.0, -1.0, 42.0]
        ]
    );
    // A point of the frame is a point there: (0, 0, −1) is (0, 0, 20) in the job frame.
    let mut ctx = session(|_| {});
    call(
        &mut ctx,
        json!({ "part": "block", "setup": "top", "steps": [
            { "scale": { "factor": 2, "about": [0, 0, -1] } }
        ] }),
    )
    .unwrap();
    assert_eq!(transform(&mut ctx, 0)[2], [0.0, 0.0, 2.0, -20.0]);
}

#[test]
fn a_drawing_turns_about_z_and_mirrors_but_never_tilts() {
    let mut ctx = session(|_| {});
    call(
        &mut ctx,
        json!({ "part": "plate", "steps": [
            { "turn": { "axis": "z", "degrees": 90 } },
            { "mirror": { "axis": "x" } },
            { "scale": { "factor": 0.5 } }
        ] }),
    )
    .unwrap();
    let t = transform(&mut ctx, 1);
    assert!(crate::transform::keeps_drawing_level(&t), "{t:?}");
    // About the plate's centre (30, 15): a quarter turn, then a mirror in X, then halved.
    assert_eq!(
        t,
        [
            [0.0, 0.5, 0.0, 22.5],
            [0.5, 0.0, 0.0, 0.0],
            [0.0, 0.0, 0.5, 0.0]
        ]
    );
    for step in [
        json!({ "turn": { "axis": "x", "degrees": 90 } }),
        json!({ "turn": { "axis": [0, 1, 1], "degrees": 30 } }),
        json!({ "lay_flat": { "face": [1, 0, 0] } }),
    ] {
        let before = undo_len(&mut ctx);
        let e = call(
            &mut ctx,
            json!({ "part": "plate", "steps": [{ "move": { "by": [1, 0, 0] } }, step] }),
        )
        .unwrap_err();
        assert_eq!(e.code, code::UNSUPPORTED, "{step}: {e}");
        assert!(format!("{:?}", e.location).contains("/steps/1"), "{e:?}");
        assert_eq!(undo_len(&mut ctx), before, "nothing changes: {step}");
        assert_eq!(transform(&mut ctx, 1), t);
    }
}

#[test]
fn bad_params_are_errors_that_change_nothing() {
    let mut ctx = session(|_| {});
    let cases = [
        (
            json!({ "steps": [{ "move": { "by": [1, 0, 0] } }] }),
            code::INVALID_PARAMS,
            "/part",
        ),
        (
            json!({ "part": "lid", "steps": [{ "move": { "by": [1, 0, 0] } }] }),
            code::UNKNOWN_REFERENCE,
            "/part",
        ),
        (
            json!({ "part": "block", "setup": "side", "steps": [{ "move": { "by": [1, 0, 0] } }] }),
            code::UNKNOWN_REFERENCE,
            "/setup",
        ),
        (
            json!({ "part": "block", "steps": [] }),
            code::INVALID_PARAMS,
            "/steps",
        ),
        (
            json!({ "part": "block", "steps": [{ "turn": { "axis": [0, 0, 0], "degrees": 5 } }] }),
            code::INVALID_PARAMS,
            "/steps/0",
        ),
        (
            json!({ "part": "block", "steps": [{ "scale": { "factor": 0 } }] }),
            code::INVALID_PARAMS,
            "/steps/0",
        ),
        (
            json!({ "part": "block", "steps": [{ "scale": { "factor": -1 } }] }),
            code::INVALID_PARAMS,
            "/steps/0",
        ),
        (
            json!({ "part": "block", "steps": [{ "scale": { "factor": 1e9 } }] }),
            code::INVALID_PARAMS,
            "/steps/0",
        ),
        (
            json!({ "part": "block", "steps": [{ "move": { "by": [1e308, 0, 0] } }, { "move": { "by": [1e308, 0, 0] } }] }),
            code::INVALID_PARAMS,
            "/steps/1",
        ),
        (
            json!({ "part": "block", "steps": [{ "lay_flat": { "face": [0, 0, 0] } }] }),
            code::INVALID_PARAMS,
            "/steps/0",
        ),
    ];
    for (params, want, at) in cases {
        let e = call(&mut ctx, params.clone()).unwrap_err();
        assert_eq!(e.code, want, "{params}: {e}");
        assert!(
            format!("{:?}", e.location).contains(&format!("\"{at}\"")),
            "{params}: {e:?}"
        );
    }
    // Unknown fields and step kinds do not read.
    for params in [
        json!({ "part": "block", "steps": [{ "spin": { "degrees": 5 } }] }),
        json!({ "part": "block", "steps": [{ "move": { "by": [1, 0, 0], "fast": true } }] }),
        json!({ "part": "block", "steps": [{ "turn": { "axis": "w", "degrees": 5 } }] }),
    ] {
        assert_eq!(
            call(&mut ctx, params).unwrap_err().code,
            code::INVALID_PARAMS
        );
    }
    let many: Vec<Value> = (0..65)
        .map(|_| json!({ "move": { "by": [1, 0, 0] } }))
        .collect();
    let e = call(&mut ctx, json!({ "part": "block", "steps": many })).unwrap_err();
    assert_eq!(e.code, code::INVALID_PARAMS);
    assert_eq!(undo_len(&mut ctx), 0);
    assert_eq!(transform(&mut ctx, 0), IDENTITY);
}

#[test]
fn the_centre_reads_the_part_and_a_changed_file_is_an_error() {
    let mut ctx = session(|v| v["parts"][0]["source"]["sha256"] = json!("0".repeat(64)));
    let e = call(
        &mut ctx,
        json!({ "part": "block", "steps": [{ "turn": { "axis": "z", "degrees": 90 } }] }),
    )
    .unwrap_err();
    assert_eq!(e.code, code::PART_CHANGED, "{e}");
    // A move, or a turn about the origin, does not read the part.
    call(
        &mut ctx,
        json!({ "part": "block", "steps": [
            { "move": { "by": [1, 0, 0] } },
            { "turn": { "axis": "z", "degrees": 90, "about": "origin" } }
        ] }),
    )
    .unwrap();
}

#[test]
fn without_an_open_job_there_is_nothing_to_transform() {
    let mut ctx = ctx_with(&[]);
    let e = call(
        &mut ctx,
        json!({ "steps": [{ "move": { "by": [1, 0, 0] } }] }),
    )
    .unwrap_err();
    assert_eq!(e.code, code::NO_OPEN_JOB);
}

/// The rule the shell asks before it offers a step (M2e.6) is the command's: for each step,
/// `drawing_refusal` refuses exactly what `part.transform` refuses on a drawing, in the same
/// words; in a frame turned so that its Z is the job's Y, a turn about that Z tilts the drawing.
#[test]
fn the_drawing_rule_is_the_commands() {
    use crate::commands::part::Step;
    use crate::commands::part::drawing_refusal;
    let mut ctx = session(|_| {});
    let frame = crate::transform::MAT_IDENTITY;
    for step in [
        json!({ "turn": { "axis": "x", "degrees": 90 } }),
        json!({ "turn": { "axis": "y", "degrees": 90 } }),
        json!({ "turn": { "axis": "z", "degrees": 90 } }),
        json!({ "turn": { "axis": "z", "degrees": 33 } }),
        json!({ "mirror": { "axis": "x" } }),
        json!({ "mirror": { "axis": "y" } }),
        json!({ "mirror": { "axis": "z" } }),
        json!({ "scale": { "factor": 2 } }),
        json!({ "move": { "by": [1, 2, 3] } }),
        json!({ "lay_flat": { "face": [1, 0, 0] } }),
        json!({ "lay_flat": { "face": [0, 0, -1] } }),
    ] {
        let parsed: Step = serde_json::from_value(step.clone()).unwrap();
        let before = transform(&mut ctx, 1);
        let undo = undo_len(&mut ctx);
        let why = drawing_refusal("plate", &before, &frame, &parsed);
        let r = call(
            &mut ctx,
            json!({ "part": "plate", "steps": [step.clone()] }),
        );
        match (why, r) {
            (None, Ok(_)) => {
                if undo_len(&mut ctx) > undo {
                    Registry::new()
                        .invoke(&mut ctx, "job.undo", json!({}))
                        .unwrap();
                }
            }
            (Some(why), Err(e)) => {
                assert_eq!(e.code, code::UNSUPPORTED, "{step}");
                assert!(e.message.ends_with(&why), "{step}: {} / {why}", e.message);
                assert!(e.message.starts_with("step 0 ("), "{}", e.message);
            }
            (why, r) => panic!("{step}: the rule says {why:?}, the command {r:?}"),
        }
        assert_eq!(transform(&mut ctx, 1), before, "{step}");
    }
    // A frame whose Z is the job's Y (rows: the frame's axes in the job frame).
    let side = [[1.0, 0.0, 0.0], [0.0, 0.0, 1.0], [0.0, -1.0, 0.0]];
    let turn_z: Step =
        serde_json::from_value(json!({ "turn": { "axis": "z", "degrees": 90 } })).unwrap();
    let turn_y: Step =
        serde_json::from_value(json!({ "turn": { "axis": "y", "degrees": 90 } })).unwrap();
    assert!(drawing_refusal("plate", &IDENTITY, &side, &turn_z).is_some());
    assert!(drawing_refusal("plate", &IDENTITY, &side, &turn_y).is_none());
    // An invalid step is the command's to report.
    let zero: Step = serde_json::from_value(json!({ "mirror": { "axis": [0, 0, 0] } })).unwrap();
    assert!(drawing_refusal("plate", &IDENTITY, &frame, &zero).is_none());
}
