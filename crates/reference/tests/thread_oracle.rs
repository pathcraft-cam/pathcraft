//! A thread mill's program judged against the thread `pathcraft-reference` derives from its job
//! (docs/oracle.md §2c item 4, M5.42b): a program that keeps the job's contract (every pass's
//! tip passes `heights.bottom`, modulo P, on +X) passes, and a generator's mistakes are reported
//! when the threads come from the reference: a helix one pitch too low (in phase, but cutting
//! below `z_lo`), half a pitch off, and off the circle's centre.
//!
//! The programs are written here by hand from the geometry, not by the strategy: an M6×1
//! internal thread in a 3 mm plate, bored by a flat end mill (T1) and cut by a single-form
//! thread mill (T2) on a helix of radius `D/2 − R` about the drawn hole.

#[path = "../../../oracle/tests/common/mod.rs"]
mod common;

use common::*;
use pathcraft_geom::Cancel;
use pathcraft_geom::Polyline;
use pathcraft_geom::Vec2;
use pathcraft_geom::Vec3;
use pathcraft_geom::Vertex;
use pathcraft_geom::m;
use pathcraft_job::Job;
use pathcraft_job::ThreadHand;
use pathcraft_job::ThreadSide;
use pathcraft_mesh::Mesh;
use pathcraft_oracle::ProgramFile;
use pathcraft_oracle::Report;
use pathcraft_oracle::VerifyInput;
use pathcraft_oracle::code;
use pathcraft_oracle::thread::Hand;
use pathcraft_oracle::thread::ThreadKind;
use pathcraft_oracle::thread::ThreadSpec;
use pathcraft_oracle::verify_threads;
use pathcraft_reference::PartView;
use pathcraft_reference::thread::Thread;
use std::collections::BTreeMap;
use std::f64::consts::PI;

const MACHINE: &str = include_str!("../../../machines/generic-grbl-300x300.json");

const CX: f64 = 10.0;
const CY: f64 = 10.0;
const DEPTH: f64 = 3.0;
/// The tip's lowest point, `heights.bottom`.
const BOTTOM: f64 = -2.5;

fn job() -> Job {
    let m = pathcraft_job::Machine::from_json(MACHINE).unwrap();
    let machines = BTreeMap::from([(m.id.clone(), m)]);
    let text = format!(
        r#"{{
        "schema": "pathcraft.job/1",
        "meta": {{ "name": "nut plate" }},
        "machine": {{ "ref": {{ "id": "generic-grbl-300x300" }} }},
        "tools": [{{
            "id": "tm",
            "tool": {{
                "number": 2, "name": "thread mill",
                "cutter": {{ "kind": "thread_mill", "d": 3.2, "form_angle": 60, "crest_flat": 0.125,
                    "teeth": 1, "neck_d": 2, "neck_len": 15 }},
                "flute_length": 1, "shank_d": 4, "stickout": 30, "gauge_length": 50,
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
                "shape": {{ "box": {{ "min": [0, 0, 0], "max": [20, 20, {DEPTH}] }} }},
                "material": "aluminium"
            }},
            "wcs": {{ "register": "G54", "origin": {{ "stock_corner": {{ "x": "min", "y": "min", "z": "top" }} }} }},
            "operations": [{{
                "id": "thread",
                "tool": "tm",
                "kind": {{ "thread": {{ "major_d": 6, "pitch": 1 }} }},
                "feeds": {{ "rpm": 18000, "cut": 300, "plunge": 300 }},
                "heights": {{ "bottom": {BOTTOM} }}
            }}]
        }}]
    }}"#,
        "0".repeat(64)
    );
    Job::from_json(&text, &machines).unwrap()
}

/// The ISO minor diameter of M6×1.
fn d1() -> f64 {
    6.0 - 1.25 * 0.75f64.sqrt()
}

/// The drawing: the hole at the minor diameter, as drawn (two half arcs).
fn drawing() -> Vec<Polyline> {
    let r = 0.5 * d1();
    vec![
        Polyline::new(
            vec![
                Vertex::arc(Vec2::new(CX + r, CY), 1.0),
                Vertex::arc(Vec2::new(CX - r, CY), 1.0),
            ],
            true,
        )
        .unwrap(),
    ]
}

/// The oracle's type for the reference's thread, field for field (the engine's mapping).
fn spec(t: &Thread) -> ThreadSpec {
    ThreadSpec {
        axis_point: t.axis_point,
        axis_dir: t.axis_dir,
        major_d: t.major_d,
        pitch: t.pitch,
        crest_d: t.crest_d,
        root_d: t.root_d,
        hand: match t.hand {
            ThreadHand::Right => Hand::Right,
            ThreadHand::Left => Hand::Left,
        },
        kind: match t.side {
            ThreadSide::Internal => ThreadKind::Internal,
            ThreadSide::External => ThreadKind::External,
        },
        z_lo: t.z_lo,
        z_hi: t.z_hi,
        phase_z: t.phase_z,
    }
}

fn specs() -> Vec<ThreadSpec> {
    let curves = drawing();
    let view = |_: &str| {
        Some(PartView {
            curves: Some(curves.as_slice()),
            top: 0.0,
            solid: None,
        })
    };
    let threads = pathcraft_reference::thread::setup_threads(&job(), 0, &view, 0.0).unwrap();
    let specs: Vec<ThreadSpec> = threads.iter().map(spec).collect();
    for s in &specs {
        s.check().unwrap();
    }
    specs
}

