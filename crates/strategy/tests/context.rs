//! Context resolution: stock, WCS origin, part top and safe_z in the workpiece frame.

use pathcraft_geom::Aabb3;
use pathcraft_geom::Vec3;
use pathcraft_job::Job;
use pathcraft_job::Machine;
use pathcraft_strategy::Context;
use serde_json::Value;
use serde_json::json;
use std::collections::BTreeMap;

const MACHINE: &str = include_str!("../../../machines/generic-grbl-300x300.json");

fn job(edit: impl Fn(&mut Value)) -> Job {
    let mut v = json!({
        "schema": "pathcraft.job/1",
        "machine": { "ref": { "id": "generic-grbl-300x300" } },
        "tools": [{ "id": "t", "tool": {
            "number": 1, "name": "flat", "cutter": { "kind": "flat", "d": 6 }, "flute_length": 20,
            "shank_d": 6, "stickout": 30, "gauge_length": 70, "flutes": 2, "center_cutting": true } }],
        "parts": [{ "id": "p", "source": { "path": "p.stl", "sha256": "0".repeat(64), "format": "stl" } }],
        "setups": [{
            "id": "s",
            "stock": { "shape": { "box": { "min": [10, 20, 0], "max": [110, 80, 21] } }, "material": "pcb" },
            "wcs": { "register": "G54", "origin": "stock_top_center" },
            "operations": [{ "id": "op", "tool": "t", "kind": { "facing": {} },
                             "feeds": { "rpm": 18000, "cut": 1000, "plunge": 300 } }]
        }]
    });
    edit(&mut v);
    let m = Machine::from_json(MACHINE).unwrap();
    Job::from_json(&v.to_string(), &BTreeMap::from([(m.id.clone(), m)])).unwrap()
}

fn part() -> Aabb3 {
    Aabb3 {
        min: Vec3::new(15.0, 25.0, 0.0),
        max: Vec3::new(105.0, 75.0, 18.0),
    }
}

fn ctx(j: &Job) -> Result<Context, pathcraft_strategy::StrategyError> {
    Context::from_job(j, 0, 0, &|id| (id == "p").then_some(part()))
}

#[test]
fn stock_top_center_origin() {
    let c = ctx(&job(|_| {})).unwrap();
    assert_eq!(
        c.stock,
        Aabb3 {
            min: Vec3::new(-50.0, -30.0, -21.0),
            max: Vec3::new(50.0, 30.0, 0.0)
        }
    );
    assert_eq!(c.part_top, Some(-3.0));
    assert_eq!(c.wcs_origin, Vec3::new(60.0, 50.0, 21.0));
    assert_eq!(c.safe_z, 5.0);
}

#[test]
fn stock_from_part_and_explicit_origin() {
    let c = ctx(&job(|v| {
        v["setups"][0]["stock"]["shape"] = json!({ "from_part": { "part": "p", "offset": 2 } });
        v["setups"][0]["wcs"]["origin"] = json!({ "explicit": [0, 0, 20] });
    }))
    .unwrap();
    assert_eq!(
        c.stock,
        Aabb3 {
            min: Vec3::new(13.0, 23.0, -22.0),
            max: Vec3::new(107.0, 77.0, 0.0)
        }
    );
}

#[test]
fn fixtures_raise_the_default_safe_z() {
    let c = ctx(&job(|v| {
        v["setups"][0]["fixtures"] = json!([{ "name": "clamp", "shape": { "box": { "min": [0, 0, 0], "max": [10, 10, 30] } } }]);
    }))
    .unwrap();
    assert_eq!(c.safe_z, 14.0);
    // The fixtures themselves, in the workpiece frame (origin at the stock's top centre).
    assert_eq!(
        c.fixtures,
        [Aabb3 {
            min: Vec3::new(-60.0, -50.0, -21.0),
            max: Vec3::new(-50.0, -40.0, 9.0)
        }]
    );
    assert!(ctx(&job(|_| {})).unwrap().fixtures.is_empty());
}

#[test]
fn a_low_explicit_safe_z_is_an_error() {
    let e = ctx(&job(|v| {
        v["setups"][0]["clearance"] = json!({ "plane": { "safe_z": 0.5 } })
    }))
    .unwrap_err();
    assert_eq!(
        (e.code, e.pointer.as_str()),
        ("invalid_value", "/setups/0/clearance/plane/safe_z")
    );
}

#[test]
fn missing_geometry_and_indices_are_errors() {
    let j = job(|_| {});
    assert_eq!(
        Context::from_job(&j, 0, 0, &|_| None).unwrap_err().code,
        "unknown_reference"
    );
    assert_eq!(
        Context::from_job(&j, 3, 0, &|_| None).unwrap_err().pointer,
        "/setups"
    );
    assert_eq!(
        Context::from_job(&j, 0, 9, &|_| None).unwrap_err().pointer,
        "/setups/0/operations"
    );
}

