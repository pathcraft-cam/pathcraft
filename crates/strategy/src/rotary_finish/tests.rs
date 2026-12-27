use super::*;
use pathcraft_geom::Aabb3;
use pathcraft_job::Heights;
use pathcraft_kin::Joint;
use pathcraft_tool::Tool;

const BALL: Cutter = Cutter::Ball { d: 6.0 };
const FLAT: Cutter = Cutter::Flat { d: 6.0 };
const E: f64 = surface::CHORD_TOL;

fn v3(x: f64, y: f64, z: f64) -> Vec3 {
    Vec3::new(x, y, z)
}

fn joint(name: &str, dir: UnitVec3, kind: JointKind) -> Joint {
    Joint {
        name: name.into(),
        dir,
        kind,
        max_feed: 5000.0,
        max_accel: 500.0,
    }
}

/// X, Y, Z and A about `dir` through the origin, part side, in `range` (radians).
fn machine_about(dir: UnitVec3, range: Range) -> KinChain {
    let linear = JointKind::Linear { limits: None };
    let joints = vec![
        joint("X", UnitVec3::X, linear),
        joint("Y", UnitVec3::Y, linear),
        joint("Z", UnitVec3::Z, linear),
        joint(
            "A",
            dir,
            JointKind::Rotary {
                pivot: Vec3::ZERO,
                range,
            },
        ),
    ];
    KinChain::new(joints, &["A"], &["X", "Y", "Z"]).unwrap()
}

fn machine() -> KinChain {
    machine_about(UnitVec3::X, Range::Continuous)
}

fn tool(cutter: Cutter) -> Tool {
    let d = cutter.diameter();
    Tool {
        number: 3,
        name: "finisher".into(),
        cutter,
        measured_d: None,
        flute_length: 20.0,
        shank_d: d,
        stickout: 30.0,
        gauge_length: 70.0,
        flutes: 2,
        center_cutting: true,
        max_ramp_angle: None,
        holder: vec![],
    }
}

fn ctx(cutter: Cutter) -> Context {
    let stock = Aabb3 {
        min: v3(0.0, -12.0, -12.0),
        max: v3(30.0, 12.0, 12.0),
    };
    Context {
        op_pointer: "/setups/0/operations/0".into(),
        setup_pointer: "/setups/0".into(),
        tool: tool(cutter),
        tool_axis: ToolAxis::Simultaneous {
            policy: "radial".into(),
        },
        stock,
        wcs_origin: Vec3::ZERO,
        part_top: None,
        heights: Heights::default(),
        safe_z: 17.0,
        planar: None,
        solid: None,
        select: Selection::All,
        wants_leads: false,
        keep_down: false,
        helix_r: None,
        material: None,
        cancel: Default::default(),
        fixtures: Vec::new(),
        feed_cap: None,
        faces: None,
    }
}

/// A closed mesh about the X axis through rows at `rows` (x, and how far the row lies below
/// `rho(θ)`; two rows at one x make a wall), `nt` cells around (θ from +Z towards +Y), closed by
/// fans at both ends.
fn revolved_rows(rows: &[(f64, f64)], nt: usize, rho: impl Fn(f64) -> f64) -> Mesh {
    let mut v = Vec::new();
    for &(x, below) in rows {
        for j in 0..nt {
            let t = 2.0 * m::PI * j as f64 / nt as f64;
            let r = rho(t) - below;
            v.push(v3(x, r * m::sin(t), r * m::cos(t)));
        }
    }
    let nx = rows.len() - 1;
    let id = |i: usize, j: usize| (i * nt + j % nt) as u32;
    let mut tris = Vec::new();
    for i in 0..nx {
        for j in 0..nt {
            tris.push([id(i, j), id(i + 1, j), id(i + 1, j + 1)]);
            tris.push([id(i, j), id(i + 1, j + 1), id(i, j + 1)]);
        }
    }
    let c0 = v.len() as u32;
    v.push(v3(rows[0].0, 0.0, 0.0));
    let c1 = v.len() as u32;
    v.push(v3(rows[nx].0, 0.0, 0.0));
    for j in 0..nt {
        tris.push([c0, id(0, j + 1), id(0, j)]);
        tris.push([c1, id(nx, j), id(nx, j + 1)]);
    }
    Mesh::new(v, tris).unwrap()
}

