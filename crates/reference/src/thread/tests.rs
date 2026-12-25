use super::*;
use pathcraft_geom::Polyline;
use pathcraft_geom::Vec2;
use pathcraft_geom::Vertex;
use std::collections::BTreeMap;

const MACHINE: &str = include_str!("../../../../machines/generic-grbl-300x300.json");

/// The M6×1 thread mill of the contract's example: crest Ø 3.2 with a 0.125 flat, neck Ø 2.
const MILL: &str = r#"{ "kind": "thread_mill", "d": 3.2, "form_angle": 60, "crest_flat": 0.125,
    "teeth": 1, "neck_d": 2, "neck_len": 15 }"#;

/// A job on a drawing with one `thread` operation of `thread` (JSON, the operation's
/// `kind.thread`), `heights` (JSON) and the thread mill `cutter` (JSON).
fn job_with(thread: &str, heights: &str, cutter: &str) -> Job {
    let m = pathcraft_job::Machine::from_json(MACHINE).unwrap();
    let machines = BTreeMap::from([(m.id.clone(), m)]);
    let text = format!(
        r#"{{
        "schema": "pathcraft.job/1",
        "meta": {{ "name": "plate" }},
        "machine": {{ "ref": {{ "id": "generic-grbl-300x300" }} }},
        "tools": [{{
            "id": "tm",
            "tool": {{
                "number": 2, "name": "thread mill", "cutter": {cutter},
                "flute_length": 5, "shank_d": 4, "stickout": 30, "gauge_length": 50,
                "flutes": 3, "center_cutting": false
            }}
        }}],
        "parts": [{{
            "id": "plate",
            "source": {{ "path": "plate.dxf", "sha256": "{}", "format": "dxf" }}
        }}],
        "setups": [{{
            "id": "top",
            "stock": {{
                "shape": {{ "box": {{ "min": [0, 0, 0], "max": [100, 60, 21] }} }},
                "material": "aluminium"
            }},
            "wcs": {{ "register": "G54", "origin": {{ "stock_corner": {{ "x": "min", "y": "min", "z": "top" }} }} }},
            "operations": [{{
                "id": "op-1",
                "tool": "tm",
                "kind": {{ "thread": {thread} }},
                "feeds": {{ "rpm": 18000, "cut": 300, "plunge": 300 }},
                "heights": {heights}
            }}]
        }}]
    }}"#,
        "0".repeat(64)
    );
    Job::from_json(&text, &machines).unwrap()
}

fn job(thread: &str) -> Job {
    job_with(thread, r#"{ "bottom": -10 }"#, MILL)
}

/// A full circle of diameter `d` about `(x, y)`, two half arcs.
fn circle(x: f64, y: f64, d: f64) -> Polyline {
    let r = 0.5 * d;
    Polyline::new(
        vec![
            Vertex::arc(Vec2::new(x + r, y), 1.0),
            Vertex::arc(Vec2::new(x - r, y), 1.0),
        ],
        true,
    )
    .unwrap()
}

fn square(x: f64, y: f64, a: f64) -> Polyline {
    let v = |x, y| Vertex::line(Vec2::new(x, y));
    Polyline::new(
        vec![v(x, y), v(x + a, y), v(x + a, y + a), v(x, y + a)],
        true,
    )
    .unwrap()
}

fn threads(job: &Job, curves: &[Polyline]) -> Result<Vec<Thread>, Error> {
    let view = |_: &str| {
        Some(PartView {
            curves: Some(curves),
            top: 0.0,
            solid: None,
        })
    };
    setup_threads(job, 0, &view, 0.0)
}

/// The contract's example: `c₀ = 0.0625 + 0.6·tan 30°`.
fn c0() -> f64 {
    0.0625 + 0.6 * m::tan(std::f64::consts::PI / 6.0)
}

fn near(a: [f64; 3], b: [f64; 3]) -> bool {
    a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-9)
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-12
}

/// `x mod p` in `[0, p)`.
fn modp(x: f64, p: f64) -> f64 {
    x.rem_euclid(p)
}

