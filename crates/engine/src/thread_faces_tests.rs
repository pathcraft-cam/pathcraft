//! A thread on a 3D part's cylindrical faces (M5.53, D139; architecture §3 "A thread's faces"):
//! the faces a selection names become the thread's target, the cylinder they lie on
//! ([`crate::faces::thread_target`]), on a mesh part (a pick on a curved facet names the whole
//! smooth surface) and on a STEP part (exact cylinders); faces of two cylinders, a planar face,
//! a tilted axis, a `side` that contradicts the faces, heights outside the faces and malformed
//! entries are errors at their fields, never panics. `job.run` checks the target before
//! anything is planned, and the strategy cuts it as a drawing's circle (M5.54).

use crate::faces::Faces;
use crate::faces::ThreadFacesError;
use crate::faces::ThreadOnFaces;
use crate::faces::mesh_faces;
use crate::faces::thread_target;
use crate::sha256;
use crate::thread_tests::bored_block;
use crate::thread_tests::grooved_block;
use pathcraft_geom::Vec3;
use pathcraft_job::Heights;
use pathcraft_job::Thread;
use pathcraft_mesh::Mesh;
use pathcraft_mesh::cylinder::CylinderSide;
use serde_json::Value;
use serde_json::json;

fn thread(side: &str) -> Thread {
    serde_json::from_value(json!({ "major_d": 6, "pitch": 1, "side": side })).unwrap()
}

/// `mesh` moved by `-origin` (the workpiece frame of a WCS at `origin`).
fn shifted(mesh: &Mesh, origin: Vec3) -> Mesh {
    Mesh::new(
        mesh.vertices().iter().map(|&v| v - origin).collect(),
        mesh.triangles().to_vec(),
    )
    .unwrap()
}

fn target(
    side: &str,
    mesh: &Mesh,
    faces: &Faces,
    selected: &[u32],
    heights: Heights,
) -> Result<ThreadOnFaces, ThreadFacesError> {
    thread_target(&thread(side), faces, mesh, selected, &heights)
}

fn heights(bottom: Option<f64>, top: Option<f64>) -> Heights {
    Heights {
        bottom,
        top,
        ..Heights::default()
    }
}

/// The bored block's triangles (`thread_tests::bored_block`, 8 per step round): the bore's wall
/// is 8k + 4 and 8k + 5, the hole's floor 8k + 6.
const BORE: u32 = 4;
const FLOOR: u32 = 6;
/// The grooved block's (12 per step): the stud's side 12k + 1, 12k + 2; the groove's outer
/// wall 12k + 5, 12k + 6.
const STUD: u32 = 1;
const GROOVE_WALL: u32 = 5;

/// A hole on a mesh part: one pick on the bore's wall names the whole wall (its 256 flats), a
/// hole of the bore's diameter about +Z through (10, 10); the heights default to the wall's
/// extent in the workpiece frame (the stock top at z = 15 in the job frame: −12 to 0), and
/// heights within it are kept.
#[test]
fn a_hole_on_a_mesh_part_is_one_pick() {
    let block = bored_block(2.45);
    let faces = mesh_faces(&block);
    let mesh = shifted(&block, Vec3::new(0.0, 0.0, 15.0));
    let t = target(
        "internal",
        &mesh,
        &faces,
        &[8 * 17 + BORE],
        Heights::default(),
    )
    .unwrap();
    let c = t.cylinder;
    assert_eq!(c.side, CylinderSide::Hole);
    // The block's bore is a circumscribed 256-gon: its vertices lie on the circle the fit
    // finds.
    let rc = 2.45 / pathcraft_geom::m::cos(std::f64::consts::PI / 256.0);
    assert!((c.diameter - 2.0 * rc).abs() < 1e-9, "{c:?}");
    assert!(
        (c.base - Vec3::new(10.0, 10.0, -12.0)).length() < 1e-9,
        "{c:?}"
    );
    assert!(
        (t.bottom + 12.0).abs() < 1e-9 && t.top.abs() < 1e-9,
        "{t:?}"
    );
    let t = target(
        "internal",
        &mesh,
        &faces,
        &[BORE + 1],
        heights(Some(-10.0), Some(-1.0)),
    )
    .unwrap();
    assert_eq!((t.bottom, t.top), (-10.0, -1.0));
}