/// A round bar of radius `r` from `x0` to `x1` (64 facets).
fn bar(x0: f64, x1: f64, r: f64) -> Mesh {
    revolved_rows(&[(x0, 0.0), (x1, 0.0)], 64, |_| r)
}

fn cylinder() -> Mesh {
    bar(0.0, 30.0, 10.0)
}

/// A cam: a lobe on a round body, with a groove 2 mm deep between walls at x = 10 and 20.
fn cam() -> Mesh {
    let mut rows = Vec::new();
    for i in 0..=30 {
        let x = i as f64;
        let inside = x > 10.0 && x < 20.0;
        if x == 10.0 {
            rows.push((x, 0.0));
        }
        if x == 20.0 {
            rows.push((x, 2.0));
        }
        rows.push((x, if inside || x == 10.0 { 2.0 } else { 0.0 }));
    }
    revolved_rows(&rows, 72, |t| {
        let lobe = m::cos(t).max(0.0);
        10.0 + 3.0 * lobe * lobe
    })
}

fn finish(stepover: f64, passes: RotaryPasses) -> RotaryFinish {
    RotaryFinish { stepover, passes }
}

/// The closest point of triangle `abc` to `p` (C. Ericson, "Real-Time Collision Detection",
/// 2005, §5.1.5).
fn closest(p: Vec3, a: Vec3, b: Vec3, c: Vec3) -> Vec3 {
    let (ab, ac, ap) = (b - a, c - a, p - a);
    let (d1, d2) = (ab.dot(ap), ac.dot(ap));
    if d1 <= 0.0 && d2 <= 0.0 {
        return a;
    }
    let bp = p - b;
    let (d3, d4) = (ab.dot(bp), ac.dot(bp));
    if d3 >= 0.0 && d4 <= d3 {
        return b;
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        return a + ab * (d1 / (d1 - d3));
    }
    let cp = p - c;
    let (d5, d6) = (ab.dot(cp), ac.dot(cp));
    if d6 >= 0.0 && d5 <= d6 {
        return c;
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        return a + ac * (d2 / (d2 - d6));
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        return b + (c - b) * ((d4 - d3) / ((d4 - d3) + (d5 - d6)));
    }
    let denom = 1.0 / (va + vb + vc);
    a + ab * (vb * denom) + ac * (vc * denom)
}

/// The distance of `p` from the nearest triangle of `mesh`, by a scan of every triangle (the
/// boxes only skip triangles farther than the nearest so far).
fn distance(mesh: &Mesh, p: Vec3) -> f64 {
    let v = mesh.vertices();
    let mut best = f64::INFINITY;
    for t in mesh.triangles() {
        let [a, b, c] = t.map(|i| v[i as usize]);
        let (lo, hi) = (a.min(b).min(c), a.max(b).max(c));
        let out = (lo - p).max(p - hi).max(Vec3::ZERO);
        if out.length() >= best {
            continue;
        }
        best = best.min((closest(p, a, b, c) - p).length());
    }
    best
}

fn hint(p: &PosePoint) -> f64 {
    assert_eq!(p.hint.len(), 1);
    assert_eq!(p.hint[0].joint, "A");
    p.hint[0].deg
}

/// The tool axis forward kinematics gives at `deg` of A.
fn fk_axis(kin: &KinChain, deg: f64) -> Vec3 {
    pathcraft_kin::fk(
        kin,
        &pathcraft_kin::Joints(vec![0.0, 0.0, 0.0, deg * m::PI / 180.0]),
    )
    .unwrap()
    .axis
    .get()
}

