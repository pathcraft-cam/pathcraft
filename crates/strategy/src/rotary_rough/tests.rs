use super::*;
use crate::rotary_finish::tests::*;
use pathcraft_geom::UnitVec3;
use pathcraft_geom::Vec3;
use pathcraft_job::ToolAxis;
use pathcraft_mesh::DropCutter;
use pathcraft_tool::Cutter;

fn rough(stepover: f64, passes: RotaryPasses) -> RotaryRough {
    RotaryRough { stepover, passes }
}

/// A lobe on a round body (the cam without its groove): no wall steeper than its flanks.
fn lobe() -> Mesh {
    revolved_rows(&[(0.0, 0.0), (30.0, 0.0)], 72, |t| {
        let l = m::cos(t).max(0.0);
        10.0 + 3.0 * l * l
    })
}

/// A tube from `x0` to `x1` between radii `r_in` and `r_out` about the X axis (64 facets).
fn tube(x0: f64, x1: f64, r_in: f64, r_out: f64) -> Mesh {
    let nt = 64;
    let mut v = Vec::new();
    for (x, r) in [(x0, r_out), (x1, r_out), (x0, r_in), (x1, r_in)] {
        for j in 0..nt {
            let t = 2.0 * m::PI * j as f64 / nt as f64;
            v.push(v3(x, r * m::sin(t), r * m::cos(t)));
        }
    }
    let id = |ring: usize, j: usize| (ring * nt + j % nt) as u32;
    let mut tris = Vec::new();
    for j in 0..nt {
        // Outer, inner, and the two annular ends.
        for (a, b) in [(0, 1), (3, 2), (2, 0), (1, 3)] {
            tris.push([id(a, j), id(b, j), id(b, j + 1)]);
            tris.push([id(a, j), id(b, j + 1), id(a, j + 1)]);
        }
    }
    Mesh::new(v, tris).unwrap()
}

/// Two meshes as one.
fn both(a: &Mesh, b: &Mesh) -> Mesh {
    let mut v = a.vertices().to_vec();
    let off = v.len() as u32;
    v.extend_from_slice(b.vertices());
    let mut t = a.triangles().to_vec();
    t.extend(b.triangles().iter().map(|t| t.map(|i| i + off)));
    Mesh::new(v, t).unwrap()
}

fn rough_ctx(cutter: Cutter, step: f64) -> Context {
    let mut c = ctx(cutter);
    c.heights.step_down = Some(step);
    c
}

/// Every pose radial with its hint, every chain ending at the stock's reach `r_s`.
fn assert_radial_chains(plan: &PosePlan, kin: &KinChain, r_s: f64) {
    for c in &plan.toolpath.chains {
        for p in &c.points {
            let (tip, w) = (p.pose.p, p.pose.axis.get());
            assert!(w.x.abs() < 1e-12);
            let radial = v3(0.0, tip.y, tip.z);
            assert!(radial.cross(w).length() < 1e-9 && radial.dot(w) > 0.0);
            assert!((fk_axis(kin, hint(p)) - w).length() < 1e-9);
        }
        let last = c.points.last().unwrap().pose.p;
        assert!((v3(0.0, last.y, last.z).length() - r_s).abs() < 1e-9);
    }
}

#[test]
fn no_level_cuts_below_the_part_plus_its_allowance() {
    let kin = machine();
    let part = cam();
    for passes in [RotaryPasses::Around, RotaryPasses::Along] {
        let mut c = rough_ctx(BALL, 1.5);
        c.heights.allowance_xy = Some(0.5);
        c.heights.allowance_z = Some(0.5);
        // Passes 0.8 of the diameter apart in debug builds, half of it in release (D111: the quick
        // check's test run stays short); the assertions are the same.
        let stepover = if cfg!(debug_assertions) { 0.8 } else { 0.5 };
        let plan = super::plan(&rough(stepover, passes), &c, &kin, &part, 14.0).unwrap();
        assert_radial_chains(&plan, &kin, 14.0);
        // Every move walked densely: the ball keeps the allowance from the part.
        let (least, _) = ball_clearance(&plan, &kin, &part, 3.0);
        assert!(
            least >= 0.5 - E,
            "{passes:?}: the ball comes {least} mm from the part"
        );
        // Each chain enters at most a step (and the passes' scallop) below the material.
        for ch in &plan.toolpath.chains {
            let above = ch.material_above.unwrap();
            assert!(above <= 1.5 + plan.scallop + E, "{passes:?}: {above}");
        }
    }
}