/// A boss on a mesh part: the stud turned out of the grooved block, an external thread's
/// target; its diameter is the stud's.
#[test]
fn a_boss_on_a_mesh_part_is_one_pick() {
    let block = grooved_block(2.95);
    let faces = mesh_faces(&block);
    let t = target(
        "external",
        &block,
        &faces,
        &[12 * 3 + STUD],
        Heights::default(),
    )
    .unwrap();
    assert_eq!(t.cylinder.side, CylinderSide::Boss);
    assert!((t.cylinder.diameter - 5.9).abs() < 1e-9);
    assert!((t.bottom - 5.0).abs() < 1e-9 && (t.top - 15.0).abs() < 1e-9);
}

/// A `side` that contradicts the faces is `invalid_job` at the side, naming the faces (D139:
/// not D132's warning, a hole carries no external thread).
#[test]
fn a_side_against_the_faces_is_an_error_naming_them() {
    let block = bored_block(2.45);
    let faces = mesh_faces(&block);
    let e = target("external", &block, &faces, &[BORE], Heights::default()).unwrap_err();
    assert_eq!(
        (e.code, e.at.as_str()),
        ("invalid_job", "/kind/thread/side")
    );
    assert!(
        e.message.contains("triangle 4") && e.message.contains("a hole"),
        "{}",
        e.message
    );
    let stud = grooved_block(2.95);
    let e = target(
        "internal",
        &stud,
        &mesh_faces(&stud),
        &[STUD],
        Heights::default(),
    )
    .unwrap_err();
    assert_eq!(
        (e.code, e.at.as_str()),
        ("invalid_job", "/kind/thread/side")
    );
    assert!(e.message.contains("a boss"), "{}", e.message);
}

/// Faces of two cylinders (the stud and the groove's outer wall: coaxial, other radii), and a
/// planar face beside a wall, are not one cylinder: `invalid_job` at the entry that breaks it.
/// A planar face alone is refused at the selection.
#[test]
fn faces_that_are_not_one_cylinder_are_refused() {
    let block = grooved_block(2.95);
    let faces = mesh_faces(&block);
    let e = target(
        "external",
        &block,
        &faces,
        &[STUD, GROOVE_WALL],
        Heights::default(),
    )
    .unwrap_err();
    assert_eq!(e.code, "invalid_job");
    assert_eq!(e.at, "/geometry/select/faces/1", "{e:?}");
    assert!(e.message.contains("not one cylinder"), "{}", e.message);
    let bored = bored_block(2.45);
    let faces = mesh_faces(&bored);
    let e = target(
        "internal",
        &bored,
        &faces,
        &[BORE, FLOOR],
        Heights::default(),
    )
    .unwrap_err();
    assert_eq!(
        (e.code, e.at.as_str()),
        ("invalid_job", "/geometry/select/faces/1")
    );
    let e = target("internal", &bored, &faces, &[FLOOR], Heights::default()).unwrap_err();
    assert_eq!(
        (e.code, e.at.as_str()),
        ("invalid_job", "/geometry/select/faces")
    );
    assert!(e.message.contains("planar"), "{}", e.message);
}

/// A hole about a tilted axis (the block turned 30° about X) is `unsupported_axis_mode` (rule
/// 7), never threaded as if along +Z; a turn of 0.005° (within the owner's 0.01°) is +Z.
#[test]
fn a_tilted_axis_is_unsupported() {
    let block = bored_block(2.45);
    let turned = |deg: f64| {
        let (s, c) = pathcraft_geom::m::sin_cos_deg(deg);
        Mesh::new(
            block
                .vertices()
                .iter()
                .map(|v| Vec3::new(v.x, c * v.y - s * v.z, s * v.y + c * v.z))
                .collect(),
            block.triangles().to_vec(),
        )
        .unwrap()
    };
    let tilted = turned(30.0);
    let e = target(
        "internal",
        &tilted,
        &mesh_faces(&tilted),
        &[BORE],
        Heights::default(),
    )
    .unwrap_err();
    assert_eq!(
        (e.code, e.at.as_str()),
        ("unsupported_axis_mode", "/geometry/select/faces")
    );
    let nearly = turned(0.005);
    assert!(
        target(
            "internal",
            &nearly,
            &mesh_faces(&nearly),
            &[BORE],
            Heights::default()
        )
        .is_ok()
    );
}