/// Every pose is radial about X through the origin, its hint names its axis, and every chain
/// starts and ends at the stock's reach `r_s`.
fn assert_radial(plan: &PosePlan, kin: &KinChain, r_s: f64) {
    for (i, c) in plan.toolpath.chains.iter().enumerate() {
        assert!(c.bends.is_empty() && c.feed_scale.is_empty());
        assert_eq!(c.group, i);
        for p in &c.points {
            let (tip, w) = (p.pose.p, p.pose.axis.get());
            assert!(w.x.abs() < 1e-12, "axis {w} is not perpendicular to X");
            let radial = v3(0.0, tip.y, tip.z);
            assert!(radial.length() > ARC_RADIUS_TOL);
            assert!(radial.cross(w).length() < 1e-9 && radial.dot(w) > 0.0);
            assert!((fk_axis(kin, hint(p)) - w).length() < 1e-9);
        }
        for p in [c.points.first().unwrap(), c.points.last().unwrap()] {
            let r = v3(0.0, p.pose.p.y, p.pose.p.z).length();
            assert!((r - r_s).abs() < 1e-9, "chain {i} enters or leaves at {r}");
        }
    }
}

/// Walks every move densely (the tip on the chord, the joint turning linearly with it) and
/// returns the least distance of the ball's centre from the part less its radius, and the
/// greatest such distance at the chains' points on the surface (not the entries and exits).
fn ball_clearance(plan: &PosePlan, kin: &KinChain, part: &Mesh, big_r: f64) -> (f64, f64) {
    let mut least = f64::INFINITY;
    let mut most = f64::NEG_INFINITY;
    for c in &plan.toolpath.chains {
        let n = c.points.len();
        for (k, pair) in c.points.windows(2).enumerate() {
            let (a, b) = (&pair[0], &pair[1]);
            for s in 0..=4 {
                let t = s as f64 / 4.0;
                let tip = a.pose.p + (b.pose.p - a.pose.p) * t;
                let w = fk_axis(kin, hint(a) + (hint(b) - hint(a)) * t);
                least = least.min(distance(part, tip + w * big_r) - big_r);
            }
            if k + 1 < n - 1 && k + 1 > 0 {
                let d = distance(part, b.pose.p + b.pose.axis.get() * big_r) - big_r;
                most = most.max(d);
            }
        }
    }
    (least, most)
}

#[test]
fn the_radial_axis_is_the_one_forward_kinematics_gives() {
    let kin = machine();
    let plan = super::plan(
        &finish(3.0, RotaryPasses::Around),
        &ctx(BALL),
        &kin,
        &cylinder(),
        12.0,
    )
    .unwrap();
    // Hints from 0 to 360°: A turns +Z towards +Y (architecture §12.1: at A +90° the axis is
    // +Y).
    assert!((fk_axis(&kin, 90.0) - v3(0.0, 1.0, 0.0)).length() < 1e-12);
    assert_radial(&plan, &kin, 12.0);
    let hints: Vec<f64> = plan.toolpath.chains[0].points.iter().map(hint).collect();
    let (lo, hi) = hints
        .iter()
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(l, h), &d| {
            (l.min(d), h.max(d))
        });
    assert_eq!((lo, hi), (0.0, 360.0));
}

#[test]
fn around_passes_ride_on_a_cylinder_without_gouging_it() {
    let kin = machine();
    let part = cylinder();
    let plan = super::plan(
        &finish(2.0, RotaryPasses::Around),
        &ctx(BALL),
        &kin,
        &part,
        12.0,
    )
    .unwrap();
    assert!(plan.diagnostics.is_empty(), "{:?}", plan.diagnostics);
    // One chain: the turns zigzag, joined by steps along the axis on the surface.
    assert_eq!(plan.toolpath.chains.len(), 1);
    assert_radial(&plan, &kin, 12.0);
    let (least, most) = ball_clearance(&plan, &kin, &part, 3.0);
    assert!(least >= -E, "the ball enters the part by {}", -least);
    assert!(
        most <= E,
        "the ball stays {most} mm off the part at a point on the surface"
    );
    // Passes at most 2 mm apart from x = 0 to 30: 16 turns (the steps between them lie at 0°
    // or 360°).
    let xs: std::collections::BTreeSet<i64> = plan.toolpath.chains[0]
        .points
        .iter()
        .filter(|p| hint(p) != 0.0 && hint(p) != 360.0)
        .map(|p| (p.pose.p.x * 1000.0).round() as i64)
        .collect();
    assert_eq!(xs.len(), 16);
    // A ball's cusp between passes 2 mm apart: R − √(R² − 1).
    assert!((plan.scallop - (3.0 - 8.0_f64.sqrt())).abs() < 1e-12);
}

