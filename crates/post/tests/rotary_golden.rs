//! Goldens of LinuxCNC's rotary output, programs written by hand in the IR, posted for a 4-axis
//! machine (the library's LinuxCNC router with an A axis along X added in code) and compared
//! byte for byte with `tests/golden/linuxcnc/<case>.nc`. Indexed (M6.13): the shape M6.12's
//! linking produces, a run of moves per index position in the workpiece frame and a `Reorient`
//! between positions on the clearance surface. Simultaneous (M7.10): turns with the tip about
//! the A axis on the clearance cylinder, each one line, between cuts that keep the angle; a
//! feed move that turns the joint waits for inverse-time feed (M7.11). `PATHCRAFT_BLESS=1 cargo test -p pathcraft-post --test
//! rotary_golden` rewrites them; review the diff before committing.
//!
//! The A axis turns about -X: RS274's positive turn, counterclockwise seen from +X from the
//! workpiece's point of view (gcode.md §2 item 15), so at A = +90 the tool axis is workpiece -Y.
//! Every golden is also checked line by line: the rotary word is only on a `G0`, never on a G1,
//! G2 or G3, and only while the last Z written is at or above the clearance height; on an
//! indexed program it stands alone, on a simultaneous one the line moves no Z.

use pathcraft_geom::Pose;
use pathcraft_geom::UnitVec3;
use pathcraft_geom::Vec3;
use pathcraft_ir::AxisMode;
use pathcraft_ir::Block;
use pathcraft_ir::FeedClass;
use pathcraft_ir::Item;
use pathcraft_ir::JointHint;
use pathcraft_ir::Move;
use pathcraft_ir::MoveKind;
use pathcraft_ir::OpRef;
use pathcraft_ir::Program;
use pathcraft_ir::Shape;
use pathcraft_ir::SpindleDir;
use pathcraft_job::Axis;
use pathcraft_job::Continuous;
use pathcraft_job::Machine;
use pathcraft_job::RotaryRange;
use pathcraft_job::WcsRegister;
use pathcraft_job::Workholding;
use pathcraft_post::PostInput;
use pathcraft_post::dialects;
use std::collections::BTreeMap;
use std::path::PathBuf;

/// The clearance cylinder's radius: the tangent height along the tool axis.
const SAFE_R: f64 = 30.0;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn machine() -> Machine {
    let text = std::fs::read_to_string(root().join("../../machines/generic-linuxcnc-400x300.json"))
        .unwrap();
    let mut m = Machine::from_json(&text).unwrap();
    m.axes.push(Axis::Rotary {
        name: "A".into(),
        dir: [-1.0, 0.0, 0.0],
        pivot: [0.0, 150.0, -60.0],
        range: RotaryRange::Continuous(Continuous::Continuous),
        max_feed: 3600.0,
        max_accel: 600.0,
        removable: false,
        body: None,
    });
    m.kinematics.part_side = vec!["A".into()];
    m
}

fn pose(p: (f64, f64, f64), axis: UnitVec3) -> Pose {
    Pose::new(Vec3::new(p.0, p.1, p.2), axis)
}

fn mv(kind: MoveKind, to: Pose) -> Item {
    Item::Move(Move {
        kind,
        shape: Shape::Line,
        to,
        hint: vec![],
    })
}

fn rapid(to: Pose) -> Item {
    mv(MoveKind::Rapid, to)
}

fn feed(to: Pose) -> Item {
    mv(
        MoveKind::Feed {
            f: 800.0,
            class: FeedClass::Cut,
        },
        to,
    )
}

fn reorient(axis: UnitVec3, deg: f64, to: (f64, f64, f64)) -> Item {
    Item::Reorient {
        axis,
        hint: vec![JointHint {
            joint: "A".into(),
            deg,
        }],
        to: Vec3::new(to.0, to.1, to.2),
    }
}

