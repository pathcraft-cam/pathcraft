//! Face selections of a 3D part (`geometry.select` `faces`, M2h.11; architecture §3 "Face
//! selections"): a face is its index in the part's file, and `geometry.faces_sha256` names that
//! file. The job takes the selection only for an operation that reads faces
//! (`OpKind::reads_faces`: the waterline, the raster, M2m.5, profile, pocket and chamfer on a
//! 3D part, M2j, and the thread, D139); every other kind refuses it as `unsupported`, naming itself. A selection
//! that counts in another file than the part's is `selection_stale`, never
//! counted in the new file.

use pathcraft_job::*;
use serde_json::Value;
use serde_json::json;
use std::collections::BTreeMap;

const MACHINE: &str = include_str!("../../../machines/generic-grbl-300x300.json");

fn machines() -> BTreeMap<String, Machine> {
    let m = Machine::from_json(MACHINE).unwrap();
    BTreeMap::from([(m.id.clone(), m)])
}

fn sha(digit: char) -> String {
    digit.to_string().repeat(64)
}

/// A STEP part (its file's sha256 all `a`) machined by one operation of `kind` with `geometry`.
fn job(kind: Value, geometry: Value) -> Value {
    json!({
        "schema": "pathcraft.job/1",
        "meta": { "name": "block" },
        "machine": { "ref": { "id": "generic-grbl-300x300" } },
        "tools": [
            { "id": "ball", "tool": {
                "number": 1, "name": "ball", "cutter": { "kind": "ball", "d": 6 },
                "flute_length": 20, "shank_d": 6, "stickout": 30, "gauge_length": 70,
                "flutes": 2, "center_cutting": true } }
        ],
        "parts": [
            { "id": "block", "source": { "path": "block.step", "sha256": sha('a'), "format": "step" } }
        ],
        "setups": [{
            "id": "top",
            "stock": {
                "shape": { "box": { "min": [0, 0, 0], "max": [100, 60, 21] } },
                "material": "aluminium"
            },
            "wcs": { "register": "G54", "origin": { "stock_corner": { "x": "min", "y": "min", "z": "top" } } },
            "operations": [{
                "id": "op",
                "tool": "ball",
                "kind": kind,
                "geometry": geometry,
                "feeds": { "rpm": 18000, "cut": 600, "plunge": 150 },
                "heights": {}
            }]
        }]
    })
}

fn waterline(geometry: Value) -> Value {
    job(json!({ "waterline": {} }), geometry)
}

fn errors(v: &Value) -> Vec<(&'static str, String)> {
    Job::from_json(&v.to_string(), &machines())
        .err()
        .unwrap_or_default()
        .iter()
        .map(|e| (e.code, e.location.to_string()))
        .collect()
}

const GEO: &str = "/setups/0/operations/0/geometry";

fn one(code: &'static str, at: &str) -> Vec<(&'static str, String)> {
    vec![(code, format!("{GEO}{at}"))]
}

/// The waterline takes faces with the file they count in, and the job writes both back as it
/// read them: the indices in their order, the check value beside them.
#[test]
fn a_waterline_takes_faces_and_the_job_round_trips_them() {
    let v = waterline(json!({ "select": { "faces": [4, 0, 7] }, "faces_sha256": sha('a') }));
    let j = Job::from_json(&v.to_string(), &machines()).unwrap();
    let g = &j.setups[0].operations[0].geometry;
    assert_eq!(g.select, Selection::Faces(vec![4, 0, 7]));
    assert_eq!(g.faces_sha256.as_deref(), Some(sha('a').as_str()));
    let written: Value = serde_json::from_str(&j.to_json()).unwrap();
    assert_eq!(
        written["setups"][0]["operations"][0]["geometry"],
        json!({ "select": { "faces": [4, 0, 7] }, "faces_sha256": sha('a') })
    );
    let again = Job::from_json(&j.to_json(), &machines()).unwrap();
    assert_eq!(again, j);
    assert_eq!(again.to_json(), j.to_json());
}

