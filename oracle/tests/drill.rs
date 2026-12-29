//! Drills (D151; oracle.md §2 step 3, "A drill"): the oracle reads a drill as a sharp cone of
//! its point angle under a cylinder of its diameter, sweeps that cone into the stock, and
//! refuses a drill that removes material on a move not along its axis (`drill_off_axis`).
//! Parts generated in code: a block with a round blind hole, its floor a cone of the drill's
//! point angle or flat, and a polygon of many sides around the drill's circle as its wall.

mod common;
use common::*;
use pathcraft_geom::Pose;
use pathcraft_geom::UnitVec3;
use pathcraft_geom::Vec3;
use pathcraft_geom::m;
use pathcraft_mesh::Mesh;
use pathcraft_oracle::StockShape;
use pathcraft_oracle::VerifyInput;
use pathcraft_oracle::code;
use pathcraft_oracle::fk::PoseSegment;
use pathcraft_oracle::heightmap::Grid;
use pathcraft_oracle::heightmap::Heightmap;
use pathcraft_oracle::profile::CutterShape;
use pathcraft_oracle::profile::ToolModel;
use pathcraft_oracle::verify;
use pathcraft_tool::Cutter;
use pathcraft_tool::Tool;

/// The drill of these tests: Ø5 mm.
const D: f64 = 5.0;
const R: f64 = D / 2.0;
/// Sides of the hole's wall: its corners stand R (1/cos(π/64) − 1) ≈ 0.003 mm outside the
/// drill's circle, below `leftover_mm`.
const SIDES: u32 = 64;

fn drill(point_angle: f64) -> Cutter {
    Cutter::Drill { d: D, point_angle }
}

fn drill_tool(number: u32, cutter: Cutter) -> Tool {
    Tool {
        number,
        name: format!("{} T{number}", cutter.kind_name()),
        cutter,
        measured_d: None,
        flute_length: 30.0,
        shank_d: D,
        stickout: 40.0,
        gauge_length: 60.0,
        flutes: 2,
        center_cutting: true,
        max_ramp_angle: None,
        holder: vec![],
    }
}

/// tan of half the point angle.
fn tan_half(angle: f64) -> f64 {
    m::tan(m::deg_to_rad(angle / 2.0))
}

/// The height of the drill's cone: where its flank reaches the full diameter, above the tip.
fn cone_height(angle: f64) -> f64 {
    R / tan_half(angle)
}

#[test]
fn a_drill_is_read_as_a_sharp_cone_of_its_point_angle() {
    let t = ToolModel::from_tool(&drill_tool(1, drill(118.0))).unwrap();
    assert!(t.drill);
    match t.shape {
        CutterShape::Cone {
            radius,
            tip,
            tan,
            flute_length,
            shank_radius,
        } => {
            assert_eq!((radius, tip, flute_length, shank_radius), (R, 0.0, 30.0, R));
            assert!((tan - tan_half(118.0)).abs() < 1e-15, "{tan}");
        }
        s => panic!("{s:?}"),
    }
    // Every other kind is no drill.
    let flat = ToolModel::from_tool(&flat_tool(2, 6.0)).unwrap();
    assert!(!flat.drill);
    for bad in [0.0, 180.0, -10.0, f64::NAN, f64::INFINITY] {
        let e = ToolModel::from_tool(&drill_tool(1, drill(bad))).unwrap_err();
        assert!(e.contains("angle"), "{bad}: {e}");
    }
    let mut measured = drill_tool(1, drill(118.0));
    measured.measured_d = Some(4.98);
    let e = ToolModel::from_tool(&measured).unwrap_err();
    assert!(e.contains("measured diameter"), "{e}");
}

fn seg(a: Vec3, b: Vec3) -> PoseSegment {
    PoseSegment {
        from: Pose::new(a, UnitVec3::Z),
        to: Pose::new(b, UnitVec3::Z),
    }
}