#[test]
fn the_contracts_m6_example_is_pinned() {
    let t = threads(
        &job(r#"{ "major_d": 6, "pitch": 1 }"#),
        &[circle(10.0, 20.0, 5.0)],
    )
    .unwrap();
    assert_eq!(t.len(), 1);
    let t = &t[0];
    assert!((c0() - 0.408_91).abs() < 1e-5, "{}", c0());
    assert!(near(t.axis_point, [10.0, 20.0, 0.0]), "{:?}", t.axis_point);
    assert_eq!(t.axis_dir, [0.0, 0.0, 1.0]);
    assert_eq!((t.major_d, t.pitch), (6.0, 1.0));
    assert_eq!((t.hand, t.side), (ThreadHand::Right, ThreadSide::Internal));
    assert!((t.z_lo - -10.0911).abs() < 1e-4, "{}", t.z_lo);
    assert!(close(t.z_lo, -10.0 + c0() - 0.5));
    // The stock top, heights.top's default.
    assert_eq!(t.z_hi, 0.0);
    assert!(
        (modp(t.phase_z, 1.0) - modp(-0.0911, 1.0)).abs() < 1e-4,
        "{}",
        t.phase_z
    );
    assert!(close(modp(t.phase_z, 1.0), modp(-10.0 + c0() + 0.5, 1.0)));
    assert_eq!(t.operation, "/setups/0/operations/0");
    assert_eq!(t.curve, 0);
}

#[test]
fn internal_and_external_left_and_right_threads() {
    // Internal: the hole's circle, groove (major flat) centred on z_c, minor flat half a
    // pitch away. External: the boss's circle, groove (minor flat) centred on z_c.
    for (side, dia, phase_off) in [("internal", 6.5, -0.75), ("external", 7.9, 0.0)] {
        for hand in ["right", "left"] {
            let j = job_with(
                &format!(r#"{{ "major_d": 8, "pitch": 1.5, "side": "{side}", "hand": "{hand}" }}"#),
                r#"{ "bottom": -6, "top": -1 }"#,
                MILL,
            );
            let t = threads(&j, &[circle(30.0, 15.0, dia)]).unwrap();
            assert_eq!(t.len(), 1, "{side} {hand}");
            let t = &t[0];
            let z_c = -6.0 + c0();
            assert!(near(t.axis_point, [30.0, 15.0, 0.0]), "{:?}", t.axis_point);
            assert!(close(t.z_lo, z_c - 0.75), "{side} {hand}: {}", t.z_lo);
            assert_eq!(t.z_hi, -1.0);
            assert!(
                close(t.phase_z, z_c + phase_off),
                "{side} {hand}: {}",
                t.phase_z
            );
            let want_side = if side == "internal" {
                ThreadSide::Internal
            } else {
                ThreadSide::External
            };
            let want_hand = if hand == "right" {
                ThreadHand::Right
            } else {
                ThreadHand::Left
            };
            assert_eq!((t.side, t.hand), (want_side, want_hand));
        }
    }
}

#[test]
fn a_rounded_crest_sets_c0_from_its_tangent_circle() {
    let rounded = r#"{ "kind": "thread_mill", "d": 3.2, "form_angle": 60, "crest_r": 0.1,
        "teeth": 1, "neck_d": 2, "neck_len": 15 }"#;
    let j = job_with(
        r#"{ "major_d": 6, "pitch": 1 }"#,
        r#"{ "bottom": -10 }"#,
        rounded,
    );
    let t = threads(&j, &[circle(0.0, 0.0, 5.0)]).unwrap();
    let half = std::f64::consts::PI / 6.0;
    let e = 0.1 * (1.0 / m::cos(half) - m::tan(half));
    // The crest's circle, centred at (R − ρ꜀, 0) in (ρ, s), touches the flank
    // s = e + t·(R − ρ): its distance (t·ρ꜀ + e)/√(1 + t²) from that line is ρ꜀.
    let t_ = m::tan(half);
    assert!(close((t_ * 0.1 + e) / (1.0 + t_ * t_).sqrt(), 0.1));
    assert!(close(t[0].z_lo, -10.0 + e + 0.6 * m::tan(half) - 0.5));
}

#[test]
fn a_multi_form_tool_takes_its_lowest_tooth() {
    let multi = r#"{ "kind": "thread_mill", "d": 3.2, "form_angle": 60, "crest_flat": 0.125,
        "teeth": 4, "pitch": 1, "neck_d": 2, "neck_len": 15 }"#;
    let j = job_with(
        r#"{ "major_d": 6, "pitch": 1 }"#,
        r#"{ "bottom": -10 }"#,
        multi,
    );
    let t = threads(&j, &[circle(0.0, 0.0, 5.0)]).unwrap();
    assert!(close(t[0].z_lo, -10.0 + c0() - 0.5));
}

