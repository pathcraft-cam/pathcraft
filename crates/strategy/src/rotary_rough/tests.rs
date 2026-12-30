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
        // No chain declares material beyond the stock's reach over its first point
        // (`replayed_in_order_no_chain_starts_or_cuts_deeper_than_declared` has the lower bound).
        for ch in &plan.toolpath.chains {
            let above = ch.material_above.unwrap();
            let first = ch.points[0].pose.p;
            let r = v3(0.0, first.y, first.z).length();
            assert!(above <= 14.0 - r + E, "{passes:?}: {above} over {r}");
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

#[test]
fn short_flutes_lift_the_roughing_tool_and_say_so() {
    let kin = machine();
    let mut c = rough_ctx(BALL, 1.0);
    c.tool.flute_length = 2.0;
    // The stock reaches 15 mm: the shank stays outside it, so the tip stays 13.01 mm out, and
    // 3 mm of stock stays over the bar everywhere.
    let plan = super::plan(
        &rough(0.5, RotaryPasses::Around),
        &c,
        &kin,
        &bar(0.0, 30.0, 10.0),
        15.0,
    )
    .unwrap();
    let d = plan
        .diagnostics
        .iter()
        .find(|d| d.code == dropcutter::SHANK_LIFT)
        .expect("the lift is reported");
    assert_eq!(d.severity, Severity::Warning);
    let at = d.at.expect("the lift has a place");
    assert!((v3(0.0, at.y, at.z).length() - 13.01).abs() < 1e-9, "{at}");
    for ch in &plan.toolpath.chains {
        for p in &ch.points {
            assert!(v3(0.0, p.pose.p.y, p.pose.p.z).length() >= 13.01 - 1e-9);
        }
    }
}

#[test]
fn a_shoulder_in_the_plane_of_a_pass_is_no_undercut() {
    // The cam's groove: walls at x = 10 and 20 from 13 (or 10) mm down to 11 (or 8) mm. Passes
    // 5 mm apart lie in the walls' planes; there the radial line grazes each wall and enters at
    // both of its edges, leaving nowhere.
    let plan = super::plan(
        &rough(5.0 / 6.0, RotaryPasses::Around),
        &rough_ctx(FLAT, 1.5),
        &machine(),
        &cam(),
        14.0,
    )
    .unwrap();
    assert!(
        plan.diagnostics.iter().all(|d| d.code != UNREACHABLE),
        "{:?}",
        plan.diagnostics
    );
}

#[test]
fn the_surface_and_every_level_share_one_budget() {
    // A short bar, levels 1 mm apart from 14 mm down to it: as the budget doubles, it first
    // runs out on the surface (at the stepover), then on the levels (at the step), then suffices.
    let kin = machine();
    let part = bar(0.0, 4.0, 10.0);
    let mut pointers = Vec::new();
    let mut budget = 100;
    let done = loop {
        match super::plan_within(
            &rough(0.5, RotaryPasses::Around),
            &rough_ctx(FLAT, 1.0),
            &kin,
            &part,
            14.0,
            Some(budget),
        ) {
            Ok(plan) => break plan,
            Err(e) => {
                assert_eq!(e.code, code::TOO_LARGE);
                pointers.push(e.pointer);
            }
        }
        budget *= 2;
        assert!(budget < 10_000_000, "{pointers:?}");
    };
    let at = |f: &str| format!("/setups/0/operations/0/{f}");
    assert_eq!(pointers.first(), Some(&at("kind/rotary_rough/stepover")));
    assert_eq!(pointers.last(), Some(&at("heights/step_down")));
    assert!(done.toolpath.chains.len() > 1);
}

/// Replays the chains in order on a radial height field of the stock: per column (0.5 mm along
/// the axis by 2° about it, at its centre), the top of the material, lowered to the tip of a flat
/// end mill of radius `big_r` wherever the tool's footprint covers the column. Checks for each
/// chain that the material under its footprint at its first point (the columns within `big_r`
/// less a column's size of it: the oracle holds a rapid's standoff to the stock under the whole
/// tool) stands at most `material_above` above it, and
/// for each point that the tool cuts no deeper than `step` (plus `slack`) below what stands over
/// it.
fn replay(plan: &PosePlan, r_s: f64, big_r: f64, step: f64, slack: f64) {
    replay_with(plan, r_s, big_r, step, slack, false);
}

/// [`replay`]; with `ball`, the cutter is a ball of radius `big_r`, which lowers a column to
/// its own surface over it.
fn replay_with(plan: &PosePlan, r_s: f64, big_r: f64, step: f64, slack: f64, ball: bool) {
    let (dx, dq) = (0.5, 2.0 * m::PI / 180.0);
    let (nx, nq) = (64usize, 180usize);
    let mut top = vec![r_s; nx * nq];
    let column = |x: f64, q: f64| -> Option<usize> {
        let i = (x / dx).floor();
        let j = (q.rem_euclid(2.0 * m::PI) / dq).floor() as usize % nq;
        (i >= 0.0 && (i as usize) < nx).then(|| i as usize * nq + j)
    };
    let place = |p: Vec3| {
        let r = v3(0.0, p.y, p.z).length();
        (p.x, m::atan2(p.y, p.z), r)
    };
    for (k, c) in plan.toolpath.chains.iter().enumerate() {
        let (x0, q0, r0) = place(c.points[0].pose.p);
        let under = (big_r - 0.6).max(0.0);
        let mut over = f64::NEG_INFINITY;
        for i in 0..nx {
            for j in 0..nq {
                let (cx, cq) = ((i as f64 + 0.5) * dx, (j as f64 + 0.5) * dq);
                let turn = (cq - q0).rem_euclid(2.0 * m::PI);
                let arc = turn.min(2.0 * m::PI - turn) * r0;
                if (cx - x0) * (cx - x0) + arc * arc <= under * under {
                    over = over.max(top[i * nq + j] - r0);
                }
            }
        }
        if column(x0, q0).is_some() {
            let above = c.material_above.unwrap();
            assert!(
                over <= above + slack,
                "chain {k}: {over} mm stand under its footprint at its first point, {above} \
                 declared"
            );
        }
        for p in &c.points {
            let (x, q, r) = place(p.pose.p);
            if let Some(col) = column(x, q) {
                let depth = top[col] - r;
                assert!(
                    depth <= step + slack,
                    "chain {k}: a cut {depth} mm deep at {x}, {q}"
                );
            }
            // Lower every column whose centre lies under the flat bottom.
            let reach_i = (big_r / dx).ceil() as i64 + 1;
            let reach_j = ((big_r / r) / dq).ceil() as i64 + 1;
            let (ci, cj) = (
                (x / dx).floor() as i64,
                (q.rem_euclid(2.0 * m::PI) / dq).floor() as i64,
            );
            for i in ci - reach_i..=ci + reach_i {
                if i < 0 || i >= nx as i64 {
                    continue;
                }
                for j in cj - reach_j..=cj + reach_j {
                    let (cx, cq) = ((i as f64 + 0.5) * dx, (j as f64 + 0.5) * dq);
                    let (ax, aq) = (cx - x, (cq - q.rem_euclid(2.0 * m::PI)) * r);
                    let d2 = ax * ax + aq * aq;
                    if d2 <= big_r * big_r {
                        let col = i as usize * nq + j.rem_euclid(nq as i64) as usize;
                        let rise = if ball {
                            big_r - (big_r * big_r - d2).sqrt()
                        } else {
                            0.0
                        };
                        top[col] = top[col].min(r + rise);
                    }
                }
            }
        }
    }
}

#[test]
fn replayed_in_order_no_chain_starts_or_cuts_deeper_than_declared() {
    let kin = machine();
    let step = 1.5;
    for passes in [RotaryPasses::Around, RotaryPasses::Along] {
        let plan = super::plan(
            &rough(0.5, passes),
            &rough_ctx(FLAT, step),
            &kin,
            &lobe(),
            15.0,
        )
        .unwrap();
        // Slack: the scallop between passes (none for a flat end mill around the axis) and
        // rounding.
        replay(&plan, 15.0, 3.0, step, plan.scallop + 0.01);
        // The check bites: half a step is exceeded somewhere.
        let caught = std::panic::catch_unwind(|| replay(&plan, 15.0, 3.0, step / 2.0, 0.01));
        assert!(caught.is_err(), "{passes:?}");
    }
}

/// A square bar (corners 10 mm from the axis, flats 7.07 mm) in stock reaching 12 mm: the levels
/// below the corners enter on the flats beside a corner, where the levels before rode up over
/// it and the ball left a ridge that stands under its footprint. Each chain declares at least
/// that much material over its entry; a level and the scallop alone fall short of it, which
/// the oracle's `rapid_clearance` blocks.
#[test]
fn an_entry_beside_a_corner_declares_the_ridge_under_the_cutter() {
    let kin = machine();
    let square = revolved_rows(&[(0.0, 0.0), (30.0, 0.0)], 4, |_| 10.0);
    for passes in [RotaryPasses::Around, RotaryPasses::Along] {
        let plan = super::plan(
            &rough(0.5, passes),
            &rough_ctx(BALL, 1.5),
            &kin,
            &square,
            12.0,
        )
        .unwrap();
        replay_with(&plan, 12.0, 3.0, 1.5, plan.scallop + 0.01, true);
        // Some entry stands beside a ridge: more than a level and the scallop is declared.
        let most = plan
            .toolpath
            .chains
            .iter()
            .filter_map(|c| c.material_above)
            .fold(0.0, f64::max);
        assert!(most > 1.5 + plan.scallop + 0.5, "{passes:?}: {most}");
    }
}

#[test]
fn an_undercut_is_found_whatever_the_winding() {
    // The sleeve over its core as in `an_undercut_is_warned_with_its_place`, once as built and
    // once with every triangle reversed (inside out): the same places and numbers.
    let part = both(&bar(0.0, 30.0, 5.0), &tube(10.0, 20.0, 9.0, 11.0));
    let reversed = Mesh::new(
        part.vertices().to_vec(),
        part.triangles()
            .iter()
            .map(|&[a, b, c]| [a, c, b])
            .collect(),
    )
    .unwrap();
    let warn = |m: &Mesh| {
        let plan = super::plan(
            &rough(0.5, RotaryPasses::Around),
            &rough_ctx(FLAT, 2.0),
            &machine(),
            m,
            12.0,
        )
        .unwrap();
        plan.diagnostics
            .into_iter()
            .find(|d| d.code == UNREACHABLE)
            .expect("the undercut is reported")
    };
    let (a, b) = (warn(&part), warn(&reversed));
    assert_eq!((&a.message, a.at), (&b.message, b.at));
}

#[test]
fn a_shoulder_just_past_a_pass_is_no_undercut() {
    // A shoulder from 12 down to 10 mm at x = 10.002: `MIN_STEP` past the pass at x = 10, so a
    // line moved that far towards it lies in its wall's plane. The line moved the other way
    // does not, and no place is counted.
    let shaft = revolved_rows(
        &[
            (0.0, 0.0),
            (10.0 + surface::MIN_STEP, 0.0),
            (10.0 + surface::MIN_STEP, 2.0),
            (30.0, 2.0),
        ],
        72,
        |_| 12.0,
    );
    let plan = super::plan(
        &rough(5.0 / 6.0, RotaryPasses::Around),
        &rough_ctx(FLAT, 1.5),
        &machine(),
        &shaft,
        14.0,
    )
    .unwrap();
    assert!(
        plan.diagnostics.iter().all(|d| d.code != UNREACHABLE),
        "{:?}",
        plan.diagnostics
    );
}

/// What is declared before a plan exists (the engine's oracle expectation) is what the plan
/// declares: for `along` passes, and for `around` passes where the part's length is a whole
/// number of stepovers (30 mm in steps of half a Ø6 cutter). Values no plan takes declare
/// nothing.
#[test]
fn the_declaration_before_a_plan_is_the_plans() {
    let kin = machine();
    for passes in [RotaryPasses::Along, RotaryPasses::Around] {
        let p = rough(0.5, passes);
        let plan = plan(&p, &rough_ctx(BALL, 1.0), &kin, &cylinder(), 12.0).unwrap();
        assert_eq!(
            declared_scallop(BALL, 6.0, &p, 12.0, 0.0),
            Some(plan.scallop),
            "{passes:?}"
        );
        assert!(plan.scallop > 0.0);
    }
    for (stepover, dia, r) in [
        (0.0, 6.0, 12.0),
        (1.5, 6.0, 12.0),
        (f64::NAN, 6.0, 12.0),
        (0.5, f64::INFINITY, 12.0),
        (0.5, 6.0, 0.0),
    ] {
        let p = rough(stepover, RotaryPasses::Along);
        assert_eq!(declared_scallop(BALL, dia, &p, r, 0.0), None);
    }
}