/// Three faces of a square bar on the A axis: the top (+Z, A = 0), the front (-Y, A = 90) with a
/// half circle, and the bottom (-Z, A = 180). Each face: down to 10 above the axis, along X, up
/// to the clearance height, which in the workpiece frame lies along that face's tool axis.
fn three_faces() -> Vec<Item> {
    let z = UnitVec3::Z;
    let y = -UnitVec3::Y;
    let b = -UnitVec3::Z;
    vec![
        Item::ToolChange {
            tool: "flat6".into(),
            number: 1,
        },
        Item::Spindle {
            rpm: 18000.0,
            dir: SpindleDir::Cw,
        },
        rapid(pose((10.0, 0.0, SAFE_R), z)),
        feed(pose((10.0, 0.0, 10.0), z)),
        feed(pose((40.0, 0.0, 10.0), z)),
        rapid(pose((40.0, 0.0, SAFE_R), z)),
        reorient(y, 90.0, (40.0, -SAFE_R, 0.0)),
        rapid(pose((10.0, -SAFE_R, 0.0), y)),
        feed(pose((10.0, -10.0, 0.0), y)),
        Item::Move(Move {
            kind: MoveKind::Feed {
                f: 600.0,
                class: FeedClass::Cut,
            },
            shape: Shape::Arc {
                center: Vec3::new(25.0, -10.0, 0.0),
                normal: y,
                ccw: true,
                turns: 0,
            },
            to: pose((40.0, -10.0, 0.0), y),
            hint: vec![],
        }),
        rapid(pose((40.0, -SAFE_R, 0.0), y)),
        reorient(b, 180.0, (40.0, 0.0, -SAFE_R)),
        rapid(pose((10.0, 0.0, -SAFE_R), b)),
        feed(pose((10.0, 0.0, -10.0), b)),
        feed(pose((40.0, 0.0, -10.0), b)),
        rapid(pose((40.0, 0.0, -SAFE_R), b)),
    ]
}

/// The tool axis at A = `deg`: the joint turns about -X, so +Z goes to -Y at 90°.
fn axis_at(deg: f64) -> UnitVec3 {
    let (s, c) = pathcraft_geom::m::sin_cos_deg(deg);
    UnitVec3::new(Vec3::new(0.0, -s, c)).unwrap()
}

/// The tip `r` from the A axis along the tool axis of A = `deg`, at `x`.
fn radial(x: f64, r: f64, deg: f64) -> Pose {
    let a = axis_at(deg);
    Pose::new(Vec3::new(x, 0.0, 0.0) + a.get() * r, a)
}

/// A rapid turn with the tip about the A axis on the clearance cylinder to `to`, the joint's
/// angle rising when `up`, with a hint (degrees) at its end.
fn around(to: Pose, up: bool, hint: Option<f64>) -> Item {
    Item::Move(Move {
        kind: MoveKind::Rapid,
        shape: Shape::Arc {
            center: Vec3::new(to.p.x, 0.0, 0.0),
            normal: UnitVec3::X,
            ccw: up,
            turns: 0,
        },
        to,
        hint: hint
            .map(|deg| JointHint {
                joint: "A".into(),
                deg,
            })
            .into_iter()
            .collect(),
    })
}

/// Slots in a round bar, 6 mm deep below the clearance cylinder's radius 30: one along X at
/// A = 0; a quarter turn about the axis with a travel along it, to A = 90, and a slot there that
/// ends in a half circle; a whole turn with a travel along the axis (the word unwrapped to 450),
/// a quarter turn on to 540.0004°, off the 0.001° grid (written rounded, within the rounding
/// budget), and a slot there; then back to A = 360. The last slot's angle is a multiple of 90°
/// as written: the oracle blocks a retract along the tool axis over the stock at other angles
/// (oracle issue #160; `engine::corpus_rotary_tests`).
fn wrapped_slots() -> Vec<Item> {
    vec![
        Item::ToolChange {
            tool: "flat6".into(),
            number: 1,
        },
        Item::Spindle {
            rpm: 18000.0,
            dir: SpindleDir::Cw,
        },
        rapid(radial(10.0, SAFE_R, 0.0)),
        feed(radial(10.0, 24.0, 0.0)),
        feed(radial(40.0, 24.0, 0.0)),
        rapid(radial(40.0, SAFE_R, 0.0)),
        around(radial(20.0, SAFE_R, 90.0), true, None),
        feed(radial(20.0, 24.0, 90.0)),
        feed(radial(35.0, 24.0, 90.0)),
        Item::Move(Move {
            kind: MoveKind::Feed {
                f: 600.0,
                class: FeedClass::Cut,
            },
            shape: Shape::Arc {
                center: Vec3::new(40.0, -24.0, 0.0),
                normal: axis_at(90.0),
                ccw: true,
                turns: 0,
            },
            to: radial(45.0, 24.0, 90.0),
            hint: vec![],
        }),
        rapid(radial(45.0, SAFE_R, 90.0)),
        around(radial(15.0, SAFE_R, 450.0), true, Some(450.0)),
        around(radial(15.0, SAFE_R, 540.0004), true, Some(540.0004)),
        feed(radial(15.0, 24.0, 540.0004)),
        feed(radial(45.0, 24.0, 540.0004)),
        rapid(radial(45.0, SAFE_R, 540.0004)),
        around(radial(45.0, SAFE_R, 360.0), false, Some(360.0)),
    ]
}

