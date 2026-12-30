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

/// A DXF in mm with a closed LWPOLYLINE per rectangle `[x0, y0, x1, y1]`, in that order.
fn dxf(rects: &[[f64; 4]]) -> Vec<u8> {
    let mut t = String::from(
        "0\nSECTION\n2\nHEADER\n9\n$INSUNITS\n70\n4\n0\nENDSEC\n0\nSECTION\n2\nENTITIES\n",
    );
    for r in rects {
        t += "0\nLWPOLYLINE\n8\n0\n90\n4\n70\n1\n";
        for (x, y) in [(r[0], r[1]), (r[2], r[1]), (r[2], r[3]), (r[0], r[3])] {
            t += &format!("10\n{x}\n20\n{y}\n");
        }
    }
    t += "0\nENDSEC\n0\nEOF\n";
    t.into_bytes()
}

/// Square A, 20 × 20 at the origin, and square B, 50 × 50 at (100, 100).
const A: [f64; 4] = [0.0, 0.0, 20.0, 20.0];
const B: [f64; 4] = [100.0, 100.0, 150.0, 150.0];

/// A job on the drawing `plate.dxf` (`bytes`): a profile `around` on `curves` and a pocket
/// `inside` on `regions`.
fn drawing_job(bytes: &[u8], curves: Value, regions: Value) -> Value {
    crate::commands::job::example_job_with(|v| {
        v["parts"] = json!([{
            "id": "plate",
            "source": { "path": "plate.dxf", "sha256": sha256::hex(bytes), "format": "dxf" },
            "transform": [[1, 0, 0, 0], [0, 1, 0, 0], [0, 0, 1, 21]]
        }]);
        v["setups"][0]["stock"]["shape"]["box"] =
            json!({ "min": [-20, -20, 0], "max": [200, 200, 21] });
        let op = |id: &str, kind: &str, select: Value| {
            json!({
                "id": id, "tool": "flat6", "kind": { kind: {} },
                "geometry": { "part": "plate", "select": select },
                "feeds": { "rpm": 18000, "cut": 1200, "plunge": 300 },
                "heights": { "bottom": -3.0 }
            })
        };
        v["setups"][0]["operations"] = json!([
            op("around", "profile", json!({ "curves": curves })),
            op("inside", "pocket", json!({ "regions": regions })),
        ]);
    })
}

fn ops(r: &Registry, ctx: &mut Ctx) -> Vec<Value> {
    get(r, ctx)["setups"][0]["operations"]
        .as_array()
        .unwrap()
        .clone()
}

/// The same two squares in the other order: an index would now name the other square. Each
/// selection follows its square to its new index, and nothing is warned of or switched off.
#[test]
fn a_reordered_drawing_keeps_each_selection_on_its_own_curve() {
    let old = dxf(&[A, B]);
    let new = dxf(&[B, A]);
    let j = drawing_job(&old, json!([0]), json!([0]));
    let (r, mut ctx) = open(&j, &[("w/plate.dxf", old), ("w/v2.dxf", new)]);
    let out = r
        .invoke(&mut ctx, "part.replace", json!({ "path": "v2.dxf" }))
        .unwrap();
    assert_eq!(codes(&out, "warning"), vec![]);
    let ops = ops(&r, &mut ctx);
    // Square A is curve 1 and region 1 of the new drawing.
    assert_eq!(ops[0]["geometry"]["select"], json!({ "curves": [1] }));
    assert_eq!(ops[1]["geometry"]["select"], json!({ "regions": [1] }));
    assert_eq!(ops[0]["enabled"], json!(true));
    assert_eq!(ops[1]["enabled"], json!(true));
    assert_eq!(out["value"]["undo"], json!(1));
}

