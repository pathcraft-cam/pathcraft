//! The goldens of the GRBL laser mode (`crates/post/tests/golden/grbl-1.1/`, M5.12) against
//! the oracle's laser checks (M5.11, oracle.md §2b): each passes `verify_laser` on its library
//! machine and its drawing with no blocking finding, and faults injected into its text are
//! reported. The engine has no laser setup yet (M5.13), so the oracle's input is built here from
//! the machine file: its chain, travel, feeds and laser, the reader's laser mode, a sheet under
//! the focus as the part, and the drawing each program burns.

use pathcraft_geom::Vec2;
use pathcraft_geom::Vec3;
use pathcraft_job::Axis;
use pathcraft_job::Machine;
use pathcraft_job::WcsRegister;
use pathcraft_mesh::Mesh;
use pathcraft_oracle::LaserInput;
use pathcraft_oracle::LaserLine;
use pathcraft_oracle::ProgramFile;
use pathcraft_oracle::Report;
use pathcraft_oracle::Severity;
use pathcraft_oracle::VerifyInput;
use pathcraft_oracle::code;
use pathcraft_oracle::verify_laser;
use pathcraft_tool::Laser;
use std::path::PathBuf;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn machine(id: &str) -> Machine {
    let text = std::fs::read_to_string(root().join(format!("machines/{id}.json"))).unwrap();
    Machine::from_json(&text).unwrap()
}

fn golden(name: &str) -> String {
    std::fs::read_to_string(root().join(format!("crates/post/tests/golden/grbl-1.1/{name}.nc")))
        .unwrap()
}

/// A closed box of 12 outward triangles.
fn box_mesh(min: Vec3, max: Vec3) -> Mesh {
    let v = |i: usize| {
        Vec3::new(
            if i & 1 == 0 { min.x } else { max.x },
            if i & 2 == 0 { min.y } else { max.y },
            if i & 4 == 0 { min.z } else { max.z },
        )
    };
    let tris = vec![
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
    Mesh::new((0..8).map(v).collect(), tris).unwrap()
}

/// The oracle's input for a laser program on `m`: a 3 mm sheet under the focus height (0) as
/// part and stock, the clearance plane at Z 5 (the goldens' safe height).
fn input(m: &Machine) -> VerifyInput {
    let (min, max) = (Vec3::new(-60.0, -40.0, -3.0), Vec3::new(80.0, 40.0, 0.0));
    let origin = m.wcs_hint.get(&WcsRegister::G54).copied();
    let tolerances = pathcraft_oracle::Tolerances::owner().unwrap();
    VerifyInput {
        part: box_mesh(min, max),
        stock: pathcraft_oracle::StockShape::Box { min, max },
        // As the pipeline reads a GRBL program: with the arc tolerance the machine states (D112).
        dialect: pathcraft_gcode::Profile::grbl_1_1()
            .laser_mode()
            .with_arc_tolerance(m.controller.arc_tolerance_mm),
        tools: Default::default(),
        kinematics: m.chain(origin).unwrap(),
        limits: pathcraft_oracle::Limits {
            axes: m
                .axes
                .iter()
                .map(|a| match a {
                    Axis::Linear {
                        name,
                        min,
                        max,
                        max_feed,
                        ..
                    } => pathcraft_oracle::AxisLimit {
                        name: name.chars().next().unwrap(),
                        min: Some(*min),
                        max: Some(*max),
                        max_feed: *max_feed,
                    },
                    Axis::Rotary { .. } => panic!("a laser test machine has no rotary axis"),
                })
                .collect(),
            max_cut_feed: m.feeds.max_cut,
            rpm_min: m.spindle.min_rpm,
            rpm_max: m.spindle.max_rpm,
            wcs_origin: origin.map(|o| Vec3::new(o[0], o[1], o[2])),
        },
        expect: pathcraft_oracle::Expectations {
            allowance_xy: 0.0,
            allowance_z: 0.0,
            scallop_max: tolerances.scallop_max_default_mm,
            clearance: pathcraft_oracle::Clearance::Plane { z: 5.0 },
            rapid_policy: pathcraft_oracle::RapidPolicy::Retract,
            ignore_regions: vec![],
            faces: None,
            target_triangles: None,
        },
        resolution: pathcraft_oracle::Resolution::owner(&tolerances),
        start: Vec3::new(0.0, 0.0, 5.0),
        tessellation_tol: None,
        fixtures: vec![],
    }
}

fn line(points: &[(f64, f64)], closed: bool) -> LaserLine {
    LaserLine {
        points: points.iter().map(|&(x, y)| Vec2::new(x, y)).collect(),
        closed,
    }
}

/// The drawing a golden burns (the shapes of `crates/post/tests/laser_golden.rs`).
fn drawing(name: &str) -> (Vec<LaserLine>, Vec<Vec<Vec2>>) {
    match name {
        "laser-engrave" => {
            let circle: Vec<(f64, f64)> = (0..720)
                .map(|k| {
                    let a = pathcraft_geom::m::deg_to_rad(f64::from(k) / 2.0);
                    (
                        40.0 + 10.0 * pathcraft_geom::m::cos(a),
                        10.0 * pathcraft_geom::m::sin(a),
                    )
                })
                .collect();
            (
                vec![
                    line(
                        &[(-20.0, -10.0), (-10.0, 10.0), (0.0, -10.0), (10.0, 10.0)],
                        false,
                    ),
                    line(&circle, true),
                ],
                vec![],
            )
        }
        "laser-raster" => (
            vec![],
            vec![vec![
                Vec2::new(0.0, 0.0),
                Vec2::new(20.0, 0.0),
                Vec2::new(20.0, 5.0),
                Vec2::new(0.0, 5.0),
            ]],
        ),
        "laser-cut" => (
            vec![line(
                &[(0.0, 0.0), (30.0, 0.0), (30.0, 20.0), (0.0, 20.0)],
                true,
            )],
            vec![],
        ),
        _ => panic!("no drawing for {name}"),
    }
}

/// Every golden: (name, machine).
const GOLDENS: &[(&str, &str)] = &[
    ("laser-engrave", "generic-grbl-dc-laser-400x400"),
    ("laser-raster", "generic-grbl-dc-laser-400x400"),
    ("laser-cut", "generic-grbl-vfd-laser-800x800"),
];

fn verify(name: &str, machine_id: &str, text: &str) -> Report {
    let m = machine(machine_id);
    let ml = m.laser.unwrap();
    let (lines, fills) = drawing(name);
    let laser = LaserInput {
        head: Laser {
            name: "diode".to_owned(),
            spot_d: 0.2,
            focus_distance: 20.0,
            power_min: 0.0,
            power_max: 1.0,
        },
        s_full: ml.s_full,
        power_min: ml.power_min,
        power_max: ml.power_max,
        lines,
        fills,
    };
    let files = [ProgramFile {
        name: name.to_owned(),
        text: text.as_bytes().to_vec(),
        tool: None,
    }];
    verify_laser(&files, &input(&m), &laser)
}

fn blocking(r: &Report) -> Vec<&'static str> {
    r.findings
        .iter()
        .filter(|f| f.severity == Severity::Block)
        .map(|f| f.code)
        .collect()
}