/// A feed move with rotary motion at the tip feed `f`: a turn with the tip about the A axis to
/// `to`, the angle rising when `up`, with a hint at its end.
fn cut_around(to: Pose, up: bool, f: f64, hint: Option<f64>) -> Item {
    let Item::Move(mut m) = around(to, up, hint) else {
        unreachable!()
    };
    m.kind = MoveKind::Feed {
        f,
        class: FeedClass::Cut,
    };
    Item::Move(m)
}

/// Inverse-time feed (M7.11) in a round bar of radius 12 from x 5 to 25: a groove 2 mm deep, a
/// quarter helix from A = 0 to A = 90 with 5 mm along the axis (one `G93` line); a cut along X
/// at that angle, which interrupts the run (`G94`, F again); then a turn back to A = 45 and a
/// helix on to A = -90, crossing zero (one run of `G93` lines); the retract along the tool axis
/// (at a multiple of 90°: oracle issue #160) and a rapid home on the clearance cylinder.
fn inverse_time() -> Vec<Item> {
    vec![
        Item::ToolChange {
            tool: "flat6".into(),
            number: 1,
        },
        Item::Spindle {
            rpm: 18000.0,
            dir: SpindleDir::Cw,
        },
        rapid(radial(10.0, SAFE_R, 0.0)),
        feed(radial(10.0, 10.0, 0.0)),
        cut_around(radial(15.0, 10.0, 90.0), true, 300.0, None),
        feed(radial(18.0, 10.0, 90.0)),
        cut_around(radial(18.0, 10.0, 45.0), false, 200.0, None),
        cut_around(radial(12.0, 10.0, -90.0), false, 300.0, None),
        rapid(radial(12.0, SAFE_R, -90.0)),
        around(radial(12.0, SAFE_R, 0.0), true, None),
    ]
}

/// LinuxCNC with `G93` on, for the inverse-time golden: a test-only copy until M7.2 enables it
/// on the real dialect (the golden is then the real dialect's output unchanged).
fn linuxcnc_g93() -> pathcraft_post::Dialect {
    let mut d = dialects::linuxcnc();
    if let Some(r) = d.rotary.as_mut() {
        r.inverse_time = true;
    }
    d
}

fn cases() -> Vec<(&'static str, AxisMode, Vec<Item>)> {
    vec![
        ("indexed-three-faces", AxisMode::Indexed, three_faces()),
        (
            "simultaneous-wrapped-slots",
            AxisMode::Simultaneous,
            wrapped_slots(),
        ),
        (
            "simultaneous-inverse-time",
            AxisMode::Simultaneous,
            inverse_time(),
        ),
    ]
}

/// The rotary word is on a `G0` only, with the last Z written at or above the clearance: alone
/// on an indexed program, with no Z word on a simultaneous one.
fn check_rotary_file(name: &str, text: &str, mode: AxisMode) {
    let mut z: Option<f64> = None;
    let mut rotations = 0;
    // The feed mode as written: `G93` until a `G94`.
    let mut inverse = false;
    for line in text.lines().filter(|l| !l.starts_with('(')) {
        if line.split_whitespace().any(|w| w == "G93") {
            inverse = true;
        }
        if line.split_whitespace().any(|w| w == "G94") {
            inverse = false;
        }
        let motion = line.split_whitespace().next().unwrap_or("");
        // F on every feed line in inverse time.
        if inverse && ["G1", "G2", "G3"].contains(&motion) {
            assert!(
                line.contains(" F"),
                "{name}: a G93 feed line without F: `{line}`"
            );
        }
        let rotary = line.contains(" A") || line.starts_with('A');
        if rotary && motion == "G1" {
            assert!(
                mode == AxisMode::Simultaneous && inverse,
                "{name}: a rotary word on a G1 outside inverse time: `{line}`"
            );
            rotations += 1;
        } else if rotary {
            if mode == AxisMode::Simultaneous {
                assert!(
                    line.starts_with("G0 ") && !line.contains(" Z"),
                    "{name}: a rotary word on a line other than a G0 without Z or a G93 G1: \
                     `{line}`"
                );
            } else {
                assert!(
                    line.starts_with("G0 A") && line.split_whitespace().count() == 2,
                    "{name}: a rotary word not alone on a G0: `{line}`"
                );
            }
            assert!(
                z.is_some_and(|z| z >= SAFE_R),
                "{name}: a rotation below the clearance height: `{line}`"
            );
            rotations += 1;
        }
        for w in line.split_whitespace() {
            if let Some(v) = w.strip_prefix('Z') {
                z = v.parse().ok();
            }
        }
    }
    assert!(!inverse, "{name}: the file ends in G93");
    assert!(rotations >= 1, "{name}: no rotary word");
}

