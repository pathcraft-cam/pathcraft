//! The oracle on linked pose chains (M7.12): grooves wrapped round a cylinder stock, linked by
//! `link_poses` with its feeds held to the joints' rates by `limit_pose_feeds`, written as
//! G-code by a small writer of this test (the post writes no `Simultaneous` block before
//! M7.10) and judged by the oracle's checks on turning moves (M7.6): rapid clearance on the
//! cylinder, gouges and contact along turning moves, rotary feed limits. Each fault is shown to
//! be found where the linked program passes.
//!
//! The machine is a fourth axis, A about X through the WCS origin (D63), `safe_r` 20 mm, T1 a
//! 6 mm flat cutter. The stock is a Ø20 × 40 mm cylinder about the axis, the part a 40 × 12 ×
//! 12 mm bar inside it, whose edges stand 6√2 ≈ 8.485 mm from the axis. Every groove runs out
//! past an end of the stock before its retract (a retract from a groove's end wall reads as
//! contact on the tri-dexel stock, issue #140).

use pathcraft_gcode::Profile;
use pathcraft_geom::Pose;
use pathcraft_geom::UnitVec3;
use pathcraft_geom::Vec3;
use pathcraft_geom::m;
use pathcraft_ir::Item;
use pathcraft_ir::JointHint;
use pathcraft_ir::MoveKind;
use pathcraft_ir::Shape;
use pathcraft_job::Feeds;
use pathcraft_job::Linking;
use pathcraft_kin::Chain;
use pathcraft_kin::Joint;
use pathcraft_kin::JointKind;
use pathcraft_kin::Joints;
use pathcraft_kin::Range;
use pathcraft_linking::FeedLimits;
use pathcraft_linking::PoseLinkParams;
use pathcraft_linking::limit_pose_feeds;
use pathcraft_linking::link_poses;
use pathcraft_mesh::Mesh;
use pathcraft_oracle::AxisLimit;
use pathcraft_oracle::Clearance;
use pathcraft_oracle::Expectations;
use pathcraft_oracle::Limits;
use pathcraft_oracle::RapidPolicy;
use pathcraft_oracle::Report;
use pathcraft_oracle::Resolution;
use pathcraft_oracle::StockShape;
use pathcraft_oracle::Tolerances;
use pathcraft_oracle::VerifyInput;
use pathcraft_oracle::code;
use pathcraft_oracle::verify;
use pathcraft_strategy::PoseBend;
use pathcraft_strategy::PoseChain;
use pathcraft_strategy::PosePoint;
use pathcraft_strategy::PoseToolpath;
use pathcraft_tool::Cutter;
use pathcraft_tool::Tool;
use std::collections::BTreeMap;

const SAFE_R: f64 = 20.0;
/// The part's edges: their distance from the axis.
const EDGE: f64 = 8.485_281_374_238_57;

fn v(x: f64, y: f64, z: f64) -> Vec3 {
    Vec3::new(x, y, z)
}

fn machine() -> Chain {
    let lin = |name: &str, d: Vec3, max_feed: f64| Joint {
        name: name.into(),
        dir: UnitVec3::new(d).expect("a unit vector"),
        kind: JointKind::Linear { limits: None },
        max_feed,
        max_accel: 500.0,
    };
    let a = Joint {
        name: "A".into(),
        dir: UnitVec3::X,
        kind: JointKind::Rotary {
            pivot: Vec3::ZERO,
            range: Range::Continuous,
        },
        max_feed: 3600.0,
        max_accel: 500.0,
    };
    Chain::new(
        vec![
            lin("X", v(1.0, 0.0, 0.0), 5000.0),
            lin("Y", v(0.0, 1.0, 0.0), 5000.0),
            lin("Z", v(0.0, 0.0, 1.0), 1000.0),
            a,
        ],
        &["A"],
        &["X", "Y", "Z"],
    )
    .expect("a valid chain")
}

fn box_mesh(min: Vec3, max: Vec3) -> Mesh {
    let c = |i: usize| {
        v(
            if i & 1 == 0 { min.x } else { max.x },
            if i & 2 == 0 { min.y } else { max.y },
            if i & 4 == 0 { min.z } else { max.z },
        )
    };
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
    Mesh::new((0..8).map(c).collect(), tris).expect("a closed box")
}

