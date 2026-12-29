use super::*;
use std::collections::BTreeMap;

const MACHINE: &str = include_str!("../../../../machines/generic-grbl-300x300.json");

/// A STEP part (its file's sha256 all `a`) with the operations `ops` (JSON objects without
/// tool, feeds and heights, which are added).
fn job(ops: &[&str]) -> Job {
    job_as("step", ops)
}

/// [`job`] with the part's file in `format` (`step`, `stl`, `3mf`).
fn job_as(format: &str, ops: &[&str]) -> Job {
    let m = pathcraft_job::Machine::from_json(MACHINE).unwrap();
    let machines = BTreeMap::from([(m.id.clone(), m)]);
    let ops: Vec<String> = ops
        .iter()
        .enumerate()
        .map(|(i, o)| {
            let tool = if o.contains(r#""chamfer""#) {
                "vee"
            } else if o.contains(r#""thread""#) {
                "mill"
            } else {
                "ball"
            };
            format!(
                r#"{{ "id": "op-{i}", "tool": "{tool}", {o},
                "feeds": {{ "rpm": 18000, "cut": 600, "plunge": 150 }}, "heights": {{}} }}"#
            )
        })
        .collect();
    let text = format!(
        r#"{{
        "schema": "pathcraft.job/1",
        "meta": {{ "name": "block" }},
        "machine": {{ "ref": {{ "id": "generic-grbl-300x300" }} }},
        "tools": [{{ "id": "ball", "tool": {{
            "number": 1, "name": "ball", "cutter": {{ "kind": "ball", "d": 6 }},
            "flute_length": 20, "shank_d": 6, "stickout": 30, "gauge_length": 70,
            "flutes": 2, "center_cutting": true }} }},
            {{ "id": "vee", "tool": {{
            "number": 2, "name": "vee", "cutter": {{ "kind": "chamfer", "d": 12, "angle": 90,
                "tip_d": 2 }},
            "flute_length": 20, "shank_d": 6, "stickout": 30, "gauge_length": 70,
            "flutes": 2, "center_cutting": true }} }},
            {{ "id": "mill", "tool": {{
            "number": 3, "name": "mill", "cutter": {{ "kind": "thread_mill", "d": 3.2,
                "form_angle": 60, "crest_flat": 0.125, "teeth": 1, "neck_d": 2,
                "neck_len": 15 }},
            "flute_length": 20, "shank_d": 6, "stickout": 30, "gauge_length": 70,
            "flutes": 2, "center_cutting": true }} }}],
        "parts": [{{ "id": "block",
            "source": {{ "path": "block.{format}", "sha256": "{a}", "format": "{format}" }} }}],
        "setups": [{{
            "id": "top",
            "stock": {{ "shape": {{ "box": {{ "min": [0, 0, 0], "max": [100, 60, 21] }} }},
                "material": "aluminium" }},
            "wcs": {{ "register": "G54",
                "origin": {{ "stock_corner": {{ "x": "min", "y": "min", "z": "top" }} }} }},
            "operations": [{ops}]
        }}]
    }}"#,
        a = "a".repeat(64),
        ops = ops.join(",")
    );
    Job::from_json(&text, &machines).unwrap()
}

fn faces(list: &str) -> String {
    format!(
        r#""kind": {{ "waterline": {{}} }},
        "geometry": {{ "select": {{ "faces": {list} }}, "faces_sha256": "{}" }}"#,
        "a".repeat(64)
    )
}

fn step(face_runs: &[usize], triangles: usize) -> PartFaces<'_> {
    PartFaces::Step {
        face_runs,
        triangles,
    }
}

const ALL: &str = r#""kind": { "dropcutter": { "stepover": 1 } }"#;

/// Faces of 2, 0, 3 and 1 triangles: face 0 is triangles 0–1, face 2 is 2–4, face 3 is 5.
const RUNS: [usize; 4] = [2, 0, 3, 1];

fn mask(on: &[usize]) -> Vec<bool> {
    (0..6).map(|t| on.contains(&t)).collect()
}

/// A 2.5D operation of kind `kind` (a JSON object) that picks faces `list` of the part (M2j).
fn picked(kind: &str, list: &str) -> String {
    format!(
        r#""kind": {kind},
        "geometry": {{ "select": {{ "faces": {list} }}, "faces_sha256": "{}" }}"#,
        "a".repeat(64)
    )
}