#[test]
fn along_passes_follow_a_cam_lobe_and_groove_without_gouging() {
    let kin = machine();
    let part = cam();
    let plan = super::plan(
        &finish(3.0, RotaryPasses::Along),
        &ctx(BALL),
        &kin,
        &part,
        13.5,
    )
    .unwrap();
    assert!(plan.diagnostics.is_empty(), "{:?}", plan.diagnostics);
    assert_radial(&plan, &kin, 13.5);
    let (least, most) = ball_clearance(&plan, &kin, &part, 3.0);
    assert!(least >= -E, "the ball enters the part by {}", -least);
    assert!(
        most <= E,
        "the ball stays {most} mm off the part at a point on the surface"
    );
    // Passes at most 3 mm apart on the cylinder of 13.5 mm: 29 angles.
    let angles: std::collections::BTreeSet<i64> = plan
        .toolpath
        .chains
        .iter()
        .flat_map(|c| c.points.iter().map(|p| (hint(p) * 1e6).round() as i64))
        .collect();
    assert!(angles.len() >= 29);
    let along = scallop(BALL, RotaryPasses::Along, 2.0 * m::PI / 29.0, 13.5).unwrap();
    assert_eq!(plan.scallop, along);
}

#[test]
fn around_passes_over_a_cam_do_not_gouge_it() {
    let kin = machine();
    let part = cam();
    let plan = super::plan(
        &finish(1.5, RotaryPasses::Around),
        &ctx(BALL),
        &kin,
        &part,
        13.5,
    )
    .unwrap();
    let (least, most) = ball_clearance(&plan, &kin, &part, 3.0);
    assert!(least >= -E, "the ball enters the part by {}", -least);
    assert!(most <= E, "{most}");
}

#[test]
fn a_flat_end_mill_leaves_a_groove_wall_by_ending_its_chain() {
    let kin = machine();
    let part = cam();
    let plan = super::plan(
        &finish(3.0, RotaryPasses::Along),
        &ctx(FLAT),
        &kin,
        &part,
        13.5,
    )
    .unwrap();
    // The flat bottom's location jumps at the groove's walls: the chains end and start again
    // there instead of cutting across.
    assert!(
        plan.toolpath.chains.len() > 29,
        "{}",
        plan.toolpath.chains.len()
    );
    assert_radial(&plan, &kin, 13.5);
    // Every point on the surface: the flat end mill (a column of radius 3 from its tip up)
    // keeps the part's vertices out of it.
    for c in &plan.toolpath.chains {
        for p in &c.points {
            let (tip, w) = (p.pose.p, p.pose.axis.get());
            for &v in part.vertices() {
                let up = (v - tip).dot(w);
                let side = ((v - tip) - w * up).length();
                assert!(
                    !(up > E && side < 3.0 - 1e-9),
                    "vertex {v} inside the tool at {tip}"
                );
            }
        }
    }
}

#[test]
fn an_allowance_keeps_the_ball_off_the_part() {
    let kin = machine();
    let part = cylinder();
    let mut c = ctx(BALL);
    c.heights.allowance_xy = Some(0.5);
    c.heights.allowance_z = Some(0.5);
    let plan = super::plan(&finish(2.0, RotaryPasses::Around), &c, &kin, &part, 12.0).unwrap();
    let (least, most) = ball_clearance(&plan, &kin, &part, 3.0);
    assert!(least >= 0.5 - E, "{least}");
    assert!(most <= 0.5 + E, "{most}");
}

