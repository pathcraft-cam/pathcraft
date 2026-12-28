//! The M6×1 internal thread of `thread_mill.rs` (oracle.md §2c), shared with `cancel.rs`: a
//! 20 × 20 mm block with a hole at the thread's minor diameter, its bore's flat end mill (T1),
//! the single-form thread mill (T2), the bore and the helix programs, for a thread `depth` mm
//! long.

use super::*;
use pathcraft_geom::m;
use pathcraft_oracle::thread::Hand;
use pathcraft_oracle::thread::ThreadKind;
use pathcraft_oracle::thread::ThreadSpec;
use pathcraft_tool::Cutter;
use std::f64::consts::PI;

/// The thread's axis.
pub const CX: f64 = 10.0;
pub const CY: f64 = 10.0;

/// The suite's thread length and plate thickness (mm), which keeps it short.
pub const SHORT: f64 = 3.0;

/// A 20 × 20 × `depth` block (top at z = 0) with a hole of radius `r` through it at (CX, CY),
/// the hole a circumscribed 256-gon so the mesh's bore holds the true circle.
pub fn block_with_hole(r: f64, depth: f64) -> Mesh {
    let n = 256usize;
    let rc = r / m::cos(PI / n as f64);
    let mut verts = Vec::new();
    for z in [0.0, -depth] {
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
        // Top (+z) and bottom (−z) annuli.
        tris.push([q(ti + k), q(to + k), q(to + k1)]);
        tris.push([q(ti + k), q(to + k1), q(ti + k1)]);
        tris.push([q(bi + k), q(bo + k1), q(bo + k)]);
        tris.push([q(bi + k), q(bi + k1), q(bo + k1)]);
        // Outer walls (outward) and the bore (toward the axis).
        tris.push([q(bo + k), q(bo + k1), q(to + k1)]);
        tris.push([q(bo + k), q(to + k1), q(to + k)]);
        tris.push([q(bi + k), q(ti + k1), q(bi + k1)]);
        tris.push([q(bi + k), q(ti + k), q(ti + k1)]);
    }
    Mesh::new(verts, tris).unwrap()
}

pub fn thread_mill(number: u32) -> Tool {
    thread_mill_neck(number, 2.0)
}

/// The thread mill above with a neck of diameter `neck_d`: the tooth's flanks run from the
/// crest down to the neck, so the tooth stands out `1.6 − neck_d/2` and its centre plane moves.
pub fn thread_mill_neck(number: u32, neck_d: f64) -> Tool {
    Tool {
        number,
        name: format!("thread mill T{number}"),
        cutter: Cutter::ThreadMill {
            d: 3.2,
            form_angle: 60.0,
            crest_flat: Some(0.125),
            crest_r: None,
            teeth: 1,
            pitch: None,
            neck_d,
            neck_len: 15.0,
        },
        measured_d: None,
        flute_length: 1.0,
        shank_d: 4.0,
        stickout: 30.0,
        gauge_length: 50.0,
        flutes: 3,
        center_cutting: false,
        max_ramp_angle: None,
        holder: vec![],
    }
}

pub fn m6_at(depth: f64) -> ThreadSpec {
    ThreadSpec {
        crest_d: pathcraft_oracle::thread::basic_crest_d(6.0, 1.0, ThreadKind::Internal),
        root_d: pathcraft_oracle::thread::basic_root_d(6.0, 1.0, ThreadKind::Internal),
        axis_point: [CX, CY, 0.0],
        axis_dir: [0.0, 0.0, 1.0],
        major_d: 6.0,
        pitch: 1.0,
        hand: Hand::Right,
        kind: ThreadKind::Internal,
        z_lo: -depth,
        z_hi: 0.0,
        phase_z: 0.0,
    }
}

/// The tooth's centre plane above the tip: `w₀ + (R − rₙ)·tan 30°` for the tool above.
pub fn c0() -> f64 {
    c0_neck(2.0)
}

pub fn c0_neck(neck_d: f64) -> f64 {
    0.0625 + (1.6 - 0.5 * neck_d) * m::tan(PI / 6.0)
}

pub fn m6_setup(depth: f64) -> VerifyInput {
    let t = m6_at(depth);
    let mut inp = input(
        block_with_hole(0.5 * t.minor_d(), depth),
        Vec3::new(0.0, 0.0, -depth),
        Vec3::new(20.0, 20.0, 0.0),
    );
    let mut t1 = flat_tool(1, 2.0);
    t1.flute_length = 15.0;
    t1.shank_d = 2.0;
    inp.tools.insert(1, t1);
    inp.tools.insert(2, thread_mill(2));
    inp
}

pub fn f4(x: f64) -> String {
    format!("{x:.4}")
}

/// The bore, T1's file: a plunge at the centre and one full circle at the bottom.
pub fn bore_at(depth: f64) -> Vec<String> {
    let r1 = 0.5 * m6_at(depth).minor_d() - 1.0;
    program(&[
        format!("G0 X{} Y{}", f4(CX), f4(CY)),
        "G0 Z1".to_string(),
        format!("G1 Z{} F300", f4(-depth - 0.5)),
        format!("G1 X{} F300", f4(CX + r1)),
        format!("G3 X{} Y{} I{} J0", f4(CX + r1), f4(CY), f4(-r1)),
        format!("G1 X{}", f4(CX)),
        "G0 Z5".to_string(),
    ])
}

/// The thread, T2's file: in at the tip height `z0` to the helix radius `e`, `turns` turns of
/// lead `lead` up (G3), then `exit` (by default out to the centre).
pub fn thread_program(e: f64, lead: f64, z0: f64, turns: u32, exit: &[String]) -> Vec<String> {
    let mut b = vec![
        format!("G0 X{} Y{}", f4(CX), f4(CY)),
        format!("G0 Z{}", f4(z0 + 1.0)),
        format!("G1 Z{} F300", f4(z0)),
        format!("G1 X{} F300", f4(CX + e)),
    ];
    let mut z = z0;
    for _ in 0..turns {
        z += lead;
        b.push(format!(
            "G3 X{} Y{} Z{} I{} J0",
            f4(CX + e),
            f4(CY),
            f4(z),
            f4(-e)
        ));
    }
    if exit.is_empty() {
        b.push(format!("G1 X{}", f4(CX)));
    } else {
        b.extend(exit.iter().cloned());
    }
    b.push("G0 Z5".to_string());
    program(&b)
}

/// The correct helix: radius `D/2 − R`, the tip so that the tooth's centre meets the middle of
/// the root flat (phase P/2) at angle 0, from below the part to above it.
pub fn correct_start_at(depth: f64) -> (f64, f64, u32) {
    let e = 3.0 - 1.6;
    let z0 = 0.5 - c0() - (depth + 1.0);
    (e, z0, depth as u32 + 1)
}
