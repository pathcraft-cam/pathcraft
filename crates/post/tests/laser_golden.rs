//! Goldens of the GRBL laser mode (M5.12): laser programs written by hand in the IR (the shapes
//! the laser operations of M5.13 produce: curves followed at a power, a raster fill with overscan
//! at the beam off, a cut in passes with the focus lowered between them), posted for the library's
//! laser machines and compared byte for byte with `tests/golden/<dialect>/<case>.nc`.
//! `PATHCRAFT_BLESS=1 cargo test -p pathcraft-post --test laser_golden` rewrites them; review the
//! diff before committing.
//!
//! Every golden is also checked line by line for the rules of a laser file: M4 (never M3), no
//! coolant, tool-change or spindle-start words, the beam dark (S0, or M5) on every G0 and at the
//! end, and every S within the machine's range.

use pathcraft_geom::Pose;
use pathcraft_geom::UnitVec3;
use pathcraft_geom::Vec3;
use pathcraft_ir::AxisMode;
use pathcraft_ir::Block;
use pathcraft_ir::Item;
use pathcraft_ir::LaserMode;
use pathcraft_ir::Move;
use pathcraft_ir::MoveKind;
use pathcraft_ir::OpRef;
use pathcraft_ir::Program;
use pathcraft_ir::Shape;
use pathcraft_job::Machine;
use pathcraft_job::WcsRegister;
use pathcraft_post::PostInput;
use pathcraft_post::dialects;
use std::collections::BTreeMap;
use std::path::PathBuf;

const SAFE_Z: f64 = 5.0;

fn at(x: f64, y: f64, z: f64) -> Pose {
    Pose::new(Vec3::new(x, y, z), UnitVec3::Z)
}

fn rapid(x: f64, y: f64, z: f64) -> Item {
    Item::Move(Move {
        kind: MoveKind::Rapid,
        shape: Shape::Line,
        to: at(x, y, z),
        hint: vec![],
    })
}

fn beam(f: f64, power: f64, x: f64, y: f64, z: f64) -> Item {
    Item::Move(Move {
        kind: MoveKind::Beam { f, power },
        shape: Shape::Line,
        to: at(x, y, z),
        hint: vec![],
    })
}

fn beam_arc(f: f64, power: f64, to: (f64, f64), center: (f64, f64), ccw: bool) -> Item {
    Item::Move(Move {
        kind: MoveKind::Beam { f, power },
        shape: Shape::Arc {
            center: Vec3::new(center.0, center.1, 0.0),
            normal: UnitVec3::Z,
            ccw,
            turns: 0,
        },
        to: at(to.0, to.1, 0.0),
        hint: vec![],
    })
}

fn arm(tool: &str, mode: LaserMode) -> Item {
    Item::Laser {
        tool: tool.into(),
        mode,
    }
}

/// From the clearance height to `(x, y)` at focus height 0: up, across, down.
fn travel(items: &mut Vec<Item>, x: f64, y: f64) {
    items.extend([rapid(x, y, SAFE_Z), rapid(x, y, 0.0)]);
}

/// Engraving: an open polyline and a circle of two half arcs, followed at 30 % power.
fn engrave() -> Vec<Item> {
    let (f, p) = (1500.0, 0.3);
    let mut items = vec![arm("diode", LaserMode::Dynamic)];
    travel(&mut items, -20.0, -10.0);
    items.extend([
        beam(f, p, -10.0, 10.0, 0.0),
        beam(f, p, 0.0, -10.0, 0.0),
        beam(f, p, 10.0, 10.0, 0.0),
    ]);
    items.push(rapid(10.0, 10.0, SAFE_Z));
    travel(&mut items, 30.0, 0.0);
    items.extend([
        beam_arc(f, p, (50.0, 0.0), (40.0, 0.0), true),
        beam_arc(f, p, (30.0, 0.0), (40.0, 0.0), true),
    ]);
    items.push(rapid(30.0, 0.0, SAFE_Z));
    items.push(arm("diode", LaserMode::Off));
    items
}

/// A raster fill of a 20 × 5 mm rectangle: lines 1 mm apart, back and forth, 2 mm of overscan
/// at the beam off at both ends, stepping over at the beam off; no rapid between the lines.
fn raster() -> Vec<Item> {
    let (f, p, over) = (2000.0, 0.45, 2.0);
    let mut items = vec![arm("diode", LaserMode::Dynamic)];
    travel(&mut items, -over, 0.0);
    for i in 0..=5 {
        let y = f64::from(i);
        let (a, b) = if i % 2 == 0 { (0.0, 20.0) } else { (20.0, 0.0) };
        let dir = if b > a { 1.0 } else { -1.0 };
        if i > 0 {
            items.push(beam(f, 0.0, a - dir * over, y, 0.0));
        }
        items.extend([
            beam(f, 0.0, a, y, 0.0),
            beam(f, p, b, y, 0.0),
            beam(f, 0.0, b + dir * over, y, 0.0),
        ]);
    }
    items.push(rapid(-over, 5.0, SAFE_Z));
    items.push(arm("diode", LaserMode::Off));
    items
}