#[test]
fn a_gap_between_two_parts_is_off_part() {
    let kin = machine();
    // Two bodies with a gap between them.
    let (a, b) = (bar(0.0, 10.0, 10.0), bar(20.0, 30.0, 10.0));
    let mut v = a.vertices().to_vec();
    let off = v.len() as u32;
    v.extend_from_slice(b.vertices());
    let mut t = a.triangles().to_vec();
    t.extend(b.triangles().iter().map(|t| t.map(|i| i + off)));
    let part = Mesh::new(v, t).unwrap();
    let plan = super::plan(
        &finish(3.0, RotaryPasses::Along),
        &ctx(BALL),
        &kin,
        &part,
        12.0,
    )
    .unwrap();
    let d = plan
        .diagnostics
        .iter()
        .find(|d| d.code == dropcutter::OFF_PART)
        .expect("the gap is reported");
    assert_eq!(d.severity, Severity::Warning);
    assert!(d.message.contains("stretches"), "{}", d.message);
    // No chain crosses the gap.
    for c in &plan.toolpath.chains {
        let xs: Vec<f64> = c.points.iter().map(|p| p.pose.p.x).collect();
        assert!(xs.iter().all(|&x| x <= 13.0 + E) || xs.iter().all(|&x| x >= 17.0 - E));
    }
    let (least, _) = ball_clearance(&plan, &kin, &part, 3.0);
    assert!(least >= -E);
}

#[test]
fn short_flutes_lift_the_tool_and_say_so() {
    let kin = machine();
    let part = cylinder();
    let mut c = ctx(BALL);
    c.tool.flute_length = 2.0;
    // The stock reaches 15 mm: the shank stays outside it, so the tip stays 13.01 mm out.
    let plan = super::plan(&finish(3.0, RotaryPasses::Around), &c, &kin, &part, 15.0).unwrap();
    let d = plan
        .diagnostics
        .iter()
        .find(|d| d.code == dropcutter::SHANK_LIFT)
        .expect("the lift is reported");
    // The facets lie 10·cos(π/64) from the axis: the tool is held up to 13.01 mm less that.
    let most = format!("{} mm above", num(13.01 - 10.0 * m::cos(m::PI / 64.0)));
    assert!(d.message.contains(&most), "{}", d.message);
    for ch in &plan.toolpath.chains {
        for p in &ch.points {
            assert!(v3(0.0, p.pose.p.y, p.pose.p.z).length() >= 13.01 - 1e-9);
        }
    }
}

#[test]
fn a_fixture_at_one_end_shortens_the_passes() {
    let kin = machine();
    let part = cylinder();
    let mut c = ctx(BALL);
    // Chuck jaws over x from −10 to 2.
    c.fixtures.push(Aabb3 {
        min: v3(-10.0, -20.0, -20.0),
        max: v3(2.0, 20.0, 20.0),
    });
    let plan = super::plan(&finish(2.0, RotaryPasses::Around), &c, &kin, &part, 12.0).unwrap();
    let d = plan
        .diagnostics
        .iter()
        .find(|d| d.code == UNREACHABLE)
        .expect("the stretch is reported");
    assert_eq!(d.pointer, "/setups/0/fixtures/0");
    for ch in &plan.toolpath.chains {
        for p in &ch.points {
            assert!(p.pose.p.x >= 5.0 - 1e-9, "{}", p.pose.p.x);
        }
    }
    // A fixture between the part's ends is refused.
    c.fixtures[0] = Aabb3 {
        min: v3(14.0, -20.0, -20.0),
        max: v3(16.0, 20.0, 20.0),
    };
    let e = plan_err(&finish(2.0, RotaryPasses::Around), &c, &kin, &part, 12.0);
    assert_eq!(
        (e.code, e.pointer.as_str()),
        (code::UNSUPPORTED, "/setups/0/fixtures/0")
    );
}

fn plan_err(p: &RotaryFinish, c: &Context, kin: &KinChain, part: &Mesh, r: f64) -> StrategyError {
    super::plan(p, c, kin, part, r).unwrap_err()
}