/// D171: an operation that is switched off may keep faces chosen in another file (*Replace
/// file…* leaves a pocket, chamfer or thread so); `stale_selection` says so, and in the
/// program the same selection is refused. The other face rules hold switched off too.
#[test]
fn a_switched_off_operation_may_keep_stale_faces() {
    let stale = one("selection_stale", "/select/faces");
    let mut v = waterline(json!({ "select": { "faces": [0] }, "faces_sha256": sha('b') }));
    assert_eq!(errors(&v), stale);
    v["setups"][0]["operations"][0]["enabled"] = json!(false);
    let j = Job::from_json(&v.to_string(), &machines()).unwrap();
    let op = &j.setups[0].operations[0];
    assert!(pathcraft_job::stale_selection(op, &j.parts[0]));
    // Not stale: in the part's file, or in the program.
    let mut fresh = v.clone();
    fresh["setups"][0]["operations"][0]["geometry"]["faces_sha256"] = json!(sha('a'));
    let f = Job::from_json(&fresh.to_string(), &machines()).unwrap();
    assert!(!pathcraft_job::stale_selection(
        &f.setups[0].operations[0],
        &f.parts[0]
    ));
    // Switched off, an empty selection and a missing check value are still refused.
    let mut empty = v.clone();
    empty["setups"][0]["operations"][0]["geometry"]["select"] = json!({ "faces": [] });
    assert_eq!(errors(&empty), one("invalid_value", "/select/faces"));
    let mut bare = v;
    bare["setups"][0]["operations"][0]["geometry"]
        .as_object_mut()
        .unwrap()
        .remove("faces_sha256");
    assert_eq!(errors(&bare), one("invalid_value", "/faces_sha256"));
}

/// The raster takes faces as the waterline does (M2m.5), and the job writes them back as it read
/// them; a stale selection is refused at the selection.
#[test]
fn a_raster_takes_faces_and_the_job_round_trips_them() {
    let geometry = json!({ "select": { "faces": [4, 0, 7] }, "faces_sha256": sha('a') });
    let v = job(json!({ "dropcutter": { "stepover": 1 } }), geometry.clone());
    let j = Job::from_json(&v.to_string(), &machines()).unwrap();
    let g = &j.setups[0].operations[0].geometry;
    assert_eq!(g.select, Selection::Faces(vec![4, 0, 7]));
    let written: Value = serde_json::from_str(&j.to_json()).unwrap();
    assert_eq!(written["setups"][0]["operations"][0]["geometry"], geometry);
    assert_eq!(Job::from_json(&j.to_json(), &machines()).unwrap(), j);
    let stale = job(
        json!({ "dropcutter": { "stepover": 1 } }),
        json!({ "select": { "faces": [0] }, "faces_sha256": sha('b') }),
    );
    assert_eq!(errors(&stale), one("selection_stale", "/select/faces"));
}

/// Without a face selection nothing of it is written: a job from before the field reads and
/// writes as it did.
#[test]
fn the_check_value_is_not_written_without_faces() {
    let j = Job::from_json(&waterline(json!({})).to_string(), &machines()).unwrap();
    assert_eq!(j.setups[0].operations[0].geometry.faces_sha256, None);
    assert!(!j.to_json().contains("faces_sha256"));
}

/// The part's file changed (another sha256 than the selection's): the faces are refused at the
/// selection, whichever of the two hashes moved. The indices are never read in the new file.
#[test]
fn faces_of_another_file_are_stale() {
    let stale = one("selection_stale", "/select/faces");
    // The selection was made in the file `b`; the part reads `a`.
    let v = waterline(json!({ "select": { "faces": [0] }, "faces_sha256": sha('b') }));
    assert_eq!(errors(&v), stale);
    // The part's file was exchanged (its hash updated), the selection kept.
    let mut v = waterline(json!({ "select": { "faces": [0] }, "faces_sha256": sha('a') }));
    assert_eq!(errors(&v), vec![]);
    v["parts"][0]["source"]["sha256"] = json!(sha('c'));
    assert_eq!(errors(&v), stale);
    // The message names the part and both files.
    let e = Job::from_json(&v.to_string(), &machines()).unwrap_err();
    let m = &e[0].message;
    assert!(
        m.contains("`block`") && m.contains(&sha('a')) && m.contains(&sha('c')),
        "{m}"
    );
}