/// The cutter location of `cutter` at `x` along the axis and angle `q` (radians): the tip's
/// distance from the axis along the radial axis there (forward kinematics' at `q`).
fn cl_at(part: &Mesh, cutter: Cutter, x: f64, q: f64) -> f64 {
    let bvh = pathcraft_mesh::Bvh::new(part).unwrap();
    let w = UnitVec3::new(fk_axis(&machine(), q * 180.0 / m::PI)).unwrap();
    let dc = DropCutter::new(&bvh, &cutter, w).unwrap();
    let c = dc.drop_at(v3(x, 0.0, 0.0)).unwrap().unwrap();
    c.tip.dot(w.get())
}

#[test]
fn the_stock_left_above_the_part_is_never_more_than_a_step() {
    let kin = machine();
    let part = lobe();
    let step = 1.5;
    for passes in [RotaryPasses::Around, RotaryPasses::Along] {
        let plan = super::plan(
            &rough(0.4, passes),
            &rough_ctx(FLAT, step),
            &kin,
            &part,
            15.0,
        )
        .unwrap();
        let tips: Vec<(Vec3, Vec3)> = plan
            .toolpath
            .chains
            .iter()
            .flat_map(|c| c.points.iter().map(|p| (p.pose.p, p.pose.axis.get())))
            .collect();
        // Stock a step and more above where the cutter touches the part, at angles all around
        // and along the part away from its ends: inside some tool position (a column of
        // radius 3 above its tip).
        for i in 0..14 {
            let x = 4.0 + 1.7 * i as f64;
            for j in 0..48 {
                let q = 2.0 * m::PI * j as f64 / 48.0;
                let w = fk_axis(&kin, q * 180.0 / m::PI);
                let r = cl_at(&part, FLAT, x, q) + step + E;
                if r >= 15.0 {
                    continue;
                }
                let p = v3(x, 0.0, 0.0) + w * r;
                let cut = tips.iter().any(|&(t, a)| {
                    let up = (p - t).dot(a);
                    up >= 0.0 && ((p - t) - a * up).length() <= 3.0
                });
                assert!(
                    cut,
                    "{passes:?}: stock at {p} ({} mm from the axis) stays",
                    r
                );
            }
        }
    }
}

#[test]
fn an_undercut_is_warned_with_its_place() {
    let kin = machine();
    // A sleeve from 9 to 11 mm around a 5 mm core, x from 10 to 20: under the sleeve the
    // radial tool cannot reach the stock.
    let part = both(&bar(0.0, 30.0, 5.0), &tube(10.0, 20.0, 9.0, 11.0));
    let plan = super::plan(
        &rough(0.5, RotaryPasses::Around),
        &rough_ctx(FLAT, 2.0),
        &kin,
        &part,
        12.0,
    )
    .unwrap();
    let d = plan
        .diagnostics
        .iter()
        .find(|d| d.code == UNREACHABLE)
        .expect("the undercut is reported");
    assert_eq!(d.severity, Severity::Warning);
    assert_eq!(d.pointer, "/setups/0/operations/0/geometry/part");
    // The first place lies under the sleeve.
    let at: f64 = d
        .message
        .split("the first at ")
        .nth(1)
        .and_then(|r| r.split(' ').next())
        .and_then(|n| n.parse().ok())
        .unwrap();
    assert!((10.0..=20.0).contains(&at), "{}", d.message);
    // The gap's inner radius: the sleeve's bore, 9 mm on its corners, 9·cos(π/64) between.
    let inner: f64 = d
        .message
        .split("leaves the part ")
        .nth(1)
        .and_then(|r| r.split(' ').next())
        .and_then(|n| n.parse().ok())
        .unwrap();
    assert!((8.99..=9.0).contains(&inner), "{}", d.message);
    // Its place: where the line leaves the sleeve, under it.
    let p = d.at.expect("the undercut has a place");
    assert!((10.0..=20.0).contains(&p.x) && (v3(0.0, p.y, p.z).length() - inner).abs() < 1e-3);
    // A plain bar has none.
    let plain = super::plan(
        &rough(0.5, RotaryPasses::Around),
        &rough_ctx(FLAT, 2.0),
        &kin,
        &bar(0.0, 30.0, 5.0),
        12.0,
    )
    .unwrap();
    assert!(plain.diagnostics.iter().all(|d| d.code != UNREACHABLE));
}