/// D135: a profile's, a pocket's and a chamfer's picked faces of a 3D part are the target, as a
/// waterline's are, and join the union; with an operation on the whole part the whole part is
/// the target.
#[test]
fn picked_faces_of_profile_pocket_and_chamfer_are_the_target() {
    for kind in [
        r#"{ "profile": { "side": "outside" } }"#,
        r#"{ "pocket": {} }"#,
        r#"{ "chamfer": { "width": 1 } }"#,
    ] {
        let j = job(&[&picked(kind, "[2]")]);
        let m = target_triangles(&j, 0, "block", step(&RUNS, 6)).unwrap();
        assert_eq!(m, Some(mask(&[2, 3, 4])), "{kind}");
        let j = job(&[&picked(kind, "[3]"), &faces("[0]")]);
        let m = target_triangles(&j, 0, "block", step(&RUNS, 6)).unwrap();
        assert_eq!(m, Some(mask(&[0, 1, 5])), "{kind}");
        let j = job(&[&picked(kind, "[3]"), ALL]);
        assert_eq!(
            target_triangles(&j, 0, "block", step(&RUNS, 6)).unwrap(),
            None,
            "{kind}"
        );
    }
}

/// [`job_as`] with the operations at `raster` turned into rasters (`dropcutter`) that keep the
/// waterline's face selection. Built on the parsed job, so this reads the reference alone,
/// whether or not the job format accepts a raster's faces yet.
fn rasters(format: &str, ops: &[&str], raster: &[usize]) -> Job {
    let kind = job(&[ALL]).setups[0].operations[0].kind.clone();
    let mut j = job_as(format, ops);
    for &i in raster {
        j.setups[0].operations[i].kind = kind.clone();
    }
    j
}

/// M2m.6: a raster's picked faces are its target, as a waterline's are (D135): they join the
/// union, a raster on the whole part makes the whole part the target, and on a mesh part an
/// entry names its planar face.
#[test]
fn a_rasters_picked_faces_are_the_target() {
    let j = rasters("step", &[&faces("[2]")], &[0]);
    let m = target_triangles(&j, 0, "block", step(&RUNS, 6)).unwrap();
    assert_eq!(m, Some(mask(&[2, 3, 4])));
    let j = rasters("step", &[&faces("[3]"), &faces("[0]")], &[0]);
    let m = target_triangles(&j, 0, "block", step(&RUNS, 6)).unwrap();
    assert_eq!(m, Some(mask(&[0, 1, 5])));
    let j = rasters("step", &[&faces("[3]"), ALL], &[0]);
    assert_eq!(
        target_triangles(&j, 0, "block", step(&RUNS, 6)).unwrap(),
        None
    );
    // The raster's selection alone, as a profile's tabs read theirs.
    let j = rasters("step", &[&faces("[3]"), &faces("[0]")], &[0]);
    let m = op_triangles(&j, 0, 0, "block", step(&RUNS, 6)).unwrap();
    assert_eq!(m, Some(mask(&[5])));
    // A selection that does not fit is an error at the raster's entry, never clamped.
    let j = rasters("step", &[&faces("[4]")], &[0]);
    let e = target_triangles(&j, 0, "block", step(&RUNS, 6)).unwrap_err();
    assert_eq!(e.code, code::INVALID_JOB);
    assert_eq!(e.pointer, "/setups/0/operations/0/geometry/select/faces/0");

    let mesh = box_mesh();
    let p = pathcraft_mesh::planar::planar_faces(&mesh);
    let j = rasters("stl", &[&faces("[3]")], &[0]);
    let m = target_triangles(&j, 0, "block", PartFaces::Mesh(&mesh))
        .unwrap()
        .unwrap();
    let mut want = vec![false; 12];
    for t in p.face_of(3).unwrap().triangles.clone() {
        want[t] = true;
    }
    assert_eq!(m, want);
}