/// M2b.10: a setup's stock and origin resolve without an operation, the same as for its
/// operations, for every origin kind.
#[test]
fn the_setup_frame_needs_no_operation_and_matches_the_context() {
    let bbox = |id: &str| (id == "p").then_some(part());
    for (shape, origin) in [
        (json!(null), json!("stock_top_center")),
        (
            json!(null),
            json!({ "stock_corner": { "x": "max", "y": "min", "z": "bottom" } }),
        ),
        (
            json!({ "from_part": { "part": "p", "offset": 2 } }),
            json!({ "explicit": [0, 0, 20] }),
        ),
        (
            json!(null),
            json!({ "part_point": { "part": "p", "point": [15, 25, 18] } }),
        ),
    ] {
        let with_op = job(|v| {
            if !shape.is_null() {
                v["setups"][0]["stock"]["shape"] = shape.clone();
            }
            v["setups"][0]["wcs"]["origin"] = origin.clone();
        });
        let c = Context::from_job(&with_op, 0, 0, &bbox).unwrap();
        let f = pathcraft_strategy::setup_frame(&with_op, 0, &bbox).unwrap();
        assert_eq!((f.stock, f.wcs_origin), (c.stock, c.wcs_origin), "{origin}");
        let without = job(|v| {
            if !shape.is_null() {
                v["setups"][0]["stock"]["shape"] = shape.clone();
            }
            v["setups"][0]["wcs"]["origin"] = origin.clone();
            v["setups"][0]["operations"] = json!([]);
        });
        assert_eq!(
            pathcraft_strategy::setup_frame(&without, 0, &bbox).unwrap(),
            f,
            "{origin}"
        );
    }
    let f = pathcraft_strategy::setup_frame(
        &job(|v| v["setups"][0]["operations"] = json!([])),
        0,
        &bbox,
    )
    .unwrap();
    assert_eq!(f.wcs_origin, Vec3::new(60.0, 50.0, 21.0));
    assert_eq!(f.stock.max, Vec3::new(50.0, 30.0, 0.0));
}

/// M2b.10: what v1 cannot machine stays an error without an operation too (rule 7).
#[test]
fn the_setup_frame_refuses_what_v1_cannot_resolve() {
    let j = job(|v| v["setups"][0]["operations"] = json!([]));
    let e = pathcraft_strategy::setup_frame(&j, 2, &|_| None).unwrap_err();
    assert_eq!((e.code, e.pointer.as_str()), ("invalid_value", "/setups"));
    let j = job(|v| {
        v["setups"][0]["operations"] = json!([]);
        v["setups"][0]["stock"]["shape"] = json!({ "from_part": { "part": "p", "offset": 1 } });
    });
    let e = pathcraft_strategy::setup_frame(&j, 0, &|_| None).unwrap_err();
    assert_eq!(
        (e.code, e.pointer.as_str()),
        ("unknown_reference", "/setups/0/stock/shape/from_part/part")
    );
}

/// M5.13: a setup's stock, origin, clearance height and fixtures resolve without any operation
/// (`setup_context`), as every operation's context has them; and a laser operation is never
/// resolved or planned as a cutter's: `Context::from_job` and `strategy::plan` refuse it.
#[test]
fn the_setup_context_needs_no_operation_and_a_laser_kind_no_cutter_context() {
    for edit in [
        json!(null),
        json!([{ "name": "clamp", "shape": { "box": { "min": [0, 0, 0], "max": [10, 10, 30] } } }]),
    ] {
        let j = job(|v| {
            if !edit.is_null() {
                v["setups"][0]["fixtures"] = edit.clone();
            }
        });
        let c = ctx(&j).unwrap();
        let s =
            pathcraft_strategy::setup_context(&j, 0, &|id| (id == "p").then_some(part())).unwrap();
        assert_eq!(
            (s.stock, s.wcs_origin, s.safe_z, &s.fixtures),
            (c.stock, c.wcs_origin, c.safe_z, &c.fixtures)
        );
        assert_eq!(s.setup_pointer, "/setups/0");
    }
    // A laser operation: its context is not a cutter's.
    let laser = |v: &mut Value| {
        v["machine"] = json!({ "inline": serde_json::from_str::<Value>(include_str!(
            "../../../machines/generic-grbl-dc-laser-400x400.json"
        ))
        .unwrap() });
        v["lasers"] = json!([{ "id": "diode",
            "laser": { "name": "5 W diode", "spot_d": 0.2, "focus_distance": 20 } }]);
        v["parts"][0]["source"]["format"] = json!("dxf");
        v["parts"][0]["source"]["path"] = json!("p.dxf");
        v["setups"][0]["operations"][0] = json!({ "id": "op", "tool": "diode",
            "kind": { "laser_line": { "power": 0.5 } },
            "feeds": { "rpm": 0, "cut": 1500, "plunge": 300 } });
    };
    let j = job(laser);
    let e = ctx(&j).unwrap_err();
    assert_eq!(e.code, "unsupported");
    assert_eq!(e.pointer, "/setups/0/operations/0/kind");
    // The setup still resolves.
    assert!(pathcraft_strategy::setup_context(&j, 0, &|id| (id == "p").then_some(part())).is_ok());
    // A cutter's context never plans a laser kind.
    let cutter = ctx(&job(|_| {})).unwrap();
    let kind = &j.setups[0].operations[0].kind;
    let e = pathcraft_strategy::plan(kind, &cutter).unwrap_err();
    assert_eq!(e.code, "unsupported");
}