/// Heights outside the faces' extent are `invalid_job` at the field, a bottom not below the
/// top too; the faces' tolerance (1e-3 mm) is allowed.
#[test]
fn heights_outside_the_faces_are_refused() {
    let block = bored_block(2.45);
    let faces = mesh_faces(&block);
    let mesh = shifted(&block, Vec3::new(0.0, 0.0, 15.0));
    let err = |b: Option<f64>, t: Option<f64>| {
        target("internal", &mesh, &faces, &[BORE], heights(b, t))
            .map(|_| ())
            .map_err(|e| (e.code, e.at))
    };
    let at = |f: &str| Err(("invalid_job", format!("/heights/{f}")));
    assert_eq!(err(Some(-12.5), None), at("bottom"));
    assert_eq!(err(None, Some(0.5)), at("top"));
    assert_eq!(err(Some(-3.0), Some(-5.0)), at("bottom"));
    assert_eq!(err(Some(-12.0005), Some(0.0005)), Ok(()));
}

/// Malformed selections are errors at the entry, never panics: an entry past the mesh, a
/// triangle of no face, the same surface named twice (two flats of one wall).
#[test]
fn malformed_entries_are_errors_at_the_entry() {
    let block = bored_block(2.45);
    let faces = mesh_faces(&block);
    for bad in [u32::MAX, 8 * 256 + 10] {
        let e = target("internal", &block, &faces, &[BORE, bad], Heights::default()).unwrap_err();
        assert_eq!(
            (e.code, e.at.as_str()),
            ("invalid_job", "/geometry/select/faces/1"),
            "{bad}"
        );
    }
    let e = target(
        "internal",
        &block,
        &faces,
        &[BORE, BORE + 8],
        Heights::default(),
    )
    .unwrap_err();
    assert_eq!(
        (e.code, e.at.as_str()),
        ("invalid_job", "/geometry/select/faces/1")
    );
    assert!(e.message.contains("entry 0"), "{}", e.message);
    // An empty selection (the job refuses it first) names no cylinder.
    let e = target("internal", &block, &faces, &[], Heights::default()).unwrap_err();
    assert_eq!(
        (e.code, e.at.as_str()),
        ("invalid_job", "/geometry/select/faces")
    );
}

/// A STEP part's exact cylinders: the test block's two drilled holes are faces of the file,
/// each a hole target of its drawn diameter about +Z; a fillet (a quarter boss) takes an
/// external thread's side only; a hole with a planar face is refused.
#[cfg(feature = "step")]
#[test]
fn holes_on_a_step_part_are_exact() {
    use pathcraft_import::step::Limits;
    use pathcraft_import::step::block_file;
    use pathcraft_mesh::stl::Units;
    let holes = [[20.0, 20.0, 5.0], [42.0, 15.0, 3.0]];
    let (mesh, report) = pathcraft_import::step::read(
        block_file([60.0, 40.0, 12.0], 6.0, &holes).as_bytes(),
        Units::Millimetres,
        Limits::default(),
    )
    .unwrap();
    let faces = Faces::from_runs(&report.face_triangles, mesh.triangle_count()).unwrap();
    let mut found = Vec::new();
    let mut planar = None;
    let mut corners = 0;
    for k in 0..faces.len() as u32 {
        match target("internal", &mesh, &faces, &[k], Heights::default()) {
            Ok(t) => found.push(t),
            Err(e) if e.message.contains("planar") => planar = planar.or(Some(k)),
            // The block's rounded vertical edges: a quarter of a cylinder each, no target.
            Err(e) if e.message.contains("covers only 90.0°") => {
                assert_eq!(e.at, "/geometry/select/faces", "face {k}: {e:?}");
                corners += 1;
            }
            Err(e) => assert_eq!(e.at, "/kind/thread/side", "face {k}: {e:?}"),
        }
    }
    assert_eq!(found.len(), 2, "{found:?}");
    assert_eq!(corners, 4);
    for [x, y, r] in holes {
        assert!(
            found
                .iter()
                .any(|t| (t.cylinder.diameter - 2.0 * r).abs() < 1e-9
                    && (t.cylinder.base - Vec3::new(x, y, 0.0)).length() < 1e-9
                    && t.bottom.abs() < 1e-9
                    && (t.top - 12.0).abs() < 1e-9),
            "{found:?}"
        );
    }
    let hole = (0..faces.len() as u32)
        .find(|&k| target("internal", &mesh, &faces, &[k], Heights::default()).is_ok())
        .unwrap();
    let e = target(
        "internal",
        &mesh,
        &faces,
        &[hole, planar.unwrap()],
        Heights::default(),
    )
    .unwrap_err();
    assert_eq!(e.at, "/geometry/select/faces/1", "{e:?}");
    assert!(e.message.contains(&format!("face {hole}")), "{}", e.message);
}