#[test]
fn the_target_is_the_union_of_the_selected_faces() {
    let j = job(&[&faces("[2]"), &faces("[3, 0]")]);
    let m = target_triangles(&j, 0, "block", step(&RUNS, 6)).unwrap();
    assert_eq!(m, Some(mask(&[0, 1, 2, 3, 4, 5])));
    let j = job(&[&faces("[3]")]);
    assert_eq!(
        target_triangles(&j, 0, "block", step(&RUNS, 6)).unwrap(),
        Some(mask(&[5]))
    );
}

/// An operation on the whole part makes it the target; a disabled one counts for nothing.
#[test]
fn an_operation_on_the_whole_part_makes_it_the_target() {
    let j = job(&[&faces("[3]"), ALL]);
    assert_eq!(
        target_triangles(&j, 0, "block", step(&RUNS, 6)).unwrap(),
        None
    );
    let disabled = format!(r#"{ALL}, "enabled": false"#);
    let j = job(&[&faces("[3]"), &disabled]);
    assert_eq!(
        target_triangles(&j, 0, "block", step(&RUNS, 6)).unwrap(),
        Some(mask(&[5]))
    );
    let j = job(&[ALL]);
    assert_eq!(
        target_triangles(&j, 0, "block", step(&RUNS, 6)).unwrap(),
        None
    );
}

/// What does not fit is an error at the selection, never clamped.
#[test]
fn what_does_not_fit_is_an_error() {
    let j = job(&[&faces("[4]")]);
    let e = target_triangles(&j, 0, "block", step(&RUNS, 6)).unwrap_err();
    assert_eq!(
        (e.code, e.pointer.as_str()),
        (
            code::INVALID_JOB,
            "/setups/0/operations/0/geometry/select/faces/0"
        )
    );
    // Only the empty face selected: no triangle to judge.
    let j = job(&[&faces("[1]")]);
    let e = target_triangles(&j, 0, "block", step(&RUNS, 6)).unwrap_err();
    assert_eq!(e.code, code::INVALID_JOB);
    // Runs that do not cover the mesh, either way.
    let j = job(&[&faces("[0]")]);
    for (runs, n) in [(&RUNS[..], 7), (&RUNS[..], 5), (&[usize::MAX, 1][..], 6)] {
        let e = target_triangles(&j, 0, "block", step(runs, n)).unwrap_err();
        assert_eq!(e.code, code::INVALID_VALUE, "{runs:?} {n}");
    }
    // A selection counted in another file.
    let mut j = job(&[&faces("[0]")]);
    j.setups[0].operations[0].geometry.faces_sha256 = Some("b".repeat(64));
    let e = target_triangles(&j, 0, "block", step(&RUNS, 6)).unwrap_err();
    assert_eq!(
        (e.code, e.pointer.as_str()),
        (
            code::INVALID_JOB,
            "/setups/0/operations/0/geometry/faces_sha256"
        )
    );
    // No such setup or part.
    let j = job(&[&faces("[0]")]);
    assert_eq!(
        target_triangles(&j, 1, "block", step(&RUNS, 6))
            .unwrap_err()
            .code,
        code::INVALID_VALUE
    );
    assert_eq!(
        target_triangles(&j, 0, "other", step(&RUNS, 6))
            .unwrap_err()
            .code,
        code::UNKNOWN_REFERENCE
    );
}

/// A closed box of 12 triangles: its 6 faces, 2 triangles each, are its planar faces.
fn box_mesh() -> Mesh {
    let v = |x: f64, y: f64, z: f64| pathcraft_geom::Vec3::new(x, y, z);
    let verts: Vec<_> = (0..8)
        .map(|i| {
            v(
                if i & 1 == 0 { 0.0 } else { 100.0 },
                if i & 2 == 0 { 0.0 } else { 60.0 },
                if i & 4 == 0 { 0.0 } else { 20.0 },
            )
        })
        .collect();
    let tris = vec![
        [0, 2, 1],
        [1, 2, 3],
        [4, 5, 6],
        [5, 7, 6],
        [0, 1, 4],
        [1, 5, 4],
        [2, 6, 3],
        [3, 6, 7],
        [0, 4, 2],
        [2, 4, 6],
        [1, 3, 5],
        [3, 7, 5],
    ];
    Mesh::new(verts, tris).unwrap()
}

/// A mesh part's entries name the planar face holding each triangle (#579): the whole face is
/// the target, whichever of its triangles names it, for STL and 3MF alike.
#[test]
fn a_mesh_part_names_its_planar_faces_by_triangle() {
    let mesh = box_mesh();
    let p = pathcraft_mesh::planar::planar_faces(&mesh);
    let face_of = |t: usize| p.face_of(t).unwrap().triangles.clone();
    for format in ["stl", "3mf"] {
        // Triangle 3 is on the top face with triangle 2; triangle 4 on a side with 5.
        let j = job_as(format, &[&faces("[3, 4]")]);
        let m = target_triangles(&j, 0, "block", PartFaces::Mesh(&mesh))
            .unwrap()
            .unwrap();
        let mut want = vec![false; 12];
        for t in face_of(3).into_iter().chain(face_of(4)) {
            want[t] = true;
        }
        assert_eq!(m, want, "{format}");
        assert_eq!(m.iter().filter(|&&t| t).count(), 4, "{format}");
    }
}

/// What a mesh part's selection cannot name is an error at its entry.
#[test]
fn a_mesh_selection_that_does_not_fit_is_an_error_at_the_entry() {
    let mesh = box_mesh();
    let at = |i: usize| format!("/setups/0/operations/0/geometry/select/faces/{i}");
    // Past the mesh.
    let j = job_as("stl", &[&faces("[0, 12]")]);
    let e = target_triangles(&j, 0, "block", PartFaces::Mesh(&mesh)).unwrap_err();
    assert_eq!((e.code, e.pointer), (code::INVALID_JOB, at(1)));
    // Two entries on one face (triangles 2 and 3 are the top).
    let j = job_as("stl", &[&faces("[2, 3]")]);
    let e = target_triangles(&j, 0, "block", PartFaces::Mesh(&mesh)).unwrap_err();
    assert_eq!((e.code, e.pointer), (code::INVALID_JOB, at(1)));
    // A triangle of no area names no face.
    let v = pathcraft_geom::Vec3::new;
    let mut verts = mesh.vertices().to_vec();
    verts.push(v(0.0, 0.0, 0.0));
    let mut tris = mesh.triangles().to_vec();
    tris.push([0, 0, 8]);
    let flat = Mesh::new(verts, tris).unwrap();
    let j = job_as("stl", &[&faces("[12]")]);
    let e = target_triangles(&j, 0, "block", PartFaces::Mesh(&flat)).unwrap_err();
    assert_eq!((e.code, e.pointer), (code::INVALID_JOB, at(0)));
    // A STEP part given a mesh, or a mesh part given runs.
    let j = job(&[&faces("[0]")]);
    let e = target_triangles(&j, 0, "block", PartFaces::Mesh(&mesh)).unwrap_err();
    assert_eq!(e.code, code::INVALID_VALUE);
    let j = job_as("stl", &[&faces("[0]")]);
    let e = target_triangles(&j, 0, "block", step(&RUNS, 6)).unwrap_err();
    assert_eq!(e.code, code::INVALID_VALUE);
}

/// The facets of a curved surface are no face: an entry on one is an error, an entry on the
/// cylinder's flat end is not.
#[test]
fn a_facet_of_a_curved_surface_is_no_face() {
    // A 64-sided prism: its sides are a cylinder's facets, its ends are faces.
    let n = 64usize;
    let v = pathcraft_geom::Vec3::new;
    let mut verts = Vec::new();
    for z in [0.0, 10.0] {
        for k in 0..n {
            let a = std::f64::consts::TAU * k as f64 / n as f64;
            verts.push(v(
                10.0 * pathcraft_geom::m::cos(a),
                10.0 * pathcraft_geom::m::sin(a),
                z,
            ));
        }
    }
    verts.push(v(0.0, 0.0, 0.0));
    verts.push(v(0.0, 0.0, 10.0));
    let (bc, tc) = (2 * n as u32, 2 * n as u32 + 1);
    let mut tris = Vec::new();
    for k in 0..n as u32 {
        let k1 = (k + 1) % n as u32;
        let (b0, b1, t0, t1) = (k, k1, k + n as u32, k1 + n as u32);
        tris.push([b0, b1, t1]);
        tris.push([b0, t1, t0]);
        tris.push([bc, b1, b0]);
        tris.push([tc, t0, t1]);
    }
    let prism = Mesh::new(verts, tris).unwrap();
    let at0 = "/setups/0/operations/0/geometry/select/faces/0".to_string();
    // Triangle 0 is a side facet.
    let j = job_as("stl", &[&faces("[0]")]);
    let e = target_triangles(&j, 0, "block", PartFaces::Mesh(&prism)).unwrap_err();
    assert_eq!((e.code, e.pointer), (code::INVALID_JOB, at0));
    // Triangle 3 is on the top end: its 64 triangles are the target.
    let j = job_as("stl", &[&faces("[3]")]);
    let m = target_triangles(&j, 0, "block", PartFaces::Mesh(&prism))
        .unwrap()
        .unwrap();
    assert_eq!(m.iter().filter(|&&t| t).count(), n);
}

/// Two open tessellated cylinder walls of `n` facets beside a plane quad (triangles `4n` and
/// `4n + 1`): a bore of radius 2.46 about (20, 30), its normals at the axis (triangles 0 to
/// `2n − 1`), and a stud of radius 2.95 about (70, 30), its normals away from it (triangles
/// `2n` to `4n − 1`), both from z 0 to 10.
fn bore_and_stud(n: usize) -> Mesh {
    let v = pathcraft_geom::Vec3::new;
    let mut verts = Vec::new();
    let mut tris = Vec::new();
    for (c, r, hole) in [((20.0, 30.0), 2.46, true), ((70.0, 30.0), 2.95, false)] {
        let o = verts.len() as u32;
        for k in 0..n {
            let a = std::f64::consts::TAU * k as f64 / n as f64;
            let (x, y) = (
                c.0 + r * pathcraft_geom::m::cos(a),
                c.1 + r * pathcraft_geom::m::sin(a),
            );
            verts.push(v(x, y, 0.0));
            verts.push(v(x, y, 10.0));
        }
        for k in 0..n {
            let (b0, t0) = (o + 2 * k as u32, o + 2 * k as u32 + 1);
            let (b1, t1) = (
                o + 2 * ((k + 1) % n) as u32,
                o + 2 * ((k + 1) % n) as u32 + 1,
            );
            if hole {
                tris.push([b0, t1, b1]);
                tris.push([b0, t0, t1]);
            } else {
                tris.push([b0, b1, t1]);
                tris.push([b0, t1, t0]);
            }
        }
    }
    let q = verts.len() as u32;
    for (x, y) in [(40.0, 0.0), (50.0, 0.0), (50.0, 10.0), (40.0, 10.0)] {
        verts.push(v(x, y, 10.0));
    }
    tris.push([q, q + 1, q + 2]);
    tris.push([q, q + 2, q + 3]);
    Mesh::new(verts, tris).unwrap()
}

fn thread_faces(list: &str, side: &str) -> String {
    format!(
        r#""kind": {{ "thread": {{ "major_d": 6, "pitch": 1, "side": "{side}" }} }},
        "geometry": {{ "select": {{ "faces": {list} }}, "faces_sha256": "{}" }}"#,
        "a".repeat(64)
    )
}

/// Issue #120 (D139): a thread's entry on a curved facet of a mesh part names the whole smooth
/// surface the facet lies on, as `reference::thread` reads it, so a bore and a stud picked by
/// one facet each are exactly their cylinders' triangles, whichever facet picks them.
#[test]
fn a_threads_facet_on_a_mesh_names_its_cylinder() {
    let n = 64;
    let mesh = bore_and_stud(n);
    let p = pathcraft_mesh::planar::planar_faces(&mesh);
    let wall = |range: std::ops::Range<usize>| {
        let mut want = vec![false; mesh.triangle_count()];
        for t in range {
            want[t] = true;
        }
        want
    };
    for format in ["stl", "3mf"] {
        for (pick, side, want) in [
            (0, "internal", wall(0..2 * n)),
            (2 * n - 1, "internal", wall(0..2 * n)),
            (2 * n, "external", wall(2 * n..4 * n)),
            (3 * n + 7, "external", wall(2 * n..4 * n)),
        ] {
            let j = job_as(format, &[&thread_faces(&format!("[{pick}]"), side)]);
            let m = target_triangles(&j, 0, "block", PartFaces::Mesh(&mesh))
                .unwrap()
                .unwrap();
            assert_eq!(m, want, "{format} triangle {pick}");
            // The same triangles `reference::thread` reads: the facet's smooth surface.
            let s = p.surface_of(pick).unwrap();
            assert_eq!(p.surfaces[s].len(), 2 * n);
            let tri = op_triangles(&j, 0, 0, "block", PartFaces::Mesh(&mesh))
                .unwrap()
                .unwrap();
            assert_eq!(tri, want);
        }
    }
    // A thread's entry on a plane still names that plane's face.
    let j = job_as("stl", &[&thread_faces(&format!("[{}]", 4 * n), "internal")]);
    let m = target_triangles(&j, 0, "block", PartFaces::Mesh(&mesh))
        .unwrap()
        .unwrap();
    assert_eq!(m, wall(4 * n..4 * n + 2));
    // Two entries on one cylinder name it twice: an error at the second.
    let j = job_as(
        "stl",
        &[&thread_faces(&format!("[0, {}]", n + 3), "internal")],
    );
    let e = target_triangles(&j, 0, "block", PartFaces::Mesh(&mesh)).unwrap_err();
    assert_eq!(
        (e.code, e.pointer.as_str()),
        (
            code::INVALID_JOB,
            "/setups/0/operations/0/geometry/select/faces/1"
        )
    );
}

/// Every other operation still reads a mesh entry as a planar face: a curved facet picked by a
/// waterline or a profile beside the thread is refused at its entry.
#[test]
fn a_curved_facet_picked_by_another_operation_is_still_refused() {
    let mesh = bore_and_stud(64);
    for other in [
        faces("[0]"),
        format!(
            r#""kind": {{ "profile": {{}} }},
            "geometry": {{ "select": {{ "faces": [130] }}, "faces_sha256": "{}" }}"#,
            "a".repeat(64)
        ),
    ] {
        let j = job_as("stl", &[&thread_faces("[0]", "internal"), &other]);
        let e = target_triangles(&j, 0, "block", PartFaces::Mesh(&mesh)).unwrap_err();
        assert_eq!(
            (e.code, e.pointer.as_str()),
            (
                code::INVALID_JOB,
                "/setups/0/operations/1/geometry/select/faces/0"
            ),
            "{other}"
        );
        assert!(e.message.contains("a facet of a curved surface"), "{e:?}");
    }
}

/// Review of #107, B1: over a bevelled part (M2j.15) a chamfer on picked edges selects its
/// bevels' face, after the part's own; a face selection names the part's faces only, never a
/// bevel's. Without the bevel's face the chamfer is refused as before.
#[test]
fn a_chamfer_on_edges_selects_its_bevels_over_a_bevelled_part() {
    let edges = format!(
        r#""kind": {{ "chamfer": {{ "width": 1 }} }},
        "geometry": {{ "select": {{ "edges": [0, 1] }}, "faces_sha256": "{}" }}"#,
        "a".repeat(64)
    );
    let j = job(&[&faces("[0]"), &edges]);
    // The part's faces (RUNS: 2, 0, 3, 1) and the chamfer's bevels as a fifth face of 2.
    let runs = [2, 0, 3, 1, 2];
    let m = target_triangles_bevelled(&j, 0, "block", step(&runs, 8), &[(1, 4)]).unwrap();
    let want: Vec<bool> = (0..8).map(|t| !(2..6).contains(&t)).collect();
    assert_eq!(m, Some(want));
    // A face selection cannot name the bevels' face.
    let j = job(&[&faces("[4]"), &edges]);
    let e = target_triangles_bevelled(&j, 0, "block", step(&runs, 8), &[(1, 4)]).unwrap_err();
    assert_eq!(e.code, code::INVALID_JOB, "{e:?}");
    assert!(e.message.contains("has 4 faces"), "{}", e.message);
    // Over the part itself the chamfer on edges is still refused.
    let j = job(&[&faces("[0]"), &edges]);
    let e = target_triangles(&j, 0, "block", step(&RUNS, 6)).unwrap_err();
    assert_eq!(e.code, code::UNSUPPORTED, "{e:?}");
}