/// The 4-axis router (M6.3's test machine): the generic router with a rotary axis A about +X.
fn router_4() -> Value {
    let mut m: Value = serde_json::from_str(MACHINE).unwrap();
    m.as_object_mut().unwrap().remove("$schema");
    m["axes"].as_array_mut().unwrap().push(json!({
        "kind": "rotary", "name": "A", "dir": [1, 0, 0], "pivot": [0, 150, -40],
        "range": "continuous", "max_feed": 7200, "max_accel": 3600 }));
    m["kinematics"]["part_side"] = json!(["A"]);
    m
}

/// A rotary setup on the 4-axis router: a 100 × 30 × 30 block whose section runs from y −10 to
/// 20 and z −15 to 15 about the axis (the WCS origin on it), a fixture box on its end, the
/// clearance cylinder's radii left to their defaults; its operation at `axis`.
fn rotary_job(axis: Value) -> Job {
    let m = router_4();
    job(|v| {
        v["machine"] = json!({ "inline": m.clone() });
        v["setups"][0]["stock"]["shape"] =
            json!({ "box": { "min": [0, -10, -15], "max": [100, 20, 15] } });
        v["setups"][0]["wcs"]["origin"] = json!({ "explicit": [0, 0, 0] });
        v["setups"][0]["workholding"] = json!({ "rotary": { "joint": "A" } });
        v["setups"][0]["clearance"] = json!({ "cylinder": {} });
        v["setups"][0]["fixtures"] = json!([{ "name": "chuck",
            "shape": { "box": { "min": [-20, -5, 0], "max": [0, 5, 10] } } }]);
        v["setups"][0]["operations"][0]["heights"] = json!({ "bottom": 19 });
        v["setups"][0]["operations"][0]["tool_axis"] = axis.clone();
    })
}

fn machine_of(j: &Job) -> &Machine {
    match &j.machine {
        pathcraft_job::MachineSel::Inline(m) => m,
        pathcraft_job::MachineSel::Ref { .. } => panic!("inline machine expected"),
    }
}

fn close(a: Vec3, b: Vec3) -> bool {
    (a - b).length() < 1e-9
}