#[test]
fn every_circle_counts_and_other_curves_are_skipped() {
    let j = job(r#"{ "major_d": 6, "pitch": 1 }"#);
    let curves = [
        circle(10.0, 10.0, 5.0),
        square(30.0, 30.0, 5.0),
        circle(50.0, 10.0, 5.1),
    ];
    let t = threads(&j, &curves).unwrap();
    assert_eq!(t.iter().map(|t| t.curve).collect::<Vec<_>>(), vec![0, 2]);
    assert!(near(t[0].axis_point, [10.0, 10.0, 0.0]));
    assert!(near(t[1].axis_point, [50.0, 10.0, 0.0]));
}

#[test]
fn the_diameter_filter_skips_circles_outside_it() {
    let j = job(r#"{ "major_d": 6, "pitch": 1, "diameters": [5.05, 5.2] }"#);
    let curves = [circle(10.0, 10.0, 5.0), circle(50.0, 10.0, 5.1)];
    let t = threads(&j, &curves).unwrap();
    assert_eq!(t.iter().map(|t| t.curve).collect::<Vec<_>>(), vec![1]);
}

#[test]
fn no_circle_left_is_nothing_to_cut() {
    let j = job(r#"{ "major_d": 6, "pitch": 1 }"#);
    let e = threads(&j, &[square(0.0, 0.0, 5.0)]).unwrap_err();
    assert_eq!(e.code, code::NOTHING_TO_CUT, "{e:?}");
    assert_eq!(e.pointer, "/setups/0/operations/0/geometry/select");
    let j = job(r#"{ "major_d": 6, "pitch": 1, "diameters": [1, 2] }"#);
    let e = threads(&j, &[circle(0.0, 0.0, 5.0)]).unwrap_err();
    assert_eq!(e.code, code::NOTHING_TO_CUT, "{e:?}");
    let e = threads(&j, &[]).unwrap_err();
    assert_eq!(e.code, code::NOTHING_TO_CUT, "{e:?}");
}

/// D116: the crest ends at the drawn diameter. Inside a hole at `max(D₁, drawn)`, so a hole
/// drawn above `D₁` (a 6H nut's minor diameter is 4.917–5.153) keeps its bore, and one drawn
/// just below `D₁` for rounding keeps the basic crest. Around a boss at `min(D, drawn)`, so a
/// stud drawn below `D` (a 6g bolt's major diameter is 5.794–5.974) keeps its blank, and one
/// drawn just above `D` keeps the basic crest.
#[test]
fn the_crest_ends_at_the_drawn_diameter() {
    let d1 = minor_d(6.0, 1.0);
    let int = job(r#"{ "major_d": 6, "pitch": 1 }"#);
    let ext = job(r#"{ "major_d": 6, "pitch": 1, "side": "external" }"#);
    for (j, dia, crest) in [
        (&int, 5.05, 5.05),
        (&int, 5.9, 5.9),
        (&int, 4.917, d1),
        (&int, d1, d1),
        (&ext, 5.9, 5.9),
        (&ext, 5.0, 5.0),
        (&ext, 6.009, 6.0),
        (&ext, 6.0, 6.0),
    ] {
        let t = threads(j, &[circle(0.0, 0.0, dia)]).unwrap();
        assert_eq!(t.len(), 1, "{dia}");
        assert!(close(t[0].crest_d, crest), "{dia}: {}", t[0].crest_d);
        assert!(
            (d1..=6.0).contains(&t[0].crest_d),
            "{dia}: {}",
            t[0].crest_d
        );
        assert_eq!(t[0].major_d, 6.0);
    }
}

/// D116 (c): the deepest root the reference states, the values the owner decided: a nut's
/// at `D + H/4`, where the flanks meet, a bolt's at `d₃ = D₁ − H/6` (M6×1: 6.2165 and 4.7731).
#[test]
fn the_root_may_lie_deeper_down_to_its_limit() {
    let h = 0.75f64.sqrt();
    let d1 = minor_d(6.0, 1.0);
    let int = job(r#"{ "major_d": 6, "pitch": 1 }"#);
    let ext = job(r#"{ "major_d": 6, "pitch": 1, "side": "external" }"#);
    let t = threads(&int, &[circle(0.0, 0.0, 5.0)]).unwrap();
    assert!(close(t[0].root_d, 6.0 + 0.25 * h), "{}", t[0].root_d);
    assert!((t[0].root_d - 6.216_506).abs() < 1e-6, "{}", t[0].root_d);
    let t = threads(&ext, &[circle(0.0, 0.0, 6.0)]).unwrap();
    assert!(close(t[0].root_d, d1 - h / 6.0), "{}", t[0].root_d);
    assert!((t[0].root_d - 4.773_130).abs() < 1e-6, "{}", t[0].root_d);
}

#[test]
fn a_circle_that_does_not_fit_the_thread_is_refused() {
    // M6×1: D₁ = 4.91747. A hole in [D₁ − 0.01, 6), a boss in (D₁, 6.01].
    let d1 = minor_d(6.0, 1.0);
    assert!((d1 - 4.917_468).abs() < 1e-6, "{d1}");
    let int = job(r#"{ "major_d": 6, "pitch": 1 }"#);
    let ext = job(r#"{ "major_d": 6, "pitch": 1, "side": "external" }"#);
    // The contract's rounding case: an M6 hole drawn at 4.917.
    assert!(threads(&int, &[circle(0.0, 0.0, 4.917)]).is_ok());
    assert!(threads(&int, &[circle(0.0, 0.0, d1 - 0.009)]).is_ok());
    assert!(threads(&ext, &[circle(0.0, 0.0, 6.009)]).is_ok());
    for (j, dia) in [(&int, d1 - 0.011), (&int, 6.0), (&ext, d1), (&ext, 6.011)] {
        let e = threads(j, &[circle(0.0, 0.0, dia)]).unwrap_err();
        assert_eq!(e.code, code::INVALID_VALUE, "{dia}: {e:?}");
        assert_eq!(e.pointer, "/setups/0/operations/0/geometry/select");
        assert!(e.message.contains("curve 0"), "{}", e.message);
    }
}

#[test]
fn a_tool_axis_other_than_plus_z_is_unsupported() {
    for axis in [[1.0, 0.0, 0.0], [0.0, 0.0, -1.0], [0.0, 0.6, 0.8]] {
        let mut j = job(r#"{ "major_d": 6, "pitch": 1 }"#);
        j.setups[0].operations[0].tool_axis = ToolAxis::Fixed(axis);
        let e = threads(&j, &[circle(0.0, 0.0, 5.0)]).unwrap_err();
        assert_eq!(e.code, code::UNSUPPORTED_AXIS_MODE, "{axis:?}: {e:?}");
        assert_eq!(e.pointer, "/setups/0/operations/0/tool_axis");
    }
    let mut j = job(r#"{ "major_d": 6, "pitch": 1 }"#);
    j.setups[0].operations[0].tool_axis = ToolAxis::Wrapped {
        joint: "A".into(),
        radius: None,
    };
    let e = threads(&j, &[circle(0.0, 0.0, 5.0)]).unwrap_err();
    assert_eq!(e.code, code::UNSUPPORTED_AXIS_MODE, "{e:?}");
}

#[test]
fn what_the_reference_cannot_read_is_refused() {
    let base = || job(r#"{ "major_d": 6, "pitch": 1 }"#);
    let one = [circle(0.0, 0.0, 5.0)];
    // No heights.bottom: the tip's lowest point fixes the phase.
    let mut j = base();
    j.setups[0].operations[0].heights.bottom = None;
    let e = threads(&j, &one).unwrap_err();
    assert_eq!(
        (e.code, e.pointer.as_str()),
        (code::INVALID_JOB, "/setups/0/operations/0/heights/bottom")
    );
    // A thread that would be empty.
    let mut j = base();
    j.setups[0].operations[0].heights.top = Some(-10.1);
    let e = threads(&j, &one).unwrap_err();
    assert_eq!(
        (e.code, e.pointer.as_str()),
        (code::INVALID_JOB, "/setups/0/operations/0/heights")
    );
    // Non-finite numbers.
    let mut j = base();
    j.setups[0].operations[0].heights.top = Some(f64::NAN);
    assert_eq!(threads(&j, &one).unwrap_err().code, code::INVALID_VALUE);
    let mut j = base();
    if let OpKind::Thread(t) = &mut j.setups[0].operations[0].kind {
        t.pitch = f64::INFINITY;
    }
    assert_eq!(threads(&j, &one).unwrap_err().code, code::INVALID_VALUE);
    // No drawing.
    let view = |_: &str| {
        Some(PartView {
            curves: None,
            top: 0.0,
            solid: None,
        })
    };
    let e = setup_threads(&base(), 0, &view, 0.0).unwrap_err();
    assert_eq!(e.pointer, "/setups/0/operations/0/geometry/part");
    // No stock top to default to.
    let view = |_: &str| {
        Some(PartView {
            curves: Some(&one),
            top: 0.0,
            solid: None,
        })
    };
    let e = setup_threads(&base(), 0, &view, f64::NAN).unwrap_err();
    assert_eq!(e.pointer, "/setups/0/operations/0/heights/top");
    // A tool that is no thread mill, or one whose fields do not make a tooth.
    let mut j = base();
    j.tools[0].tool.cutter = Cutter::Flat { d: 3.0 };
    let e = threads(&j, &one).unwrap_err();
    assert_eq!(
        (e.code, e.pointer.as_str()),
        (code::INVALID_VALUE, "/setups/0/operations/0/tool")
    );
    for edit in [
        (|c: &mut Cutter| {
            if let Cutter::ThreadMill { crest_r, .. } = c {
                *crest_r = Some(0.1);
            }
        }) as fn(&mut Cutter),
        |c| {
            if let Cutter::ThreadMill { crest_flat, .. } = c {
                *crest_flat = None;
            }
        },
        |c| {
            if let Cutter::ThreadMill { neck_d, .. } = c {
                *neck_d = 3.2;
            }
        },
        |c| {
            if let Cutter::ThreadMill { form_angle, .. } = c {
                *form_angle = f64::NAN;
            }
        },
    ] {
        let mut j = base();
        edit(&mut j.tools[0].tool.cutter);
        let e = threads(&j, &one).unwrap_err();
        assert_eq!(e.code, code::INVALID_VALUE, "{e:?}");
    }
    let mut j = base();
    j.tools[0].tool.measured_d = Some(3.19);
    assert_eq!(threads(&j, &one).unwrap_err().code, code::INVALID_VALUE);
    let mut j = base();
    j.setups[0].operations[0].tool = "nope".into();
    assert_eq!(threads(&j, &one).unwrap_err().code, code::UNKNOWN_REFERENCE);
}

#[test]
fn disabled_operations_and_other_kinds_give_no_thread() {
    let mut j = job(r#"{ "major_d": 6, "pitch": 1 }"#);
    j.setups[0].operations[0].enabled = false;
    assert_eq!(threads(&j, &[]).unwrap(), vec![]);
    let view = |_: &str| None;
    assert_eq!(setup_threads(&j, 7, &view, 0.0).unwrap(), vec![]);
}

// ---------------------------------------------------------------------------------------------
// A thread on a 3D part's faces (D139, M5.55).

/// A tessellated cylinder wall about `(cx, cy)`, radius `r`, from `z0` to `z1`, `n` facets: a
/// hole's (normals at the axis) or a boss's (away from it). Then a plane quad beside it, so the
/// faces as STEP runs are `[2n, 2]`: face 0 the wall, face 1 the plane.
fn wall_mesh(c: (f64, f64), r: f64, z: (f64, f64), n: usize, hole: bool) -> pathcraft_mesh::Mesh {
    use pathcraft_geom::Vec3;
    let mut verts = Vec::new();
    for k in 0..n {
        let a = std::f64::consts::TAU * k as f64 / n as f64;
        let (x, y) = (c.0 + r * m::cos(a), c.1 + r * m::sin(a));
        verts.push(Vec3::new(x, y, z.0));
        verts.push(Vec3::new(x, y, z.1));
    }
    let mut tris = Vec::new();
    for k in 0..n {
        let (b0, t0) = (2 * k as u32, 2 * k as u32 + 1);
        let (b1, t1) = (2 * ((k + 1) % n) as u32, 2 * ((k + 1) % n) as u32 + 1);
        if hole {
            tris.push([b0, t1, b1]);
            tris.push([b0, t0, t1]);
        } else {
            tris.push([b0, b1, t1]);
            tris.push([b0, t1, t0]);
        }
    }
    let q = verts.len() as u32;
    for (x, y) in [(50.0, 0.0), (60.0, 0.0), (60.0, 10.0), (50.0, 10.0)] {
        verts.push(Vec3::new(x, y, z.1));
    }
    tris.push([q, q + 1, q + 2]);
    tris.push([q, q + 2, q + 3]);
    pathcraft_mesh::Mesh::new(verts, tris).unwrap()
}

/// A job with one `thread` (`thread`, JSON) on a 3D part's faces `faces`, with `heights`
/// (bottom, top).
fn faces_job(thread: &str, faces: &[u32], heights: (Option<f64>, Option<f64>)) -> Job {
    let mut j = job_with(thread, r#"{ "bottom": -10 }"#, MILL);
    j.setups[0].operations[0].heights.bottom = heights.0;
    j.setups[0].operations[0].heights.top = heights.1;
    j.parts[0].source.path = "plate.step".into();
    j.parts[0].source.format = pathcraft_job::PartFormat::Step;
    j.parts[0].source.sha256 = "a".repeat(64);
    let op = &mut j.setups[0].operations[0];
    op.geometry.select = pathcraft_job::Selection::Faces(faces.to_vec());
    op.geometry.faces_sha256 = Some("a".repeat(64));
    j
}

/// The threads of `job` on the part's solid `mesh`, its faces as STEP runs `runs` (or, with
/// `None`, as a mesh part's).
fn solid_threads(
    job: &Job,
    mesh: &pathcraft_mesh::Mesh,
    runs: Option<&[usize]>,
) -> Result<Vec<Thread>, Error> {
    let faces = match runs {
        Some(face_runs) => crate::faces::PartFaces::Step {
            face_runs,
            triangles: mesh.triangle_count(),
        },
        None => crate::faces::PartFaces::Mesh(mesh),
    };
    let view = |_: &str| {
        Some(PartView {
            curves: None,
            top: 0.0,
            solid: Some(crate::SolidView {
                mesh,
                faces,
                edges: &[],
            }),
        })
    };
    setup_threads(job, 0, &view, 0.0)
}

/// The fields a thread on faces shares with the drawn circle's (all but `curve`).
fn same_thread(a: &Thread, b: &Thread) {
    assert!(near(a.axis_point, b.axis_point), "{a:?} {b:?}");
    assert_eq!(a.axis_dir, b.axis_dir);
    assert!((a.crest_d - b.crest_d).abs() < 1e-9, "{a:?} {b:?}");
    for (x, y) in [(a.z_lo, b.z_lo), (a.z_hi, b.z_hi), (a.phase_z, b.phase_z)] {
        assert!((x - y).abs() < 1e-9, "{a:?} {b:?}");
    }
    assert_eq!(
        (a.major_d, a.pitch, a.hand, a.side),
        (b.major_d, b.pitch, b.hand, b.side)
    );
}

/// D139: a hole's wall and a boss's, picked as faces, give the thread a drawn circle of the
/// same diameter gives, their heights the faces' extent; given heights inside it are taken.
#[test]
fn a_thread_on_a_cylinders_faces_is_the_drawn_circles_thread() {
    let runs = [128usize, 2];
    for (side, hole, dia) in [("internal", true, 5.0), ("external", false, 5.9)] {
        let thread = format!(r#"{{ "major_d": 6, "pitch": 1, "side": "{side}" }}"#);
        let mesh = wall_mesh((10.0, 20.0), 0.5 * dia, (-10.0, 0.0), 64, hole);
        let got =
            solid_threads(&faces_job(&thread, &[0], (None, None)), &mesh, Some(&runs)).unwrap();
        let drawn = threads(
            &job_with(&thread, r#"{ "bottom": -10, "top": 0 }"#, MILL),
            &[circle(10.0, 20.0, dia)],
        )
        .unwrap();
        assert_eq!(got.len(), 1);
        same_thread(&got[0], &drawn[0]);
        // A mesh part names the whole tessellated wall by one of its triangles.
        let got = solid_threads(&faces_job(&thread, &[37], (None, None)), &mesh, None).unwrap();
        same_thread(&got[0], &drawn[0]);
        // Heights given inside the faces' extent.
        let got = solid_threads(
            &faces_job(&thread, &[0], (Some(-8.0), Some(-1.0))),
            &mesh,
            Some(&runs),
        )
        .unwrap();
        let drawn = threads(
            &job_with(&thread, r#"{ "bottom": -8, "top": -1 }"#, MILL),
            &[circle(10.0, 20.0, dia)],
        )
        .unwrap();
        same_thread(&got[0], &drawn[0]);
    }
}

/// D139, M5.55: faces that miss the thread are caught, each at its place: a hole too small for
/// M6 (Ø 4.0), faces that are not one cylinder, a side the faces contradict, heights outside the
/// faces, a cylinder about another axis, and no solid to read.
#[test]
fn faces_that_miss_the_thread_are_refused() {
    let runs = [128usize, 2];
    let m6 = r#"{ "major_d": 6, "pitch": 1 }"#;
    let hole = wall_mesh((10.0, 20.0), 2.5, (-10.0, 0.0), 64, true);
    let small = wall_mesh((10.0, 20.0), 2.0, (-10.0, 0.0), 64, true);
    let e = solid_threads(&faces_job(m6, &[0], (None, None)), &small, Some(&runs)).unwrap_err();
    assert_eq!(e.code, code::INVALID_VALUE, "{e:?}");
    assert!(e.message.contains("does not fit"), "{}", e.message);
    let e = solid_threads(&faces_job(m6, &[0, 1], (None, None)), &hole, Some(&runs)).unwrap_err();
    assert_eq!(e.code, code::INVALID_JOB, "{e:?}");
    assert!(e.message.contains("not one cylinder"), "{}", e.message);
    let ext = r#"{ "major_d": 6, "pitch": 1, "side": "external" }"#;
    let e = solid_threads(&faces_job(ext, &[0], (None, None)), &hole, Some(&runs)).unwrap_err();
    assert_eq!(e.code, code::INVALID_JOB);
    assert_eq!(e.pointer, "/setups/0/operations/0/kind/thread/side");
    let e = solid_threads(
        &faces_job(m6, &[0], (Some(-11.0), None)),
        &hole,
        Some(&runs),
    )
    .unwrap_err();
    assert_eq!(e.pointer, "/setups/0/operations/0/heights/bottom", "{e:?}");
    let e = solid_threads(&faces_job(m6, &[2], (None, None)), &hole, Some(&runs)).unwrap_err();
    assert_eq!(e.pointer, "/setups/0/operations/0/geometry/select/faces/0");
    // The same wall about X.
    let tilted = pathcraft_mesh::Mesh::new(
        hole.vertices()
            .iter()
            .map(|p| pathcraft_geom::Vec3::new(p.z, p.y, p.x))
            .collect(),
        hole.triangles().to_vec(),
    )
    .unwrap();
    let e = solid_threads(&faces_job(m6, &[0], (None, None)), &tilted, Some(&runs)).unwrap_err();
    assert_eq!(e.code, code::UNSUPPORTED_AXIS_MODE, "{e:?}");
    let view = |_: &str| {
        Some(PartView {
            curves: None,
            top: 0.0,
            solid: None,
        })
    };
    let e = setup_threads(&faces_job(m6, &[0], (None, None)), 0, &view, 0.0).unwrap_err();
    assert_eq!(e.code, code::UNSUPPORTED, "{e:?}");
}