/// A drawing without the selected square: the selection is never read by index in the new
/// drawing. The profile on square B and the pocket in region 1 are switched off, select all
/// and are warned of by name, although the new drawing has a curve 0 and a region 0.
#[test]
fn a_curve_or_region_the_new_drawing_lacks_switches_its_operation_off() {
    let old = dxf(&[A, B]);
    // Square A alone, and B replaced by a smaller one elsewhere.
    for new in [dxf(&[A]), dxf(&[[60.0, 60.0, 70.0, 70.0], A])] {
        let j = drawing_job(&old, json!([1]), json!([1]));
        let (r, mut ctx) = open(&j, &[("w/plate.dxf", old.clone()), ("w/v2.dxf", new)]);
        let out = r
            .invoke(&mut ctx, "part.replace", json!({ "path": "v2.dxf" }))
            .unwrap();
        let at = |o: usize, rest: &str| format!("/setups/0/operations/{o}/geometry/select{rest}");
        assert_eq!(
            codes(&out, "warning"),
            vec![
                ("curve_lost".to_owned(), at(0, "/curves/0")),
                ("selection_lost".to_owned(), at(0, "")),
                ("curve_lost".to_owned(), at(1, "/regions/0")),
                ("selection_lost".to_owned(), at(1, "")),
            ]
        );
        let said = out["diagnostics"].to_string();
        assert!(said.contains("operation around loses curve 1"), "{said}");
        assert!(said.contains("operation inside loses region 1"), "{said}");
        for op in ops(&r, &mut ctx) {
            assert_eq!(op["enabled"], json!(false), "{op}");
            assert_eq!(op["geometry"]["select"], json!("all"), "{op}");
        }
    }
}

/// A selection of two curves keeps the one the new drawing has and loses the other; the
/// operation stays on. A drawing changed only elsewhere leaves a selection as it is.
#[test]
fn a_drawing_selection_keeps_what_the_new_drawing_has() {
    let old = dxf(&[A, B]);
    let extra = [60.0, 0.0, 70.0, 10.0];
    let j = drawing_job(&old, json!([0, 1]), json!([0]));
    let (r, mut ctx) = open(
        &j,
        &[
            ("w/plate.dxf", old),
            ("w/more.dxf", dxf(&[A, B, extra])),
            ("w/less.dxf", dxf(&[extra, B])),
        ],
    );
    // One square more: both selections are what they were.
    let out = r
        .invoke(&mut ctx, "part.replace", json!({ "path": "more.dxf" }))
        .unwrap();
    assert_eq!(codes(&out, "warning"), vec![]);
    assert_eq!(
        out["value"]["changed"],
        json!(["/parts/0/source/path", "/parts/0/source/sha256"])
    );
    // Square A gone: the profile keeps B under its index, the pocket in A is switched off.
    let out = r
        .invoke(&mut ctx, "part.replace", json!({ "path": "less.dxf" }))
        .unwrap();
    let lost: Vec<String> = codes(&out, "warning").into_iter().map(|c| c.0).collect();
    assert_eq!(lost, ["curve_lost", "curve_lost", "selection_lost"]);
    let ops = ops(&r, &mut ctx);
    assert_eq!(ops[0]["geometry"]["select"], json!({ "curves": [1] }));
    assert_eq!(ops[0]["enabled"], json!(true));
    assert_eq!(ops[1]["enabled"], json!(false));
}

/// A STEP part's picked edges are carried by their vertex chains: of the box's twelve, those
/// the wider box still has stay under their indices there, the others are warned of, and the
/// selection counts in the new file.
#[cfg(feature = "step")]
#[test]
fn a_step_parts_edges_are_carried_by_their_vertices() {
    use pathcraft_import::step::box_file;
    let old = box_file([100.0, 60.0, 20.0], false).into_bytes();
    let new = box_file([100.0, 80.0, 20.0], false).into_bytes();
    let all: Vec<u32> = (0..12).collect();
    let mut j = job("block.step", "step", &old, json!({ "edges": all }));
    j["tools"][1]["tool"]["cutter"] =
        json!({ "kind": "chamfer", "d": 30, "angle": 90, "tip_d": 1 });
    j["setups"][0]["operations"][0]["kind"] =
        json!({ "chamfer": { "width": 1.0, "side": "outside" } });
    j["setups"][0]["operations"][0]["heights"] = json!({});
    let (r, mut ctx) = open(&j, &[("w/block.step", old), ("w/wide.step", new.clone())]);
    let out = r
        .invoke(&mut ctx, "part.replace", json!({ "path": "wide.step" }))
        .unwrap();
    let lost = codes(&out, "warning");
    assert!(
        lost.iter()
            .all(|(c, at)| c == "face_lost" && at.contains("/select/edges/"))
    );
    let op = get(&r, &mut ctx)["setups"][0]["operations"][0].clone();
    let kept = op["geometry"]["select"]["edges"].as_array().unwrap().len();
    // The four edges of the face at y = 0 are what they were.
    assert_eq!(kept, 4, "{out}");
    assert_eq!(lost.len(), 8);
    assert_eq!(op["geometry"]["faces_sha256"], json!(sha256::hex(&new)));
}