/// A 20 × 20 × DEPTH block (top at z = 0) with a hole of radius `r` through it at (CX, CY),
/// the hole a circumscribed 256-gon so the mesh's bore holds the true circle.
fn block_with_hole(r: f64) -> Mesh {
    let n = 256usize;
    let rc = r / m::cos(PI / n as f64);
    let mut verts = Vec::new();
    for z in [0.0, -DEPTH] {
        for k in 0..n {
            let th = 2.0 * PI * k as f64 / n as f64;
            verts.push(Vec3::new(CX + rc * m::cos(th), CY + rc * m::sin(th), z));
        }
        for k in 0..n {
            let th = 2.0 * PI * k as f64 / n as f64;
            let (c, s) = (m::cos(th), m::sin(th));
            let t = 10.0 / c.abs().max(s.abs());
            verts.push(Vec3::new(CX + t * c, CY + t * s, z));
        }
    }
    let (ti, to, bi, bo) = (0, n, 2 * n, 3 * n);
    let mut tris: Vec<[u32; 3]> = Vec::new();
    let q = |a: usize| a as u32;
    for k in 0..n {
        let k1 = (k + 1) % n;
        tris.push([q(ti + k), q(to + k), q(to + k1)]);
        tris.push([q(ti + k), q(to + k1), q(ti + k1)]);
        tris.push([q(bi + k), q(bo + k1), q(bo + k)]);
        tris.push([q(bi + k), q(bi + k1), q(bo + k1)]);
        tris.push([q(bo + k), q(bo + k1), q(to + k1)]);
        tris.push([q(bo + k), q(to + k1), q(to + k)]);
        tris.push([q(bi + k), q(ti + k1), q(bi + k1)]);
        tris.push([q(bi + k), q(ti + k), q(ti + k1)]);
    }
    Mesh::new(verts, tris).unwrap()
}

fn setup() -> VerifyInput {
    let mut inp = input(
        block_with_hole(0.5 * d1()),
        Vec3::new(0.0, 0.0, -DEPTH),
        Vec3::new(20.0, 20.0, 0.0),
    );
    let mut t1 = flat_tool(1, 2.0);
    t1.flute_length = 15.0;
    t1.shank_d = 2.0;
    inp.tools.insert(1, t1);
    inp.tools.insert(2, job().tools[0].tool.clone());
    inp
}

fn g(x: f64) -> String {
    format!("{x:.4}")
}

/// The bore, T1's file: a plunge at the centre and one full circle below the plate.
fn bore() -> Vec<String> {
    let r1 = 0.5 * d1() - 1.0;
    program(&[
        format!("G0 X{} Y{}", g(CX), g(CY)),
        "G0 Z1".to_string(),
        format!("G1 Z{} F300", g(-DEPTH - 0.5)),
        format!("G1 X{} F300", g(CX + r1)),
        format!("G3 X{} Y{} I{} J0", g(CX + r1), g(CY), g(-r1)),
        format!("G1 X{}", g(CX)),
        "G0 Z5".to_string(),
    ])
}

/// The thread, T2's file: about `(cx, CY)`, in at the tip height `z0` to the helix radius
/// `D/2 − R` on +X, up one pitch per turn (G3, right-handed) until the tooth's centre is above
/// the plate, then back to the centre and up.
fn thread(cx: f64, z0: f64) -> Vec<String> {
    let e = 3.0 - 1.6;
    let mut b = vec![
        format!("G0 X{} Y{}", g(cx), g(CY)),
        format!("G0 Z{}", g(z0 + 1.0)),
        format!("G1 Z{} F300", g(z0)),
        format!("G1 X{} F300", g(cx + e)),
    ];
    let mut z = z0;
    while z < 0.5 {
        z += 1.0;
        b.push(format!(
            "G3 X{} Y{} Z{} I{} J0",
            g(cx + e),
            g(CY),
            g(z),
            g(-e)
        ));
    }
    b.push(format!("G1 X{}", g(cx)));
    b.push("G0 Z5".to_string());
    program(&b)
}

fn run(thread: &[String]) -> Report {
    let files = [
        ProgramFile {
            name: "bore".into(),
            text: text(&bore()),
            tool: Some(1),
        },
        ProgramFile {
            name: "thread".into(),
            text: text(thread),
            tool: Some(2),
        },
    ];
    verify_threads(&files, &setup(), None, &specs(), &Cancel::never())
        .unwrap()
        .0
}

#[test]
fn a_program_on_the_contract_passes_against_the_derived_thread() {
    let r = run(&thread(CX, BOTTOM));
    assert_eq!(r.count(code::GOUGE), 0, "{:?}", blocks(&r));
    assert_eq!(r.count(code::UNSUPPORTED), 0, "{:?}", blocks(&r));
    assert!(r.blocking().next().is_none(), "{:?}", blocks(&r));
}

/// A helix one pitch lower is in phase, but its lowest turn cuts the plain bore below `z_lo`.
#[test]
fn a_helix_a_pitch_below_the_bottom_is_a_gouge() {
    let r = run(&thread(CX, BOTTOM - 1.0));
    assert!(r.count(code::GOUGE) > 0, "{:?}", blocks(&r));
}

#[test]
fn a_helix_half_a_pitch_off_is_a_gouge() {
    let r = run(&thread(CX, BOTTOM - 0.5));
    assert!(r.count(code::GOUGE) > 0, "{:?}", blocks(&r));
}

#[test]
fn a_helix_off_the_circles_centre_is_a_gouge() {
    let r = run(&thread(CX + 0.05, BOTTOM));
    assert!(r.count(code::GOUGE) > 0, "{:?}", blocks(&r));
}