/// The check value is required with faces, is a sha256, and belongs to nothing else.
#[test]
fn the_check_value_is_required_and_well_formed() {
    let at = one("invalid_value", "/faces_sha256");
    assert_eq!(
        errors(&waterline(json!({ "select": { "faces": [0] } }))),
        at
    );
    for bad in ["", "abc", &sha('A'), &sha('g'), &format!("{}0", sha('a'))] {
        let v = waterline(json!({ "select": { "faces": [0] }, "faces_sha256": bad }));
        assert_eq!(errors(&v), at, "{bad}");
    }
    // Beside `all` it says nothing.
    assert_eq!(errors(&waterline(json!({ "faces_sha256": sha('a') }))), at);
    assert_eq!(
        errors(&job(
            json!({ "zlevel": {} }),
            json!({ "faces_sha256": sha('a') })
        )),
        at
    );
}

/// A selection names at least one face and none twice.
#[test]
fn the_faces_are_some_and_distinct() {
    let at = one("invalid_value", "/select/faces");
    let faces = |f: Value| waterline(json!({ "select": { "faces": f }, "faces_sha256": sha('a') }));
    assert_eq!(errors(&faces(json!([]))), at);
    assert_eq!(errors(&faces(json!([3, 1, 3]))), at);
    let e = Job::from_json(&faces(json!([3, 1, 3])).to_string(), &machines()).unwrap_err();
    assert!(e[0].message.contains("face 3 is named twice"), "{}", e[0]);
    // An index is a u32: anything else does not parse (never clamped).
    for bad in [
        json!([-1]),
        json!([1.5]),
        json!([4294967296u64]),
        json!(["0"]),
    ] {
        assert_eq!(errors(&faces(bad.clone()))[0].0, "parse", "{bad}");
    }
    // Any order is kept.
    assert_eq!(errors(&faces(json!([9, 2, 5]))), vec![]);
}

/// More faces than any import reads are refused before they are sorted.
#[test]
fn too_many_faces_are_refused() {
    let many: Vec<u32> = (0..=MAX_SELECTED_FACES as u32).collect();
    let v = waterline(json!({ "select": { "faces": many }, "faces_sha256": sha('a') }));
    assert_eq!(errors(&v), one("too_large", "/select/faces"));
}

/// Of the 3D operations the waterline and the raster read faces. Z-level refuses them as
/// `unsupported`, naming itself, with or without the check value; the waterline refuses what a
/// 3D part does not have.
#[test]
fn every_other_operation_refuses_faces() {
    let select = one("unsupported", "/select");
    for (kind, name) in [(json!({ "zlevel": {} }), "zlevel")] {
        for geometry in [
            json!({ "select": { "faces": [0] }, "faces_sha256": sha('a') }),
            json!({ "select": { "faces": [0] } }),
        ] {
            let v = job(kind.clone(), geometry);
            let e = Job::from_json(&v.to_string(), &machines()).unwrap_err();
            assert_eq!(e.len(), 1, "{e:?}");
            assert_eq!(e[0].code, "unsupported");
            assert_eq!(e[0].location.to_string(), format!("{GEO}/select"));
            assert!(e[0].message.contains(name), "{}", e[0].message);
        }
    }
    for (kind, name) in [
        (json!({ "waterline": {} }), "waterline"),
        (json!({ "dropcutter": { "stepover": 1 } }), "dropcutter"),
    ] {
        for other in [
            json!({ "edges": [0] }),
            json!({ "curves": [0] }),
            json!({ "regions": [0] }),
        ] {
            let v = job(kind.clone(), json!({ "select": other }));
            assert_eq!(errors(&v), select, "{other}");
            let e = Job::from_json(&v.to_string(), &machines()).unwrap_err();
            assert!(e[0].message.contains(name), "{}", e[0].message);
        }
    }
}