#[test]
fn only_the_radial_policy_on_one_perpendicular_rotary_joint_plans() {
    let kin = machine();
    let part = cylinder();
    let p = finish(2.0, RotaryPasses::Around);
    let mut c = ctx(BALL);
    c.tool_axis = ToolAxis::default();
    let e = plan_err(&p, &c, &kin, &part, 12.0);
    assert_eq!(
        (e.code, e.pointer.as_str()),
        (
            code::UNSUPPORTED_AXIS_MODE,
            "/setups/0/operations/0/tool_axis"
        )
    );
    c.tool_axis = ToolAxis::Simultaneous {
        policy: "tilted".into(),
    };
    assert_eq!(
        plan_err(&p, &c, &kin, &part, 12.0).code,
        code::UNSUPPORTED_AXIS_MODE
    );

    // A three-axis machine.
    let linear = JointKind::Linear { limits: None };
    let three = KinChain::new(
        vec![
            joint("X", UnitVec3::X, linear),
            joint("Y", UnitVec3::Y, linear),
            joint("Z", UnitVec3::Z, linear),
        ],
        &[],
        &["X", "Y", "Z"],
    )
    .unwrap();
    let e = plan_err(&p, &ctx(BALL), &three, &part, 12.0);
    assert_eq!(
        (e.code, e.pointer.as_str()),
        (
            code::UNSUPPORTED_AXIS_MODE,
            "/setups/0/operations/0/tool_axis/simultaneous"
        )
    );
    // A rotary joint tilted towards the spindle reaches no radial axis.
    let tilted = machine_about(UnitVec3::new(v3(1.0, 0.0, 0.1)).unwrap(), Range::Continuous);
    assert_eq!(
        plan_err(&p, &ctx(BALL), &tilted, &part, 12.0).code,
        code::UNSUPPORTED_AXIS_MODE
    );
    // About Y works as about X.
    let about_y = machine_about(UnitVec3::Y, Range::Continuous);
    let turned = cylinder();
    let turned = Mesh::new(
        turned
            .vertices()
            .iter()
            .map(|v| v3(v.y, v.x, v.z))
            .collect(),
        turned.triangles().to_vec(),
    )
    .unwrap();
    let plan = super::plan(&p, &ctx(BALL), &about_y, &turned, 12.0).unwrap();
    for ch in &plan.toolpath.chains {
        for pt in &ch.points {
            assert!(pt.pose.axis.get().y.abs() < 1e-12);
            // On the facets, 10·cos(π/64) from the axis, or out at the stock's 12 mm.
            let r = v3(pt.pose.p.x, 0.0, pt.pose.p.z).length();
            assert!((9.98..=12.0 + 1e-9).contains(&r), "{r}");
        }
    }
}

#[test]
fn a_joint_range_narrower_than_the_passes_is_refused() {
    let part = cylinder();
    let half = machine_about(
        UnitVec3::X,
        Range::Limited {
            min: -m::PI / 2.0,
            max: m::PI / 2.0,
        },
    );
    let e = plan_err(
        &finish(2.0, RotaryPasses::Around),
        &ctx(BALL),
        &half,
        &part,
        12.0,
    );
    assert_eq!(
        (e.code, e.pointer.as_str()),
        (
            code::UNSUPPORTED,
            "/setups/0/operations/0/kind/rotary_finish/passes"
        )
    );
    // A limited range of a turn and more starts at its angle nearest 0 that fits.
    let wide = machine_about(
        UnitVec3::X,
        Range::Limited {
            min: -m::PI / 2.0,
            max: 2.0 * m::PI,
        },
    );
    let plan = super::plan(
        &finish(2.0, RotaryPasses::Around),
        &ctx(BALL),
        &wide,
        &part,
        12.0,
    )
    .unwrap();
    let first = hint(&plan.toolpath.chains[0].points[0]);
    assert_eq!(first, 0.0);
    let shifted = machine_about(
        UnitVec3::X,
        Range::Limited {
            min: -2.0 * m::PI - 0.2,
            max: -0.1,
        },
    );
    let plan = super::plan(
        &finish(2.0, RotaryPasses::Around),
        &ctx(BALL),
        &shifted,
        &part,
        12.0,
    )
    .unwrap();
    let hints: Vec<f64> = plan.toolpath.chains[0].points.iter().map(hint).collect();
    // From −0.1 rad less a turn up to −0.1 rad, the nearest to 0 that fits.
    let top = -0.1 * 180.0 / m::PI;
    assert!(
        hints
            .iter()
            .all(|&h| (top - 360.0 - 1e-9..=top + 1e-9).contains(&h))
    );
    assert!(hints.iter().any(|&h| (h - top).abs() < 1e-9));
}

