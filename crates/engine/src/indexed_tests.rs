//! Indexed operations through `job.run` (M6.11, architecture §12.1): a rotary setup's operations
//! are planned in their operation frames, the part mesh, the stock's box and `safe_z` turned to
//! each operation's angle, the in-process material starting again at each index position; the
//! run then stops before linking with `unsupported_axis_mode` (linking on the clearance cylinder
//! is M6.12), writing nothing.

use super::*;
use crate::pipeline::tests_hook;
use crate::tests::box_stl;
use crate::tests::ctx_with;
use pathcraft_geom::Aabb3;
use pathcraft_geom::Vec3;
use serde_json::json;

const MACHINE: &str = include_str!("../../../machines/generic-grbl-300x300.json");

/// The generic router with a rotary axis A about +X (crates/job/tests/rotary.rs's machine).
fn router_4() -> Value {
    let mut m: Value = serde_json::from_str(MACHINE).unwrap();
    m.as_object_mut().unwrap().remove("$schema");
    m["id"] = json!("router-4");
    m["axes"].as_array_mut().unwrap().push(json!({
        "kind": "rotary", "name": "A", "dir": [1, 0, 0], "pivot": [0, 150, -40],
        "range": "continuous", "max_feed": 7200, "max_accel": 3600 }));
    m["kinematics"]["part_side"] = json!(["A"]);
    m
}

/// A block on the A axis (y −10 to 20, z −15 to 15, the WCS origin on the axis) with a part
/// inside it (y −8 to 18, z −12 to 12): facing at A = 0, then at A = 90° Z-level roughing of the
/// part leaving 1 mm, facing, and rest Z-level roughing of what is left.
fn files() -> Vec<(&'static str, Vec<u8>)> {
    let stl = box_stl(Vec3::new(0.0, -8.0, -12.0), Vec3::new(100.0, 18.0, 12.0));
    let feeds = json!({ "rpm": 18000, "cut": 1000, "plunge": 300 });
    let a90 = json!({ "indexed": { "joints": { "A": 90 } } });
    let job = json!({
        "schema": "pathcraft.job/1",
        "machine": { "inline": router_4() },
        "tools": [{ "id": "t", "tool": {
            "number": 1, "name": "flat", "cutter": { "kind": "flat", "d": 6 }, "flute_length": 30,
            "shank_d": 6, "stickout": 40, "gauge_length": 80, "flutes": 2, "center_cutting": true } }],
        "parts": [{ "id": "p", "source": { "path": "part.stl", "sha256": sha256::hex(&stl), "format": "stl" } }],
        "setups": [{
            "id": "round",
            "stock": { "shape": { "box": { "min": [0, -10, -15], "max": [100, 20, 15] } }, "material": "aluminium" },
            "wcs": { "register": "G54", "origin": { "explicit": [0, 0, 0] } },
            "workholding": { "rotary": { "joint": "A" } },
            "clearance": { "cylinder": {} },
            "verify_part": "p",
            "operations": [
                { "id": "top", "tool": "t", "kind": { "facing": {} }, "feeds": feeds,
                  "heights": { "bottom": 14 } },
                { "id": "side", "tool": "t", "kind": { "zlevel": { "stepover": 0.4 } },
                  "geometry": { "part": "p" }, "feeds": feeds, "tool_axis": a90,
                  "heights": { "step_down": 2, "allowance_xy": 1, "allowance_z": 1 } },
                { "id": "side-top", "tool": "t", "kind": { "facing": {} }, "feeds": feeds,
                  "tool_axis": a90, "heights": { "bottom": 19 } },
                { "id": "side-again", "tool": "t", "kind": { "zlevel": { "stepover": 0.4, "rest": true } },
                  "geometry": { "part": "p" }, "feeds": feeds, "tool_axis": a90,
                  "heights": { "step_down": 2 } }
            ]
        }]
    });
    vec![
        ("w/part.stl", stl),
        ("w/job.json", serde_json::to_vec_pretty(&job).unwrap()),
    ]
}

fn close(a: Vec3, b: Vec3) -> bool {
    (a - b).length() < 1e-9
}