/// A plunge into a plate on 0.01 mm cells: the stock left is the drill's cone, the tip's
/// depth on the axis and the full diameter `R / tan(angle / 2)` above it, and the plate
/// untouched outside the drill's circle.
#[test]
fn a_drilled_hole_has_a_cone_bottom_in_the_stock() {
    for angle in [90.0, 118.0, 135.0] {
        let shape = ToolModel::from_tool(&drill_tool(1, drill(angle)))
            .unwrap()
            .shape;
        let g = Grid {
            cell: 0.01,
            i0: -300,
            j0: -300,
            nx: 600,
            ny: 600,
        };
        let plate = StockShape::Box {
            min: v(-3.0, -3.0, -10.0),
            max: v(3.0, 3.0, 0.0),
        };
        let mut hm = Heightmap::tile(&plate, g).unwrap();
        // The tip on a cell centre, 4 mm deep.
        let c = 0.005;
        let tip = -4.0;
        hm.cut(&shape, &seg(v(c, c, 1.0), v(c, c, tip)), 1, 0.0)
            .unwrap();
        let tan = tan_half(angle);
        let at = |i: usize, j: usize| hm.cell(i, j).unwrap().0 as f64;
        // The tip on the axis.
        assert!(
            (at(300, 300) - tip).abs() < 1e-6,
            "{angle}: {}",
            at(300, 300)
        );
        // Along the row through the axis: the cone up to the full diameter, then the top.
        for i in 0..600 {
            let rho = (hm.grid.cx(i) - c).abs();
            let h = at(i, 300);
            let want = if rho <= R { tip + rho / tan } else { 0.0 };
            assert!(
                (h - want.min(0.0)).abs() < 1e-5,
                "{angle} ρ {rho}: {h} vs {want}"
            );
        }
        // The full diameter: the last cell inside it is within a cell of the cone's height.
        let edge = (0..600)
            .filter(|&i| (hm.grid.cx(i) - c).abs() <= R)
            .map(|i| at(i, 300))
            .fold(f64::NEG_INFINITY, f64::max);
        let full = tip + cone_height(angle);
        assert!(
            edge <= full + 1e-6 && edge > full - 0.01 / tan,
            "{angle}: {edge} vs {full}"
        );
    }
}

/// A 20 × 20 × 10 block (top at z 0) with a round blind hole at (10, 10), Ø`D`, its wall a
/// polygon of [`SIDES`] sides around the drill's circle. `floor`: `Some(angle)` a cone of that
/// point angle with its tip at `depth` (its faces touch the drill's cone), `None` flat at
/// `depth`.
fn holed_block(depth: f64, floor: Option<f64>) -> Mesh {
    wide_holed_block(depth, floor, R)
}

