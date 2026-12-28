//! Test helpers: parts generated in code (no committed assets), a standard machine and tool,
//! and hand-written GRBL-style programs in the safe subset.
#![allow(dead_code)]

pub mod thread;

use pathcraft_gcode::Profile;
use pathcraft_geom::UnitVec3;
use pathcraft_geom::Vec3;
use pathcraft_kin::Chain;
use pathcraft_kin::Joint;
use pathcraft_kin::JointKind;
use pathcraft_mesh::Mesh;
use pathcraft_oracle::AxisLimit;
use pathcraft_oracle::Expectations;
use pathcraft_oracle::Limits;
use pathcraft_oracle::RapidPolicy;
use pathcraft_oracle::Report;
use pathcraft_oracle::Resolution;
use pathcraft_oracle::StockShape;
use pathcraft_oracle::Tolerances;
use pathcraft_oracle::VerifyInput;
use pathcraft_tool::Cutter;
use pathcraft_tool::Tool;
use std::collections::BTreeMap;

pub fn v(x: f64, y: f64, z: f64) -> Vec3 {
    Vec3::new(x, y, z)
}

/// A closed box with outward-facing triangles.
pub fn box_mesh(min: Vec3, max: Vec3) -> Mesh {
    let c = |i: usize| {
        v(
            if i & 1 == 0 { min.x } else { max.x },
            if i & 2 == 0 { min.y } else { max.y },
            if i & 4 == 0 { min.z } else { max.z },
        )
    };
    let verts: Vec<Vec3> = (0..8).map(c).collect();
    let tris = vec![
        [0, 2, 1],
        [1, 2, 3], // bottom (z = min)
        [4, 5, 6],
        [5, 7, 6], // top
        [0, 1, 4],
        [1, 5, 4], // y = min
        [2, 6, 3],
        [3, 6, 7], // y = max
        [0, 4, 2],
        [2, 4, 6], // x = min
        [1, 3, 5],
        [3, 7, 5], // x = max
    ];
    Mesh::new(verts, tris).unwrap()
}

pub fn flat_tool(number: u32, d: f64) -> Tool {
    Tool {
        number,
        name: format!("{d} mm flat"),
        cutter: Cutter::Flat { d },
        measured_d: None,
        flute_length: 20.0,
        shank_d: d,
        stickout: 30.0,
        gauge_length: 50.0,
        flutes: 2,
        center_cutting: true,
        max_ramp_angle: None,
        holder: vec![],
    }
}

fn linear(name: &str, dir: Vec3) -> Joint {
    Joint {
        name: name.into(),
        dir: UnitVec3::new(dir).unwrap(),
        kind: JointKind::Linear { limits: None },
        max_feed: 5000.0,
        max_accel: 500.0,
    }
}

pub fn xyz_chain() -> Chain {
    Chain::new(
        vec![
            linear("X", v(1.0, 0.0, 0.0)),
            linear("Y", v(0.0, 1.0, 0.0)),
            linear("Z", v(0.0, 0.0, 1.0)),
        ],
        &[],
        &["X", "Y", "Z"],
    )
    .unwrap()
}

pub fn tolerances() -> Tolerances {
    Tolerances::owner().unwrap()
}