#[test]
fn levels_step_down_from_the_stock_to_the_part() {
    let kin = machine();
    let plan = super::plan(
        &rough(0.5, RotaryPasses::Around),
        &rough_ctx(FLAT, 1.5),
        &kin,
        &cylinder(),
        14.0,
    )
    .unwrap();
    assert!(plan.diagnostics.is_empty(), "{:?}", plan.diagnostics);
    // The tips' distinct radii below the stock: 12.5, 11, and the part's facets at
    // 10·cos(π/64) (the last level, on the part everywhere).
    let mut radii: Vec<i64> = plan
        .toolpath
        .chains
        .iter()
        .flat_map(|c| c.points.iter())
        .map(|p| (v3(0.0, p.pose.p.y, p.pose.p.z).length() * 1000.0).round() as i64)
        .filter(|&r| r < 14_000)
        .collect();
    radii.sort_unstable();
    radii.dedup();
    let facet = (10.0 * m::cos(m::PI / 64.0) * 1000.0).round() as i64;
    assert_eq!(radii.first(), Some(&facet), "{radii:?}");
    assert!(
        radii.contains(&12_500) && radii.contains(&11_000),
        "{radii:?}"
    );
    assert!(radii.iter().all(|&r| r >= facet - 1));
    // The default step is a quarter of the diameter.
    let plan = super::plan(
        &rough(0.5, RotaryPasses::Around),
        &ctx(FLAT),
        &kin,
        &cylinder(),
        14.0,
    )
    .unwrap();
    let firsts: Vec<f64> = plan
        .toolpath
        .chains
        .iter()
        .map(|c| c.points[0].pose.p)
        .map(|p| v3(0.0, p.y, p.z).length())
        .collect();
    assert!((firsts[0] - 12.5).abs() < 1e-9, "{firsts:?}");
}

#[test]
fn a_gap_between_parts_is_roughed_to_the_bottom_and_warned() {
    let kin = machine();
    let part = both(&bar(0.0, 10.0, 10.0), &bar(20.0, 30.0, 10.0));
    let plan = super::plan(
        &rough(0.5, RotaryPasses::Along),
        &rough_ctx(FLAT, 2.0),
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
    assert!(d.message.contains("down to"), "{}", d.message);
    // Nothing deeper than the bottom: the facets of the bars.
    for ch in &plan.toolpath.chains {
        for p in &ch.points {
            assert!(v3(0.0, p.pose.p.y, p.pose.p.z).length() >= 10.0 * m::cos(m::PI / 64.0) - E);
        }
    }
}

#[test]
fn parameters_that_do_not_apply_are_errors() {
    let kin = machine();
    let part = cylinder();
    for s in [0.0, 1.5, f64::NAN] {
        let e = super::plan(
            &rough(s, RotaryPasses::Around),
            &ctx(FLAT),
            &kin,
            &part,
            12.0,
        )
        .unwrap_err();
        assert_eq!(
            (e.code, e.pointer.as_str()),
            (
                code::INVALID_VALUE,
                "/setups/0/operations/0/kind/rotary_rough/stepover"
            )
        );
    }
    for step in [0.0, -1.0, f64::INFINITY] {
        let e = super::plan(
            &rough(0.5, RotaryPasses::Around),
            &rough_ctx(FLAT, step),
            &kin,
            &part,
            12.0,
        )
        .unwrap_err();
        assert_eq!(
            (e.code, e.pointer.as_str()),
            (
                code::INVALID_VALUE,
                "/setups/0/operations/0/heights/step_down"
            )
        );
    }
    for field in ["top", "bottom"] {
        let mut c = ctx(FLAT);
        match field {
            "top" => c.heights.top = Some(1.0),
            _ => c.heights.bottom = Some(1.0),
        }
        let e = super::plan(&rough(0.5, RotaryPasses::Around), &c, &kin, &part, 12.0).unwrap_err();
        assert_eq!(
            (e.code, e.pointer),
            (
                code::INVALID_VALUE,
                format!("/setups/0/operations/0/heights/{field}")
            )
        );
    }
    let mut c = ctx(FLAT);
    c.tool_axis = ToolAxis::default();
    let e = super::plan(&rough(0.5, RotaryPasses::Around), &c, &kin, &part, 12.0).unwrap_err();
    assert_eq!(e.code, code::UNSUPPORTED_AXIS_MODE);
    // A drill (#200) is no end mill: refused at the tool, as the cone kinds are.
    let drill = Cutter::Drill {
        d: 6.0,
        point_angle: 118.0,
    };
    let e = super::plan(
        &rough(0.5, RotaryPasses::Around),
        &ctx(drill),
        &kin,
        &part,
        12.0,
    )
    .unwrap_err();
    assert_eq!(
        (e.code, e.pointer.as_str()),
        (code::UNSUPPORTED, "/setups/0/operations/0/tool")
    );
    // So many levels that they would exceed the budget.
    let e = super::plan(
        &rough(0.5, RotaryPasses::Around),
        &rough_ctx(FLAT, 1e-300),
        &kin,
        &part,
        12.0,
    )
    .unwrap_err();
    assert_eq!(e.code, code::TOO_LARGE);
}

#[test]
fn the_parameters_of_a_job_operation() {
    let r = RotaryRough::of(&pathcraft_job::RotaryRough {
        stepover: 0.3,
        passes: RotaryPasses::Along,
    });
    assert_eq!(r, rough(0.3, RotaryPasses::Along));
}