#[test]
fn a_part_that_does_not_surround_the_axis_is_an_error() {
    // A box beside the axis: on the far side the tip would stand beyond the axis (D143).
    let v = vec![
        v3(0.0, 15.0, -2.0),
        v3(10.0, 15.0, -2.0),
        v3(10.0, 20.0, -2.0),
        v3(0.0, 20.0, -2.0),
        v3(0.0, 15.0, 2.0),
        v3(10.0, 15.0, 2.0),
        v3(10.0, 20.0, 2.0),
        v3(0.0, 20.0, 2.0),
    ];
    let t = vec![
        [0, 1, 2],
        [0, 2, 3],
        [4, 6, 5],
        [4, 7, 6],
        [0, 4, 5],
        [0, 5, 1],
        [1, 5, 6],
        [1, 6, 2],
        [2, 6, 7],
        [2, 7, 3],
        [3, 7, 4],
        [3, 4, 0],
    ];
    let part = Mesh::new(v, t).unwrap();
    // Flutes long enough that the shank's floor does not hold the tip out.
    let mut c = ctx(BALL);
    c.tool.flute_length = 30.0;
    let e = plan_err(
        &finish(2.0, RotaryPasses::Around),
        &c,
        &machine(),
        &part,
        25.0,
    );
    assert_eq!(
        (e.code, e.pointer.as_str()),
        (code::INVALID_VALUE, "/setups/0/operations/0/geometry/part")
    );
    assert!(e.message.contains("D143"), "{}", e.message);
}

#[test]
fn heights_selections_and_stepovers_that_do_not_apply_are_errors() {
    let kin = machine();
    let part = cylinder();
    let p = finish(2.0, RotaryPasses::Around);
    for (field, set) in [
        (
            "top",
            (|h: &mut Heights| h.top = Some(1.0)) as fn(&mut Heights),
        ),
        ("bottom", |h| h.bottom = Some(1.0)),
        ("step_down", |h| h.step_down = Some(1.0)),
        ("allowance_xy", |h| h.allowance_xy = Some(-1.0)),
        ("allowance_z", |h| h.allowance_z = Some(f64::NAN)),
    ] {
        let mut c = ctx(BALL);
        set(&mut c.heights);
        let e = plan_err(&p, &c, &kin, &part, 12.0);
        assert_eq!(
            (e.code, e.pointer),
            (
                code::INVALID_VALUE,
                format!("/setups/0/operations/0/heights/{field}")
            )
        );
    }
    let mut c = ctx(BALL);
    c.select = Selection::Faces(vec![]);
    assert_eq!(plan_err(&p, &c, &kin, &part, 12.0).code, code::UNSUPPORTED);
    for s in [0.0, -1.0, 6.5, f64::NAN] {
        let e = plan_err(
            &finish(s, RotaryPasses::Around),
            &ctx(BALL),
            &kin,
            &part,
            12.0,
        );
        assert_eq!(
            (e.code, e.pointer.as_str()),
            (
                code::INVALID_VALUE,
                "/setups/0/operations/0/kind/rotary_finish/stepover"
            )
        );
    }
    // So many passes that they would exceed the budget.
    for passes in [RotaryPasses::Around, RotaryPasses::Along] {
        let e = plan_err(&finish(1e-300, passes), &ctx(BALL), &kin, &part, 12.0);
        assert_eq!(e.code, code::TOO_LARGE);
    }
    // A ball's passes 6 mm apart on a 12 mm cylinder do not meet between them.
    let e = plan_err(
        &finish(6.0, RotaryPasses::Along),
        &ctx(BALL),
        &kin,
        &part,
        12.0,
    );
    assert_eq!(
        (e.code, e.pointer.as_str()),
        (
            code::INVALID_VALUE,
            "/setups/0/operations/0/kind/rotary_finish/stepover"
        )
    );
    let e = plan_err(
        &p,
        &ctx(Cutter::Vbit {
            d: 6.0,
            angle: 60.0,
            tip_d: 0.0,
        }),
        &kin,
        &part,
        12.0,
    );
    assert_eq!(e.code, code::UNSUPPORTED);
    for r in [0.0, f64::INFINITY] {
        let e = plan_err(&p, &ctx(BALL), &kin, &part, r);
        assert_eq!(
            (e.code, e.pointer.as_str()),
            (code::INVALID_VALUE, "/setups/0/stock")
        );
    }
}