/// [`holed_block`] with a hole of radius `radius` (at least the drill's).
fn wide_holed_block(depth: f64, floor: Option<f64>, radius: f64) -> Mesh {
    let (cx, cy) = (10.0, 10.0);
    let rp = radius / m::cos(m::PI / SIDES as f64);
    let wall_z = match floor {
        Some(a) => -depth + radius / tan_half(a),
        None => -depth,
    };
    let mut verts: Vec<Vec3> = Vec::new();
    let mut tris: Vec<[u32; 3]> = Vec::new();
    // Each triangle is turned to face `want`.
    let push = |verts: &Vec<Vec3>, tris: &mut Vec<[u32; 3]>, t: [u32; 3], want: Vec3| {
        let p = |k: u32| verts[k as usize];
        let n = (p(t[1]) - p(t[0])).cross(p(t[2]) - p(t[0]));
        tris.push(if n.dot(want) >= 0.0 {
            t
        } else {
            [t[0], t[2], t[1]]
        });
    };
    // Outer corners, top (0..4) and bottom (4..8), counter-clockwise from (20, 20).
    let corners = [(20.0, 20.0), (0.0, 20.0), (0.0, 0.0), (20.0, 0.0)];
    for &(x, y) in &corners {
        verts.push(v(x, y, 0.0));
    }
    for &(x, y) in &corners {
        verts.push(v(x, y, -10.0));
    }
    // The hole's rim (8..8+n) and the wall's foot (8+n..8+2n).
    let n = SIDES;
    let ang = |k: u32| 2.0 * m::PI * (k % n) as f64 / n as f64;
    for k in 0..n {
        verts.push(v(cx + rp * m::cos(ang(k)), cy + rp * m::sin(ang(k)), 0.0));
    }
    for k in 0..n {
        verts.push(v(
            cx + rp * m::cos(ang(k)),
            cy + rp * m::sin(ang(k)),
            wall_z,
        ));
    }
    // The floor's centre: the cone's tip, or the flat floor's middle.
    let centre = verts.len() as u32;
    verts.push(v(cx, cy, -depth));
    let rim = |k: u32| 8 + k % n;
    let foot = |k: u32| 8 + n + k % n;
    let up = v(0.0, 0.0, 1.0);
    // Top: a fan from each corner over its quarter of the rim, and a triangle between corners.
    let quarter = n / 4;
    for q in 0..4u32 {
        for k in q * quarter..(q + 1) * quarter {
            push(&verts, &mut tris, [q, rim(k), rim(k + 1)], up);
        }
        push(
            &verts,
            &mut tris,
            [q, rim((q + 1) * quarter), (q + 1) % 4],
            up,
        );
    }
    // Outer sides and bottom.
    for q in 0..4u32 {
        let r = (q + 1) % 4;
        let (a, b) = (corners[q as usize], corners[r as usize]);
        let out = v((a.0 + b.0) / 2.0 - cx, (a.1 + b.1) / 2.0 - cy, 0.0);
        push(&verts, &mut tris, [q, r, 4 + r], out);
        push(&verts, &mut tris, [q, 4 + r, 4 + q], out);
    }
    push(&verts, &mut tris, [4, 5, 6], -up);
    push(&verts, &mut tris, [4, 6, 7], -up);
    // The hole's wall, facing its axis, and its floor, facing up.
    for k in 0..n {
        let mid = (ang(k) + ang(k) + 2.0 * m::PI / n as f64) / 2.0;
        let inward = v(-m::cos(mid), -m::sin(mid), 0.0);
        push(&verts, &mut tris, [rim(k), rim(k + 1), foot(k + 1)], inward);
        push(&verts, &mut tris, [rim(k), foot(k + 1), foot(k)], inward);
        push(&verts, &mut tris, [centre, foot(k), foot(k + 1)], up);
    }
    Mesh::new(verts, tris).unwrap()
}

fn hole_input(part: Mesh, angle: f64) -> VerifyInput {
    let mut inp = input(part, v(0.0, 0.0, -10.0), v(20.0, 20.0, 0.0));
    inp.tools.clear();
    inp.tools.insert(1, drill_tool(1, drill(angle)));
    inp
}

/// A plunge at the hole's centre to tip depth `depth`, then `extra` lines in the hole.
fn plunge(depth: f64, extra: &[String]) -> Vec<String> {
    let mut b = vec![
        "G0 X10 Y10".to_owned(),
        "G0 Z1".to_owned(),
        format!("G1 Z{} F100", f(-depth)),
    ];
    b.extend(extra.iter().cloned());
    b.push("G0 Z5".to_owned());
    program(&b)
}

#[test]
fn a_hole_drilled_to_its_depth_passes() {
    for angle in [118.0, 135.0] {
        let r = verify(
            &text(&plunge(6.0, &[])),
            &hole_input(holed_block(6.0, Some(angle)), angle),
        );
        assert!(r.pass, "{angle}: {:?}", blocks(&r));
        assert_eq!(r.count(code::GOUGE), 0);
        assert_eq!(r.count(code::DRILL_OFF_AXIS), 0);
        assert!(r.metrics.removed_volume_mm3 > 0.0);
    }
}

#[test]
fn a_hole_drilled_too_deep_at_the_tip_is_a_gouge() {
    let gouge = tolerances().gouge_mm;
    let angle = 118.0;
    // The tip just past the limit below the part's cone: the exact check reads the tip's
    // depth inside the solid.
    let over = gouge + 0.002;
    let lines = plunge(6.0 + over, &[]);
    let r = verify(
        &text(&lines),
        &hole_input(holed_block(6.0, Some(angle)), angle),
    );
    assert!(!r.pass);
    let ex = r
        .with_code(code::GOUGE)
        .find(|g| g.detail.as_deref() == Some("exact"))
        .unwrap_or_else(|| panic!("{:?}", blocks(&r)));
    assert!((ex.value.unwrap() - over).abs() < 1e-6, "{ex:?}");
    assert_eq!(ex.limit, Some(gouge));
    assert_eq!(
        ex.line,
        line_of(&lines, &format!("G1 Z{} F100", f(-6.0 - over)))
    );
    // Just within the limit it is no gouge.
    let r = verify(
        &text(&plunge(6.0 + gouge - 0.002, &[])),
        &hole_input(holed_block(6.0, Some(angle)), angle),
    );
    assert!(r.pass, "{:?}", blocks(&r));
}