/// The kinds that read faces are the waterline, the raster (M2m.5), the 2.5D operations that
/// take their contours from picked faces (M2j): profile, pocket and chamfer, and the thread
/// (D139). A kind added to the format is decided here.
#[test]
fn the_kinds_that_read_faces() {
    for (kind, reads) in [
        (json!({ "waterline": {} }), true),
        (json!({ "profile": {} }), true),
        (json!({ "pocket": {} }), true),
        (json!({ "chamfer": { "width": 1 } }), true),
        (json!({ "thread": { "major_d": 6, "pitch": 1 } }), true),
        (json!({ "zlevel": {} }), false),
        (json!({ "dropcutter": { "stepover": 1 } }), true),
        (json!({ "facing": {} }), false),
        (json!({ "drill": {} }), false),
        (json!({ "adaptive": {} }), false),
    ] {
        let k: OpKind = serde_json::from_value(kind.clone()).unwrap();
        assert_eq!(k.reads_faces(), reads, "{kind}");
    }
}

/// A STEP part machined by a 2.5D operation of `kind` with `geometry` and `heights`, with an
/// end mill and a chamfer mill.
fn planar_job(kind: Value, tool: &str, geometry: Value, heights: Value) -> Value {
    let mut v = job(kind, geometry);
    v["tools"] = json!([
        { "id": "flat", "tool": {
            "number": 1, "name": "flat", "cutter": { "kind": "flat", "d": 6 },
            "flute_length": 20, "shank_d": 6, "stickout": 30, "gauge_length": 70,
            "flutes": 2, "center_cutting": true } },
        { "id": "chamfer", "tool": {
            "number": 2, "name": "chamfer",
            "cutter": { "kind": "chamfer", "d": 12, "angle": 90, "tip_d": 2 },
            "flute_length": 10, "shank_d": 12, "stickout": 30, "gauge_length": 70,
            "flutes": 2, "center_cutting": false } }
    ]);
    v["setups"][0]["operations"][0]["tool"] = json!(tool);
    v["setups"][0]["operations"][0]["heights"] = heights;
    v
}

fn picked() -> Value {
    json!({ "select": { "faces": [3, 1] }, "faces_sha256": sha('a') })
}

/// Profile, pocket and chamfer take picked faces of a 3D part (M2j.1): no drawing, and no
/// `heights.bottom`, since the faces give the depth. The job writes the selection back as it
/// read it.
#[test]
fn profile_pocket_and_chamfer_take_faces_of_a_3d_part() {
    for (kind, tool) in [
        (json!({ "profile": { "side": "outside" } }), "flat"),
        (json!({ "pocket": {} }), "flat"),
        (json!({ "chamfer": { "width": 1 } }), "chamfer"),
    ] {
        let v = planar_job(kind.clone(), tool, picked(), json!({}));
        assert_eq!(errors(&v), vec![], "{kind}");
        let j = Job::from_json(&v.to_string(), &machines()).unwrap();
        assert_eq!(
            j.setups[0].operations[0].geometry.select,
            Selection::Faces(vec![3, 1])
        );
        assert_eq!(Job::from_json(&j.to_json(), &machines()).unwrap(), j);
        // A bottom of its own is still taken (what it means beside the faces is the
        // strategy's).
        let v = planar_job(kind.clone(), tool, picked(), json!({ "bottom": -5 }));
        assert_eq!(errors(&v), vec![], "{kind}");
    }
}

/// The face checks apply to them as to the waterline: the check value, stale files, duplicates.
#[test]
fn their_faces_are_checked_as_the_waterlines() {
    let pocket = |geometry: Value| planar_job(json!({ "pocket": {} }), "flat", geometry, json!({}));
    assert_eq!(
        errors(&pocket(json!({ "select": { "faces": [0] } }))),
        one("invalid_value", "/faces_sha256")
    );
    assert_eq!(
        errors(&pocket(
            json!({ "select": { "faces": [0] }, "faces_sha256": sha('b') })
        )),
        one("selection_stale", "/select/faces")
    );
    assert_eq!(
        errors(&pocket(
            json!({ "select": { "faces": [2, 2] }, "faces_sha256": sha('a') })
        )),
        one("invalid_value", "/select/faces")
    );
}

