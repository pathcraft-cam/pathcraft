//! Face selections end to end (M2h.11, `crate::faces`): `view.scene` says which triangles each
//! face of a STEP part has and which file they count in; a selection is checked against the
//! part's faces before anything is planned; a mesh part has none; a changed file is an error,
//! and no index is ever read in another file.

use crate::Location;
use crate::Registry;
use crate::code;
use crate::explain::explain;
use crate::sha256;
use crate::tests::ctx_with;
use crate::zlevel_tests::mesh_job;
use serde_json::Value;
use serde_json::json;

#[cfg(feature = "step")]
use pathcraft_import::step::box_file;

/// A waterline on the part `name` (its bytes `part`, a box of 100 x 60 x 20 mm in a stock 10 mm
/// wider on every side) with `geometry`; the job inline, so its locations are `/job/…` params.
fn waterline_job(name: &str, format: &str, part: &[u8], geometry: Value) -> Value {
    let mut job = mesh_job(
        part,
        // A margin round the box: the loops round it run over the stock.
        [-10.0, -10.0, 0.0],
        [110.0, 70.0, 21.0],
        json!({ "kind": "ball", "d": 6 }),
        json!([{
            "id": "finish", "tool": "finisher", "kind": { "waterline": {} },
            "geometry": geometry,
            "feeds": { "rpm": 18000, "cut": 1200, "plunge": 300 },
            "heights": { "step_down": 5 }
        }]),
    );
    job["parts"][0]["source"] =
        json!({ "path": name, "sha256": sha256::hex(part), "format": format });
    job
}

fn at(pointer: &str) -> Option<Location> {
    Some(Location::Param {
        pointer: format!("/job/setups/0/operations/0/geometry{pointer}"),
    })
}

#[cfg(feature = "step")]
fn step_box() -> Vec<u8> {
    box_file([100.0, 60.0, 20.0], false).into_bytes()
}

/// `view.scene` gives a STEP part's faces as runs of its triangles, with the hash of the file
/// they count in; the runs are the same wherever the job places the part, in another session,
/// and from the kept import.
#[cfg(feature = "step")]
#[test]
fn view_scene_names_each_faces_triangles_and_their_file() {
    let step = step_box();
    let hash = sha256::hex(&step);
    let job = waterline_job("box.step", "step", &step, json!({}));
    let r = Registry::new();
    let mut ctx = ctx_with(&[("box.step", step.clone())]);
    let scene = |ctx: &mut crate::Ctx, job: &Value| {
        r.invoke(ctx, "view.scene", json!({ "job": job })).unwrap()["value"]["parts"][0].clone()
    };
    let part = scene(&mut ctx, &job);
    assert_eq!(part["triangles"], json!(12));
    assert_eq!(part["face_triangles"], json!([2, 2, 2, 2, 2, 2]));
    assert_eq!(part["faces_sha256"], json!(hash));
    // The kept import (the session's part cache) gives the same faces.
    let imports = ctx.session.part_cache.imports();
    assert_eq!(scene(&mut ctx, &job), part);
    assert_eq!(ctx.session.part_cache.imports(), imports);
    // Moved, turned and mirrored in the job frame: the same runs, the same file.
    for transform in [
        json!([[1, 0, 0, 30], [0, 1, 0, -5], [0, 0, 1, 2]]),
        json!([[0, -1, 0, 60], [1, 0, 0, 0], [0, 0, 1, 0]]),
        json!([[-1, 0, 0, 100], [0, 1, 0, 0], [0, 0, 1, 0]]),
    ] {
        let mut moved = job.clone();
        moved["parts"][0]["transform"] = transform.clone();
        // The stock holds the box wherever it lies.
        moved["setups"][0]["stock"]["shape"] =
            json!({ "box": { "min": [-10, -10, 0], "max": [140, 110, 23] } });
        let p = scene(&mut ctx, &moved);
        assert_eq!(p["face_triangles"], part["face_triangles"], "{transform}");
        assert_eq!(p["faces_sha256"], part["faces_sha256"], "{transform}");
    }
    // A new session reads the same file to the same faces (the re-import is stable).
    let mut fresh = ctx_with(&[("box.step", step)]);
    assert_eq!(scene(&mut fresh, &job), part);
}

