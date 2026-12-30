//! Face selections end to end (M2h.11, `crate::faces`): `view.scene` says which triangles each
//! face of a STEP part, and which planar faces a mesh part has, and which file they count in; a
//! selection is checked against the part's faces before anything is planned (a mesh part's by a
//! triangle of each); a changed file is an error, and no index is ever read in another file.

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

/// A waterline on the part `name` (its bytes `part`, a box of 100 x 60 x 20 mm in a stock 4 mm
/// wider on every side) with `geometry`; the job inline, so its locations are `/job/…` params.
fn waterline_job(name: &str, format: &str, part: &[u8], geometry: Value) -> Value {
    let mut job = mesh_job(
        part,
        // A margin round the box within the tool's reach, its corners too (4 · √2 < 6): the
        // loops round it run over the stock and clear it.
        [-4.0, -4.0, 0.0],
        [104.0, 64.0, 21.0],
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

fn box_stl() -> Vec<u8> {
    crate::tests::box_stl(
        pathcraft_geom::Vec3::new(0.0, 0.0, 0.0),
        pathcraft_geom::Vec3::new(100.0, 60.0, 20.0),
    )
}

/// A cylinder of radius 30 and height 20 on the origin as an STL: 48 flats round its side (a
/// curved surface, whose facets are not planar faces) and its two ends fanned from their
/// centres, the ends' triangles last.
fn cylinder_stl() -> Vec<u8> {
    use pathcraft_geom::Vec3;
    let n = 48u32;
    let mut v = Vec::new();
    for i in 0..n {
        let a = std::f64::consts::TAU * f64::from(i) / f64::from(n);
        let (s, c) = (pathcraft_geom::m::sin(a), pathcraft_geom::m::cos(a));
        v.push(Vec3::new(30.0 * c, 30.0 * s, 0.0));
        v.push(Vec3::new(30.0 * c, 30.0 * s, 20.0));
    }
    let (bottom, top) = (2 * n, 2 * n + 1);
    v.push(Vec3::new(0.0, 0.0, 0.0));
    v.push(Vec3::new(0.0, 0.0, 20.0));
    let mut t = Vec::new();
    for i in 0..n {
        let j = (i + 1) % n;
        t.push([2 * i, 2 * j, 2 * j + 1]);
        t.push([2 * i, 2 * j + 1, 2 * i + 1]);
    }
    for i in 0..n {
        let j = (i + 1) % n;
        t.push([bottom, 2 * j, 2 * i]);
        t.push([top, 2 * i + 1, 2 * j + 1]);
    }
    pathcraft_mesh::stl::write_binary(&pathcraft_mesh::Mesh::new(v, t).unwrap())
}

/// A mesh states no faces: `view.scene` gives an STL part's planar faces as sets of its
/// triangles, with the file they count in. A box's six sides, wherever the job places it and
/// in a new session; a cylinder's two ends and none of the flats of its side.
#[test]
fn a_mesh_part_shows_its_planar_faces() {
    let stl = box_stl();
    let job = waterline_job("box.stl", "stl", &stl, json!({}));
    let r = Registry::new();
    let mut ctx = ctx_with(&[("box.stl", stl.clone())]);
    let scene = |ctx: &mut crate::Ctx, job: &Value| {
        r.invoke(ctx, "view.scene", json!({ "job": job })).unwrap()["value"]["parts"][0].clone()
    };
    let part = scene(&mut ctx, &job);
    assert_eq!(part["triangles"], json!(12));
    assert_eq!(
        part["planar_faces"],
        json!([[0, 1], [2, 3], [4, 5], [6, 7], [8, 9], [10, 11]])
    );
    assert_eq!(part["faces_sha256"], json!(sha256::hex(&stl)));
    assert!(part.get("face_triangles").is_none(), "{part}");
    let mut moved = job.clone();
    moved["parts"][0]["transform"] = json!([[0, -1, 0, 60], [1, 0, 0, 0], [0, 0, 1, 0]]);
    moved["setups"][0]["stock"]["shape"] =
        json!({ "box": { "min": [-10, -10, 0], "max": [140, 110, 23] } });
    assert_eq!(
        scene(&mut ctx, &moved)["planar_faces"],
        part["planar_faces"]
    );
    let mut fresh = ctx_with(&[("box.stl", stl)]);
    assert_eq!(scene(&mut fresh, &job), part);

    let cyl = cylinder_stl();
    let job = waterline_job("cyl.stl", "stl", &cyl, json!({}));
    let mut ctx = ctx_with(&[("cyl.stl", cyl)]);
    let part = scene(&mut ctx, &job);
    assert_eq!(part["triangles"], json!(192));
    let faces = part["planar_faces"].as_array().unwrap();
    assert_eq!(faces.len(), 2, "{part}");
    // The ends: every triangle after the side's 96, alternating bottom and top.
    let bottom: Vec<Value> = (96..192).step_by(2).map(|t| json!(t)).collect();
    let top: Vec<Value> = (97..192).step_by(2).map(|t| json!(t)).collect();
    assert_eq!(faces[0], json!(bottom));
    assert_eq!(faces[1], json!(top));
}

/// A mesh part's face is named by any one of its triangles: the selection passes the check and
/// reaches the waterline (M2h.12); the job is valid. The top alone gets no loop (a waterline
/// does not finish a top face): nothing to cut. With a side it plans, and says that the top
/// gets no loop, at its entry.
#[test]
fn a_mesh_face_named_by_a_triangle_reaches_the_strategy() {
    let stl = box_stl();
    let r = Registry::new();
    let generate = |faces: Value| {
        let job = waterline_job(
            "box.stl",
            "stl",
            &stl,
            json!({ "select": { "faces": faces }, "faces_sha256": sha256::hex(&stl) }),
        );
        let mut ctx = ctx_with(&[("box.stl", stl.clone())]);
        let v = r
            .invoke(&mut ctx, "job.validate", json!({ "job": job }))
            .unwrap();
        assert_eq!(v["diagnostics"], json!([]), "{v}");
        r.invoke(&mut ctx, "toolpath.generate", json!({ "job": job }))
    };
    // The top (triangles 2 and 3) by either triangle.
    let e = generate(json!([2])).unwrap_err();
    assert_eq!(e.code, code::NOTHING_TO_CUT, "{e}");
    assert_eq!(e.location, at("/select/faces"));
    // The top with a side.
    let v = generate(json!([3, 4])).unwrap();
    let warned: Vec<&Value> = v["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|d| d["code"] == "unreachable")
        .collect();
    assert_eq!(warned.len(), 1, "{v:#}");
    assert_eq!(
        warned[0]["location"]["pointer"],
        "/job/setups/0/operations/0/geometry/select/faces/0"
    );
}

/// A mesh selection's entry that names no planar face (a triangle past the mesh, a facet of a
/// curved surface), or a face an earlier entry names, is an error at the entry; a mesh with no
/// planar face at all says why. Nothing is clamped, merged or left out.
#[test]
fn a_mesh_selection_names_planar_faces_once() {
    let r = Registry::new();
    let stl = box_stl();
    let cyl = cylinder_stl();
    // (part file, its bytes, the entries, the bad entry, words of the message)
    type Case<'a> = (&'a str, &'a [u8], Value, usize, &'a [&'a str]);
    let cases: [Case<'_>; 4] = [
        (
            "box.stl",
            &stl,
            json!([0, 12]),
            1,
            &["triangle 12", "12 triangles (0 to 11)"],
        ),
        (
            "box.stl",
            &stl,
            json!([4, 0, 5]),
            2,
            &["triangle 5", "entry 0 already"],
        ),
        // A flat of the cylinder's side.
        (
            "cyl.stl",
            &cyl,
            json!([96, 7]),
            1,
            &["triangle 7", "curved surface"],
        ),
        (
            "box.stl",
            &stl,
            json!([u32::MAX]),
            0,
            &["no", "planar face"],
        ),
    ];
    for (name, bytes, faces, bad, words) in cases {
        let job = waterline_job(
            name,
            "stl",
            bytes,
            json!({ "select": { "faces": faces }, "faces_sha256": sha256::hex(bytes) }),
        );
        let mut ctx = ctx_with(&[(name, bytes.to_vec())]);
        for command in ["toolpath.generate", "job.run"] {
            let e = r
                .invoke(&mut ctx, command, json!({ "job": job }))
                .unwrap_err();
            assert_eq!(e.code, code::INVALID_JOB, "{faces} {command}: {e}");
            assert_eq!(e.location, at(&format!("/select/faces/{bad}")), "{faces}");
            for w in words {
                assert!(e.message.contains(w), "{faces}: {w:?} in {e}");
            }
        }
    }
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

/// Faces the part has reach the raster, which cuts by its cutter's contact with them (M2m.5):
/// the box's top gives a plan of its own, smaller than the whole part's; the underside picked
/// with it is a warning at its entry, and alone nothing to cut. The job itself is valid (`job.validate` finds no error).
#[cfg(feature = "step")]
#[test]
fn faces_the_part_has_reach_the_raster_which_cuts_by_them() {
    let step = step_box();
    let hash = sha256::hex(&step);
    let r = Registry::new();
    let job = |geometry: Value| {
        let mut job = waterline_job("box.step", "step", &step, geometry);
        job["setups"][0]["operations"][0]["kind"] = json!({ "dropcutter": { "stepover": 2 } });
        job["setups"][0]["operations"][0]["heights"] = json!({});
        job
    };
    let generate = |geometry: Value| {
        let job = job(geometry);
        let mut ctx = ctx_with(&[("box.step", step.clone())]);
        let v = r
            .invoke(&mut ctx, "job.validate", json!({ "job": job }))
            .unwrap();
        assert!(
            v["diagnostics"]
                .as_array()
                .is_some_and(|d| d.iter().all(|d| d["severity"] != "error")),
            "{v}"
        );
        r.invoke(&mut ctx, "toolpath.generate", json!({ "job": job }))
            .unwrap()
    };
    let length = |v: &Value| v["value"]["operations"][0]["feed_length"].as_f64().unwrap();
    let whole = generate(json!({}));
    let two = generate(json!({ "select": { "faces": [1, 0] }, "faces_sha256": hash }));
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
        "/job/setups/0/operations/0/geometry/select/faces/1"
    );
    let message = warned[0]["message"].as_str().unwrap();
    assert!(
        message.starts_with("picked face 0 is touched by no pass")
            && message.contains("faces down"),
        "{two:#}"
    );
    let under = job(json!({ "select": { "faces": [0] }, "faces_sha256": hash }));
    let mut ctx = ctx_with(&[("box.step", step.clone())]);
    let e = r
        .invoke(&mut ctx, "toolpath.generate", json!({ "job": under }))
        .unwrap_err();
    assert_eq!(e.code, code::NOTHING_TO_CUT, "{e}");
    assert_eq!(e.location, at("/select/faces"));
}

/// A selection on a mesh part without any planar face (a cut-off pyramid's sides, each next to
/// an equal one at a shallow angle, read as one curved surface) is an error that says why.
#[test]
fn faces_of_a_mesh_without_planar_faces_are_an_error() {
    use pathcraft_geom::Vec3;
    // A shallow tent: two equal roof halves 10° apart, open below. Each reads as a facet of a
    // curved surface beside the other, so the mesh offers no face.
    let h = 50.0 * pathcraft_geom::m::tan(10f64.to_radians());
    let v = vec![
        Vec3::new(0.0, 0.0, 0.0),
        Vec3::new(50.0, 0.0, h),
        Vec3::new(100.0, 0.0, 0.0),
        Vec3::new(0.0, 60.0, 0.0),
        Vec3::new(50.0, 60.0, h),
        Vec3::new(100.0, 60.0, 0.0),
    ];
    let t = vec![[0, 1, 4], [0, 4, 3], [1, 2, 5], [1, 5, 4]];
    let stl = pathcraft_mesh::stl::write_binary(&pathcraft_mesh::Mesh::new(v, t).unwrap());
    let job = waterline_job(
        "tent.stl",
        "stl",
        &stl,
        json!({ "select": { "faces": [0] }, "faces_sha256": sha256::hex(&stl) }),
    );
    let mut ctx = ctx_with(&[("tent.stl", stl)]);
    let e = Registry::new()
        .invoke(&mut ctx, "toolpath.generate", json!({ "job": job }))
        .unwrap_err();
    assert_eq!(e.code, code::INVALID_JOB, "{e}");
    assert_eq!(e.location, at("/select/faces"));
    assert!(
        e.message.contains("has none") && e.message.contains("without a planar face"),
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

/// `job.run` verifies a face-limited waterline against its faces (M2h.12, oracle.md §2 step 4
/// "Target faces"): the program passes, and the stock it leaves on the box's other faces is
/// `unselected_leftover`, a metric, not `unexpected_leftover`. The whole part's waterline has
/// none.
#[cfg(feature = "step")]
#[test]
fn job_run_judges_a_face_limited_waterline_against_its_faces() {
    let step = step_box();
    let hash = sha256::hex(&step);
    let run = |geometry: Value| {
        let mut job = waterline_job("box.step", "step", &step, geometry);
        // A flat end mill: at the lowest level it clears the stock's corners, which a ball's
        // round end leaves a cusp in (and which lie as near the wall beside as the target).
        for t in job["tools"].as_array_mut().unwrap() {
            if t["id"] == "finisher" {
                t["tool"]["cutter"] = json!({ "kind": "flat", "d": 6 });
            }
        }
        // The stock's top on the box's: no waterline finishes a top face (a raster does), so
        // a layer above it would be left on every run.
        job["setups"][0]["stock"]["shape"]["box"]["max"][2] = json!(20.0);
        let mut ctx = ctx_with(&[
            ("box.step", step.clone()),
            ("job.json", serde_json::to_vec(&job).unwrap()),
        ]);
        Registry::new()
            .invoke(&mut ctx, "job.run", json!({ "path": "job.json" }))
            .unwrap_or_else(|e| panic!("{e}\n{:#?}", e.diagnostics))
    };
    let unselected = |v: &Value| {
        v["value"]["report"]["metrics"]["unselected_leftover_area_mm2"]
            .as_f64()
            .unwrap_or(0.0)
    };
    let wall = run(json!({ "select": { "faces": [5] }, "faces_sha256": hash }));
    let report = &wall["value"]["report"];
    assert_eq!(report["pass"], json!(true), "{report:#}");
    assert_eq!(
        report["counts"].get("unexpected_leftover"),
        None,
        "{report:#}"
    );
    assert!(unselected(&wall) > 0.0, "{report:#}");
    let whole = run(json!({}));
    assert_eq!(
        whole["value"]["report"]["counts"].get("unexpected_leftover"),
        None
    );
    assert_eq!(unselected(&whole), 0.0);
}

/// `view.scene` gives a STEP part's B-rep edges (M2j.13): a box's 12, each between two faces,
/// its chain of the part's vertices from corner to corner; a placement keeps them, as it keeps
/// the faces' runs.
#[cfg(feature = "step")]
#[test]
fn view_scene_names_a_step_parts_edges() {
    let step = step_box();
    let job = waterline_job("box.step", "step", &step, json!({}));
    let r = Registry::new();
    let mut ctx = ctx_with(&[("box.step", step.clone())]);
    let scene = |ctx: &mut crate::Ctx, job: &Value| {
        r.invoke(ctx, "view.scene", json!({ "job": job })).unwrap()["value"]["parts"][0].clone()
    };
    let part = scene(&mut ctx, &job);
    let edges = part["edges"].as_array().unwrap();
    assert_eq!(edges.len(), 12, "{part}");
    let bytes = crate::base64::decode(part["vertices_f32"].as_str().unwrap()).unwrap();
    let vertices = bytes.len() / 12;
    let mut pairs: Vec<Vec<u64>> = Vec::new();
    for e in edges {
        let chain = e["vertices"].as_array().unwrap();
        assert!(chain.len() >= 2, "{e}");
        assert!(
            chain
                .iter()
                .all(|v| (v.as_u64().unwrap() as usize) < vertices),
            "{e}"
        );
        let faces: Vec<u64> = e["faces"]
            .as_array()
            .unwrap()
            .iter()
            .map(|f| f.as_u64().unwrap())
            .collect();
        assert_eq!(faces.len(), 2, "{e}");
        assert!(faces.iter().all(|&f| f < 6), "{e}");
        pairs.push(faces);
    }
    pairs.sort();
    pairs.dedup();
    assert_eq!(pairs.len(), 12);
    // Turned and mirrored, the same edges.
    let mut moved = job.clone();
    moved["parts"][0]["transform"] = json!([[-1, 0, 0, 100], [0, 1, 0, 0], [0, 0, 1, 0]]);
    moved["setups"][0]["stock"]["shape"] =
        json!({ "box": { "min": [-10, -10, 0], "max": [140, 110, 23] } });
    assert_eq!(scene(&mut ctx, &moved)["edges"], part["edges"]);
    // A mesh part has no edges.
    let stl = box_stl();
    let job = waterline_job("box.stl", "stl", &stl, json!({}));
    let mut ctx = ctx_with(&[("box.stl", stl)]);
    assert!(scene(&mut ctx, &job).get("edges").is_none());
}

/// `view.scene` reads each face against +Z for picking (M2j.8): a box's top is a floor at its
/// height in the view frame, its bottom turned away, its sides walls; each side meets the top,
/// the bottom and two sides. A mesh part's planar faces get the same, in `planar_faces` order.
#[test]
fn view_scene_gives_each_face_its_kind_and_neighbours() {
    let r = Registry::new();
    let scene = |ctx: &mut crate::Ctx, job: &Value| {
        r.invoke(ctx, "view.scene", json!({ "job": job })).unwrap()["value"]["parts"][0].clone()
    };
    let check = |part: &Value| {
        let kinds = part["face_kinds"].as_array().unwrap();
        assert_eq!(part["face_axis"], json!([0.0, 0.0, 1.0]), "{part}");
        assert_eq!(kinds.len(), 6, "{part}");
        let top = part["bbox"]["max"][2].as_f64().unwrap();
        let bottom = part["bbox"]["min"][2].as_f64().unwrap();
        let of = |k: &str| kinds.iter().filter(|f| f["kind"] == k).count();
        assert_eq!(
            (of("floor"), of("wall"), of("turned_away")),
            (1, 4, 1),
            "{part}"
        );
        for (i, f) in kinds.iter().enumerate() {
            let near = f["neighbours"].as_array().unwrap();
            assert_eq!(near.len(), 4, "face {i}: {f}");
            assert!(!near.contains(&json!(i)), "face {i}: {f}");
            match f["kind"].as_str().unwrap() {
                "floor" => {
                    assert_eq!(f["normal"], json!([0.0, 0.0, 1.0]), "{f}");
                    assert!((f["height"].as_f64().unwrap() - top).abs() < 1e-9, "{f}");
                }
                "wall" => {
                    assert!(f["normal"][2].as_f64().unwrap().abs() < 1e-12, "{f}");
                    assert!((f["low"].as_f64().unwrap() - bottom).abs() < 1e-9, "{f}");
                    assert!((f["high"].as_f64().unwrap() - top).abs() < 1e-9, "{f}");
                }
                _ => assert!(f.get("height").is_none(), "{f}"),
            }
        }
    };
    let stl = box_stl();
    let job = waterline_job("box.stl", "stl", &stl, json!({}));
    let mut ctx = ctx_with(&[("box.stl", stl)]);
    check(&scene(&mut ctx, &job));
    #[cfg(feature = "step")]
    {
        let step = step_box();
        let job = waterline_job("box.step", "step", &step, json!({}));
        let mut ctx = ctx_with(&[("box.step", step)]);
        check(&scene(&mut ctx, &job));
    }
}

/// A pocket on the picked floor of a mesh part (M2j.4): a 60 x 40 x 12 plate with a 30 x 20
/// pocket down to 6, its floor named by one of its triangles. The pocket plans to the floor's
/// height with no bottom given, and `job.run`'s oracle judges the program against the part with
/// no gouge.
#[test]
fn a_pocket_on_a_picked_floor_passes_the_oracle() {
    let xs = [0.0, 15.0, 45.0, 60.0];
    let ys = [0.0, 10.0, 30.0, 40.0];
    let mesh =
        crate::corpus_tests::columns(&xs, &ys, |i, j| if i == 1 && j == 1 { 6.0 } else { 12.0 });
    // A triangle of the floor: all its corners at 6 inside the pocket.
    let floor = (0..mesh.triangle_count())
        .find(|&t| {
            let [a, b, c] = mesh.triangle(t).unwrap();
            [a, b, c].iter().all(|p| p.z == 6.0) && (a.x + b.x + c.x) / 3.0 > 15.0
        })
        .unwrap();
    let stl = pathcraft_mesh::stl::write_binary(&mesh);
    let job = mesh_job(
        &stl,
        [0.0, 0.0, 0.0],
        [60.0, 40.0, 12.0],
        json!({ "kind": "flat", "d": 6 }),
        json!([{
            "id": "pocket", "tool": "finisher", "kind": { "pocket": {} },
            "geometry": { "select": { "faces": [floor] }, "faces_sha256": sha256::hex(&stl) },
            "feeds": { "rpm": 18000, "cut": 1200, "plunge": 300 },
            "heights": { "step_down": 2 }
        }]),
    );
    let checked = crate::zlevel_tests::check(stl, job);
    crate::zlevel_tests::assert_passes(checked.judged.report());
}

/// M2j.14 (D137): a chamfer takes edges of a STEP part in the job. The engine checks every index
/// against the part's B-rep edges (the box has 12) before planning: an index past them is
/// `invalid_job` at the index. Valid edges reach the strategy, which bevels the loops they
/// close (M2j.16, `chamfer_edges_tests`): two edges that close none are `unsupported` at the
/// selection, naming the chain's ends; nothing is planned from the whole part instead.
#[cfg(feature = "step")]
#[test]
fn a_chamfer_takes_edges_checked_against_the_part() {
    let step = step_box();
    let hash = sha256::hex(&step);
    let r = Registry::new();
    let mut job = waterline_job(
        "box.step",
        "step",
        &step,
        json!({ "select": { "edges": [0, 11] }, "faces_sha256": hash }),
    );
    job["setups"][0]["operations"][0]["kind"] = json!({ "chamfer": { "width": 1 } });
    job["setups"][0]["operations"][0]["heights"] = json!({});
    job["tools"][1]["tool"]["cutter"] =
        json!({ "kind": "chamfer", "d": 12, "angle": 90, "tip_d": 2 });
    let mut ctx = ctx_with(&[("box.step", step.clone())]);
    let v = r
        .invoke(&mut ctx, "job.validate", json!({ "job": job }))
        .unwrap();
    assert_eq!(v["diagnostics"], json!([]), "{v}");
    let e = r
        .invoke(&mut ctx, "toolpath.generate", json!({ "job": job }))
        .unwrap_err();
    assert_eq!(e.code, code::UNSUPPORTED, "{e}");
    assert_eq!(e.location, at("/select/edges"), "{e}");
    assert!(e.message.contains("do not close into a loop"), "{e}");
    for (edges, bad) in [(json!([12]), 0), (json!([3, 4_000_000_000u32]), 1)] {
        job["setups"][0]["operations"][0]["geometry"]["select"] = json!({ "edges": edges });
        let e = r
            .invoke(&mut ctx, "toolpath.generate", json!({ "job": job }))
            .unwrap_err();
        assert_eq!(e.code, code::INVALID_JOB, "{e}");
        assert_eq!(e.location, at(&format!("/select/edges/{bad}")), "{e}");
        assert!(e.message.contains("12 edges"), "{e}");
    }
}

/// A job of the 100 x 60 x 20 box (STL) and one operation `op` (JSON), stock 4 mm around it.
fn picked_job(stl: &[u8], op: Value) -> crate::load::Loaded {
    let job = waterline_job("box.stl", "stl", stl, json!({}));
    let mut job = job;
    job["setups"][0]["operations"] = json!([op]);
    let ctx = ctx_with(&[("box.stl", stl.to_vec())]);
    crate::load::load_job(
        &ctx,
        &crate::load::JobSource {
            path: None,
            job: Some(job),
            session: false,
        },
    )
    .unwrap()
}

/// A profile on the box's walls (triangle 4 names the -y wall), with or without tabs.
fn wall_profile(stl: &[u8], tabs: bool, enabled: bool) -> Value {
    let mut kind = json!({ "side": "outside" });
    if tabs {
        kind["tabs"] = json!({ "count": 2, "width": 10, "height": 1.5 });
    }
    json!({
        "id": "walls", "tool": "flat6", "kind": { "profile": kind }, "enabled": enabled,
        "geometry": { "select": { "faces": [4] }, "faces_sha256": sha256::hex(stl) },
        "feeds": { "rpm": 18000, "cut": 1200, "plunge": 300 },
        "heights": { "bottom": -20 }
    })
}

/// The operations `tab_regions` asks `picked_solids` for: a profile with tabs on picked faces or
/// following its silhouette.
fn profile_tabs(op: &pathcraft_job::Operation) -> bool {
    matches!(&op.kind, pathcraft_job::OpKind::Profile(p) if p.tabs.is_some())
        && matches!(
            op.geometry.select,
            pathcraft_job::Selection::Faces(_) | pathcraft_job::Selection::All
        )
}

/// M2j.3: `picked_solids` reads a part's solid, with the faces `target_triangles` reads, only
/// for an enabled profile with tabs that picks the part's faces or follows its silhouette, moved
/// into the workpiece frame; without tabs, disabled, or picking no faces, nothing; a part it
/// cannot read is an error.
#[test]
fn picked_solids_reads_a_profiles_picked_part_and_nothing_else() {
    let stl = box_stl();
    let ctx = ctx_with(&[("box.stl", stl.clone())]);
    let origin = pathcraft_geom::Vec3::new(1.0, 2.0, 20.0);
    let solids = |ctx: &crate::Ctx, op: Value| {
        let loaded = picked_job(&stl, op);
        let parts = crate::pipeline::load_parts(ctx, &loaded, &mut Vec::new()).unwrap();
        crate::pipeline::picked_solids(Some(ctx), &loaded, 0, &parts, origin, &profile_tabs)
    };
    let got = solids(&ctx, wall_profile(&stl, true, true)).unwrap();
    let (mesh, runs, step, _) = got.get("block").unwrap();
    assert_eq!(mesh.triangle_count(), 12);
    assert!(
        runs.is_empty(),
        "a mesh part's faces are its planar faces: {runs:?}"
    );
    assert!(!step);
    let b = mesh.bbox();
    assert_eq!((b.min.x, b.min.y, b.min.z), (-1.0, -2.0, -20.0));
    assert_eq!((b.max.x, b.max.y, b.max.z), (99.0, 58.0, 0.0));

    assert!(
        solids(&ctx, wall_profile(&stl, false, true))
            .unwrap()
            .is_empty()
    );
    assert!(
        solids(&ctx, wall_profile(&stl, true, false))
            .unwrap()
            .is_empty()
    );
    let waterline = json!({
        "id": "finish", "tool": "finisher", "kind": { "waterline": {} },
        "geometry": { "select": { "faces": [4] }, "faces_sha256": sha256::hex(&stl) },
        "feeds": { "rpm": 18000, "cut": 1200, "plunge": 300 },
        "heights": { "step_down": 5 }
    });
    assert!(solids(&ctx, waterline).unwrap().is_empty());

    // A profile with tabs on the part's silhouette (`select: all`, M2j.18 and M2j.19) gets the
    // solid too.
    let mut loaded = picked_job(&stl, wall_profile(&stl, true, true));
    let op = &mut loaded.job.setups[0].operations[0];
    op.geometry.select = pathcraft_job::Selection::All;
    op.geometry.faces_sha256 = None;
    let parts = crate::pipeline::load_parts(&ctx, &loaded, &mut Vec::new()).unwrap();
    let got = crate::pipeline::picked_solids(Some(&ctx), &loaded, 0, &parts, origin, &profile_tabs)
        .unwrap();
    assert_eq!(got.get("block").map(|s| s.0.triangle_count()), Some(12));

    // The file changed since the job was written: an error, never no solid.
    let loaded = picked_job(&stl, wall_profile(&stl, true, true));
    let parts = crate::pipeline::load_parts(&ctx, &loaded, &mut Vec::new()).unwrap();
    let changed = ctx_with(&[(
        "box.stl",
        crate::tests::box_stl(
            pathcraft_geom::Vec3::new(0.0, 0.0, 0.0),
            pathcraft_geom::Vec3::new(90.0, 60.0, 20.0),
        ),
    )]);
    assert!(
        crate::pipeline::picked_solids(Some(&changed), &loaded, 0, &parts, origin, &profile_tabs)
            .is_err()
    );
    // Without a context (the tests' `verify_input`), nothing is read.
    assert!(
        crate::pipeline::picked_solids(None, &loaded, 0, &parts, origin, &profile_tabs)
            .unwrap()
            .is_empty()
    );
}

/// M2j.12's star plate (`pathcraft_import::step::star_plate_file`, the measured tealight star):
/// `view.scene` reads its faces against +Z as a pocket, a profile and chamfers pick them: the
/// top and the pocket's floor are floors, the walls and the corners' and pocket's cylinders
/// walls, the chamfer's planar strips and the corners' and pocket's cones 45° slopes (a cone at
/// one angle is a slope, M2j.11, so a front end offers it in a chamfer's band), the bottom
/// turned away.
#[cfg(feature = "step")]
#[test]
fn view_scene_reads_the_star_plates_faces() {
    use pathcraft_import::step::StarPlate;
    let star = StarPlate {
        tips: 5,
        tip_r: 65.0,
        inner_r: 36.0,
        fillet: 5.0,
        height: 18.0,
        chamfer: 4.0,
        pocket_r: 30.0,
        pocket_depth: 15.0,
        pocket_chamfer: 1.0,
    };
    let step = pathcraft_import::step::star_plate_file(&star).into_bytes();
    let job = waterline_job("star.step", "step", &step, json!({}));
    let mut ctx = ctx_with(&[("star.step", step)]);
    let part = Registry::new()
        .invoke(&mut ctx, "view.scene", json!({ "job": job }))
        .unwrap()["value"]["parts"][0]
        .clone();
    let kinds = part["face_kinds"].as_array().unwrap();
    assert_eq!(kinds.len(), 35, "{part}");
    let of = |k: &str| kinds.iter().filter(|f| f["kind"] == k).count();
    assert_eq!(
        (
            of("floor"),
            of("wall"),
            of("slope"),
            of("curved"),
            of("turned_away")
        ),
        (2, 16, 16, 0, 1),
        "{:?}",
        kinds.iter().map(|f| &f["kind"]).collect::<Vec<_>>()
    );
    for f in kinds.iter().filter(|f| f["kind"] == "slope") {
        assert!(
            (f["angle_deg"].as_f64().unwrap() - 45.0).abs() < 1e-6,
            "{f}"
        );
    }
    let mut floors: Vec<f64> = kinds.iter().filter_map(|f| f["height"].as_f64()).collect();
    floors.sort_by(f64::total_cmp);
    let bottom = part["bbox"]["min"][2].as_f64().unwrap();
    assert_eq!(floors.len(), 2, "{floors:?}");
    assert!((floors[0] - bottom - 3.0).abs() < 1e-9, "{floors:?}");
    assert!((floors[1] - bottom - 18.0).abs() < 1e-9, "{floors:?}");
}

/// M2j.15: a chamfer on a STEP box's picked top edges: `picked_solids` hands the reference the
/// part with its faces and edges in the workpiece frame, and the reference takes the bevel off
/// (`bevelled_part`): 1 mm wide with a 90° mill, 0.5·1·1 per mm of the 320 mm outline less the
/// four shared corners (1/3 each).
#[cfg(feature = "step")]
#[test]
fn a_chamfer_on_picked_edges_gets_its_part_with_the_bevel_off() {
    let step = step_box();
    let mut job = waterline_job("box.step", "step", &step, json!({}));
    let ctx = ctx_with(&[("box.step", step.clone())]);
    let probe = crate::load::load_job(
        &ctx,
        &crate::load::JobSource {
            path: None,
            job: Some(job.clone()),
            session: false,
        },
    )
    .unwrap();
    let part = probe.job.parts[0].clone();
    let read = crate::load::load_part_with_faces(&ctx, &probe, 0, &part, true).unwrap();
    let crate::PartGeom::Solid(m) = &read.geom else {
        panic!("a solid")
    };
    let top = m.bbox().max.z;
    let picked: Vec<usize> = read
        .faces
        .edges()
        .iter()
        .enumerate()
        .filter(|(_, e)| {
            e.vertices
                .iter()
                .all(|&v| m.vertices()[v as usize].z == top)
        })
        .map(|(i, _)| i)
        .collect();
    assert_eq!(picked.len(), 4);
    job["tools"]
        .as_array_mut()
        .unwrap()
        .push(json!({ "id": "vee", "tool": {
            "number": 3, "name": "chamfer", "cutter": { "kind": "chamfer", "d": 12, "angle": 90,
                "tip_d": 0 },
            "flute_length": 10, "shank_d": 6, "stickout": 30, "gauge_length": 70,
            "flutes": 2, "center_cutting": true } }));
    job["setups"][0]["operations"] = json!([{
        "id": "bevel", "tool": "vee", "kind": { "chamfer": { "width": 1 } },
        "geometry": { "select": { "edges": picked }, "faces_sha256": sha256::hex(&step) },
        "feeds": { "rpm": 18000, "cut": 1200, "plunge": 300 }
    }]);
    let loaded = crate::load::load_job(
        &ctx,
        &crate::load::JobSource {
            path: None,
            job: Some(job),
            session: false,
        },
    )
    .unwrap();
    let parts = crate::pipeline::load_parts(&ctx, &loaded, &mut Vec::new()).unwrap();
    let origin = pathcraft_geom::Vec3::new(0.0, 0.0, top);
    let solids = crate::pipeline::picked_solids(Some(&ctx), &loaded, 0, &parts, origin, &|op| {
        matches!(op.kind, pathcraft_job::OpKind::Chamfer(_))
    })
    .unwrap();
    let (mesh, runs, step_part, edges) = solids.get("block").unwrap();
    assert!(*step_part && edges.len() == 12 && runs.len() == 6);
    let view = |_: &str| {
        Some(pathcraft_reference::PartView {
            curves: None,
            top: 0.0,
            solid: Some(pathcraft_reference::SolidView {
                mesh,
                faces: pathcraft_reference::faces::PartFaces::Step {
                    face_runs: runs,
                    triangles: mesh.triangle_count(),
                },
                edges,
            }),
        })
    };
    let out = pathcraft_reference::bevel::bevelled_part(&loaded.job, 0, "block", &view)
        .unwrap()
        .unwrap()
        .mesh;
    let vol = |m: &pathcraft_mesh::Mesh| {
        m.iter_triangles()
            .map(|[a, b, c]| a.dot(b.cross(c)))
            .sum::<f64>()
            / 6.0
    };
    let removed = 0.5 * 320.0 - 4.0 / 3.0;
    assert!(
        (vol(mesh) - vol(&out) - removed).abs() < 1e-6,
        "{}",
        vol(mesh) - vol(&out)
    );
}

/// Review of #107, B1: a chamfer on a STEP box's top edges and a waterline on its +x wall in one
/// setup. The oracle's part is the bevelled one, so the target mask counts the bevelled part's
/// own triangles: as many as it has, marking exactly the clipped +x wall's and the chamfer's
/// bevels (its selection).
#[cfg(feature = "step")]
#[test]
fn a_bevelled_part_takes_its_target_faces_over_its_own_triangles() {
    let step = step_box();
    let hash = sha256::hex(&step);
    let mut job = waterline_job("box.step", "step", &step, json!({}));
    let ctx = ctx_with(&[("box.step", step.clone())]);
    let probe = crate::load::load_job(
        &ctx,
        &crate::load::JobSource {
            path: None,
            job: Some(job.clone()),
            session: false,
        },
    )
    .unwrap();
    let part = probe.job.parts[0].clone();
    let read = crate::load::load_part_with_faces(&ctx, &probe, 0, &part, true).unwrap();
    let crate::PartGeom::Solid(m) = &read.geom else {
        panic!("a solid")
    };
    let top = m.bbox().max.z;
    let picked: Vec<usize> = read
        .faces
        .edges()
        .iter()
        .enumerate()
        .filter(|(_, e)| {
            e.vertices
                .iter()
                .all(|&v| m.vertices()[v as usize].z == top)
        })
        .map(|(i, _)| i)
        .collect();
    let normal = |[a, b, c]: [pathcraft_geom::Vec3; 3]| {
        let n = (b - a).cross(c - a);
        n * (1.0 / n.length())
    };
    // The +x wall: the face whose triangles all face +x.
    let runs = read.faces.runs();
    let mut start = 0;
    let mut wall = None;
    for (f, &n) in runs.iter().enumerate() {
        let tris: Vec<_> = m.iter_triangles().skip(start).take(n).collect();
        if tris.iter().all(|&t| normal(t).x > 0.99) {
            wall = Some(f);
        }
        start += n;
    }
    let wall = wall.expect("a +x wall");
    job["tools"]
        .as_array_mut()
        .unwrap()
        .push(json!({ "id": "vee", "tool": {
            "number": 3, "name": "chamfer", "cutter": { "kind": "chamfer", "d": 12, "angle": 90,
                "tip_d": 0 },
            "flute_length": 10, "shank_d": 6, "stickout": 30, "gauge_length": 70,
            "flutes": 2, "center_cutting": true } }));
    let finish = job["setups"][0]["operations"][0].clone();
    let mut on_wall = finish;
    on_wall["geometry"] = json!({ "select": { "faces": [wall] }, "faces_sha256": hash });
    job["setups"][0]["operations"] = json!([on_wall, {
        "id": "bevel", "tool": "vee", "kind": { "chamfer": { "width": 1 } },
        "geometry": { "select": { "edges": picked }, "faces_sha256": hash },
        "feeds": { "rpm": 18000, "cut": 1200, "plunge": 300 }
    }]);
    let loaded = crate::load::load_job(
        &ctx,
        &crate::load::JobSource {
            path: None,
            job: Some(job),
            session: false,
        },
    )
    .unwrap();
    let mut diagnostics = Vec::new();
    let parts = crate::pipeline::setup_parts(&ctx, &loaded, 0, &mut diagnostics).unwrap();
    let machine = crate::pipeline::machine(&ctx, &loaded).unwrap();
    let context = crate::pipeline::setup_context(&loaded, Some(machine), 0, &parts).unwrap();
    let start = pathcraft_geom::Pose::new(
        pathcraft_geom::Vec3::new(0.0, 0.0, context.safe_z),
        pathcraft_geom::UnitVec3::Z,
    );
    let (input, _) =
        crate::pipeline::verify_input_for(&ctx, &loaded, machine, 0, &context, &parts, start)
            .unwrap();
    let mask = input.expect.target_triangles.expect("a target");
    assert_eq!(mask.len(), input.part.triangle_count());
    // The bevelled part has more triangles than the box's 12.
    assert!(mask.len() > 12, "{}", mask.len());
    let marked: Vec<_> = input
        .part
        .iter_triangles()
        .zip(&mask)
        .filter(|(_, m)| **m)
        .map(|(t, _)| t)
        .collect();
    // The +x wall's triangles, clipped below the bevel's foot, and the chamfer's bevels (its
    // own face, 45° here), nothing else.
    let bevel = |t: [pathcraft_geom::Vec3; 3]| (normal(t).z - 0.5f64.sqrt()).abs() < 1e-6;
    for t in &marked {
        assert!(normal(*t).x > 0.99 || bevel(*t), "{t:?}");
    }
    let facing_x = input
        .part
        .iter_triangles()
        .filter(|&t| normal(t).x > 0.99)
        .count();
    let bevels = input.part.iter_triangles().filter(|&t| bevel(t)).count();
    assert!(facing_x >= 2 && bevels >= 4, "{facing_x} {bevels}");
    assert_eq!(marked.len(), facing_x + bevels);
}

/// A profile on a 3D part (M2j.5): its picked walls, checked against the part, give the loop,
/// the side and the bottom (the job needs none); `select: all` is the part's silhouette; a
/// face that is no wall is refused, naming it; a bottom above the walls' foot is a
/// `faces_differ` warning and runs.
#[cfg(feature = "step")]
#[test]
fn a_profile_runs_round_the_picked_walls_or_the_silhouette() {
    let step = step_box();
    let hash = sha256::hex(&step);
    let r = Registry::new();
    let mut job = waterline_job(
        "box.step",
        "step",
        &step,
        json!({ "select": { "faces": [2, 3, 4, 5] }, "faces_sha256": hash }),
    );
    let op = &mut job["setups"][0]["operations"][0];
    op["kind"] = json!({ "profile": { "side": "outside" } });
    op["heights"] = json!({ "step_down": 5 });
    job["tools"][1]["tool"]["cutter"] = json!({ "kind": "flat", "d": 6 });
    let mut ctx = ctx_with(&[("box.step", step.clone())]);
    // The strategies' diagnostics, without the import's.
    let planned = |v: &Value| -> Vec<Value> {
        v["diagnostics"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|d| d["code"] != json!("bounding_box"))
            .cloned()
            .collect()
    };
    let feed = |v: &Value| v["value"]["operations"][0]["feed_length"].as_f64();
    let v = r
        .invoke(&mut ctx, "job.validate", json!({ "job": job }))
        .unwrap();
    assert_eq!(v["diagnostics"], json!([]), "{v}");
    let walls = r
        .invoke(&mut ctx, "toolpath.generate", json!({ "job": job }))
        .unwrap();
    assert_eq!(planned(&walls), Vec::<Value>::new(), "{walls}");
    // The silhouette of the box is its outline: the same loop.
    let mut all = job.clone();
    all["setups"][0]["operations"][0]["geometry"] = json!({});
    let v = r
        .invoke(&mut ctx, "job.validate", json!({ "job": all }))
        .unwrap();
    assert_eq!(v["diagnostics"], json!([]), "{v}");
    let silhouette = r
        .invoke(&mut ctx, "toolpath.generate", json!({ "job": all }))
        .unwrap();
    assert_eq!(silhouette["value"], walls["value"]);
    // A bottom above the walls' foot: a warning, and the profile stops there.
    job["setups"][0]["operations"][0]["heights"]["bottom"] = json!(-10);
    let high = r
        .invoke(&mut ctx, "toolpath.generate", json!({ "job": job }))
        .unwrap();
    let d = planned(&high);
    assert_eq!(d.len(), 1, "{high}");
    assert_eq!(d[0]["code"], json!("faces_differ"), "{high}");
    assert!(explain("faces_differ").is_some());
    assert!(feed(&high) < feed(&walls), "{high}");
    // The top is no wall.
    job["setups"][0]["operations"][0]["geometry"]["select"] = json!({ "faces": [1, 2, 3, 4, 5] });
    let e = r
        .invoke(&mut ctx, "toolpath.generate", json!({ "job": job }))
        .unwrap_err();
    assert_eq!(e.code, code::INVALID_VALUE, "{e}");
    assert_eq!(e.location, at("/select/faces/0"), "{e}");
    assert!(e.message.contains("face 1"), "{e}");
}

/// A chamfer on picked faces of a mesh part plans, posts and passes the oracle (M2j.6): the
/// chamfered block's four bevel faces, each named by its first triangle; a `side` the faces
/// contradict is an error at the side.
#[test]
fn a_chamfer_on_picked_slopes_passes_the_oracle() {
    let stl = pathcraft_mesh::stl::write_binary(&crate::corpus_tests::chamfered_block(
        60.0, 40.0, 12.0, 2.0, 2.0,
    ));
    let hash = sha256::hex(&stl);
    let job = |side: &str| {
        crate::zlevel_tests::mesh_job(
            &stl,
            [0.0, 0.0, 0.0],
            [60.0, 40.0, 12.0],
            json!({ "kind": "chamfer", "d": 12, "angle": 90, "tip_d": 2 }),
            json!([{
                "id": "chamfer", "tool": "finisher",
                "kind": { "chamfer": { "width": 2, "side": side } },
                "geometry": {
                    "select": { "faces": [12, 14, 16, 18] },
                    "faces_sha256": hash
                },
                "feeds": { "rpm": 18000, "cut": 800, "plunge": 300 }
            }]),
        )
    };
    let checked = crate::zlevel_tests::check(stl.clone(), job("outside"));
    crate::zlevel_tests::assert_passes(checked.judged.report());
    let report = checked.judged.report();
    assert_eq!(report.metrics.max_leftover_mm, 0.0, "{:?}", report.metrics);
    let r = Registry::new();
    let mut ctx = ctx_with(&[("dome.stl", stl.clone())]);
    let e = r
        .invoke(
            &mut ctx,
            "toolpath.generate",
            json!({ "job": job("inside") }),
        )
        .unwrap_err();
    assert_eq!(e.code, code::INVALID_VALUE, "{e}");
    assert_eq!(
        e.location,
        Some(Location::Param {
            pointer: "/job/setups/0/operations/0/kind/chamfer/side".into()
        }),
        "{e}"
    );
}

/// A plate 40 × 40 × 10 with a pocket 16 × 16 down to 4 whose rim has a 1 mm × 45° chamfer, as
/// a mesh, with the first triangles of the chamfer's four strips and of the pocket's floor.
fn rim_chamfered_plate() -> (pathcraft_mesh::Mesh, Vec<u32>, u32) {
    use pathcraft_geom::Vec3;
    let square = |a: f64, b: f64, z: f64| -> Vec<Vec3> {
        vec![
            Vec3::new(a, a, z),
            Vec3::new(b, a, z),
            Vec3::new(b, b, z),
            Vec3::new(a, b, z),
        ]
    };
    let rings = [
        vec![Vec3::new(20.0, 20.0, 0.0)],
        square(0.0, 40.0, 0.0),
        square(0.0, 40.0, 10.0),
        square(11.0, 29.0, 10.0),
        square(12.0, 28.0, 9.0),
        square(12.0, 28.0, 4.0),
        vec![Vec3::new(20.0, 20.0, 4.0)],
    ];
    let mut tris: Vec<[Vec3; 3]> = Vec::new();
    // The first triangle of each segment's sides.
    let mut first: Vec<Vec<u32>> = Vec::new();
    for w in rings.windows(2) {
        let mut starts = Vec::new();
        for k in 0..4 {
            let at = |r: &Vec<Vec3>, i: usize| r[i % 4 % r.len()];
            let (a0, a1, b0, b1) = (
                at(&w[0], k),
                at(&w[0], k + 1),
                at(&w[1], k),
                at(&w[1], k + 1),
            );
            starts.push(tris.len() as u32);
            if a0 != a1 {
                tris.push([a0, a1, b1]);
            }
            if b0 != b1 {
                tris.push([a0, b1, b0]);
            }
        }
        first.push(starts);
    }
    let volume: f64 = tris.iter().map(|[a, b, c]| a.dot(b.cross(*c))).sum();
    if volume < 0.0 {
        for t in &mut tris {
            t.swap(1, 2);
        }
    }
    let vertices: Vec<Vec3> = tris.iter().flatten().copied().collect();
    let triangles: Vec<[u32; 3]> = (0..tris.len() as u32)
        .map(|i| [3 * i, 3 * i + 1, 3 * i + 2])
        .collect();
    let mesh = pathcraft_mesh::Mesh::new(vertices, triangles).unwrap();
    (mesh, first[3].clone(), first[5][0])
}

/// A pocket on its picked floor and the chamfer round its rim on the picked strips pass the
/// oracle with no gouge. The cone cannot follow the chamfer's creases in the pocket's four
/// inside corners, which the chamfer reports as `unreachable` there, and the only leftover lies
/// in those corners (with the flat end mill's radius in the pocket's).
#[test]
fn a_rim_chamfer_leaves_only_the_pockets_corners() {
    let (mesh, strips, floor) = rim_chamfered_plate();
    let stl = pathcraft_mesh::stl::write_binary(&mesh);
    let hash = sha256::hex(&stl);
    let job = crate::zlevel_tests::mesh_job(
        &stl,
        [0.0, 0.0, 0.0],
        [40.0, 40.0, 10.0],
        json!({ "kind": "chamfer", "d": 12, "angle": 90, "tip_d": 2 }),
        json!([
            {
                "id": "pocket", "tool": "flat6", "kind": { "pocket": {} },
                "geometry": { "select": { "faces": [floor] }, "faces_sha256": hash },
                "feeds": { "rpm": 18000, "cut": 1200, "plunge": 300 },
                "heights": { "step_down": 3 }
            },
            {
                "id": "chamfer", "tool": "finisher",
                "kind": { "chamfer": { "width": 1, "side": "inside" } },
                "geometry": { "select": { "faces": strips }, "faces_sha256": hash },
                "feeds": { "rpm": 18000, "cut": 800, "plunge": 300 }
            }
        ]),
    );
    let r = Registry::new();
    let mut ctx = ctx_with(&[("dome.stl", stl.clone())]);
    let g = r
        .invoke(&mut ctx, "toolpath.generate", json!({ "job": job }))
        .unwrap();
    let corners = [(12.0, 12.0), (28.0, 12.0), (28.0, 28.0), (12.0, 28.0)];
    let in_corner = |x: f64, y: f64| {
        corners
            .iter()
            .any(|&(cx, cy)| (x - cx) * (x - cx) + (y - cy) * (y - cy) < 16.0)
    };
    let unreachable: Vec<&Value> = g["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|d| {
            d["code"] == json!("unreachable") && d["message"].as_str().unwrap().contains("bevelled")
        })
        .collect();
    assert_eq!(unreachable.len(), 4, "{g}");
    let checked = crate::zlevel_tests::check(stl, job);
    let report = checked.judged.report();
    crate::zlevel_tests::assert_passes(report);
    let leftover: Vec<_> = report
        .findings
        .iter()
        .filter(|f| f.code.contains("leftover"))
        .collect();
    assert_eq!(leftover.len(), 4, "{leftover:?}");
    for f in leftover {
        let at = f.at.unwrap();
        assert!(in_corner(at[0], at[1]), "{f:?}");
    }
}

/// M2j.11: a chamfer on the star plate's outline band (its ten planar strips and the five
/// corner cones, which read as slopes now that a cone at one angle is one) plans, posts and
/// passes the oracle with no gouge: 4 mm wide with a 90° chamfer mill, from the stock top at
/// the star's top.
#[cfg(feature = "step")]
#[test]
fn a_chamfer_on_the_star_plates_band_with_its_cones_passes_the_oracle() {
    use pathcraft_import::step::StarPlate;
    let star = StarPlate {
        tips: 5,
        tip_r: 65.0,
        inner_r: 36.0,
        fillet: 5.0,
        height: 18.0,
        chamfer: 4.0,
        pocket_r: 30.0,
        pocket_depth: 15.0,
        pocket_chamfer: 1.0,
    };
    let step = pathcraft_import::step::star_plate_file(&star).into_bytes();
    // Faces: the bottom, then per inner corner its two walls, its cylinder, the two chamfer
    // strips over the walls and the cone round the corner; then the top and the pocket's.
    let band: Vec<usize> = (0..5)
        .flat_map(|k| [4 + 6 * k, 5 + 6 * k, 6 + 6 * k])
        .collect();
    let mut job = crate::zlevel_tests::mesh_job(
        &step,
        [-66.0, -66.0, 0.0],
        [66.0, 66.0, 18.0],
        json!({ "kind": "chamfer", "d": 12, "angle": 90, "tip_d": 2 }),
        json!([{
            "id": "chamfer", "tool": "finisher",
            "kind": { "chamfer": { "width": 4, "side": "outside" } },
            "geometry": { "select": { "faces": band }, "faces_sha256": sha256::hex(&step) },
            "feeds": { "rpm": 18000, "cut": 800, "plunge": 300 }
        }]),
    );
    job["parts"][0]["source"]["format"] = json!("step");
    let checked = crate::zlevel_tests::check(step, job);
    crate::zlevel_tests::assert_passes(checked.judged.report());
}

/// A mushroom in the job frame: a 20 x 20 foot from z 0 to 5 under a 30 x 30 head up to 10,
/// which overhangs it by 5 on every side, centred on (16.5, 16.5).
pub(crate) fn mushroom() -> pathcraft_mesh::Mesh {
    use pathcraft_geom::Vec3;
    let c = 16.5;
    let ring = |r: f64, z: f64| {
        [(-r, -r), (r, -r), (r, r), (-r, r)].map(|(x, y)| Vec3::new(c + x, c + y, z))
    };
    // 0..4 the foot's bottom, 4..8 its top, 8..12 the head's underside, 12..16 its top; each
    // counter-clockwise seen from +Z.
    let mut v = Vec::new();
    v.extend(ring(10.0, 0.0));
    v.extend(ring(10.0, 5.0));
    v.extend(ring(15.0, 5.0));
    v.extend(ring(15.0, 10.0));
    let mut t: Vec<[u32; 3]> = vec![[0, 2, 1], [0, 3, 2], [12, 13, 14], [12, 14, 15]];
    for k in 0..4u32 {
        let n = (k + 1) % 4;
        // The foot's and the head's walls, facing out.
        for lower in [0u32, 8] {
            t.push([lower + k, lower + n, lower + 4 + n]);
            t.push([lower + k, lower + 4 + n, lower + 4 + k]);
        }
        // The head's underside, the ring between the foot's top and the head's edge, facing
        // down.
        t.push([4 + k, 8 + n, 8 + k]);
        t.push([4 + k, 4 + n, 8 + n]);
    }
    pathcraft_mesh::Mesh::new(v, t).unwrap()
}

/// The mushroom on stock 1.5 mm larger than its head, cut out round its silhouette (the head)
/// by a 6 mm end mill with two tabs `height` mm high.
pub(crate) fn mushroom_job(stl: &[u8], height: f64) -> Value {
    mesh_job(
        stl,
        [0.0, 0.0, 0.0],
        [33.0, 33.0, 10.0],
        json!({ "kind": "flat", "d": 6 }),
        json!([{
            "id": "cut-out", "tool": "finisher",
            "kind": { "profile": { "side": "outside",
                                   "tabs": { "count": 2, "width": 10, "height": height } } },
            "feeds": { "rpm": 18000, "cut": 1200, "plunge": 300 },
            "heights": { "step_down": 2.5 }
        }]),
    )
}

/// Tabs on a silhouette that overhangs its foot (M2j.19): the profile runs round the head
/// down to the part's lowest point, and its tabs stand 2 mm above that, under the head. The
/// oracle judges the posted program with the reference's own silhouette tabs: no gouge, the
/// part held by its tabs, and the two tabs excused as intended leftover.
#[test]
fn tabs_under_an_overhanging_silhouette_pass_the_oracle() {
    let stl = pathcraft_mesh::stl::write_binary(&mushroom());
    let checked = crate::zlevel_tests::check(stl.clone(), mushroom_job(&stl, 2.0));
    let report = checked.judged.report();
    crate::zlevel_tests::assert_passes(report);
    assert_eq!(report.count("part_not_held"), 0);
    assert_eq!(
        report.count("ignored_leftover"),
        2,
        "{:#?}",
        report.findings
    );
}

/// The silhouette's bottom (the part's lowest point, no `heights.bottom` given) feeds the tabs'
/// height check: tabs as high as the part leave nothing to cut above them, refused at the
/// height.
#[test]
fn silhouette_tabs_as_high_as_the_part_are_refused_at_their_height() {
    let stl = pathcraft_mesh::stl::write_binary(&mushroom());
    let ctx = ctx_with(&[("dome.stl", stl.clone())]);
    let loaded = crate::load::load_job(
        &ctx,
        &crate::load::JobSource {
            path: None,
            job: Some(mushroom_job(&stl, 10.0)),
            session: false,
        },
    )
    .unwrap();
    let e = crate::pipeline::check_setup(&ctx, &loaded, None)
        .err()
        .expect("tabs as high as the part are refused");
    let at = format!("{:?}", e.location);
    assert!(at.contains("/kind/profile/tabs/height"), "{e:?}");
}
