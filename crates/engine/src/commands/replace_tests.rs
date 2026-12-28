//! `part.replace` (M2n.3): a moved file keeps everything; a revised file keeps the picked faces
//! it still has, under their entries there, and warns of each one it has not; one undo step.

use super::*;
use crate::Registry;
use crate::sha256;
use crate::tests::ctx_with;
use crate::zlevel_tests::mesh_job;
use pathcraft_geom::Vec3;
use serde_json::Value;

const JOB: &str = "w/job.json";

/// A box from the origin to `size` as binary STL: the bottom's two triangles first, then the
/// top's, then the four sides', the whole list turned left by `turn` triangles.
fn box_stl(size: [f64; 3], turn: usize) -> Vec<u8> {
    let c = |i: usize| {
        Vec3::new(
            if i & 1 == 0 { 0.0 } else { size[0] },
            if i & 2 == 0 { 0.0 } else { size[1] },
            if i & 4 == 0 { 0.0 } else { size[2] },
        )
    };
    let mut triangles = vec![
        [0, 2, 3],
        [0, 3, 1],
        [4, 5, 7],
        [4, 7, 6],
        [0, 1, 5],
        [0, 5, 4],
        [2, 6, 7],
        [2, 7, 3],
        [0, 4, 6],
        [0, 6, 2],
        [1, 3, 7],
        [1, 7, 5],
    ];
    triangles.rotate_left(turn);
    pathcraft_mesh::stl::write_binary(&Mesh::new((0..8).map(c).collect(), triangles).unwrap())
}

/// A job whose part `name` (bytes `part`) a waterline cuts on the faces `faces`, placed off
/// the origin, with two nested instances of it.
fn job(name: &str, format: &str, part: &[u8], select: Value) -> Value {
    let hash = sha256::hex(part);
    let mut job = mesh_job(
        part,
        [-4.0, -4.0, 0.0],
        [204.0, 164.0, 41.0],
        json!({ "kind": "ball", "d": 6 }),
        json!([{
            "id": "finish", "tool": "finisher", "kind": { "waterline": {} },
            "geometry": { "part": "block", "select": select, "faces_sha256": hash },
            "feeds": { "rpm": 18000, "cut": 1200, "plunge": 300 },
            "heights": { "step_down": 5 }
        }]),
    );
    job["parts"][0]["source"] = json!({ "path": name, "sha256": hash, "format": format });
    job["parts"][0]["transform"] = json!([[1, 0, 0, 30], [0, 1, 0, 20], [0, 0, 1, 0]]);
    job
}

/// A session with `files` beside the job file, the job open from it.
fn open(job: &Value, files: &[(&str, Vec<u8>)]) -> (Registry, Ctx) {
    let mut all = vec![(JOB, serde_json::to_vec(job).unwrap())];
    all.extend(files.iter().cloned());
    let r = Registry::new();
    let mut ctx = ctx_with(&all);
    r.invoke(&mut ctx, "job.open", json!({ "path": JOB }))
        .unwrap();
    (r, ctx)
}

fn get(r: &Registry, ctx: &mut Ctx) -> Value {
    r.invoke(ctx, "job.get", json!({})).unwrap()["value"]["job"].clone()
}