/// Cutting a 30 × 20 mm rectangle in three passes at full power, the focus lowered 1 mm along Z
/// at the beam off between them.
fn cut() -> Vec<Item> {
    let (f, p) = (300.0, 1.0);
    let mut items = vec![arm("diode", LaserMode::Dynamic)];
    travel(&mut items, 0.0, 0.0);
    for pass in 0..3 {
        let z = -f64::from(pass);
        if pass > 0 {
            items.push(beam(f, 0.0, 0.0, 0.0, z));
        }
        items.extend([
            beam(f, p, 30.0, 0.0, z),
            beam(f, p, 30.0, 20.0, z),
            beam(f, p, 0.0, 20.0, z),
            beam(f, p, 0.0, 0.0, z),
        ]);
    }
    items.push(rapid(0.0, 0.0, SAFE_Z));
    items.push(arm("diode", LaserMode::Off));
    items
}

fn program(items: Vec<Item>) -> Program {
    Program {
        setup: "top".into(),
        blocks: vec![Block {
            source: OpRef {
                op_id: "laser-1".into(),
                region: None,
            },
            axis_mode: AxisMode::Fixed,
            items,
        }],
    }
}

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn machine(id: &str) -> Machine {
    let path = root().join("../../machines").join(format!("{id}.json"));
    Machine::from_json(&std::fs::read_to_string(path).unwrap()).unwrap()
}

/// The cases: (golden name, machine, program).
fn cases() -> Vec<(&'static str, &'static str, Vec<Item>)> {
    vec![
        ("laser-engrave", "generic-grbl-dc-laser-400x400", engrave()),
        ("laser-raster", "generic-grbl-dc-laser-400x400", raster()),
        ("laser-cut", "generic-grbl-vfd-laser-800x800", cut()),
    ]
}

/// The rules of a laser file, line by line (module docs).
fn check_laser_file(name: &str, text: &str, m: &Machine) {
    let s_full = m.laser.unwrap().s_full;
    let (mut armed, mut s) = (false, 0.0);
    for line in text.lines().filter(|l| !l.starts_with('(')) {
        for word in line.split(' ') {
            assert!(
                !["M3", "M6", "M7", "M8", "M9"].contains(&word) && !word.starts_with('T'),
                "{name}: `{line}`"
            );
            match word {
                "M4" => armed = true,
                "M5" => armed = false,
                _ => {}
            }
            if let Some(v) = word.strip_prefix('S') {
                s = v.parse().unwrap();
                assert!(m.laser.unwrap().allows(s / s_full), "{name}: `{line}`");
            }
        }
        if line.starts_with("G0") {
            assert!(
                !armed || s == 0.0,
                "{name}: a rapid with the beam on: `{line}`"
            );
        }
    }
    assert!(!armed || s == 0.0, "{name}: the beam on at the end");
    assert!(text.ends_with("M5\nG0 Z5\nM30\n"), "{name}");
    assert!(text.contains("\nM4 S0\n"), "{name}");
    assert!(text.contains("$32=1"), "{name}");
}

#[test]
fn grbl_laser_goldens_match() {
    let bless = std::env::var_os("PATHCRAFT_BLESS").is_some();
    let d = dialects::grbl_1_1();
    let mut diffs = Vec::new();
    for (name, machine_id, items) in cases() {
        let m = machine(machine_id);
        let p = program(items);
        let files = pathcraft_post::post(&PostInput {
            program: &p,
            start: at(0.0, 0.0, SAFE_Z),
            safe_z: SAFE_Z,
            machine: &m,
            workholding: &pathcraft_job::Workholding::Table,
            dialect: &d,
            wcs: WcsRegister::G54,
            job_name: name,
            tool_names: &BTreeMap::new(),
            keep_down: false,
        })
        .unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(files.len(), 1, "{name}");
        let text = &files[0].text;
        check_laser_file(name, text, &m);
        let path = root()
            .join("tests/golden")
            .join(d.id)
            .join(format!("{name}.nc"));
        if bless {
            std::fs::write(&path, text).unwrap();
        } else if std::fs::read_to_string(&path).ok().as_deref() != Some(text.as_str()) {
            diffs.push(path.display().to_string());
        }
    }
    assert!(
        diffs.is_empty(),
        "laser goldens out of date (review, then PATHCRAFT_BLESS=1 cargo test -p pathcraft-post \
         --test laser_golden): {diffs:?}"
    );
}