/// A drift in material made of steps each within the noise (review of #242): a plunge 6 mm
/// deep, then 2500 feed moves of 0.0004 mm along X, 1 mm in all. Each step alone is within
/// `height_noise_mm` (0.0005 mm); the drill's distance from the axis line it entered the
/// material on passes the noise at the second step, which is reported, and so is every step
/// after it, the last 1 mm from the line. The same steps taken only to 0.0004 mm in all (4
/// steps of 0.0001 mm) stay within the noise and pass.
#[test]
fn a_drift_of_steps_within_the_noise_is_judged_from_the_entry_line() {
    let noise = tolerances().height_noise_mm;
    let block = box_mesh(v(0.0, 0.0, -10.0), v(20.0, 20.0, -8.0));
    let steps = |n: usize, step: f64| -> Vec<String> {
        (1..=n)
            .map(|k| format!("G1 X{:.4} F100", 10.0 + k as f64 * step))
            .collect()
    };
    let moves = steps(2500, 0.0004);
    assert!(0.0004 < noise);
    let lines = plunge(6.0, &moves);
    let r = verify(&text(&lines), &hole_input(block.clone(), 118.0));
    assert!(!r.pass);
    let n = r.count(code::DRILL_OFF_AXIS);
    assert_eq!(n, 2499, "{:?}", blocks(&r));
    let first = line_of(&lines, &moves[0]);
    // Listed: the 20 largest, the last steps, 1 mm from the line at the end.
    let worst = r
        .with_code(code::DRILL_OFF_AXIS)
        .filter_map(|f| f.value)
        .fold(0.0f64, f64::max);
    assert!((worst - 1.0).abs() < 1e-9, "{worst}");
    assert!(
        r.with_code(code::DRILL_OFF_AXIS).all(|f| f.line > first),
        "the first step is within the noise"
    );
    // Inside the limit as a sequence: 0.0004 mm in all.
    let r = verify(
        &text(&plunge(6.0, &steps(4, 0.0001))),
        &hole_input(block.clone(), 118.0),
    );
    assert_eq!(r.count(code::DRILL_OFF_AXIS), 0, "{:?}", blocks(&r));
    // Leaving the material and entering again starts a new line: the same 1 mm, in two
    // moves of 0.5 mm with a retract above the stock between them, is reported for each.
    let lines = plunge(
        6.0,
        &[
            "G1 X10.5 F100".to_owned(),
            "G0 Z5".to_owned(),
            "G0 X12".to_owned(),
            "G1 Z-6 F100".to_owned(),
        ],
    );
    let r = verify(&text(&lines), &hole_input(block, 118.0));
    let found: Vec<_> = r.with_code(code::DRILL_OFF_AXIS).collect();
    assert_eq!(found.len(), 1, "{:?}", blocks(&r));
    assert_eq!(found[0].line, line_of(&lines, "G1 X10.5 F100"));
}

/// A drift with pieces between its steps that cut nothing (second review of #242): the same
/// 2500 steps of 0.0004 mm, (a) each written twice, the second a feed move of zero length, and
/// (b) each followed by a feed move 0.0001 mm up. A piece that removes nothing keeps the axis
/// line, so both drift past the noise and are reported, the largest 1 mm from the line.
#[test]
fn a_drift_with_moves_that_cut_nothing_between_its_steps_is_still_judged() {
    let block = box_mesh(v(0.0, 0.0, -10.0), v(20.0, 20.0, -8.0));
    let x = |k: usize| format!("{:.4}", 10.0 + k as f64 * 0.0004);
    let twice: Vec<String> = (1..=2500)
        .flat_map(|k| {
            let l = format!("G1 X{} F100", x(k));
            [l.clone(), l]
        })
        .collect();
    let up: Vec<String> = (1..=2500)
        .flat_map(|k| {
            let z = -6.0 + k as f64 * 0.0001;
            [format!("G1 X{} F100", x(k)), format!("G1 Z{:.4} F100", z)]
        })
        .collect();
    for (name, moves) in [("zero-length repeats", twice), ("steps up", up)] {
        let r = verify(
            &text(&plunge(6.0, &moves)),
            &hole_input(block.clone(), 118.0),
        );
        assert!(!r.pass, "{name}");
        assert!(
            r.count(code::DRILL_OFF_AXIS) > 2000,
            "{name}: {}",
            r.count(code::DRILL_OFF_AXIS)
        );
        let worst = r
            .with_code(code::DRILL_OFF_AXIS)
            .filter_map(|f| f.value)
            .fold(0.0f64, f64::max);
        assert!((worst - 1.0).abs() < 1e-9, "{name}: {worst}");
    }
}