/// A mesh states no faces: `view.scene` gives none for an STL part.
#[test]
fn a_mesh_part_shows_no_faces() {
    let stl = crate::tests::box_stl(
        pathcraft_geom::Vec3::new(0.0, 0.0, 0.0),
        pathcraft_geom::Vec3::new(100.0, 60.0, 20.0),
    );
    let job = waterline_job("dome.stl", "stl", &stl, json!({}));
    let mut ctx = ctx_with(&[("dome.stl", stl)]);
    let v = Registry::new()
        .invoke(&mut ctx, "view.scene", json!({ "job": job }))
        .unwrap();
    let part = &v["value"]["parts"][0];
    assert_eq!(part["triangles"], json!(12));
    assert!(part.get("face_triangles").is_none(), "{part}");
    assert!(part.get("faces_sha256").is_none(), "{part}");
}

/// A face the part does not have is an error at its index, before anything is planned; the
/// message says how many faces the part has. Nothing is clamped or left out.
#[cfg(feature = "step")]
#[test]
fn a_face_beyond_the_parts_faces_is_an_error_at_its_index() {
    let step = step_box();
    let hash = sha256::hex(&step);
    let r = Registry::new();
    for (faces, bad) in [(json!([6]), 0), (json!([0, 5, 4000000000u32]), 2)] {
        let job = waterline_job(
            "box.step",
            "step",
            &step,
            json!({ "select": { "faces": faces }, "faces_sha256": hash }),
        );
        let mut ctx = ctx_with(&[("box.step", step.clone())]);
        for command in ["toolpath.generate", "job.run"] {
            let e = r
                .invoke(&mut ctx, command, json!({ "job": job }))
                .unwrap_err();
            assert_eq!(e.code, code::INVALID_JOB, "{command}: {e}");
            assert_eq!(e.location, at(&format!("/select/faces/{bad}")), "{command}");
            assert!(e.message.contains("has 6 faces (0 to 5)"), "{command}: {e}");
        }
    }
}