/// On a 3D part they read faces only, and a profile also the whole part, its silhouette (M2j.5):
/// otherwise the whole part, curves and regions stay refused at the part, the message naming
/// the operation and the way to faces. A drawing's operation still needs its bottom.
#[test]
fn without_faces_a_3d_part_is_still_refused() {
    for (kind, tool, name) in [
        (json!({ "profile": {} }), "flat", "profile"),
        (json!({ "pocket": {} }), "flat", "pocket"),
        (json!({ "chamfer": { "width": 1 } }), "chamfer", "chamfer"),
    ] {
        for geometry in [json!({}), json!({ "select": { "regions": [0] } })] {
            if name == "profile" && geometry == json!({}) {
                continue;
            }
            let v = planar_job(kind.clone(), tool, geometry, json!({ "bottom": -5 }));
            let e = Job::from_json(&v.to_string(), &machines()).unwrap_err();
            assert_eq!(e.len(), 1, "{e:?}");
            assert_eq!(e[0].code, "unsupported");
            assert_eq!(e[0].location.to_string(), format!("{GEO}/part"));
            assert!(
                e[0].message.contains(name) && e[0].message.contains("`faces`"),
                "{}",
                e[0].message
            );
        }
    }
    // Drilling reads no faces: its message does not offer them.
    let v = planar_job(
        json!({ "drill": {} }),
        "flat",
        picked(),
        json!({ "bottom": -5 }),
    );
    let e = Job::from_json(&v.to_string(), &machines()).unwrap_err();
    assert!(
        e.iter().any(|e| e.code == "unsupported"
            && e.location.to_string() == format!("{GEO}/part")
            && !e.message.contains("`faces`")),
        "{e:?}"
    );
}

/// A profile takes the whole of a 3D part (`select: all`), its silhouette (M2j.5, D134), with
/// or without a bottom of its own: the part gives one.
#[test]
fn a_profile_takes_a_3d_parts_silhouette() {
    for heights in [json!({}), json!({ "bottom": -5 })] {
        let v = planar_job(
            json!({ "profile": { "side": "outside" } }),
            "flat",
            json!({}),
            heights.clone(),
        );
        assert_eq!(errors(&v), vec![], "{heights}");
    }
    // Curves of a 3D part name what a profile takes.
    let v = planar_job(
        json!({ "profile": {} }),
        "flat",
        json!({ "select": { "curves": [0] } }),
        json!({}),
    );
    let e = Job::from_json(&v.to_string(), &machines()).unwrap_err();
    assert!(
        e.iter()
            .any(|e| e.code == "unsupported" && e.message.contains("silhouette (`all`)")),
        "{e:?}"
    );
}

/// Faces of a drawing are refused as before: a drawing has curves and regions.
#[test]
fn faces_of_a_drawing_are_refused() {
    let mut v = planar_job(json!({ "pocket": {} }), "flat", picked(), json!({}));
    v["parts"][0]["source"] = json!({ "path": "plate.dxf", "sha256": sha('a'), "format": "dxf" });
    assert_eq!(errors(&v), one("unsupported", "/select"));
}

/// A selection by index over several instances of the part stays refused (nesting): which
/// instance's face is meant is not defined.
#[test]
fn faces_of_a_part_with_several_instances_are_refused() {
    let mut v = waterline(json!({ "select": { "faces": [0] }, "faces_sha256": sha('a') }));
    v["setups"][0]["nesting"] = json!({ "instances": [
        { "id": "block-1", "part": "block", "placement": { "offset": [0, 0, 0] } },
        { "id": "block-2", "part": "block", "placement": { "offset": [50, 0, 0] } }
    ] });
    let e = errors(&v);
    assert!(
        e.contains(&("unsupported", format!("{GEO}/select"))),
        "{e:?}"
    );
}

/// A face selection of the test part, with its file.
const FACES: &str = "faces";