/// Two holes joined by a feed move above the stock: the drill reaches the second hole through
/// the air, more than the noise from the first hole's line and from where it last cut, so the
/// second plunge starts a new line and nothing is reported.
#[test]
fn two_holes_joined_by_a_feed_above_the_stock_pass() {
    let block = box_mesh(v(0.0, 0.0, -10.0), v(20.0, 20.0, -8.0));
    let lines = plunge(
        6.0,
        &[
            "G1 Z1 F100".to_owned(),
            "G1 X14 F100".to_owned(),
            "G1 Z-6 F100".to_owned(),
        ],
    );
    let r = verify(&text(&lines), &hole_input(block, 118.0));
    assert!(r.pass, "{:?}", blocks(&r));
    assert_eq!(r.count(code::DRILL_OFF_AXIS), 0);
}

/// A drill in the hole moved sideways in material is refused at that line, its part across
/// the axis as the value; the same move in the air above the stock is no cut and passes.
#[test]
fn a_drill_moved_sideways_in_material_is_refused() {
    let noise = tolerances().height_noise_mm;
    let angle = 118.0;
    // A hole drilled to 6 mm in a plain block (no part in the way: the check is not a gouge).
    let block = box_mesh(v(0.0, 0.0, -10.0), v(20.0, 20.0, -8.0));
    for across in [0.5, 2.0 * noise] {
        let mv = format!("G1 X{:.4} F100", 10.0 + across);
        let lines = plunge(6.0, std::slice::from_ref(&mv));
        let r = verify(&text(&lines), &hole_input(block.clone(), angle));
        assert!(!r.pass, "{across}");
        let found: Vec<_> = r.with_code(code::DRILL_OFF_AXIS).collect();
        assert_eq!(found.len(), 1, "{across}: {:?}", blocks(&r));
        assert_eq!(found[0].line, line_of(&lines, &mv));
        assert!(
            (found[0].value.unwrap() - across).abs() < 1e-9,
            "{:?}",
            found[0]
        );
        assert_eq!(found[0].limit, Some(noise));
    }
    // Across by less than the noise: along the axis, as #160 reads a retract.
    let mv = "G1 X10.0002 F100".to_owned();
    let r = verify(
        &text(&plunge(6.0, std::slice::from_ref(&mv))),
        &hole_input(block.clone(), angle),
    );
    assert_eq!(r.count(code::DRILL_OFF_AXIS), 0, "{:?}", blocks(&r));
    // Sideways above the stock: no material, no finding.
    let lines = program(&[
        "G0 X10 Y10".to_owned(),
        "G0 Z1".to_owned(),
        "G1 Z0.5 F100".to_owned(),
        "G1 X12 F100".to_owned(),
        "G0 Z5".to_owned(),
    ]);
    let r = verify(&text(&lines), &hole_input(block, angle));
    assert!(r.pass, "{:?}", blocks(&r));
}