/// Faces the part has reach the waterline, which cuts by them (M2h.12): two of the box's faces
/// give a plan of their own, smaller than the whole part's; all six cut what the whole part
/// cuts. The job itself is valid (`job.validate`).
#[cfg(feature = "step")]
#[test]
fn faces_the_part_has_reach_the_waterline_which_cuts_by_them() {
    let step = step_box();
    let hash = sha256::hex(&step);
    let r = Registry::new();
    let generate = |geometry: Value| {
        let job = waterline_job("box.step", "step", &step, geometry);
        let mut ctx = ctx_with(&[("box.step", step.clone())]);
        let v = r
            .invoke(&mut ctx, "job.validate", json!({ "job": job }))
            .unwrap();
        assert_eq!(v["diagnostics"], json!([]), "{v}");
        r.invoke(&mut ctx, "toolpath.generate", json!({ "job": job }))
            .unwrap()
    };
    let length = |v: &Value| v["value"]["operations"][0]["feed_length"].as_f64().unwrap();
    let whole = generate(json!({}));
    // Face 5 is a wall, face 1 the top, which no waterline level comes near (its flat level
    // leaves it free, the next one lies a step down): a warning at its entry.
    let two = generate(json!({ "select": { "faces": [1, 5] }, "faces_sha256": hash }));
    assert!(
        length(&two) > 0.0 && length(&two) < length(&whole),
        "{two:#}"
    );
    let warned: Vec<&Value> = two["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|d| d["code"] == "unreachable")
        .collect();
    assert_eq!(warned.len(), 1, "{two:#}");
    assert_eq!(
        warned[0]["location"]["pointer"],
        "/job/setups/0/operations/0/geometry/select/faces/0"
    );
    assert!(
        warned[0]["message"]
            .as_str()
            .unwrap()
            .starts_with("selected face 1 gets no loop"),
        "{two:#}"
    );
    let six = generate(json!({ "select": { "faces": [0, 1, 2, 3, 4, 5] }, "faces_sha256": hash }));
    assert_eq!(
        six["value"]["operations"][0],
        whole["value"]["operations"][0]
    );
}

/// A selection on a mesh part, which has no faces, is an error that says why.
#[test]
fn faces_of_a_mesh_part_are_an_error() {
    let stl = crate::tests::box_stl(
        pathcraft_geom::Vec3::new(0.0, 0.0, 0.0),
        pathcraft_geom::Vec3::new(100.0, 60.0, 20.0),
    );
    let job = waterline_job(
        "dome.stl",
        "stl",
        &stl,
        json!({ "select": { "faces": [0] }, "faces_sha256": sha256::hex(&stl) }),
    );
    let mut ctx = ctx_with(&[("dome.stl", stl)]);
    let e = Registry::new()
        .invoke(&mut ctx, "toolpath.generate", json!({ "job": job }))
        .unwrap_err();
    assert_eq!(e.code, code::INVALID_JOB, "{e}");
    assert_eq!(e.location, at("/select/faces"));
    assert!(
        e.message.contains("has none") && e.message.contains("mesh"),
        "{e}"
    );
}

/// The file changes after the faces were chosen. While the job still records the old file, the
/// part is `part_changed`; once the job records the new file, the selection is
/// `selection_stale`. In neither case is an index read in the new file, although the new file
/// here has a face 0 too.
#[cfg(feature = "step")]
#[test]
fn a_changed_file_never_takes_over_the_selection() {
    let old = step_box();
    let new = box_file([100.0, 60.0, 10.0], false).into_bytes();
    let chosen = json!({ "select": { "faces": [0] }, "faces_sha256": sha256::hex(&old) });
    let r = Registry::new();
    // The job records the old file, the disk holds the new one.
    let job = waterline_job("box.step", "step", &old, chosen.clone());
    let mut ctx = ctx_with(&[("box.step", new.clone())]);
    let e = r
        .invoke(&mut ctx, "toolpath.generate", json!({ "job": job }))
        .unwrap_err();
    assert_eq!(e.code, code::PART_CHANGED, "{e}");
    // The job records the new file; the selection still counts in the old one.
    let job = waterline_job("box.step", "step", &new, chosen);
    for command in ["job.validate", "toolpath.generate", "view.scene"] {
        let mut ctx = ctx_with(&[("box.step", new.clone())]);
        let e = r
            .invoke(&mut ctx, command, json!({ "job": job }))
            .unwrap_err();
        // `job.validate` lists what it found; the others stop at the one problem.
        let (found, location) = match e.diagnostics.first() {
            Some(d) if e.code == code::INVALID_JOB => (d.code.clone(), d.location.clone()),
            _ => (e.code.clone(), e.location.clone()),
        };
        assert_eq!(found, "selection_stale", "{command}: {e}");
        assert_eq!(location, at("/select/faces"), "{command}");
    }
    // Chosen again in the new file, it is the part's face.
    let job = waterline_job(
        "box.step",
        "step",
        &new,
        json!({ "select": { "faces": [0] }, "faces_sha256": sha256::hex(&new) }),
    );
    // Face 0 of the new file reaches the waterline (M2h.12), which says it is the box's
    // underside, out of a +Z tool's reach.
    let mut ctx = ctx_with(&[("box.step", new)]);
    let e = r
        .invoke(&mut ctx, "toolpath.generate", json!({ "job": job }))
        .unwrap_err();
    assert_eq!(e.code, code::NOTHING_TO_CUT, "{e}");
    assert!(
        e.message.contains("selected face 0") && e.message.contains("faces down"),
        "{e}"
    );
}

/// The stale selection is explained in plain words with what to do.
#[test]
fn a_stale_selection_is_explained() {
    let x = explain("selection_stale").unwrap();
    assert!(x.action.contains("Select geometry"), "{}", x.action);
}