fn flat_tool() -> Tool {
    Tool {
        number: 1,
        name: "6 mm flat".into(),
        cutter: Cutter::Flat { d: 6.0 },
        measured_d: None,
        flute_length: 20.0,
        shank_d: 6.0,
        stickout: 30.0,
        gauge_length: 50.0,
        flutes: 2,
        center_cutting: true,
        max_ramp_angle: None,
        holder: vec![],
    }
}

fn axis_limit(name: char, max_feed: f64) -> AxisLimit {
    AxisLimit {
        name,
        min: None,
        max: None,
        max_feed,
    }
}

fn rod() -> VerifyInput {
    let tolerances = Tolerances::owner().expect("the owner's tolerances");
    let mut tools = BTreeMap::new();
    tools.insert(1, flat_tool());
    let mut resolution = Resolution::owner(&tolerances);
    resolution.cell = 0.5;
    VerifyInput {
        part: box_mesh(v(0.0, -6.0, -6.0), v(40.0, 6.0, 6.0)),
        stock: StockShape::Cylinder {
            base: Vec3::ZERO,
            axis: UnitVec3::X,
            radius: 10.0,
            length: 40.0,
        },
        dialect: Profile::grbl_1_1().with_arc_tolerance(Some(0.002)),
        tools,
        kinematics: machine(),
        limits: Limits {
            axes: vec![
                axis_limit('X', 5000.0),
                axis_limit('Y', 5000.0),
                axis_limit('Z', 1000.0),
                axis_limit('A', 3600.0),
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
            clearance: Clearance::Cylinder {
                point: Vec3::ZERO,
                axis: UnitVec3::X,
                radius: SAFE_R,
                unit_body_in_fixtures: true,
            },
            rapid_policy: RapidPolicy::Retract,
            ignore_regions: vec![],
            faces: None,
            target_triangles: None,
        },
        resolution,
        start: v(0.0, 0.0, 30.0),
        tessellation_tol: None,
        fixtures: vec![],
    }
}

/// The radial pose at `x`, `r` from the axis, where A at `deg` puts the tool.
fn radial(x: f64, r: f64, deg: f64) -> PosePoint {
    let (s, c) = m::sin_cos_deg(deg);
    PosePoint {
        pose: Pose::new(
            v(x, r * s, r * c),
            UnitVec3::new(v(0.0, s, c)).expect("a unit vector"),
        ),
        hint: vec![JointHint {
            joint: "A".into(),
            deg,
        }],
    }
}

/// A groove at radius `r`, wrapped from (x0, a0) to (x1, a1): one helical move about X.
fn groove(x0: f64, a0: f64, x1: f64, a1: f64, r: f64) -> PoseChain {
    PoseChain {
        points: vec![radial(x0, r, a0), radial(x1, r, a1)],
        bends: vec![PoseBend::Arc {
            center: Vec3::ZERO,
            normal: UnitVec3::X,
            ccw: a1 < a0,
        }],
        feed_scale: vec![],
        group: 0,
        ..Default::default()
    }
}

/// Two grooves above the part's edges, the second at another angle and running the other way.
fn grooves(r: f64) -> PoseToolpath {
    PoseToolpath {
        chains: vec![
            groove(5.0, 0.0, 45.0, 90.0, r),
            groove(35.0, 180.0, -5.0, 240.0, r),
        ],
        reorder: false,
    }
}

fn params(safe_r: f64, cut: f64) -> PoseLinkParams {
    PoseLinkParams {
        op_pointer: "/setups/0/operations/0".into(),
        clearance_pointer: "/setups/0/clearance/cylinder/safe_r".into(),
        safe_r,
        feeds: Feeds {
            rpm: 18000.0,
            cut,
            plunge: 150.0,
            ramp: None,
            lead: None,
        },
        linking: Linking::default(),
        ramp_limit: 90.0,
        wrap_radius: None,
    }
}

fn start() -> PosePoint {
    PosePoint {
        pose: Pose::new(v(0.0, 0.0, 30.0), UnitVec3::Z),
        hint: vec![JointHint {
            joint: "A".into(),
            deg: 0.0,
        }],
    }
}

fn limits() -> FeedLimits {
    FeedLimits {
        axes: vec![
            ("X".into(), v(1.0, 0.0, 0.0), 5000.0),
            ("Y".into(), v(0.0, 1.0, 0.0), 5000.0),
            ("Z".into(), v(0.0, 0.0, 1.0), 1000.0),
        ],
        max_plunge: 1000.0,
        max_cut: 4000.0,
        feed_steps: 1000.0,
    }
}

fn f3(x: f64) -> String {
    let s = format!("{x:.3}");
    if s == "-0.000" { "0.000".to_owned() } else { s }
}

/// The joint values of every move, written as G-code: G0 for rapids, G1 in units per minute
/// for moves that turn no joint, G93 inverse time (`F = f / L`, L the IR path's length) for
/// those that do. An arc that turns the joint is one line, which the controller's joint
/// interpolation follows exactly (architecture §12.1); this writer takes no other turning
/// move. `from` must stand at Z 30 with A at 0, where the program's preamble leaves it. Returns the lines and the 1-based line of every item.
fn write(items: &[Item], from: &PosePoint, kin: &Chain) -> (Vec<String>, Vec<usize>) {
    let mut lines: Vec<String> = [
        "(PathCraft pose linking test)",
        "G21",
        "G17 G90 G91.1 G94",
        "G40 G80 G49",
        "G54",
        "G0 Z30",
        "G0 A0",
        "M3 S18000",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    let a = kin.index("A").expect("A");
    let hints = |h: &[JointHint]| -> Vec<(usize, f64)> {
        h.iter().map(|h| (a, h.deg * m::PI / 180.0)).collect()
    };
    let mut q = pathcraft_kin::ik(kin, from.pose, &Joints(vec![0.0; 4]), &hints(&from.hint))
        .expect("the start");
    let mut at = from.pose.p;
    let mut inverse = false;
    // The program's first rapid sets X and Y at the start's height (Z 30, above the
    // clearance cylinder), so the machine is known everywhere before the tool moves down.
    lines.push(format!("G0 X{} Y{}", f3(q.0[0]), f3(q.0[1])));
    let mut written: [Option<String>; 4] = [
        Some(f3(q.0[0])),
        Some(f3(q.0[1])),
        Some(f3(30.0)),
        Some(f3(0.0)),
    ];
    let mut item_lines = Vec::new();
    for item in items {
        let Item::Move(mv) = item else {
            item_lines.push(0);
            continue;
        };
        let next = pathcraft_kin::ik(kin, mv.to, &q, &hints(&mv.hint)).expect("a reachable pose");
        let turning = q.0[a] != next.0[a];
        match mv.shape {
            Shape::Line => assert!(
                !turning || mv.kind == MoveKind::Rapid && (q.0[a] - next.0[a]).abs() < 1e-6,
                "this writer takes no straight turning move"
            ),
            Shape::Arc { normal, .. } => assert!(
                turning && normal.approx_eq(UnitVec3::X, 0.0),
                "this writer takes arcs about the joint's line only"
            ),
        }
        // Only the words that change, as a post writes them; X and Y are unknown until written
        // (the program's start sets only Z and A).
        let values = [
            ('X', next.0[0]),
            ('Y', next.0[1]),
            ('Z', next.0[2]),
            ('A', next.0[a] * 180.0 / m::PI),
        ];
        let words: Vec<String> = values
            .iter()
            .zip(written.iter_mut())
            .filter_map(|(&(l, x), w)| {
                let text = f3(x);
                (w.as_deref() != Some(text.as_str())).then(|| {
                    *w = Some(text.clone());
                    format!("{l}{text}")
                })
            })
            .collect();
        let words = words.join(" ");
        let line = match mv.kind {
            MoveKind::Rapid => format!("G0 {words}"),
            MoveKind::Feed { f, .. } if turning => {
                let length = match mv.shape {
                    Shape::Line => (mv.to.p - at).length(),
                    Shape::Arc { center, normal, .. } => {
                        let n = normal.get();
                        let w = at - center;
                        let r = (w - n * w.dot(n)).length();
                        let sweep = (next.0[a] - q.0[a]).abs();
                        let rise = (mv.to.p - at).dot(n);
                        (sweep * r * sweep * r + rise * rise).sqrt()
                    }
                };
                let mode = if inverse { "" } else { "G93 " };
                inverse = true;
                format!("{mode}G1 {words} F{}", f3(f / length))
            }
            MoveKind::Feed { f, .. } => {
                let mode = if inverse { "G94 " } else { "" };
                inverse = false;
                format!("{mode}G1 {words} F{}", f3(f))
            }
            MoveKind::Beam { .. } => panic!("no beam here"),
        };
        if inverse && mv.kind == MoveKind::Rapid {
            lines.push("G94".to_owned());
            inverse = false;
        }
        lines.push(line);
        item_lines.push(lines.len());
        q = next;
        at = mv.to.p;
    }
    if inverse {
        lines.push("G94".to_owned());
    }
    lines.extend(["M5", "M9", "M30"].iter().map(|s| s.to_string()));
    (lines, item_lines)
}

fn judge(lines: &[String]) -> Report {
    let mut text = lines.join("\n");
    text.push('\n');
    verify(text.as_bytes(), &rod())
}

fn blocks(r: &Report) -> Vec<String> {
    r.blocking()
        .map(|f| format!("{}@{}: {}", f.code, f.line, f.message))
        .collect()
}

/// Links `tp` and limits its feeds, as the engine does.
fn linked(tp: &PoseToolpath, p: &PoseLinkParams) -> Vec<Item> {
    let mut l = link_poses(tp, p, &machine(), &start()).expect("linked");
    limit_pose_feeds(&mut l.items, &start(), &machine(), &limits()).expect("limited");
    l.items
}

/// Two wrapped grooves, entered down the tool axis, linked on the cylinder with A and X
/// turning and moving together: the oracle passes them, with every rapid clear of the
/// clearance cylinder and the turning cuts free of gouges.
#[test]
fn linked_grooves_pass_the_oracle() {
    let items = linked(&grooves(9.0), &params(SAFE_R, 400.0));
    let (lines, _) = write(&items, &start(), &machine());
    let r = judge(&lines);
    assert!(r.pass, "{:?}\n{}", blocks(&r), lines.join("\n"));
    assert!(r.metrics.tri_dexel);
    assert!(r.metrics.removed_volume_mm3 > 0.0);
    // The two grooves are the moves that turn the joint at a feed.
    assert_eq!(r.motion.len(), 2, "{:?}", r.motion);
    assert_eq!(r.count(code::RAPID_CLEARANCE), 0);
    assert_eq!(r.count(code::RAPID_CONTACT), 0);
    // A link turns the joint while X moves, on the cylinder.
    assert!(
        lines.iter().any(|l| l.starts_with("G0 X35.000 A180.000")),
        "{}",
        lines.join("\n")
    );
}

/// A clearance cylinder inside the stock (`safe_r` 9.5 against its radius 10): the links and
/// retracts that turn the part under the tool are found by the oracle at their lines, so the
/// links really run where `safe_r` puts them.
#[test]
fn a_clearance_cylinder_inside_the_stock_is_found_at_the_links() {
    let items = linked(&grooves(9.0), &params(9.5, 400.0));
    let (lines, at) = write(&items, &start(), &machine());
    let r = judge(&lines);
    assert!(!r.pass);
    let rapid_lines: Vec<usize> = items
        .iter()
        .zip(&at)
        .filter(|(i, _)| matches!(i, Item::Move(m) if m.kind == MoveKind::Rapid))
        .map(|(_, &l)| l)
        .collect();
    let found: Vec<usize> = r
        .blocking()
        .filter(|f| f.code == code::RAPID_CLEARANCE || f.code == code::RAPID_CONTACT)
        .map(|f| f.line)
        .collect();
    assert!(!found.is_empty(), "{:?}", blocks(&r));
    assert!(
        found.iter().all(|l| rapid_lines.contains(l)),
        "{found:?} {rapid_lines:?} {:?}",
        blocks(&r)
    );
}

/// A cut feed whose A rate would pass 3600 deg/min: unlimited, the oracle finds the feed limit
/// at the groove's line; held to the joint's rate by `limit_pose_feeds`, it passes.
#[test]
fn feeds_held_to_the_joints_rates_pass_the_oracles_rotary_feed_limit() {
    let tp = grooves(9.0);
    let p = params(SAFE_R, 3000.0);
    let raw = link_poses(&tp, &p, &machine(), &start())
        .expect("linked")
        .items;
    let (lines, at) = write(&raw, &start(), &machine());
    let r = judge(&lines);
    let groove_lines: Vec<usize> = raw
        .iter()
        .zip(&at)
        .filter(|(i, _)| {
            matches!(i, Item::Move(m) if matches!(m.shape, Shape::Arc { .. })
                && m.kind != MoveKind::Rapid)
        })
        .map(|(_, &l)| l)
        .collect();
    let over: Vec<usize> = r.with_code(code::FEED_LIMIT).map(|f| f.line).collect();
    assert_eq!(over, groove_lines, "{:?}", blocks(&r));
    let items = linked(&tp, &p);
    let (lines, _) = write(&items, &start(), &machine());
    let r = judge(&lines);
    assert!(r.pass, "{:?}\n{}", blocks(&r), lines.join("\n"));
    for m in &r.motion {
        assert!(m.joint_rates["A"] <= 3600.0, "{:?}", m.joint_rates);
    }
}

/// Grooves cut below the part's edges: the oracle finds the gouge on the turning cut, not on a
/// link, so the linked moves around a cut add none of their own.
#[test]
fn a_gouge_along_a_turning_cut_is_found_at_the_cut() {
    let deep = EDGE - 0.5;
    let items = linked(&grooves(deep), &params(SAFE_R, 400.0));
    let (lines, at) = write(&items, &start(), &machine());
    let r = judge(&lines);
    let cut_lines: Vec<usize> = items
        .iter()
        .zip(&at)
        .filter(|(i, _)| {
            matches!(i, Item::Move(m) if matches!(m.kind, MoveKind::Feed { class: pathcraft_ir::FeedClass::Cut, .. }))
        })
        .map(|(_, &l)| l)
        .collect();
    // Line 0 is the final stock's comparison with the part, at no line.
    let gouges: Vec<usize> = r
        .with_code(code::GOUGE)
        .map(|f| f.line)
        .filter(|&l| l != 0)
        .collect();
    assert!(!gouges.is_empty(), "{:?}", blocks(&r));
    assert!(gouges.iter().all(|l| cut_lines.contains(l)), "{gouges:?}");
}

/// The grooves as a wrapped operation reports them: the material 1 mm above each entry (the
/// stock's radius 10 over a groove at 9). The entry's rapid stops 1 mm above the stock and
/// the oracle passes the program.
#[test]
fn a_rapid_to_the_standoff_above_the_reported_material_passes_the_oracle() {
    let mut tp = grooves(9.0);
    for c in &mut tp.chains {
        c.material_above = Some(1.0);
    }
    let items = linked(&tp, &params(SAFE_R, 400.0));
    let (lines, _) = write(&items, &start(), &machine());
    let r = judge(&lines);
    assert!(r.pass, "{:?}\n{}", blocks(&r), lines.join("\n"));
    // The entry's rapid ends 1 mm above the stock (Z 11 at A 0 and A 180).
    assert_eq!(
        lines.iter().filter(|l| l.starts_with("G0 Z11.000")).count(),
        2,
        "{}",
        lines.join("\n")
    );
}

/// Line leads on the unrolled plane of the grooves: helices that continue each groove, fed at
/// a feed that turns the joint. The oracle passes the program.
#[test]
fn line_leads_on_the_unrolled_plane_pass_the_oracle() {
    let mut tp = grooves(9.0);
    for c in &mut tp.chains {
        c.line_room = [2.0, 2.0];
    }
    let mut p = params(SAFE_R, 400.0);
    p.wrap_radius = Some(9.0);
    p.linking.lead_in = Some(pathcraft_job::Lead::Line { length: 2.0 });
    p.linking.lead_out = Some(pathcraft_job::Lead::Line { length: 2.0 });
    let items = linked(&tp, &p);
    let (lines, _) = write(&items, &start(), &machine());
    let r = judge(&lines);
    assert!(r.pass, "{:?}\n{}", blocks(&r), lines.join("\n"));
    // Each groove has a lead-in, its cut and a lead-out that turn the joint at a feed.
    assert_eq!(r.motion.len(), 6, "{:?}", r.motion);
}

/// A chain that understates its material (5 mm clear of it, where the stock stands 1 mm
/// above the groove): the entry's rapid runs into the stock, and the oracle finds it at that
/// rapid. With a lead-in the entry is the lead's start, where nothing was measured: linking
/// plunges from the cylinder there whatever the chain says, and the program passes.
#[test]
fn an_understated_material_is_found_and_a_lead_ins_entry_plunges_from_the_cylinder() {
    let mut tp = grooves(9.0);
    for c in &mut tp.chains {
        c.material_above = Some(-5.0);
        c.line_room = [2.0, 2.0];
    }
    let items = linked(&tp, &params(SAFE_R, 400.0));
    let (lines, at) = write(&items, &start(), &machine());
    let r = judge(&lines);
    // The rapid straight down onto the first groove's start, inside the stock.
    let entry = items
        .iter()
        .zip(&at)
        .find(|(i, _)| {
            matches!(i, Item::Move(m) if m.kind == MoveKind::Rapid
            && (m.to.p - v(5.0, 0.0, 9.0)).length() < 1e-9)
        })
        .map(|(_, &l)| l)
        .expect("the rapid onto the groove");
    let found: Vec<usize> = r
        .blocking()
        .filter(|f| f.code == code::RAPID_CONTACT || f.code == code::RAPID_CLEARANCE)
        .map(|f| f.line)
        .collect();
    assert!(
        found.contains(&entry),
        "{:?}\n{}",
        blocks(&r),
        lines.join("\n")
    );
    let mut p = params(SAFE_R, 400.0);
    p.wrap_radius = Some(9.0);
    p.linking.lead_in = Some(pathcraft_job::Lead::Line { length: 2.0 });
    let items = linked(&tp, &p);
    let (lines, _) = write(&items, &start(), &machine());
    let r = judge(&lines);
    assert!(r.pass, "{:?}\n{}", blocks(&r), lines.join("\n"));
    // Every descent onto a lead's start is a plunge from the cylinder: no rapid ends below
    // Z 20, and each groove is entered by one plunge to Z 9.
    assert!(
        lines
            .iter()
            .filter(|l| l.starts_with("G0") && l.contains('Z'))
            .all(|l| l.contains("Z20.000") || l.contains("Z30")),
        "{}",
        lines.join("\n")
    );
    assert_eq!(
        lines.iter().filter(|l| l.starts_with("G1 Z9.000")).count(),
        2,
        "{}",
        lines.join("\n")
    );
}

/// A lead that runs into the part: a groove beyond the stock's end at radius 6.3, turning A from
/// 0° to 6°, whose lead-out of 6 mm, within the room the chain (wrongly) reports, carries the
/// tilted tool back over the bar's top face. The oracle finds the gouge at the lead-out's line.
#[test]
fn a_lead_into_the_part_is_found_at_the_lead() {
    let r = 6.3;
    let mut g = groove(50.0, 0.0, 44.0, 6.0, r);
    g.line_room = [0.0, 6.0];
    let tp = PoseToolpath {
        chains: vec![g],
        reorder: false,
    };
    let mut p = params(SAFE_R, 400.0);
    p.wrap_radius = Some(r);
    p.linking.lead_out = Some(pathcraft_job::Lead::Line { length: 6.0 });
    let items = linked(&tp, &p);
    let (lines, at) = write(&items, &start(), &machine());
    let report = judge(&lines);
    let lead = items
        .iter()
        .zip(&at)
        .find(|(i, _)| {
            matches!(i, Item::Move(m) if matches!(m.kind, MoveKind::Feed {
                class: pathcraft_ir::FeedClass::LeadOut, .. }))
        })
        .map(|(_, &l)| l)
        .expect("a lead-out");
    let gouges: Vec<usize> = report.with_code(code::GOUGE).map(|f| f.line).collect();
    assert!(
        gouges.contains(&lead),
        "{gouges:?} {lead} {:?}\n{}",
        blocks(&report),
        lines.join("\n")
    );
}