/// M6.11: an indexed operation's context is resolved in its operation frame (architecture
/// §12.1): the workpiece frame turned by A's angle about +X (right-hand), where the tool axis is
/// +Z. The stock is its bounding box there, the fixtures and the part's top are turned with it,
/// and `safe_z` is the clearance cylinder's `safe_r` above the axis (its default: the farthest
/// material, the block's corner 25 mm from the axis, plus 5 mm). At A = 0 it is the workpiece
/// frame; without the machine, or on a table setup, it is `unsupported_axis_mode`.
#[test]
fn an_indexed_context_is_resolved_in_its_operation_frame() {
    // A part inside the block: y −8 to 18, z −12 to 12.
    let part = |id: &str| {
        (id == "p").then_some(Aabb3 {
            min: Vec3::new(0.0, -8.0, -12.0),
            max: Vec3::new(100.0, 18.0, 12.0),
        })
    };
    let resolve = |j: &Job| Context::from_job_on(j, Some(machine_of(j)), 0, 0, &part);

    // A = 90°: (x, y, z) turns to (x, −z, y).
    let j = rotary_job(json!({ "indexed": { "joints": { "A": 90 } } }));
    let c = resolve(&j).unwrap();
    assert!(
        close(c.stock.min, Vec3::new(0.0, -15.0, -10.0)),
        "{:?}",
        c.stock
    );
    assert!(
        close(c.stock.max, Vec3::new(100.0, 15.0, 20.0)),
        "{:?}",
        c.stock
    );
    assert!((c.safe_z - 30.0).abs() < 1e-9, "{}", c.safe_z);
    assert_eq!(c.fixtures.len(), 1);
    assert!(
        close(c.fixtures[0].min, Vec3::new(-20.0, -10.0, -5.0)),
        "{:?}",
        c.fixtures
    );
    assert!(
        close(c.fixtures[0].max, Vec3::new(0.0, 0.0, 5.0)),
        "{:?}",
        c.fixtures
    );
    // The part's box turned: its top is its y's 18; facing down to 19 plans as for +Z.
    assert!((c.part_top.unwrap() - 18.0).abs() < 1e-9);
    let m = pathcraft_strategy::operation_motion(&j, Some(machine_of(&j)), 0, 0).unwrap();
    assert!(close(
        m.point(Vec3::new(1.0, 2.0, 3.0)),
        Vec3::new(1.0, -3.0, 2.0)
    ));
    // It plans as for +Z.
    assert!(pathcraft_strategy::plan(&j.setups[0].operations[0].kind, &c).is_ok());

    // A = 0 and the fixed +Z axis: the workpiece frame.
    let at0 = resolve(&rotary_job(json!({ "indexed": { "joints": { "A": 0 } } }))).unwrap();
    let fixed = resolve(&rotary_job(json!({ "fixed": [0, 0, 1] }))).unwrap();
    assert_eq!(at0.stock, fixed.stock);
    assert!(close(fixed.stock.max, Vec3::new(100.0, 20.0, 15.0)));
    assert_eq!(at0.safe_z, fixed.safe_z);
    // The setup starts there too.
    let s = pathcraft_strategy::setup_context_on(&j, Some(machine_of(&j)), 0, &part).unwrap();
    assert_eq!((s.stock, s.safe_z), (fixed.stock, fixed.safe_z));

    // Without the machine: neither the operation frame nor the clearance cylinder resolves.
    let e = Context::from_job(&j, 0, 0, &part).unwrap_err();
    assert_eq!(
        (e.code, e.pointer.as_str()),
        (
            "unsupported_axis_mode",
            "/setups/0/operations/0/tool_axis/indexed"
        )
    );
    let e = ctx(&rotary_job(json!({ "fixed": [0, 0, 1] }))).unwrap_err();
    assert_eq!(
        (e.code, e.pointer.as_str()),
        ("unsupported_axis_mode", "/setups/0/clearance/cylinder")
    );
    // The frame of a rotary setup itself resolves without the machine.
    assert!(pathcraft_strategy::setup_frame(&j, 0, &|_| None).is_ok());
}

/// M6.11: round stock on the rotary axis (D117) is its bounding box in the operation frame; on
/// the table it stays `unsupported_axis_mode`.
#[test]
fn round_stock_is_its_box_in_the_operation_frame() {
    let round = |j: &mut Value| {
        j["setups"][0]["stock"]["shape"] = json!({ "cylinder":
            { "axis": [1, 0, 0], "center": [50, 0, 0], "radius": 20, "length": 100 } });
    };
    let m = router_4();
    let j = job(|v| {
        v["machine"] = json!({ "inline": m.clone() });
        round(v);
        v["setups"][0]["wcs"]["origin"] = json!({ "explicit": [0, 0, 0] });
        v["setups"][0]["workholding"] = json!({ "rotary": { "joint": "A" } });
        v["setups"][0]["clearance"] = json!({ "cylinder": {} });
        v["setups"][0]["operations"][0]["heights"] = json!({ "bottom": 10 });
        v["setups"][0]["operations"][0]["tool_axis"] =
            json!({ "indexed": { "joints": { "A": 37 } } });
    });
    let part = |_: &str| {
        Some(Aabb3 {
            min: Vec3::new(0.0, -10.0, -10.0),
            max: Vec3::new(100.0, 10.0, 10.0),
        })
    };
    let c = Context::from_job_on(&j, Some(machine_of(&j)), 0, 0, &part).unwrap();
    assert!(
        close(c.stock.min, Vec3::new(0.0, -20.0, -20.0)),
        "{:?}",
        c.stock
    );
    assert!(
        close(c.stock.max, Vec3::new(100.0, 20.0, 20.0)),
        "{:?}",
        c.stock
    );
    assert!((c.safe_z - 25.0).abs() < 1e-9, "{}", c.safe_z);
    // Its round section for the material, turned with the frame: the axis stays the A axis.
    let motion = pathcraft_strategy::operation_motion(&j, Some(machine_of(&j)), 0, 0).unwrap();
    let r = pathcraft_strategy::round_stock(&j, 0, c.wcs_origin, &motion).unwrap();
    assert!(
        close(r.center, Vec3::new(50.0, 0.0, 0.0)) && close(r.axis.get(), Vec3::new(1.0, 0.0, 0.0))
    );
    assert_eq!((r.radius, r.length), (20.0, 100.0));
    assert!(
        pathcraft_strategy::round_stock(
            &rotary_job(json!({ "fixed": [0, 0, 1] })),
            0,
            Vec3::ZERO,
            &motion
        )
        .is_none()
    );
}