/// The point angle at a blind hole's floor, in a hole of the drill's own diameter. The
/// achievable surface is swept with the drill's own cone and holds every cutter back by half a
/// cell's diagonal at walls (oracle.md §2 step 4): in such a hole the drill reaches down only
/// until its cone meets the wall's top, `R / tan(angle / 2)` below it. So:
/// - a floor that is a 140° cone: a 140° drill fits it; a sharper 118° drill leaves a ring up
///   to `R (1/tan 59° − 1/tan 70°)` ≈ 0.59 mm at the wall, excused; a blunter 160° drill
///   cuts into it, a gouge;
/// - a flat floor drilled to the tip: the ring the cone leaves is excused for every angle;
/// - drilled only 0.5 mm deep: the stock on the axis stands `R / tan(angle / 2) − 0.5` above
///   what the drill reaches, leftover that a sharper point makes larger.
#[test]
fn the_point_angle_sets_the_leftover_at_a_blind_holes_floor() {
    let floor = 140.0;
    let part = || holed_block(6.0, Some(floor));
    for angle in [140.0, 118.0] {
        let r = verify(&text(&plunge(6.0, &[])), &hole_input(part(), angle));
        assert!(r.pass, "{angle}: {:?}", blocks(&r));
        assert_eq!(
            r.count(code::UNEXPECTED_LEFTOVER),
            0,
            "{angle}: {:?}",
            r.findings
        );
    }
    let r = verify(&text(&plunge(6.0, &[])), &hole_input(part(), 160.0));
    assert!(!r.pass);
    assert!(r.count(code::GOUGE) > 0, "{:?}", blocks(&r));

    let mut left = Vec::new();
    for angle in [90.0, 118.0, 140.0] {
        let flat = || holed_block(6.0, None);
        let r = verify(&text(&plunge(6.0, &[])), &hole_input(flat(), angle));
        assert!(r.pass, "{angle}: {:?}", blocks(&r));
        assert_eq!(
            r.count(code::UNEXPECTED_LEFTOVER),
            0,
            "{angle}: {:?}",
            r.findings
        );
        let r = verify(&text(&plunge(0.5, &[])), &hole_input(flat(), angle));
        assert!(r.pass, "{angle}: {:?}", blocks(&r));
        assert!(r.count(code::UNEXPECTED_LEFTOVER) > 0, "{angle}");
        let max = r.metrics.max_leftover_mm;
        let axis = cone_height(angle) - 0.5;
        // The wall's cells stand up to a cell outside the drill's circle.
        let slack = r.metrics.cell_mm / tan_half(angle);
        assert!((max - axis).abs() <= slack, "{angle}: {max} vs {axis}");
        left.push(max);
    }
    assert!(left[0] > left[1] && left[1] > left[2], "{left:?}");
}

/// The fourth axis at a 30° index: a plunge along the tilted tool axis is along it within the
/// height noise (the forward kinematics leaves about 1e-15 mm across it), a move sideways
/// there is across it by its length. A drill on a rotary setup is refused by name, as every
/// cone cutter is there (its fine tiles are judged on table setups only), never passed.
#[test]
fn a_drill_along_its_axis_at_a_tilted_index_is_along_it() {
    let noise = tolerances().height_noise_mm;
    let chain = fourth_axis();
    let at = |x: f64, z: f64| pathcraft_oracle::fk::pose(&chain, &[x, 0.0, z, 30.0]).unwrap();
    let down = PoseSegment {
        from: at(20.0, 14.0),
        to: at(20.0, 10.0),
    };
    let across = down.across_axis();
    assert!(across <= noise, "{across}");
    assert!((down.from.axis.get().z - m::cos(m::deg_to_rad(30.0))).abs() < 1e-12);
    let sideways = PoseSegment {
        from: at(20.0, 10.0),
        to: at(20.5, 10.0),
    };
    assert!((sideways.across_axis() - 0.5).abs() < 1e-12);

    let mut inp = rotary_bar();
    inp.tools.clear();
    inp.tools.insert(1, drill_tool(1, drill(118.0)));
    let lines: Vec<String> = [
        "(PathCraft drill at an index)",
        "G21",
        "G17 G90 G91.1 G94",
        "G40 G80 G49",
        "G54",
        "G0 Z30",
        "G0 A30",
        "M3 S18000",
        "G0 X20 Y0",
        "G1 Z10 F100",
        "G0 Z30",
        "M5",
        "M9",
        "M30",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    let r = verify(&text(&lines), &inp);
    assert!(!r.pass);
    assert!(
        r.with_code(code::UNSUPPORTED)
            .any(|f| f.message.contains("cone cutter")),
        "{:?}",
        blocks(&r)
    );
}