/// Part, stock, GRBL profile, T1 = 6 mm flat, a generous machine with a known WCS origin. The
/// machine states GRBL's documented `$12` (0.002 mm), as the bundled GRBL machines do (D112).
pub fn input(part: Mesh, stock_min: Vec3, stock_max: Vec3) -> VerifyInput {
    let mut tools = BTreeMap::new();
    tools.insert(1, flat_tool(1, 6.0));
    VerifyInput {
        part,
        stock: StockShape::Box {
            min: stock_min,
            max: stock_max,
        },
        dialect: Profile::grbl_1_1().with_arc_tolerance(Some(0.002)),
        tools,
        kinematics: xyz_chain(),
        limits: Limits {
            axes: vec![
                AxisLimit {
                    name: 'X',
                    min: Some(-1000.0),
                    max: Some(1000.0),
                    max_feed: 5000.0,
                },
                AxisLimit {
                    name: 'Y',
                    min: Some(-1000.0),
                    max: Some(1000.0),
                    max_feed: 5000.0,
                },
                AxisLimit {
                    name: 'Z',
                    min: Some(-200.0),
                    max: Some(200.0),
                    max_feed: 1000.0,
                },
            ],
            max_cut_feed: 4000.0,
            rpm_min: 8000.0,
            rpm_max: 24000.0,
            wcs_origin: Some(Vec3::ZERO),
        },
        expect: Expectations {
            allowance_xy: 0.0,
            allowance_z: 0.0,
            scallop_max: 0.01,
            clearance: pathcraft_oracle::Clearance::Plane { z: 5.0 },
            rapid_policy: RapidPolicy::Retract,
            ignore_regions: vec![],
            faces: None,
            target_triangles: None,
        },
        resolution: Resolution::owner(&tolerances()),
        start: v(0.0, 0.0, 5.0),
        tessellation_tol: None,
        fixtures: vec![],
    }
}

pub const PREAMBLE: &[&str] = &[
    "(PathCraft test program)",
    "G21",
    "G17 G90 G91.1 G94",
    "G40 G80 G49",
    "G54",
    "G0 Z5",
    "M3 S18000",
];

pub const POSTAMBLE: &[&str] = &["G0 Z5", "M5", "M9", "M30"];

/// Preamble + body + postamble as lines.
pub fn program(body: &[String]) -> Vec<String> {
    PREAMBLE
        .iter()
        .map(|s| s.to_string())
        .chain(body.iter().cloned())
        .chain(POSTAMBLE.iter().map(|s| s.to_string()))
        .collect()
}

pub fn text(lines: &[String]) -> Vec<u8> {
    let mut s = lines.join("\n");
    s.push('\n');
    s.into_bytes()
}

/// 1-based line number of the first line equal to `l`.
pub fn line_of(lines: &[String], l: &str) -> usize {
    lines.iter().position(|x| x == l).unwrap() + 1
}

pub fn f(x: f64) -> String {
    let s = format!("{x:.3}");
    if s == "-0.000" { "0.000".to_owned() } else { s }
}

/// A zigzag facing pass at depth `z` over `[x0, x1] × [y0, y1]` (tool centre path), stepping
/// `step` in Y, approached from outside the stock at the clearance height.
pub fn facing(x0: f64, x1: f64, y0: f64, y1: f64, z: f64, step: f64) -> Vec<String> {
    let mut b = vec![
        format!("G0 X{} Y{}", f(x0), f(y0)),
        "G0 Z1".to_owned(),
        format!("G1 Z{} F300", f(z)),
    ];
    let mut y = y0;
    let mut right = true;
    loop {
        b.push(format!("G1 X{} F1000", f(if right { x1 } else { x0 })));
        right = !right;
        if y >= y1 - 1e-9 {
            break;
        }
        y = (y + step).min(y1);
        b.push(format!("G1 Y{}", f(y)));
    }
    b.push("G0 Z5".to_owned());
    b
}

pub fn blocks(r: &Report) -> Vec<String> {
    r.blocking()
        .map(|f| format!("{}@{}: {}", f.code, f.line, f.message))
        .collect()
}

/// Applies an XY map to a program's G0/G1 lines (tracking the modal position from `start`), so
/// that every transformed line carries both X and Y.
pub fn map_program(
    lines: &[String],
    start: (f64, f64),
    map: impl Fn(f64, f64) -> (f64, f64),
) -> Vec<String> {
    let (mut x, mut y) = start;
    lines
        .iter()
        .map(|l| {
            let words: Vec<&str> = l.split(' ').collect();
            let has = |c: char| words.iter().any(|w| w.starts_with(c));
            if !(has('X') || has('Y')) || l.starts_with('(') {
                return l.clone();
            }
            for w in &words {
                if let Some(n) = w.strip_prefix('X') {
                    x = n.parse().unwrap();
                }
                if let Some(n) = w.strip_prefix('Y') {
                    y = n.parse().unwrap();
                }
            }
            let (nx, ny) = map(x, y);
            let mut out: Vec<String> = Vec::new();
            let mut placed = false;
            for w in &words {
                if w.starts_with('X') || w.starts_with('Y') {
                    if !placed {
                        out.push(format!("X{} Y{}", f(nx), f(ny)));
                        placed = true;
                    }
                } else {
                    out.push(w.to_string());
                }
            }
            out.join(" ")
        })
        .collect()
}