#[test]
fn linuxcnc_rotary_goldens_match() {
    let bless = std::env::var_os("PATHCRAFT_BLESS").is_some();
    let m = machine();
    let workholding = Workholding::Rotary {
        joint: "A".into(),
        pivot: None,
    };
    let mut diffs = Vec::new();
    for (name, axis_mode, items) in cases() {
        // Inverse time on the test-only copy, until M7.2 (`linuxcnc_g93`).
        let d = if name == "simultaneous-inverse-time" {
            linuxcnc_g93()
        } else {
            dialects::linuxcnc()
        };
        let p = Program {
            setup: "bar".into(),
            blocks: vec![Block {
                source: OpRef {
                    op_id: "op-1".into(),
                    region: None,
                },
                axis_mode,
                items,
            }],
        };
        let files = pathcraft_post::post(&PostInput {
            program: &p,
            start: pose((0.0, 0.0, SAFE_R), UnitVec3::Z),
            safe_z: SAFE_R,
            machine: &m,
            workholding: &workholding,
            dialect: &d,
            wcs: WcsRegister::G54,
            job_name: name,
            tool_names: &BTreeMap::new(),
            keep_down: false,
        })
        .unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(files.len(), 1, "{name}");
        let text = &files[0].text;
        check_rotary_file(name, text, axis_mode);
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
        "rotary goldens out of date (review, then PATHCRAFT_BLESS=1 cargo test -p pathcraft-post \
         --test rotary_golden): {diffs:?}"
    );
}

/// An index angle that radians do not hold exactly (30°): the moves after the turn keep it,
/// though the angle solved again from their tool axis differs from it in the last bits, which
/// must not read as a turn of the joint (a regression test: such moves were refused).
#[test]
fn the_moves_after_a_turn_to_30_degrees_keep_its_angle() {
    let d = dialects::linuxcnc();
    let m = machine();
    let workholding = Workholding::Rotary {
        joint: "A".into(),
        pivot: None,
    };
    // The A joint turns about -X, so at A = 30 the tool axis is +Z turned by 30° about +X; its
    // sine as linking's frame gives it, one bit below 0.5.
    #[allow(clippy::excessive_precision)]
    let (s, c) = (0.49999999999999994_f64, 0.8660254037844387_f64);
    let axis = UnitVec3::new(Vec3::new(0.0, -s, c)).unwrap();
    // A point (x, y, z) of the operation frame in the workpiece frame.
    let at = |x: f64, y: f64, z: f64| pose((x, y * c - z * s, y * s + z * c), axis);
    let to = at(0.0, 0.0, SAFE_R);
    let items = vec![
        Item::ToolChange {
            tool: "flat6".into(),
            number: 1,
        },
        reorient(axis, 30.0, (to.p.x, to.p.y, to.p.z)),
        Item::Spindle {
            rpm: 18000.0,
            dir: SpindleDir::Cw,
        },
        rapid(at(10.0, 3.0, SAFE_R)),
        feed(at(10.0, 3.0, 10.0)),
        feed(at(40.0, 3.0, 10.0)),
        rapid(at(40.0, 3.0, SAFE_R)),
    ];
    let p = Program {
        setup: "bar".into(),
        blocks: vec![Block {
            source: OpRef {
                op_id: "op-1".into(),
                region: None,
            },
            axis_mode: AxisMode::Indexed,
            items,
        }],
    };
    let files = pathcraft_post::post(&PostInput {
        program: &p,
        start: pose((0.0, 0.0, SAFE_R), UnitVec3::Z),
        safe_z: SAFE_R,
        machine: &m,
        workholding: &workholding,
        dialect: &d,
        wcs: WcsRegister::G54,
        job_name: "thirty",
        tool_names: &BTreeMap::new(),
        keep_down: false,
    })
    .unwrap();
    let text = &files[0].text;
    check_rotary_file("thirty", text, AxisMode::Indexed);
    let turns: Vec<&str> = text.lines().filter(|l| l.starts_with("G0 A")).collect();
    assert_eq!(turns, ["G0 A0", "G0 A30"], "{text}");
    assert!(text.lines().any(|l| l.starts_with("G1 X40")), "{text}");
}