/// The tapped block's STL (`thread_tests::bored_block`, Ø 4.92, above the minor diameter's
/// window) threaded M6 × 1 on the faces
/// `select`, with `edit` applied to the operation.
fn stl_job(select: Value, edit: impl Fn(&mut Value)) -> Vec<(&'static str, Vec<u8>)> {
    let stl = pathcraft_mesh::stl::write_binary(&bored_block(2.46));
    let mut op = json!({
        "id": "thread", "tool": "thread-m6", "geometry": {
            "part": "tapped", "select": { "faces": select }, "faces_sha256": sha256::hex(&stl)
        },
        "kind": { "thread": { "major_d": 6, "pitch": 1 } },
        "feeds": { "rpm": 12000, "cut": 600, "plunge": 300 }
    });
    edit(&mut op);
    let job = json!({
        "schema": "pathcraft.job/1",
        "meta": { "name": "M6 x 1 on a mesh's bore" },
        "machine": { "ref": { "id": "generic-grbl-300x300" } },
        "tools": [crate::commands::job::thread_tool_example()],
        "parts": [{
            "id": "tapped",
            "source": { "path": "tapped.stl", "sha256": sha256::hex(&stl), "format": "stl" }
        }],
        "setups": [{
            "id": "top",
            "stock": {
                "shape": { "box": { "min": [0, 0, 0], "max": [20, 20, 15] } },
                "material": "aluminium"
            },
            "wcs": {
                "register": "G54",
                "origin": { "stock_corner": { "x": "min", "y": "min", "z": "top" } }
            },
            "operations": [op]
        }]
    });
    vec![
        ("j/tapped.stl", stl),
        ("j/job.json", serde_json::to_vec_pretty(&job).unwrap()),
    ]
}