/// An M6 × 1 thread on the STEP part with `geometry` (`json!(FACES)`: faces 3 and 4 of its
/// file), with no heights: on faces they default to the faces' extent (D139).
fn thread(geometry: Value) -> Value {
    let geometry = if geometry == json!(FACES) {
        json!({ "select": { "faces": [3, 4] }, "faces_sha256": sha('a') })
    } else {
        geometry
    };
    let mut v = job(json!({ "thread": { "major_d": 6, "pitch": 1 } }), geometry);
    v["tools"][0]["tool"]["cutter"] = json!({
        "kind": "thread_mill", "d": 3.2, "form_angle": 60, "crest_flat": 0.125,
        "teeth": 1, "neck_d": 2, "neck_len": 12
    });
    v["tools"][0]["tool"]["flute_length"] = json!(2);
    v["tools"][0]["tool"]["center_cutting"] = json!(false);
    v
}

/// D139: a thread takes faces of a 3D part with the file they count in, and needs no
/// `heights.bottom` then (the faces' extent gives it, checked with the part); the job writes
/// the selection back as it read it.
#[test]
fn a_thread_takes_faces_of_a_3d_part() {
    let v = thread(json!(FACES));
    assert_eq!(errors(&v), vec![]);
    let j = Job::from_json(&v.to_string(), &machines()).unwrap();
    let again = Job::from_json(&j.to_json(), &machines()).unwrap();
    assert_eq!(again, j);
    assert_eq!(
        j.setups[0].operations[0].geometry.select,
        Selection::Faces(vec![3, 4])
    );
    // The selection's rules are the waterline's: the file, at least one face, none twice,
    // the file current.
    let faces =
        |f: Value, sha: Value| thread(json!({ "select": { "faces": f }, "faces_sha256": sha }));
    assert_eq!(
        errors(&thread(json!({ "select": { "faces": [3] } }))),
        one("invalid_value", "/faces_sha256")
    );
    assert_eq!(
        errors(&faces(json!([]), json!(sha('a')))),
        one("invalid_value", "/select/faces")
    );
    assert_eq!(
        errors(&faces(json!([3, 3]), json!(sha('a')))),
        one("invalid_value", "/select/faces")
    );
    assert_eq!(
        errors(&faces(json!([3]), json!(sha('b')))),
        one("selection_stale", "/select/faces")
    );
}

/// A thread's faces are a 3D part's: on a drawing they are refused at the part, which names
/// the selections a drawing has. A thread on a 3D part without faces stays refused: a 3D part
/// has no curves to read.
#[test]
fn a_threads_faces_are_a_3d_parts() {
    let mut v = thread(json!(FACES));
    v["parts"][0]["source"]["format"] = json!("dxf");
    v["parts"][0]["source"]["path"] = json!("plate.dxf");
    let e = Job::from_json(&v.to_string(), &machines()).unwrap_err();
    assert_eq!(e.len(), 1, "{e:?}");
    assert_eq!(
        (e[0].code, e[0].location.to_string()),
        ("unsupported", format!("{GEO}/part"))
    );
    assert!(e[0].message.contains("`curves`"), "{}", e[0].message);
    let mut v = thread(json!({}));
    v["setups"][0]["operations"][0]["heights"] = json!({ "bottom": -5 });
    assert_eq!(errors(&v), one("unsupported", "/part"));
}

/// A chamfer on the STEP part with `geometry`, with a chamfer mill (D137, M2j.14).
fn chamfer(geometry: Value) -> Value {
    let mut v = job(json!({ "chamfer": { "width": 1 } }), geometry);
    v["tools"][0]["tool"]["cutter"] =
        json!({ "kind": "chamfer", "d": 12, "angle": 90, "tip_d": 2 });
    v["tools"][0]["tool"]["center_cutting"] = json!(false);
    v
}

fn edges(e: Value, sha: Value) -> Value {
    chamfer(json!({ "select": { "edges": e }, "faces_sha256": sha }))
}

