//! Indexed cuts past the rotary joint's axis (M7.24, architecture §12.1 "Cuts past the axis"):
//! in an operation frame a depth is a height `z`, signed, and `z < 0` is beyond the axis. A slot
//! deeper than the stock's radius, a flat below the centre and a pocket through the middle are
//! planned to their own depth, posted and verified like any other indexed cut; nothing stops,
//! clamps or warns at `z = 0`. The machine is the library's 4-axis LinuxCNC mill
//! (`rotary_tests`).

use super::*;
use crate::corpus_rotary::slabs;
use crate::corpus_tests::dxf;
use crate::corpus_tests::rounded_rect;
use crate::load;
use crate::pipeline;
use crate::rotary_tests::ctx;
use crate::rotary_tests::round_trip;
use pathcraft_geom::Vec3;
use pathcraft_ir::Item;
use pathcraft_ir::MoveKind;
use pathcraft_mesh::Mesh;
use serde_json::json;

/// The stock: a 20 × 20 bar 40 mm long on the A axis, the WCS origin on the axis at its left
/// end. Its "radius", the distance from the axis to a face, is `HALF`.
const HALF: f64 = 10.0;
const LENGTH: f64 = 24.0;

fn stl(mesh: &Mesh) -> Vec<u8> {
    let mut out = vec![0u8; 80];
    out.extend((mesh.triangles().len() as u32).to_le_bytes());
    let v = mesh.vertices();
    for t in mesh.triangles() {
        out.extend([0u8; 12]);
        for &i in t {
            let p = v[i as usize];
            for c in [p.x, p.y, p.z] {
                out.extend((c as f32).to_le_bytes());
            }
        }
        out.extend([0u8; 2]);
    }
    out
}

/// A job on the bar with the part `part` to verify against, the drawing `drawing` (in the
/// operation frame, D65) and the operations `ops`.
fn job(part: &Mesh, drawing: &str, ops: Value) -> Vec<(&'static str, Vec<u8>)> {
    let stl = stl(part);
    let dxf = drawing.as_bytes().to_vec();
    let job = json!({
        "schema": "pathcraft.job/1",
        "meta": { "name": "below the axis" },
        "machine": { "ref": { "id": "generic-linuxcnc-4axis-400x300" } },
        "tools": [{ "id": "t", "tool": {
            "number": 1, "name": "flat", "cutter": { "kind": "flat", "d": 6 }, "flute_length": 25,
            "shank_d": 6, "stickout": 35, "gauge_length": 60, "flutes": 2, "center_cutting": true } }],
        "parts": [
            { "id": "p", "source": { "path": "bar.stl", "sha256": sha256::hex(&stl), "format": "stl" } },
            { "id": "d", "source": { "path": "d.dxf", "sha256": sha256::hex(&dxf), "format": "dxf" } }
        ],
        "setups": [{
            "id": "bar",
            "stock": { "shape": { "box": { "min": [0, -HALF, -HALF], "max": [LENGTH, HALF, HALF] } },
                       "material": "aluminium" },
            "wcs": { "register": "G54", "origin": { "explicit": [0, 0, 0] } },
            "workholding": { "rotary": { "joint": "A" } },
            "clearance": { "cylinder": {} },
            "verify_part": "p",
            "operations": ops
        }]
    });
    vec![
        ("w/bar.stl", stl),
        ("w/d.dxf", dxf),
        ("w/job.json", serde_json::to_vec_pretty(&job).unwrap()),
    ]
}