/// Applies an XY map to a mesh's vertices.
pub fn map_mesh(m: &Mesh, map: impl Fn(f64, f64) -> (f64, f64)) -> Mesh {
    let verts = m
        .vertices()
        .iter()
        .map(|p| {
            let (x, y) = map(p.x, p.y);
            v(x, y, p.z)
        })
        .collect();
    Mesh::new(verts, m.triangles().to_vec()).unwrap()
}

/// A fourth axis: X, Y and Z linear, A rotary about X through the WCS origin (D63), unlimited.
pub fn fourth_axis() -> Chain {
    let lin = |name: &str, d: Vec3| Joint {
        name: name.into(),
        dir: UnitVec3::new(d).expect("a unit vector"),
        kind: JointKind::Linear { limits: None },
        max_feed: 5000.0,
        max_accel: 500.0,
    };
    let a = Joint {
        name: "A".into(),
        dir: UnitVec3::X,
        kind: JointKind::Rotary {
            pivot: v(0.0, 0.0, 0.0),
            range: pathcraft_kin::Range::Continuous,
        },
        max_feed: 3600.0,
        max_accel: 500.0,
    };
    Chain::new(
        vec![
            lin("X", v(1.0, 0.0, 0.0)),
            lin("Y", v(0.0, 1.0, 0.0)),
            lin("Z", v(0.0, 0.0, 1.0)),
            a,
        ],
        &["A"],
        &["X", "Y", "Z"],
    )
    .expect("a valid chain")
}

/// The rotary bar of `rotary_judging.rs`: [`fourth_axis`], the clearance cylinder of radius
/// 20 mm about X, a 40 × 20 × 20 mm bar of stock about the axis and a 40 × 16 × 16 mm part
/// inside it (each face 2 mm under the stock's), T1 the 6 mm flat cutter, 0.25 mm cells.
pub fn rotary_bar() -> VerifyInput {
    let mut inp = input(
        box_mesh(v(0.0, -8.0, -8.0), v(40.0, 8.0, 8.0)),
        v(0.0, -10.0, -10.0),
        v(40.0, 10.0, 10.0),
    );
    inp.kinematics = fourth_axis();
    inp.limits.axes.push(AxisLimit {
        name: 'A',
        min: None,
        max: None,
        max_feed: 3600.0,
    });
    inp.expect.clearance = pathcraft_oracle::Clearance::Cylinder {
        point: v(0.0, 0.0, 0.0),
        axis: UnitVec3::X,
        radius: 20.0,
        unit_body_in_fixtures: true,
    };
    inp.resolution.cell = 0.25;
    inp.start = v(0.0, 0.0, 30.0);
    inp
}

/// Every ray of a tri-dexel stock in all three directions, bit for bit (`None`: no stock).
pub fn tri_bits(t: Option<&pathcraft_oracle::tridexel::TriDexel>) -> Option<Vec<u32>> {
    let t = t?;
    let (nx, ny, nz) = (t.grid.nx, t.grid.ny, t.zl.nz);
    let mut out = Vec::new();
    let mut push = |v: Vec<[f32; 2]>| {
        out.push(u32::MAX); // a separator, so rays cannot run together
        for [a, b] in v {
            out.push(a.to_bits());
            out.push(b.to_bits());
        }
    };
    for j in 0..ny {
        for i in 0..nx {
            push(t.z_ray(i, j));
        }
    }
    for k in 0..nz {
        for j in 0..ny {
            push(t.x_ray(j, k));
        }
        for i in 0..nx {
            push(t.y_ray(i, k));
        }
    }
    Some(out)
}