fn call(files: &[(&'static str, Vec<u8>)], id: &str) -> Result<Value, crate::CommandError> {
    let mut ctx = crate::tests::ctx_with(files);
    crate::Registry::new().invoke(&mut ctx, id, json!({ "path": "j/job.json" }))
}

fn run(files: &[(&'static str, Vec<u8>)]) -> crate::CommandError {
    call(files, "job.run").unwrap_err()
}

fn pointer(e: &crate::CommandError) -> String {
    match &e.location {
        Some(crate::Location::File { pointer, .. }) => pointer.clone().unwrap_or_default(),
        other => format!("{other:?}"),
    }
}

/// End to end: `job.validate` takes a thread on a mesh part's faces, and `job.run` checks its
/// target before planning: a contradicting side is `invalid_job` at the side, an entry off the
/// mesh at the entry, a bottom below the faces at the height. (A valid target is planned, and
/// verified once the reference derives the thread from the faces, M5.55.)
#[test]
fn job_run_checks_the_target_before_planning() {
    let ok = stl_job(json!([BORE]), |_| {});
    call(&ok, "job.validate").unwrap();
    let e = run(&stl_job(json!([BORE]), |op| {
        op["kind"]["thread"]["side"] = json!("external");
    }));
    assert_eq!(e.code, "invalid_job", "{e}");
    assert!(
        pointer(&e).ends_with("/operations/0/kind/thread/side"),
        "{e:?}"
    );
    let e = run(&stl_job(json!([BORE, 99_999]), |_| {}));
    assert_eq!(e.code, "invalid_job", "{e}");
    assert!(pointer(&e).ends_with("/geometry/select/faces/1"), "{e:?}");
    let e = run(&stl_job(json!([BORE]), |op| {
        op["heights"] = json!({ "bottom": -14 });
    }));
    assert_eq!(e.code, "invalid_job", "{e}");
    assert!(
        pointer(&e).ends_with("/operations/0/heights/bottom"),
        "{e:?}"
    );
}

/// M5.54: the strategy cuts a thread on a mesh's bore exactly as on a drawing's circle of the
/// bore's diameter at its axis: the same program, move for move, with the heights the faces
/// give (the bore's floor −12 and its top 0 in the workpiece frame) written into the drawing's
/// job. The strategy's own reading of the target agrees (one thread, its crest at the bore).
#[test]
fn a_thread_on_a_bore_is_cut_as_on_its_circle() {
    let rc = 2.46 / pathcraft_geom::m::cos(std::f64::consts::PI / 256.0);
    let on_faces = stl_job(json!([BORE]), |_| {});
    let dxf = crate::corpus_tests::dxf(4, &[], &[(10.0, 10.0, rc)]).into_bytes();
    let mut job: Value = serde_json::from_slice(&on_faces[1].1).unwrap();
    job["parts"] = json!([{
        "id": "tapped",
        "source": { "path": "plate.dxf", "sha256": sha256::hex(&dxf), "format": "dxf" },
        "transform": [[1, 0, 0, 0], [0, 1, 0, 0], [0, 0, 1, 15]]
    }]);
    let op = &mut job["setups"][0]["operations"][0];
    op["geometry"] = json!({ "part": "tapped" });
    op["heights"] = json!({ "bottom": -12, "top": 0 });
    let on_circle = vec![
        ("j/plate.dxf", dxf),
        ("j/job.json", serde_json::to_vec_pretty(&job).unwrap()),
    ];
    let program = |files: &[(&'static str, Vec<u8>)]| {
        let ctx = crate::tests::ctx_with(files);
        let source = crate::load::JobSource {
            path: Some("j/job.json".into()),
            job: None,
            session: false,
        };
        let loaded = crate::load::load_job(&ctx, &source).unwrap();
        let g = crate::pipeline::generate(&ctx, &loaded, None).unwrap_or_else(|e| panic!("{e}"));
        format!("{:?}", g.program)
    };
    let (a, b) = (program(&on_faces), program(&on_circle));
    assert!(a.contains("Arc"), "{a}");
    // The STL's vertices are f32: the fitted axis lies within 1e-7 mm of the drawn centre, so
    // every number is compared at 1e-5 mm.
    assert_eq!(rounded(&a), rounded(&b));
}

/// `text` with every number in it rounded to 5 decimals (−0 as 0).
fn rounded(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut num = String::new();
    let flush = |num: &mut String, out: &mut String| {
        if num.is_empty() {
            return;
        }
        match num.parse::<f64>() {
            Ok(x) if num.contains('.') => {
                let r = format!("{:.5}", x);
                out.push_str(if r == "-0.00000" { "0.00000" } else { &r });
            }
            _ => out.push_str(num),
        }
        num.clear();
    };
    for ch in text.chars() {
        let continues = ch.is_ascii_digit()
            || ch == '.'
            || (ch == '-' && num.is_empty())
            || ((ch == 'e' || ch == '-') && !num.is_empty() && num.contains('.'));
        if continues {
            num.push(ch);
        } else {
            flush(&mut num, &mut out);
            out.push(ch);
        }
    }
    flush(&mut num, &mut out);
    out
}

/// M5.55: the verification reference reads a thread on a mesh part's faces by itself
/// (`pathcraft_reference::thread::setup_threads`, D33), from the part `picked_solids` hands it
/// (as `thread_specs` does), and agrees with the engine's own reading of the target
/// ([`thread_target`]): the bore's axis, its diameter as the crest (above `D₁`), and the
/// thread's range from the faces' extent.
#[test]
fn the_reference_reads_a_thread_on_faces_as_the_engine_does() {
    let block = bored_block(2.5);
    let stl = pathcraft_mesh::stl::write_binary(&block);
    let files = {
        let mut f = stl_job(json!([BORE]), |_| {});
        let mut job: Value = serde_json::from_slice(&f[1].1).unwrap();
        job["parts"][0]["source"]["sha256"] = json!(sha256::hex(&stl));
        job["setups"][0]["operations"][0]["geometry"]["faces_sha256"] = json!(sha256::hex(&stl));
        f[0].1 = stl.clone();
        f[1].1 = serde_json::to_vec_pretty(&job).unwrap();
        f
    };
    let ctx = crate::tests::ctx_with(&files);
    let loaded = crate::load::load_job(
        &ctx,
        &crate::load::JobSource {
            path: Some("j/job.json".into()),
            job: None,
            session: false,
        },
    )
    .unwrap();
    let parts = crate::pipeline::load_parts(&ctx, &loaded, &mut Vec::new()).unwrap();
    let origin = Vec3::new(0.0, 0.0, 15.0);
    let solids = crate::pipeline::picked_solids(Some(&ctx), &loaded, 0, &parts, origin, &|op| {
        matches!(op.kind, pathcraft_job::OpKind::Thread(_))
    })
    .unwrap();
    let (mesh, runs, step, edges) = solids.get("tapped").unwrap();
    assert!(runs.is_empty() && !step);
    let view = |_: &str| {
        Some(pathcraft_reference::PartView {
            curves: None,
            top: 0.0,
            solid: Some(pathcraft_reference::SolidView {
                mesh,
                faces: pathcraft_reference::faces::PartFaces::Mesh(mesh),
                edges,
            }),
        })
    };
    let threads = pathcraft_reference::thread::setup_threads(&loaded.job, 0, &view, 0.0).unwrap();
    assert_eq!(threads.len(), 1);
    let r = &threads[0];
    // The engine's reading of the same part as loaded (the STL's single-precision corners).
    let e = target(
        "internal",
        mesh,
        &mesh_faces(mesh),
        &[BORE],
        Heights::default(),
    )
    .unwrap();
    let c = e.cylinder;
    assert!((r.axis_point[0] - c.base.x).abs() < 1e-9, "{r:?} {c:?}");
    assert!((r.axis_point[1] - c.base.y).abs() < 1e-9, "{r:?} {c:?}");
    assert!((r.crest_d - c.diameter).abs() < 1e-9, "{r:?} {c:?}");
    let c0 = 0.0625 + 0.6 * pathcraft_geom::m::tan(std::f64::consts::PI / 6.0);
    assert!((r.z_lo - (e.bottom + c0 - 0.5)).abs() < 1e-9, "{r:?} {e:?}");
    assert!((r.z_hi - e.top).abs() < 1e-9, "{r:?} {e:?}");
}

/// A wall of `n` flats round a circle of radius `r` about +Z through (10, 10), from z = −12 to
/// 0, of which only the flats `flats` are built: facing away from the axis (`boss`) or at it.
fn arc_wall(r: f64, n: usize, flats: std::ops::Range<usize>, boss: bool) -> Mesh {
    use pathcraft_geom::m;
    let at = |k: usize, z: f64| {
        let a = std::f64::consts::TAU * k as f64 / n as f64;
        Vec3::new(10.0 + r * m::cos(a), 10.0 + r * m::sin(a), z)
    };
    let (mut verts, mut tris) = (Vec::new(), Vec::new());
    for k in flats {
        let i = verts.len() as u32;
        verts.extend([at(k, -12.0), at(k + 1, -12.0), at(k + 1, 0.0), at(k, 0.0)]);
        if boss {
            tris.extend([[i, i + 1, i + 2], [i, i + 2, i + 3]]);
        } else {
            tris.extend([[i, i + 2, i + 1], [i, i + 3, i + 2]]);
        }
    }
    Mesh::new(verts, tris).unwrap()
}

/// A thread is a full helix: faces that are only part of a cylinder (a rounded corner's quarter
/// boss, half a hole, a ring with flats missing) are refused at the selection, saying how much
/// they cover, before anything is planned; a closed ring passes however coarse its flats are
/// (the gap is measured against the flats' own width).
#[test]
fn faces_that_do_not_close_the_circle_are_refused() {
    for (what, mesh, side, covered) in [
        (
            "quarter boss",
            arc_wall(3.0, 64, 0..16, true),
            "external",
            "90.0°",
        ),
        (
            "half hole",
            arc_wall(2.6, 64, 0..32, false),
            "internal",
            "180.0°",
        ),
        (
            "ring missing three flats",
            arc_wall(3.0, 24, 0..21, true),
            "external",
            "315.0°",
        ),
    ] {
        let faces = mesh_faces(&mesh);
        let e = target(side, &mesh, &faces, &[0], Heights::default()).unwrap_err();
        assert_eq!(e.code, crate::code::INVALID_JOB, "{what}: {e:?}");
        assert_eq!(e.at, "/geometry/select/faces", "{what}");
        assert!(
            e.message.contains(&format!("covers only {covered}")),
            "{what}: {e:?}"
        );
    }
    // Closed rings, coarse and fine, hole and boss, are targets.
    for (n, boss, side) in [
        (24, true, "external"),
        (24, false, "internal"),
        (256, true, "external"),
        (256, false, "internal"),
    ] {
        let mesh = arc_wall(if boss { 2.95 } else { 2.55 }, n, 0..n, boss);
        let faces = mesh_faces(&mesh);
        let t = target(side, &mesh, &faces, &[0], Heights::default());
        assert!(t.is_ok(), "{n} flats, boss {boss}: {t:?}");
    }
}