fn codes(out: &Value, severity: &str) -> Vec<(String, String)> {
    out["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|d| d["severity"] == severity)
        .map(|d| {
            (
                d["code"].as_str().unwrap().to_owned(),
                d["location"]["pointer"]
                    .as_str()
                    .unwrap_or_default()
                    .to_owned(),
            )
        })
        .collect()
}

/// A moved file (the same bytes elsewhere) changes the part's path and nothing else: the
/// operations, the picked faces and their file, the placement stay; one undo step.
#[test]
fn a_moved_file_relinked_keeps_everything() {
    let stl = box_stl([100.0, 60.0, 20.0], 0);
    let j = job("w/gone/block.stl", "stl", &stl, json!({ "faces": [0, 2] }));
    // The file is no longer where the job says; it is in `moved/` beside the job.
    let (r, mut ctx) = open(&j, &[("w/moved/block.stl", stl)]);
    let before = get(&r, &mut ctx);
    let out = r
        .invoke(
            &mut ctx,
            "part.replace",
            json!({ "path": "moved/block.stl" }),
        )
        .unwrap();
    assert_eq!(out["value"]["changed"], json!(["/parts/0/source/path"]));
    assert_eq!(out["value"]["undo"], json!(1));
    assert_eq!(codes(&out, "warning"), vec![]);
    let after = get(&r, &mut ctx);
    let mut expected = before.clone();
    expected["parts"][0]["source"]["path"] = json!("moved/block.stl");
    assert_eq!(after, expected);
    // The job reads its part again.
    r.invoke(&mut ctx, "view.scene", json!({ "session": true }))
        .unwrap();
    r.invoke(&mut ctx, "job.undo", json!({})).unwrap();
    assert_eq!(get(&r, &mut ctx), before);
}

/// A revised file: the bottom is the same face under another triangle index, the top moved
/// up. The bottom stays picked under its new entry, the top is warned of by name and leaves
/// the selection, and the selection counts in the new file.
#[test]
fn a_revised_file_missing_a_picked_face_warns_naming_the_face() {
    let old = box_stl([100.0, 60.0, 20.0], 0);
    // Taller, and its triangles in another order: the bottom's are triangles 10 and 11.
    let new = box_stl([100.0, 60.0, 25.0], 2);
    let j = job("block.stl", "stl", &old, json!({ "faces": [2, 0] }));
    let (r, mut ctx) = open(&j, &[("w/block.stl", old), ("w/block-v2.stl", new.clone())]);
    let before = get(&r, &mut ctx);
    let out = r
        .invoke(
            &mut ctx,
            "part.replace",
            json!({ "part": "block", "path": "block-v2.stl" }),
        )
        .unwrap();
    let face = "/setups/0/operations/0/geometry/select/faces/0";
    assert_eq!(
        codes(&out, "warning"),
        vec![("face_lost".to_owned(), face.to_owned())]
    );
    let warning = out["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["code"] == "face_lost")
        .unwrap()["message"]
        .as_str()
        .unwrap();
    assert!(warning.contains("operation finish"), "{warning}");
    assert!(warning.contains("face 2"), "{warning}");
    assert!(warning.contains("`block`"), "{warning}");
    assert!(
        codes(&out, "info").contains(&("faces_carried".to_owned(), "/parts/0/source".to_owned()))
    );
    let after = get(&r, &mut ctx);
    let mut expected = before.clone();
    expected["parts"][0]["source"]["path"] = json!("block-v2.stl");
    expected["parts"][0]["source"]["sha256"] = json!(sha256::hex(&new));
    let geometry = &mut expected["setups"][0]["operations"][0]["geometry"];
    geometry["select"] = json!({ "faces": [10] });
    geometry["faces_sha256"] = json!(sha256::hex(&new));
    assert_eq!(after, expected);
    assert_eq!(out["value"]["undo"], json!(1));
    // The carried entry names a face of the new file: the scene reads, and one undo step
    // takes all of it back.
    r.invoke(&mut ctx, "view.scene", json!({ "session": true }))
        .unwrap();
    r.invoke(&mut ctx, "job.undo", json!({})).unwrap();
    assert_eq!(get(&r, &mut ctx), before);
}

/// An operation that keeps none of its faces is switched off and selects all, with its
/// warning; nothing is cut from a face nobody picked.
#[test]
fn an_operation_without_a_face_left_is_switched_off() {
    let old = box_stl([100.0, 60.0, 20.0], 0);
    let new = box_stl([100.0, 60.0, 25.0], 0);
    let j = job("block.stl", "stl", &old, json!({ "faces": [2] }));
    let (r, mut ctx) = open(&j, &[("w/block.stl", old), ("w/v2.stl", new)]);
    let out = r
        .invoke(&mut ctx, "part.replace", json!({ "path": "v2.stl" }))
        .unwrap();
    let select = "/setups/0/operations/0/geometry/select";
    assert_eq!(
        codes(&out, "warning"),
        vec![
            ("face_lost".to_owned(), format!("{select}/faces/0")),
            ("selection_lost".to_owned(), select.to_owned()),
        ]
    );
    let op = get(&r, &mut ctx)["setups"][0]["operations"][0].clone();
    assert_eq!(op["enabled"], json!(false));
    assert_eq!(op["geometry"]["select"], json!("all"));
    assert_eq!(op["geometry"].get("faces_sha256"), None);
}

/// A file overwritten in place: the old faces come from the session's kept import when the
/// session read the part before, and without it every picked face is warned of.
#[test]
fn a_file_overwritten_in_place_is_compared_with_the_kept_import() {
    let old = box_stl([100.0, 60.0, 20.0], 0);
    let new = box_stl([100.0, 60.0, 25.0], 2);
    let j = job("block.stl", "stl", &old, json!({ "faces": [0] }));
    let replace = |seen: bool| {
        let (r, mut ctx) = open(&j, &[("w/block.stl", old.clone())]);
        if seen {
            r.invoke(&mut ctx, "view.scene", json!({ "session": true }))
                .unwrap();
        }
        ctx.host.write("w/block.stl", &new).unwrap();
        let out = r
            .invoke(&mut ctx, "part.replace", json!({ "path": "block.stl" }))
            .unwrap();
        (out, get(&r, &mut ctx)["setups"][0]["operations"][0].clone())
    };
    let (out, op) = replace(true);
    assert_eq!(codes(&out, "warning"), vec![]);
    assert_eq!(op["geometry"]["select"], json!({ "faces": [10] }));
    let (out, op) = replace(false);
    assert_eq!(codes(&out, "warning").len(), 2, "{out}");
    assert!(
        out["diagnostics"][1]["message"]
            .as_str()
            .is_some_and(|m| m.contains("not there to compare")),
        "{out}"
    );
    assert_eq!(op["enabled"], json!(false));
}

/// A STEP part's faces and edges are carried by what they are: the box grown along Y keeps
/// the face at y = 0 and loses the one at y = 60.
#[cfg(feature = "step")]
#[test]
fn a_step_parts_faces_are_carried_by_their_triangles() {
    use pathcraft_import::step::box_file;
    let old = box_file([100.0, 60.0, 20.0], false).into_bytes();
    let new = box_file([100.0, 80.0, 20.0], false).into_bytes();
    let all: Vec<u32> = (0..6).collect();
    let j = job("block.step", "step", &old, json!({ "faces": all }));
    let (r, mut ctx) = open(&j, &[("w/block.step", old), ("w/wide.step", new.clone())]);
    let out = r
        .invoke(&mut ctx, "part.replace", json!({ "path": "wide.step" }))
        .unwrap();
    // Only the face in the plane y = 0 has the triangles it had.
    let lost = codes(&out, "warning");
    assert_eq!(lost.len(), 5, "{out}");
    assert!(lost.iter().all(|(c, _)| c == "face_lost"));
    let op = get(&r, &mut ctx)["setups"][0]["operations"][0].clone();
    assert_eq!(
        op["geometry"]["select"]["faces"].as_array().unwrap().len(),
        1
    );
    assert_eq!(op["geometry"]["faces_sha256"], json!(sha256::hex(&new)));
    assert_eq!(op["enabled"], json!(true));
    r.invoke(&mut ctx, "view.scene", json!({ "session": true }))
        .unwrap();
}

/// A drawing is no 3D model: the replacement is refused and nothing changes; so is a file
/// that does not read.
#[test]
fn a_file_of_another_kind_or_a_broken_one_changes_nothing() {
    let stl = box_stl([100.0, 60.0, 20.0], 0);
    let j = job("block.stl", "stl", &stl, json!({ "faces": [0] }));
    let (r, mut ctx) = open(
        &j,
        &[("w/block.stl", stl), ("w/broken.stl", b"solid".to_vec())],
    );
    let before = get(&r, &mut ctx);
    let e = r
        .invoke(&mut ctx, "part.replace", json!({ "path": "plate.dxf" }))
        .unwrap_err();
    assert_eq!(e.code, code::UNSUPPORTED);
    let e = r
        .invoke(&mut ctx, "part.replace", json!({ "path": "broken.stl" }))
        .unwrap_err();
    assert_eq!(e.code, code::IMPORT_FAILED);
    let e = r
        .invoke(&mut ctx, "part.replace", json!({ "path": "nowhere.stl" }))
        .unwrap_err();
    assert_eq!(e.code, code::IO);
    assert_eq!(get(&r, &mut ctx), before);
    assert_eq!(
        r.invoke(&mut ctx, "job.get", json!({})).unwrap()["value"]["undo"],
        json!([])
    );
}