fn boxed(min: [f64; 3], max: [f64; 3]) -> Aabb3 {
    Aabb3 {
        min: Vec3::new(min[0], min[1], min[2]),
        max: Vec3::new(max[0], max[1], max[2]),
    }
}

fn same_box(a: Aabb3, b: Aabb3) -> bool {
    close(a.min, b.min) && close(a.max, b.max)
}

#[test]
fn a_rotary_setups_operations_plan_in_their_frames_and_stop_before_linking() {
    let r = Registry::new();
    let mut ctx = ctx_with(&files());
    let before = ctx.session.plan_cache.len();
    tests_hook::take();
    tests_hook::take_frames();
    let e = r
        .invoke(
            &mut ctx,
            "job.run",
            json!({ "path": "w/job.json", "output": "w/out.nc" }),
        )
        .unwrap_err();
    assert_eq!(e.code, code::UNSUPPORTED_AXIS_MODE, "{e:?}");
    assert!(e.message.contains("M6.12"), "{}", e.message);
    assert!(
        matches!(&e.location, Some(Location::File { pointer: Some(p), .. })
            if p == "/setups/0/workholding/rotary"),
        "{:?}",
        e.location
    );

    // Every operation was planned, each in its own frame.
    let frames = tests_hook::take_frames();
    let ids: Vec<&str> = frames.iter().map(|f| f.op_id.as_str()).collect();
    assert_eq!(ids, ["top", "side", "side-top", "side-again"]);
    // A = 0: the workpiece frame. The clearance cylinder's default radius is the block's corner,
    // 25 mm from the axis, plus 5 mm.
    assert!(same_box(
        frames[0].stock,
        boxed([0.0, -10.0, -15.0], [100.0, 20.0, 15.0])
    ));
    assert!((frames[0].safe_z - 30.0).abs() < 1e-9);
    // A = 90°: (x, y, z) turns to (x, −z, y): the block's and the part's boxes with it.
    for f in &frames[1..] {
        assert!(
            same_box(f.stock, boxed([0.0, -15.0, -10.0], [100.0, 15.0, 20.0])),
            "{f:?}"
        );
        assert!((f.safe_z - 30.0).abs() < 1e-9);
    }
    let solid = frames[1].solid.expect("the part, turned");
    assert!(
        same_box(solid, boxed([0.0, -12.0, -8.0], [100.0, 12.0, 18.0])),
        "{solid:?}"
    );
    // The material the rest roughing at A = 90° reads starts from the stock's box there, with
    // what the two operations before it at A = 90° cut; the facing at A = 0 is in another
    // frame and not in it.
    let seen = tests_hook::take();
    let again = seen
        .iter()
        .find(|(id, _)| id == "side-again")
        .and_then(|(_, m)| m.clone())
        .expect("Z-level roughing reads the material");
    let from: Vec<&str> = again.cuts().iter().map(|c| c.op_pointer.as_str()).collect();
    assert_eq!(from, ["/setups/0/operations/1", "/setups/0/operations/2"]);
    assert!(same_box(again.stock(), frames[1].stock));

    // Nothing was written; the plans were kept.
    assert!(!ctx.host.read("w/out.nc").is_ok_and(|_| true));
    assert!(ctx.session.plan_cache.len() > before);
}

/// A rest roughing first at its index position has nothing to rest on, even after operations at
/// other angles: its error says the material starts again at each index position.
#[test]
fn rest_machining_first_at_an_index_position_says_why_it_has_nothing() {
    let mut f = files();
    let mut job: Value = serde_json::from_slice(&f[1].1).unwrap();
    job["setups"][0]["operations"][1]["kind"]["zlevel"]["rest"] = json!(true);
    f[1].1 = serde_json::to_vec(&job).unwrap();
    let e = Registry::new()
        .invoke(
            &mut ctx_with(&f),
            "job.run",
            json!({ "path": "w/job.json", "output": "w/out.nc" }),
        )
        .unwrap_err();
    assert_eq!(e.code, code::INVALID_VALUE, "{e:?}");
    assert!(e.message.contains("index position"), "{}", e.message);
}