/// The kinds that read edges are the chamfer alone (D137); a kind added to the format is
/// decided here.
#[test]
fn only_the_chamfer_reads_edges() {
    for (kind, reads) in [
        (json!({ "chamfer": { "width": 1 } }), true),
        (json!({ "profile": {} }), false),
        (json!({ "pocket": {} }), false),
        (json!({ "waterline": {} }), false),
        (json!({ "thread": { "major_d": 6, "pitch": 1 } }), false),
        (json!({ "drill": {} }), false),
        (json!({ "facing": {} }), false),
    ] {
        let k: OpKind = serde_json::from_value(kind.clone()).unwrap();
        assert_eq!(k.reads_edges(), reads, "{kind}");
    }
}

/// A chamfer takes edges of a STEP part with the file they count in, and the job writes both
/// back as it read them, the indices in their order.
#[test]
fn a_chamfer_takes_edges_and_the_job_round_trips_them() {
    let v = edges(json!([7, 2, 11]), json!(sha('a')));
    assert_eq!(errors(&v), vec![]);
    let j = Job::from_json(&v.to_string(), &machines()).unwrap();
    let g = &j.setups[0].operations[0].geometry;
    assert_eq!(g.select, Selection::Edges(vec![7, 2, 11]));
    let written: Value = serde_json::from_str(&j.to_json()).unwrap();
    assert_eq!(
        written["setups"][0]["operations"][0]["geometry"],
        json!({ "select": { "edges": [7, 2, 11] }, "faces_sha256": sha('a') })
    );
    let again = Job::from_json(&j.to_json(), &machines()).unwrap();
    assert_eq!(again, j);
    assert_eq!(again.to_json(), j.to_json());
}

/// An edge selection keeps a face selection's rules: the check value is required and current,
/// at least one edge, none twice, at most the bound; an index is a u32.
#[test]
fn an_edge_selection_keeps_the_rules_of_faces() {
    assert_eq!(
        errors(&chamfer(json!({ "select": { "edges": [0] } }))),
        one("invalid_value", "/faces_sha256")
    );
    assert_eq!(
        errors(&edges(json!([0]), json!(sha('b')))),
        one("selection_stale", "/select/edges")
    );
    assert_eq!(
        errors(&edges(json!([]), json!(sha('a')))),
        one("invalid_value", "/select/edges")
    );
    let e = Job::from_json(
        &edges(json!([4, 1, 4]), json!(sha('a'))).to_string(),
        &machines(),
    )
    .unwrap_err();
    assert_eq!(e.len(), 1);
    assert!(e[0].message.contains("edge 4 is named twice"), "{}", e[0]);
    let many: Vec<u32> = (0..=MAX_SELECTED_FACES as u32).collect();
    assert_eq!(
        errors(&edges(json!(many), json!(sha('a')))),
        one("too_large", "/select/edges")
    );
    for bad in [
        json!([-1]),
        json!([1.5]),
        json!([4294967296u64]),
        json!(["0"]),
    ] {
        assert_eq!(
            errors(&edges(bad.clone(), json!(sha('a'))))[0].0,
            "parse",
            "{bad}"
        );
    }
}