/// The cusp found by marching up the bisector until a pass's cutter covers the point: an
/// independent reading of the formula.
fn marched(cutter: Cutter, h: f64, rho: f64) -> Option<f64> {
    let big_r = cutter.diameter() / 2.0;
    let mut t = rho;
    while t < rho + big_r {
        let (along, side) = (t * m::cos(h), t * m::sin(h));
        if side <= big_r && along >= rho + cutter.profile(side).unwrap() {
            return Some(t - rho);
        }
        t += 1e-6;
    }
    None
}

#[test]
fn the_along_scallop_is_where_two_profiles_cross_on_the_bisector() {
    for cutter in [BALL, FLAT, Cutter::Bull { d: 6.0, r: 1.0 }] {
        for (dq, rho) in [(0.05, 10.0), (0.2, 12.0), (0.3, 5.0)] {
            let s = scallop(cutter, RotaryPasses::Along, dq, rho);
            let want = marched(cutter, dq / 2.0, rho);
            match (s, want) {
                (Some(s), Some(w)) => {
                    assert!((s - w).abs() < 2e-6, "{cutter:?} {dq} {rho}: {s} {w}")
                }
                (None, None) => {}
                other => panic!("{cutter:?} {dq} {rho}: {other:?}"),
            }
        }
    }
    // A flat end mill's flats meet at ρ / cos(h) − ρ; a ball's cusp is near the flat floor's
    // `s² / 8R` times (ρ + R) / ρ for small steps, s the arc at ρ.
    let f = scallop(FLAT, RotaryPasses::Along, 0.2, 10.0).unwrap();
    assert!((f - (10.0 / m::cos(0.1) - 10.0)).abs() < 1e-12);
    let b = scallop(BALL, RotaryPasses::Along, 0.01, 10.0).unwrap();
    let s = 0.1;
    assert!((b / (s * s / 24.0 * 13.0 / 10.0) - 1.0).abs() < 1e-3, "{b}");
    // Passes too far apart for the profiles to cross.
    assert_eq!(scallop(FLAT, RotaryPasses::Along, 1.0, 10.0), None);
    assert_eq!(scallop(BALL, RotaryPasses::Along, 1.0, 10.0), None);
    // Around: the raster's flat-floor cusp.
    assert_eq!(scallop(FLAT, RotaryPasses::Around, 3.0, 10.0), Some(0.0));
    let bull = scallop(
        Cutter::Bull { d: 6.0, r: 1.0 },
        RotaryPasses::Around,
        5.0,
        10.0,
    )
    .unwrap();
    assert!((bull - (1.0 - 0.75_f64.sqrt())).abs() < 1e-12);
}

#[test]
fn the_parameters_of_a_job_operation() {
    let r = RotaryFinish::of(&pathcraft_job::RotaryFinish {
        stepover: 1.5,
        passes: RotaryPasses::Along,
    });
    assert_eq!(r, finish(1.5, RotaryPasses::Along));
}