/// `files` with `edit` applied to its job.
fn edited(
    mut files: Vec<(&'static str, Vec<u8>)>,
    edit: impl Fn(&mut Value),
) -> Vec<(&'static str, Vec<u8>)> {
    for (name, bytes) in &mut files {
        if *name == "w/job.json" {
            let mut job: Value = serde_json::from_slice(bytes).unwrap();
            edit(&mut job);
            *bytes = serde_json::to_vec_pretty(&job).unwrap();
        }
    }
    files
}

fn feeds() -> Value {
    json!({ "rpm": 18000, "cut": 1000, "plunge": 300 })
}

fn indexed(a: f64) -> Value {
    json!({ "indexed": { "joints": { "A": a } } })
}

/// `job.run` of `files`, and the program it wrote, if any.
fn run(files: &[(&'static str, Vec<u8>)]) -> (Result<Value, CommandError>, Option<String>) {
    let (mut c, host) = ctx(files);
    let out = Registry::new().invoke(
        &mut c,
        "job.run",
        json!({ "path": "w/job.json", "output": "w/bar.ngc" }),
    );
    let text = host
        .0
        .borrow()
        .get("w/bar.ngc")
        .map(|b| String::from_utf8(b.clone()).unwrap());
    (out, text)
}

/// The feed moves' ends of the IR of `files`, each with its height along the tool axis before
/// it: the operation frame's `z`, 0 on the joint's axis (the X axis of the workpiece frame) and
/// negative beyond it.
fn feed_ends(files: &[(&'static str, Vec<u8>)]) -> Result<Vec<(f64, Vec3)>, CommandError> {
    let (c, _) = ctx(files);
    let loaded = load::load_job(
        &c,
        &load::JobSource {
            path: Some("w/job.json".to_owned()),
            job: None,
            session: false,
        },
    )?;
    let g = pipeline::generate(&c, &loaded, None)?;
    Ok(g.program
        .blocks
        .iter()
        .flat_map(|b| &b.items)
        .filter_map(|item| match item {
            Item::Move(m) if matches!(m.kind, MoveKind::Feed { .. }) => {
                Some((m.to.p.dot(m.to.axis.get()), m.to.p))
            }
            _ => None,
        })
        .collect())
}

/// The lowest height of `feed_ends`.
fn lowest(files: &[(&'static str, Vec<u8>)]) -> f64 {
    feed_ends(files)
        .unwrap()
        .iter()
        .fold(f64::INFINITY, |low, e| low.min(e.0))
}

/// The warnings and errors of a `job.run`, each as `code: message`.
fn findings(out: &Value) -> Vec<String> {
    out["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|d| d["severity"] != "info")
        .map(|d| format!("{}: {}", d["code"].as_str().unwrap(), d["message"]))
        .collect()
}

/// The slot's ends in X.
const SLOT: (f64, f64) = (8.0, 16.0);

/// The bar with a slot across it from the top face (A = 0) down to the height `floor`.
fn slotted(floor: f64) -> Mesh {
    slabs(
        &[0.0, SLOT.0, SLOT.1, LENGTH],
        &[-HALF, HALF],
        |_, _| -HALF,
        |i, _| if i == 1 { floor } else { HALF },
    )
}

/// The slot's outline: it runs 6 mm past both sides of the bar, where its corners are rounded
/// wider than the tool, so the tool passes through and reaches all of it.
fn slot_drawing() -> String {
    dxf(
        4,
        &[rounded_rect(SLOT.0, -16.0, SLOT.1 - SLOT.0, 32.0, 3.5)],
        &[],
    )
}

/// A pocket of the slot's outline from the top face down to `bottom`, at A = 0.
fn slot_job(bottom: f64, step_down: f64) -> Vec<(&'static str, Vec<u8>)> {
    job(
        &slotted(bottom),
        &slot_drawing(),
        json!([{ "id": "slot", "tool": "t", "kind": { "pocket": { "stepover": 0.4 } },
                 "geometry": { "part": "d" }, "feeds": feeds(), "tool_axis": indexed(0.0),
                 "heights": { "top": HALF, "bottom": bottom, "step_down": step_down } }]),
    )
}

/// A slot across the bar 14 mm deep from the top face, 4 mm past the axis: planned to its
/// depth, posted with the height as a negative Z word, and verified with nothing to report.
#[test]
fn a_slot_deeper_than_the_stocks_radius_is_cut_to_its_depth() {
    let f = slot_job(-4.0, 3.0);
    let (out, text) = run(&f);
    let out = out.unwrap();
    let report = &out["value"]["report"];
    assert_eq!(report["pass"], true, "{report:#}");
    assert_eq!(report["metrics"]["max_gouge_mm"], 0.0);
    assert_eq!(findings(&out), Vec::<String>::new());
    // The 14 mm in five equal levels, two of them beyond the axis: the axis is no level.
    let ends = feed_ends(&f).unwrap();
    for z in [7.2, 4.4, 1.6, -1.2, -4.0] {
        assert!(ends.iter().any(|e| (e.0 - z).abs() < 1e-9), "no cut at {z}");
    }
    assert!(
        !ends.iter().any(|e| e.0.abs() < 1e-9),
        "a level at the axis"
    );
    assert!((lowest(&f) + 4.0).abs() < 1e-9, "{}", lowest(&f));
    let text = text.unwrap();
    assert!(text.lines().any(|l| l == "G1 Z-4 F300"), "{text}");
    // Every pose of it survives post, reader and the oracle's forward kinematics.
    assert!(round_trip(&f) > 20);
}

/// A floor on the joint's axis itself: the tool's tip cuts at the axis's height on both sides
/// of the axis line, passing over it.
#[test]
fn a_floor_on_the_joints_axis_is_cut_with_the_tip_on_the_axis() {
    let f = slot_job(0.0, 5.0);
    let (out, text) = run(&f);
    let out = out.unwrap();
    let report = &out["value"]["report"];
    assert_eq!(report["pass"], true, "{report:#}");
    assert_eq!(findings(&out), Vec::<String>::new());
    let ends = feed_ends(&f).unwrap();
    assert!(lowest(&f).abs() < 1e-9, "{}", lowest(&f));
    for side in [-1.0, 1.0] {
        assert!(
            ends.iter()
                .any(|e| e.0.abs() < 1e-9 && e.1.z.abs() < 1e-9 && side * e.1.y > HALF),
            "{ends:?}"
        );
    }
    assert!(text.unwrap().lines().any(|l| l == "G1 Z0 F300"));
    assert!(round_trip(&f) > 20);
}

/// A flat 3 mm below the centre, faced from A = 90°: 13 mm off the bar's side.
#[test]
fn a_flat_below_the_centre_is_cut_to_its_height() {
    // The mill's A turns about -X, so at A = 90° the tool axis is the workpiece's -Y: the
    // height -3 in the operation frame is the plane y = 3.
    let part = slabs(&[0.0, LENGTH], &[3.0, HALF], |_, _| -HALF, |_, _| HALF);
    let f = job(
        &part,
        &slot_drawing(),
        json!([{ "id": "flat", "tool": "t", "kind": { "facing": {} }, "feeds": feeds(),
                 "tool_axis": indexed(90.0), "heights": { "bottom": -3, "step_down": 5 } }]),
    );
    let (out, text) = run(&f);
    let out = out.unwrap();
    let report = &out["value"]["report"];
    assert_eq!(report["pass"], true, "{report:#}");
    assert_eq!(report["metrics"]["max_gouge_mm"], 0.0);
    assert_eq!(findings(&out), Vec::<String>::new());
    assert!((lowest(&f) + 3.0).abs() < 1e-9, "{}", lowest(&f));
    let text = text.unwrap();
    assert!(text.lines().any(|l| l == "G0 A90"), "{text}");
    assert!(text.lines().any(|l| l.starts_with("G1 Z-3")), "{text}");
    assert!(round_trip(&f) > 10);
}

/// A closed pocket from the top face through the middle of the bar, its floor 4 mm above the
/// far face. The part's pocket has sharp corners, which the round tool leaves standing: the
/// only findings are that leftover, nowhere deeper than a corner's.
#[test]
fn a_pocket_through_the_middle_is_cut_to_its_floor() {
    let part = slabs(
        &[0.0, 6.0, 18.0, LENGTH],
        &[-HALF, -5.0, 5.0, HALF],
        |_, _| -HALF,
        |i, j| if (i, j) == (1, 1) { -6.0 } else { HALF },
    );
    let f = job(
        &part,
        &dxf(4, &[rounded_rect(6.0, -5.0, 12.0, 10.0, 3.5)], &[]),
        json!([{ "id": "pocket", "tool": "t", "kind": { "pocket": { "stepover": 0.4 } },
                 "geometry": { "part": "d" }, "feeds": feeds(), "tool_axis": indexed(0.0),
                 "heights": { "top": HALF, "bottom": -6, "step_down": 8 } }]),
    );
    let (out, text) = run(&f);
    let out = out.unwrap();
    let report = &out["value"]["report"];
    assert_eq!(report["pass"], true, "{report:#}");
    assert_eq!(report["metrics"]["max_gouge_mm"], 0.0);
    let found = findings(&out);
    assert!(
        found.iter().all(|d| d.starts_with("unexpected_leftover: ")),
        "{found:#?}"
    );
    // Along a ray a corner of radius 3.5 leaves at most its radius.
    let left = report["metrics"]["max_leftover_mm"].as_f64().unwrap();
    assert!(left <= 3.5, "{left}");
    assert!((lowest(&f) + 6.0).abs() < 1e-9, "{}", lowest(&f));
    assert!(text.unwrap().lines().any(|l| l == "G1 Z-6 F300"));
    assert!(round_trip(&f) > 20);
}

/// A 3D operation reads the part on both sides of the axis: Z-level roughing of the slotted
/// bar follows the slot down to its floor at -4 (its last level stands just above a flat floor,
/// as on a table).
#[test]
fn zlevel_roughing_follows_the_part_past_the_axis() {
    let f = job(
        &slotted(-4.0),
        &slot_drawing(),
        json!([{ "id": "rough", "tool": "t", "kind": { "zlevel": { "stepover": 0.4 } },
                 "geometry": { "part": "p" }, "feeds": feeds(), "tool_axis": indexed(0.0),
                 "heights": { "step_down": 3 } }]),
    );
    let (out, _) = run(&f);
    let out = out.unwrap();
    let report = &out["value"]["report"];
    assert_eq!(report["pass"], true, "{report:#}");
    assert_eq!(report["metrics"]["max_gouge_mm"], 0.0);
    let low = lowest(&f);
    assert!((-4.0..-3.9).contains(&low), "{low}");
    // The same part with its floor above the axis is planned the same way: the same number of
    // moves below the top level, the floor's height apart.
    let above = job(
        &slotted(4.0),
        &slot_drawing(),
        json!([{ "id": "rough", "tool": "t", "kind": { "zlevel": { "stepover": 0.4 } },
                 "geometry": { "part": "p" }, "feeds": feeds(), "tool_axis": indexed(0.0),
                 "heights": { "step_down": 3 } }]),
    );
    assert!((lowest(&above) - 8.0 - low).abs() < 1e-9, "{low}");
}

/// The other 2D kinds take a bottom below the axis as the height it is: each plans down to it,
/// and a drill to the axis itself ends with its tip on the axis.
#[test]
fn every_2d_kind_plans_to_a_bottom_below_the_axis() {
    let outline = dxf(4, &[rounded_rect(6.0, -5.0, 12.0, 10.0, 3.5)], &[]);
    let hole = dxf(4, &[], &[(12.0, 0.0, 3.0)]);
    let levels = json!({ "bottom": -4, "step_down": 5 });
    for (kind, drawing, heights, bottom) in [
        (
            json!({ "profile": { "side": "inside" } }),
            &outline,
            levels.clone(),
            -4.0,
        ),
        (
            json!({ "profile": { "side": "outside" } }),
            &outline,
            levels.clone(),
            -4.0,
        ),
        (json!({ "pocket": {} }), &outline, levels.clone(), -4.0),
        (json!({ "adaptive": {} }), &outline, levels.clone(), -4.0),
        (json!({ "engrave": {} }), &outline, levels.clone(), -4.0),
        (json!({ "drill": {} }), &hole, json!({ "bottom": -4 }), -4.0),
        (json!({ "drill": {} }), &hole, json!({ "bottom": 0 }), 0.0),
    ] {
        let f = job(
            &slotted(-4.0),
            drawing,
            json!([{ "id": "op", "tool": "t", "kind": kind, "geometry": { "part": "d" },
                     "feeds": feeds(), "tool_axis": indexed(0.0), "heights": heights }]),
        );
        let ends = feed_ends(&f).unwrap_or_else(|e| panic!("{kind}: {e:?}"));
        let low = ends.iter().fold(f64::INFINITY, |low, e| low.min(e.0));
        assert!((low - bottom).abs() < 1e-9, "{kind}: {low}");
        if bottom == 0.0 {
            // The drill's tip ends on the joint's axis.
            let on_axis = |e: &&(f64, Vec3)| {
                Vec3::new(0.0, e.1.y, e.1.z).length() <= pathcraft_ir::ARC_RADIUS_TOL
            };
            assert_eq!(ends.iter().filter(on_axis).count(), 1, "{ends:?}");
        }
    }
}

/// The tool's length is judged over the whole depth, the part beyond the axis included: flutes
/// shorter than a slot 14 mm deep under a shank as wide as the cut are the strategy's error,
/// and a holder that reaches the stock beside the slot at full depth is the oracle's, nothing
/// written; the same holder 2 mm further up passes.
#[test]
fn the_tools_length_is_judged_over_the_depth_past_the_axis() {
    let short = edited(slot_job(-4.0, 3.0), |job| {
        job["tools"][0]["tool"]["flute_length"] = json!(8);
        job["tools"][0]["tool"]["stickout"] = json!(12);
    });
    let (out, text) = run(&short);
    let e = out.unwrap_err();
    assert_eq!(e.code, code::INVALID_VALUE, "{e:?}");
    assert!(
        e.message
            .contains("the pocket is 14 mm deep, more than the flute length 8 mm"),
        "{}",
        e.message
    );
    assert!(text.is_none());

    let holder = |stickout: f64| {
        edited(slot_job(-4.0, 7.0), |job| {
            let tool = &mut job["tools"][0]["tool"];
            tool["flute_length"] = json!(9);
            tool["shank_d"] = json!(4);
            tool["stickout"] = json!(stickout);
            tool["holder"] = json!([{ "z0": stickout, "d0": 12, "z1": stickout + 4.0, "d1": 12 }]);
        })
    };
    let (out, text) = run(&holder(13.0));
    let e = out.unwrap_err();
    assert_eq!(e.code, "verification_failed", "{e:?}");
    assert!(
        e.diagnostics.iter().any(|d| d.code == "holder_contact"),
        "{:#?}",
        e.diagnostics
    );
    assert!(text.is_none());
    let (out, text) = run(&holder(15.0));
    assert_eq!(out.unwrap()["value"]["report"]["pass"], true);
    assert!(text.is_some());
}

/// A workpiece-frame fixture beyond the joint's axis is resolved in the operation frame like
/// one above it (§12.1: the fixtures over their whole extent, on both sides of the axis). A
/// clamp beside the bar whose top lies 2 mm below the axis: the slot cut to 1 mm below the
/// axis passes over it, and the slot cut to 4 mm below runs into it, which the oracle reports
/// by name; no program is written.
#[test]
fn a_fixture_beyond_the_axis_is_seen_by_a_cut_past_it() {
    let clamped = |bottom: f64| {
        edited(slot_job(bottom, 5.0), |job| {
            job["setups"][0]["fixtures"] = json!([{ "name": "far clamp", "shape": { "box": {
                "min": [6, HALF, -9], "max": [18, HALF + 6.0, -2] } } }]);
        })
    };
    let over = clamped(-1.0);
    let (out, text) = run(&over);
    let out = out.unwrap();
    assert_eq!(out["value"]["report"]["pass"], true, "{out:#}");
    assert_eq!(findings(&out), Vec::<String>::new());
    assert!((lowest(&over) + 1.0).abs() < 1e-9, "{}", lowest(&over));
    assert!(text.is_some());

    let (out, text) = run(&clamped(-4.0));
    let e = out.unwrap_err();
    assert_eq!(e.code, "verification_failed", "{e:?}");
    assert!(
        e.diagnostics
            .iter()
            .any(|d| d.code == "fixture_contact" && d.message.contains("far clamp")),
        "{e:?}"
    );
    assert!(text.is_none(), "a program was written");
}