/// Edges of a mesh part, edges for any other operation and edges of a drawing stay
/// `unsupported` at the selection, each naming why.
#[test]
fn edges_of_a_mesh_or_for_another_operation_are_unsupported() {
    let select = one("unsupported", "/select");
    let mut v = edges(json!([0]), json!(sha('a')));
    v["parts"][0]["source"]["format"] = json!("stl");
    v["parts"][0]["source"]["path"] = json!("block.stl");
    let e = Job::from_json(&v.to_string(), &machines()).unwrap_err();
    assert_eq!((e[0].code, e[0].location.to_string()), select[0].clone());
    assert!(e[0].message.contains("no edges"), "{}", e[0].message);
    let mut v = edges(json!([0]), json!(sha('a')));
    v["setups"][0]["operations"][0]["kind"] = json!({ "profile": {} });
    v["setups"][0]["operations"][0]["tool"] = json!("ball");
    v["tools"][0]["tool"]["cutter"] = json!({ "kind": "flat", "d": 6 });
    v["tools"][0]["tool"]["center_cutting"] = json!(true);
    let e = Job::from_json(&v.to_string(), &machines()).unwrap_err();
    let refusal = e
        .iter()
        .find(|x| (x.code, x.location.to_string()) == select[0])
        .unwrap_or_else(|| panic!("{e:?}"));
    assert!(refusal.message.contains("profile"), "{}", refusal.message);
    for (kind, name) in [
        (json!({ "waterline": {} }), "waterline"),
        (json!({ "zlevel": {} }), "zlevel"),
    ] {
        let mut v = job(
            kind,
            json!({ "select": { "edges": [0] }, "faces_sha256": sha('a') }),
        );
        v["setups"][0]["operations"][0]["kind"] = v["setups"][0]["operations"][0]["kind"].clone();
        let e = Job::from_json(&v.to_string(), &machines()).unwrap_err();
        assert!(
            e.iter()
                .any(|x| x.code == "unsupported" && x.location.to_string() == select[0].1),
            "{name}: {e:?}"
        );
    }
    let mut v = edges(json!([0]), json!(sha('a')));
    v["parts"][0]["source"]["format"] = json!("dxf");
    v["parts"][0]["source"]["path"] = json!("plate.dxf");
    let e = Job::from_json(&v.to_string(), &machines()).unwrap_err();
    assert!(
        e.iter()
            .any(|x| x.code == "unsupported" && x.location.to_string() == select[0].1),
        "{e:?}"
    );
}

/// D27 (M2j.14): every corpus job, written before edge selections, reads and writes back as a
/// fixed point, each operation's geometry as it was: no `edges` and no check value appear.
#[test]
fn corpus_jobs_from_before_edges_read_and_write_unchanged() {
    const SINCE: [&str; 1] = ["45-chamfer-edges"];
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let machines: BTreeMap<String, Machine> = std::fs::read_dir(root.join("machines"))
        .unwrap()
        .filter_map(|d| {
            let p = d.ok()?.path();
            (p.extension()? == "json").then(|| std::fs::read_to_string(p).ok())?
        })
        .filter_map(|t| Machine::from_json(&t).ok())
        .map(|m| (m.id.clone(), m))
        .collect();
    let mut dirs: Vec<_> = std::fs::read_dir(root.join("corpus"))
        .unwrap()
        .map(|d| d.unwrap().path())
        .collect();
    dirs.sort();
    let mut read = 0;
    for dir in dirs {
        let path = dir.join("job.json");
        // Jobs written after edge selections, which pick edges.
        if SINCE.iter().any(|d| dir.ends_with(d)) {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        assert!(!text.contains("\"edges\""), "{}", path.display());
        let j = Job::from_json(&text, &machines)
            .unwrap_or_else(|e| panic!("{}: {e:?}", path.display()));
        let written = j.to_json();
        let again = Job::from_json(&written, &machines).unwrap();
        assert_eq!(again, j, "{}", path.display());
        assert_eq!(again.to_json(), written, "{}", path.display());
        assert!(!written.contains("\"edges\""), "{}", path.display());
        let before: Value = serde_json::from_str(&text).unwrap();
        let after: Value = serde_json::from_str(&written).unwrap();
        for (s, setup) in before["setups"].as_array().unwrap().iter().enumerate() {
            for (o, op) in setup["operations"].as_array().unwrap().iter().enumerate() {
                let geometry = |v: &Value| {
                    let g = &v["setups"][s]["operations"][o]["geometry"];
                    (g["select"].clone(), g["faces_sha256"].clone())
                };
                let (sel, sha) = geometry(&after);
                let (sel0, sha0) = (
                    op["geometry"]["select"].clone(),
                    op["geometry"]["faces_sha256"].clone(),
                );
                // `select: all` is the default and may be left out either way.
                let all = |v: &Value| v.is_null() || *v == json!("all");
                assert!(
                    (all(&sel) && all(&sel0)) || sel == sel0,
                    "{}: {sel0} became {sel}",
                    path.display()
                );
                assert_eq!(sha, sha0, "{}", path.display());
            }
        }
        read += 1;
    }
    assert!(read >= 30, "{read} corpus jobs");
}