/// Two parts: only the selections on the replaced part are touched.
#[test]
fn the_other_parts_selections_stay() {
    let block = box_stl([100.0, 60.0, 20.0], 0);
    let taller = box_stl([100.0, 60.0, 25.0], 0);
    let mut j = job("block.stl", "stl", &block, json!({ "faces": [2] }));
    let mut lid = j["parts"][0].clone();
    lid["id"] = json!("lid");
    lid["source"]["path"] = json!("lid.stl");
    j["parts"].as_array_mut().unwrap().push(lid);
    let mut second = j["setups"][0]["operations"][0].clone();
    second["id"] = json!("finish-lid");
    second["geometry"]["part"] = json!("lid");
    j["setups"][0]["operations"]
        .as_array_mut()
        .unwrap()
        .push(second.clone());
    let (r, mut ctx) = open(
        &j,
        &[
            ("w/block.stl", block.clone()),
            ("w/lid.stl", block),
            ("w/v2.stl", taller),
        ],
    );
    r.invoke(
        &mut ctx,
        "part.replace",
        json!({ "part": "block", "path": "v2.stl" }),
    )
    .unwrap();
    let ops = get(&r, &mut ctx)["setups"][0]["operations"].clone();
    assert_eq!(ops[0]["enabled"], json!(false));
    assert_eq!(ops[1]["geometry"], second["geometry"]);
    assert_eq!(ops[1]["enabled"], json!(true));
    // Without `part`, a job of two parts asks which.
    let e = r
        .invoke(&mut ctx, "part.replace", json!({ "path": "v2.stl" }))
        .unwrap_err();
    assert_eq!(e.code, code::INVALID_PARAMS);
}

/// `units_in_file` given: the same bytes read in other units are another shape, so nothing is
/// carried by its triangles, and the part records the units.
#[test]
fn other_units_are_another_shape() {
    let stl = box_stl([4.0, 2.0, 1.0], 0);
    let j = job("block.stl", "stl", &stl, json!({ "faces": [0] }));
    let (r, mut ctx) = open(&j, &[("w/block.stl", stl)]);
    let out = r
        .invoke(
            &mut ctx,
            "part.replace",
            json!({ "path": "block.stl", "units_in_file": "inch" }),
        )
        .unwrap();
    let lost: Vec<String> = codes(&out, "warning").into_iter().map(|c| c.0).collect();
    assert_eq!(lost, ["face_lost", "selection_lost"]);
    let j = get(&r, &mut ctx);
    assert_eq!(j["parts"][0]["units_in_file"], json!("inch"));
    assert_eq!(j["setups"][0]["operations"][0]["enabled"], json!(false));
}