#[test]
fn the_grbl_laser_goldens_pass_the_oracle() {
    for &(name, m) in GOLDENS {
        let r = verify(name, m, &golden(name));
        assert!(r.pass, "{name}: {:?}", r.findings);
        assert_eq!(blocking(&r), Vec::<&str>::new(), "{name}");
        // The burns follow the drawing: the engraving's arcs within the chord error.
        let off = r.metrics.laser_off_track_mm.unwrap();
        assert!(off < 0.005, "{name}: {off}");
        // Curves and cuts burn their whole drawing; the raster's lines are 1 mm apart under a
        // 0.2 mm spot, so it leaves most of its region unburnt (a warning, not a block).
        let coverage = r.metrics.laser_coverage_pct.unwrap();
        if name == "laser-raster" {
            assert_eq!(r.count(code::UNBURNT), 1, "{name}");
        } else {
            assert!(coverage > 99.9, "{name}: {coverage}");
        }
    }
}

/// Faults injected into the goldens' text, each a rule of the laser dialect broken, are blocked.
#[test]
fn faults_in_the_laser_goldens_are_blocked() {
    let faults: &[(&str, &str, &str, &str)] = &[
        // No S0 before a rapid after burning.
        (
            "laser-engrave",
            "S0\nG0 Z5\nG0 X30",
            "G0 Z5\nG0 X30",
            code::BEAM_ON_RAPID,
        ),
        // Constant power.
        (
            "laser-engrave",
            "M4 S0",
            "M3 S0",
            code::UNSUPPORTED_CONSTRUCT,
        ),
        // Above full power.
        ("laser-engrave", "S3600", "S13000", code::POWER_LIMIT),
        // The overscan burns.
        (
            "laser-raster",
            "G1 X22 S0\nG1 Y1",
            "G1 X22\nG1 Y1",
            code::BURN_OUTSIDE,
        ),
        // The beam still on at the end.
        (
            "laser-cut",
            "S0\nG0 Z5\nM5\nM5\n",
            "G1 X0.1\n",
            code::BEAM_ON_AT_END,
        ),
    ];
    for &(name, old, new, want) in faults {
        let m = GOLDENS.iter().find(|g| g.0 == name).unwrap().1;
        let text = golden(name);
        assert!(text.contains(old), "{name}: {old:?}");
        let r = verify(name, m, &text.replacen(old, new, 1));
        assert!(!r.pass, "{name}: {old:?} -> {new:?}");
        assert!(
            blocking(&r).contains(&want),
            "{name}: {old:?} -> {new:?}: {:?}",
            r.findings
        );
    }
}