/// D171: a pocket, a chamfer and a thread on a 3D part read only picked faces, so `all` is no
/// selection for them. Each one that loses every face is switched off and keeps the entries it
/// had (they count in the old file); the job is valid so, with a `selection_stale` warning per
/// operation wherever it is validated or opened; switching one on is refused until its faces
/// are chosen again in the new file.
#[test]
fn a_pocket_chamfer_or_thread_without_a_face_left_stays_off_with_its_old_faces() {
    let old = box_stl([100.0, 60.0, 20.0], 0);
    let new = box_stl([100.0, 60.0, 25.0], 0);
    let old_hash = sha256::hex(&old);
    let mut j = job("block.stl", "stl", &old, json!({ "faces": [2] }));
    let mut chamfer_tool = j["tools"][0].clone();
    chamfer_tool["id"] = json!("cham");
    chamfer_tool["tool"]["number"] = json!(3);
    chamfer_tool["tool"]["cutter"] = json!({ "kind": "chamfer", "d": 12, "angle": 90, "tip_d": 2 });
    let mut thread_tool = crate::commands::job::thread_tool_example();
    thread_tool["tool"]["number"] = json!(4);
    let tools = j["tools"].as_array_mut().unwrap();
    tools.push(chamfer_tool);
    tools.push(thread_tool);
    let op = |id: &str, tool: &str, kind: Value| {
        json!({
            "id": id, "tool": tool, "kind": kind,
            "geometry": { "part": "block", "select": { "faces": [2] }, "faces_sha256": old_hash },
            "feeds": { "rpm": 18000, "cut": 600, "plunge": 300 }
        })
    };
    j["setups"][0]["operations"] = json!([
        op("pocket", "flat6", json!({ "pocket": {} })),
        op(
            "chamfer",
            "cham",
            json!({ "chamfer": { "width": 1, "side": "inside" } })
        ),
        op(
            "thread",
            "thread-m6",
            json!({ "thread": { "major_d": 6, "pitch": 1 } })
        ),
    ]);
    let (r, mut ctx) = open(&j, &[("w/block.stl", old), ("w/v2.stl", new.clone())]);
    let before = ops(&r, &mut ctx);
    let out = r
        .invoke(&mut ctx, "part.replace", json!({ "path": "v2.stl" }))
        .unwrap();
    let lost: Vec<String> = codes(&out, "warning").into_iter().map(|c| c.0).collect();
    assert_eq!(lost, ["face_lost", "selection_lost"].repeat(3));
    let after = ops(&r, &mut ctx);
    for (was, now) in before.iter().zip(&after) {
        // Switched off, and otherwise what it was: its faces and the file they count in.
        let mut expected = was.clone();
        expected["enabled"] = json!(false);
        assert_eq!(now, &expected);
    }
    // The job is valid so, and says which operations wait for their faces.
    let v = r
        .invoke(&mut ctx, "job.validate", json!({ "session": true }))
        .unwrap();
    let stale = codes(&v, "warning");
    assert_eq!(stale.len(), 3, "{v}");
    for (o, (code, at)) in stale.iter().enumerate() {
        assert_eq!(code, "selection_stale");
        assert_eq!(at, &format!("/setups/0/operations/{o}/geometry/select"));
    }
    for id in ["pocket", "chamfer", "thread"] {
        assert!(
            v["diagnostics"]
                .to_string()
                .contains(&format!("operation {id} "))
        );
        // Switching it on with the old faces is refused, and changes nothing.
        let e = r
            .invoke(
                &mut ctx,
                "op.update",
                json!({ "id": id, "changes": { "enabled": true } }),
            )
            .unwrap_err();
        assert_eq!(e.code, code::INVALID_JOB, "{id}");
        assert_eq!(e.diagnostics[0].code, "selection_stale", "{id}");
        // With its faces chosen again in the new file, it switches on.
        let again = json!({ "id": id, "changes": {
            "enabled": true,
            "geometry": { "select": { "faces": [0] }, "faces_sha256": sha256::hex(&new) }
        } });
        r.invoke(&mut ctx, "op.update", again).unwrap();
    }
    assert_eq!(ops(&r, &mut ctx), {
        let mut all = before;
        for op in &mut all {
            op["geometry"]["select"] = json!({ "faces": [0] });
            op["geometry"]["faces_sha256"] = json!(sha256::hex(&new));
        }
        all
    });
    let v = r
        .invoke(&mut ctx, "job.validate", json!({ "session": true }))
        .unwrap();
    assert_eq!(codes(&v, "warning"), vec![]);
}

/// A job file with a switched-off operation on stale faces opens, with its warning; the same
/// operation in the program is refused as before.
#[test]
fn a_stale_selection_opens_only_on_a_switched_off_operation() {
    let old = box_stl([100.0, 60.0, 20.0], 0);
    let new = box_stl([100.0, 60.0, 25.0], 0);
    let mut j = job("block.stl", "stl", &new, json!({ "faces": [2] }));
    j["setups"][0]["operations"][0]["geometry"]["faces_sha256"] = json!(sha256::hex(&old));
    let r = Registry::new();
    let mut ctx = ctx_with(&[("w/block.stl", new)]);
    let e = r
        .invoke(&mut ctx, "job.open", json!({ "job": j }))
        .unwrap_err();
    assert_eq!(e.diagnostics[0].code, "selection_stale");
    j["setups"][0]["operations"][0]["enabled"] = json!(false);
    let v = r.invoke(&mut ctx, "job.open", json!({ "job": j })).unwrap();
    assert_eq!(codes(&v, "warning").len(), 1, "{v}");
    assert!(
        v["diagnostics"][0]["message"]
            .as_str()
            .is_some_and(|m| m.contains("operation finish")),
        "{v}"
    );
}
