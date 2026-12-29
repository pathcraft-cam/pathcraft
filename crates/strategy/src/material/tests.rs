use super::*;
use pathcraft_tool::Cutter;

const OP: &str = "/setups/0/operations/2";
const TOL: f64 = 0.01;

fn tool(cutter: Cutter) -> Tool {
    Tool {
        number: 1,
        name: "t".into(),
        shank_d: cutter.diameter(),
        cutter,
        measured_d: None,
        flute_length: 20.0,
        stickout: 30.0,
        gauge_length: 70.0,
        flutes: 2,
        center_cutting: true,
        max_ramp_angle: None,
        holder: vec![],
    }
}

fn flat(d: f64) -> Tool {
    tool(Cutter::Flat { d })
}

fn ball(d: f64) -> Tool {
    tool(Cutter::Ball { d })
}

fn v(x: f64, y: f64, z: f64) -> Vec3 {
    Vec3::new(x, y, z)
}

fn p2(x: f64, y: f64) -> Vec2 {
    Vec2::new(x, y)
}

fn chain(points: Vec<Vec3>, bends: Vec<Bend>) -> Chain {
    Chain {
        points,
        bends,
        material_top: 0.0,
        enters_material: true,
        dwell: None,
        group: 0,
        entry_room: 0.0,
        waste: None,
        lead_room: [0.0; 2],
        line_room: [0.0; 2],
        feed_scale: Vec::new(),
        power: Vec::new(),
    }
}

fn cut(op: usize, tool: Tool, chains: Vec<Chain>) -> Arc<Cut> {
    Arc::new(Cut {
        op_pointer: format!("/setups/0/operations/{op}"),
        tool,
        toolpath: Toolpath {
            axis: UnitVec3::Z,
            chains,
            reorder: false,
            links: Vec::new(),
        },
    })
}

/// Stock 100 × 60, from z = −20 to the top at 0.
fn stock() -> Aabb3 {
    Aabb3 {
        min: v(0.0, 0.0, -20.0),
        max: v(100.0, 60.0, 0.0),
    }
}

fn material(cuts: Vec<Arc<Cut>>) -> InProcess {
    InProcess::new(OP, stock(), cuts)
}

fn area(regions: &[Region]) -> f64 {
    regions.iter().map(Region::area).sum()
}

fn holds(regions: &[Region], p: Vec2) -> bool {
    regions.iter().any(|r| r.contains(p))
}

/// A straight slot along y = 30 from x = 20 to 80, its tip at z.
fn slot(tool: Tool, z: f64) -> Arc<Cut> {
    cut(
        0,
        tool,
        vec![chain(vec![v(20.0, 30.0, z), v(80.0, 30.0, z)], vec![])],
    )
}

#[test]
fn the_swept_radius_inverts_the_profile() {
    let r = 3.0;
    assert_eq!(swept_radius(&flat(6.0), 0.0), Some(r));
    assert_eq!(swept_radius(&flat(6.0), 7.0), Some(r));
    assert_eq!(swept_radius(&flat(6.0), -1e-9), None);
    for d in [0.25, 1.0, 2.0, 2.9] {
        let want = (r * r - (r - d) * (r - d)).sqrt();
        let got = swept_radius(&ball(6.0), d).unwrap();
        assert!(
            (got - want).abs() < 1e-9 && got <= want + 1e-12,
            "ball at {d}: {got} vs {want}"
        );
    }
    assert_eq!(swept_radius(&ball(6.0), 3.0), Some(r));
    // A bull-nose: its flat 2 mm, then the corner radius 1.
    let bull = tool(Cutter::Bull { d: 6.0, r: 1.0 });
    // Within the profile's rounding at the rim of the flat (1 − √(1 − ε²) is 0 for ε below 1e-8).
    assert!((swept_radius(&bull, 0.0).unwrap() - 2.0).abs() < 1e-7);
    let got = swept_radius(&bull, 0.5).unwrap();
    assert!((got - (2.0 + 0.75f64.sqrt())).abs() < 1e-9, "{got}");
    // The measured diameter is the one that cuts.
    let mut worn = flat(6.0);
    worn.measured_d = Some(5.9);
    assert_eq!(swept_radius(&worn, 1.0), Some(2.95));
}

#[test]
fn a_slot_cut_with_a_flat_end_mill_leaves_the_stock_minus_a_stadium() {
    let ip = material(vec![slot(flat(6.0), -5.0)]);
    let stadium = 60.0 * 6.0 + m::PI * 9.0;
    for z in [0.0, -2.0, -5.0] {
        let regions = ip.regions_at(UnitVec3::Z, z, TOL).unwrap();
        assert_eq!(regions.len(), 1, "z = {z}");
        assert_eq!(regions[0].holes().len(), 1, "z = {z}");
        let a = area(&regions);
        // Never less material than there is; at most the tolerance along the slot's outline.
        let outline = 120.0 + 2.0 * m::PI * 3.0;
        assert!(a >= 6000.0 - stadium - 1e-6, "z = {z}: {a}");
        assert!(a <= 6000.0 - stadium + TOL * outline, "z = {z}: {a}");
        for (p, kept) in [
            (p2(50.0, 33.0 + 2.0 * TOL), true),
            (p2(50.0, 33.0 - 2.0 * TOL), false),
            (p2(50.0, 27.0 - 2.0 * TOL), true),
            (p2(50.0, 27.0 + 2.0 * TOL), false),
            (p2(17.0 - 2.0 * TOL, 30.0), true),
            (p2(17.0 + 2.0 * TOL, 30.0), false),
            (p2(80.0 + 2.1, 32.1), false),
            (p2(83.0 + 2.0 * TOL, 30.0), true),
            (p2(5.0, 5.0), true),
        ] {
            assert_eq!(holds(&regions, p), kept, "z = {z}, {p}");
        }
    }
    // Below the slot's floor the stock is whole; above the stock or below it, nothing.
    let below = ip.regions_at(UnitVec3::Z, -5.001, TOL).unwrap();
    assert!((area(&below) - 6000.0).abs() < 1e-6);
    assert!(ip.regions_at(UnitVec3::Z, 0.001, TOL).unwrap().is_empty());
    assert!(ip.regions_at(UnitVec3::Z, -20.001, TOL).unwrap().is_empty());
}

#[test]
fn nothing_cut_leaves_the_stock_outline() {
    let ip = material(vec![]);
    let regions = ip.regions_at(UnitVec3::Z, -1.0, TOL).unwrap();
    assert_eq!(regions.len(), 1);
    assert!((area(&regions) - 6000.0).abs() < 1e-9);
    // A cut wholly above the stock or far beside it cuts nothing.
    let air = cut(
        0,
        flat(6.0),
        vec![chain(vec![v(20.0, 30.0, 1.0), v(80.0, 30.0, 1.0)], vec![])],
    );
    let beside = cut(
        1,
        flat(6.0),
        vec![chain(
            vec![v(-20.0, 30.0, -5.0), v(-20.0, 50.0, -5.0)],
            vec![],
        )],
    );
    let ip = material(vec![air, beside]);
    assert!((area(&ip.regions_at(UnitVec3::Z, -1.0, TOL).unwrap()) - 6000.0).abs() < 1e-9);
}

#[test]
fn a_ball_end_mill_sweeps_its_width_at_each_depth() {
    // Tip 2 mm below the top: at the top it sweeps 2·√(r² − (r − 2)²).
    let r: f64 = 3.0;
    let ip = material(vec![slot(ball(6.0), -2.0)]);
    for (z, d) in [(0.0, 2.0), (-1.0, 1.0), (-1.5, 0.5)] {
        let half = (r * r - (r - d) * (r - d)).sqrt();
        let regions = ip.regions_at(UnitVec3::Z, z, TOL).unwrap();
        let width = 60.0 * 2.0 * half + m::PI * half * half;
        let a = area(&regions);
        assert!(a >= 6000.0 - width - 1e-6, "z = {z}: {a}");
        assert!(
            a <= 6000.0 - width + 2.0 * TOL * (120.0 + 2.0 * m::PI * half),
            "z = {z}: {a}"
        );
        assert!(
            holds(&regions, p2(50.0, 30.0 + half + 2.0 * TOL)),
            "z = {z}"
        );
        assert!(
            !holds(&regions, p2(50.0, 30.0 + half - 2.0 * TOL)),
            "z = {z}"
        );
    }
    // At the tip's own height a ball cuts no area.
    assert!((area(&ip.regions_at(UnitVec3::Z, -2.0, TOL).unwrap()) - 6000.0).abs() < 1e-6);
}

/// A closed square ring around (50, 30) of half-size `h` at height z.
fn ring(h: f64, z: f64) -> Chain {
    let (cx, cy) = (50.0, 30.0);
    chain(
        vec![
            v(cx - h, cy - h, z),
            v(cx + h, cy - h, z),
            v(cx + h, cy + h, z),
            v(cx - h, cy + h, z),
            v(cx - h, cy - h, z),
        ],
        vec![],
    )
}

#[test]
fn a_pockets_rings_leave_the_island_inside_and_the_stock_outside() {
    // Rings of half-size 10 and 15 with a 6 mm end mill sweep the band from 7 to 18 around
    // the centre: its outer corners rounded by the tool's radius, its inner ones sharp.
    let ip = material(vec![cut(
        0,
        flat(6.0),
        vec![ring(10.0, -3.0), ring(15.0, -3.0)],
    )]);
    let regions = ip.regions_at(UnitVec3::Z, -1.0, TOL).unwrap();
    assert_eq!(regions.len(), 2);
    let band = 36.0 * 36.0 - (4.0 - m::PI) * 9.0 - 14.0 * 14.0;
    let a = area(&regions);
    assert!(a >= 6000.0 - band - 1e-6, "{a}");
    assert!(a <= 6000.0 - band + TOL * (4.0 * 36.0 + 4.0 * 14.0), "{a}");
    let island = regions.iter().find(|r| r.contains(p2(50.0, 30.0))).unwrap();
    assert!(
        (island.area() - 196.0).abs() < TOL * 56.0,
        "{}",
        island.area()
    );
    for (p, kept) in [
        (p2(50.0, 30.0), true),
        (p2(56.9, 36.9), true),
        (p2(57.1, 30.0), false),
        (p2(67.9, 30.0), false),
        (p2(68.1, 30.0), true),
        (p2(67.0, 47.0), false),
        // The rounded outer corner: 3 mm around (65, 45).
        (p2(65.0 + 2.2, 45.0 + 2.2), true),
    ] {
        assert_eq!(holds(&regions, p), kept, "{p}");
    }
}

#[test]
fn an_arc_ring_is_honoured_within_the_tolerance() {
    // A circle of radius 10 around (50, 30) in two counter-clockwise halves, then the same in
    // one clockwise pass: each sweeps the annulus from 7 to 13.
    let c = v(50.0, 30.0, -3.0);
    let half_ccw = Bend::Arc {
        center: c,
        ccw: true,
    };
    let half_cw = Bend::Arc {
        center: c,
        ccw: false,
    };
    let ccw = chain(
        vec![
            v(60.0, 30.0, -3.0),
            v(40.0, 30.0, -3.0),
            v(60.0, 30.0, -3.0),
        ],
        vec![half_ccw, half_ccw],
    );
    let cw = chain(
        vec![
            v(60.0, 30.0, -3.0),
            v(40.0, 30.0, -3.0),
            v(60.0, 30.0, -3.0),
        ],
        vec![half_cw, half_cw],
    );
    let annulus = m::PI * (13.0 * 13.0 - 7.0 * 7.0);
    for c in [ccw, cw] {
        let ip = material(vec![cut(0, flat(6.0), vec![c])]);
        let regions = ip.regions_at(UnitVec3::Z, -1.0, TOL).unwrap();
        assert_eq!(regions.len(), 2);
        let a = area(&regions);
        assert!(a >= 6000.0 - annulus - 1e-6, "{a}");
        assert!(a <= 6000.0 - annulus + TOL * 2.0 * m::PI * 20.0, "{a}");
        for (p, kept) in [
            (p2(50.0 + 7.0 - 2.0 * TOL, 30.0), true),
            (p2(50.0, 30.0 - 7.0 - 2.0 * TOL), false),
            (p2(50.0, 30.0 - 7.0 + 2.0 * TOL), true),
            (p2(50.0 - 13.0 + 2.0 * TOL, 30.0), false),
            (p2(50.0 - 13.0 - 2.0 * TOL, 30.0), true),
        ] {
            assert_eq!(holds(&regions, p), kept, "{p}");
        }
    }
}

#[test]
fn a_ramp_cuts_only_where_its_tip_is_at_or_below_the_height() {
    // From the top at x = 20 down to −6 at x = 80: at z = −3 the tip is below from x = 50 on.
    let ramp = cut(
        0,
        flat(6.0),
        vec![chain(vec![v(20.0, 30.0, 0.0), v(80.0, 30.0, -6.0)], vec![])],
    );
    let ip = material(vec![ramp]);
    let regions = ip.regions_at(UnitVec3::Z, -3.0, TOL).unwrap();
    let cut_area = 30.0 * 6.0 + m::PI * 9.0;
    let a = area(&regions);
    assert!(
        a >= 6000.0 - cut_area - 1e-6 && a <= 6000.0 - cut_area + 0.5,
        "{a}"
    );
    assert!(holds(&regions, p2(46.9, 30.0)));
    assert!(!holds(&regions, p2(47.1, 30.0)));
    assert!(!holds(&regions, p2(60.0, 30.0)));
    // Wherever the height clips the ramp (rounding at the clip point included), the part below
    // it cuts.
    for k in 1..60 {
        let z = -0.1 * k as f64;
        let regions = ip.regions_at(UnitVec3::Z, z, TOL).unwrap();
        assert!(!holds(&regions, p2(80.0, 30.0)), "z = {z}");
        assert!(holds(&regions, p2(16.0, 30.0)), "z = {z}");
    }
}

#[test]
fn earlier_cuts_count_in_order_and_together() {
    let a = slot(flat(6.0), -5.0);
    let b = cut(
        1,
        flat(6.0),
        vec![chain(vec![v(50.0, 5.0, -2.0), v(50.0, 55.0, -2.0)], vec![])],
    );
    let both = material(vec![a.clone(), b]);
    let regions = both.regions_at(UnitVec3::Z, -1.0, TOL).unwrap();
    // The cross divides nothing: one region, its hole the union of both slots.
    assert_eq!(regions.len(), 1);
    assert!(!holds(&regions, p2(50.0, 50.0)));
    assert!(!holds(&regions, p2(70.0, 30.0)));
    // Below the second slot's floor only the first counts.
    let deeper = both.regions_at(UnitVec3::Z, -3.0, TOL).unwrap();
    assert!(holds(&deeper, p2(50.0, 50.0)));
    assert!(!holds(&deeper, p2(70.0, 30.0)));
    assert_eq!(both.cuts().len(), 2);
    assert_eq!(both.cuts()[0], a);
}

#[test]
fn a_plunge_leaves_the_ball_profile_in_the_heightfield() {
    let plunge = cut(
        0,
        ball(6.0),
        vec![chain(vec![v(50.0, 30.0, 0.0), v(50.0, 30.0, -4.0)], vec![])],
    );
    let single = cut(1, ball(6.0), vec![chain(vec![v(20.0, 20.0, -2.5)], vec![])]);
    let ip = material(vec![plunge, single]);
    let hf = ip.heightfield(UnitVec3::Z, 0.5, TOL).unwrap();
    assert_eq!(hf.dims(), (200, 120));
    assert_eq!(hf.cell_size(), p2(0.5, 0.5));
    assert_eq!(hf.floor(), -20.0);
    let ball6 = ball(6.0);
    let (nx, ny) = hf.dims();
    let mut lowered = 0;
    for j in 0..ny {
        for i in 0..nx {
            let p = hf.centre(i, j).unwrap();
            let mut want: f64 = 0.0;
            for (c, z) in [(p2(50.0, 30.0), -4.0), (p2(20.0, 20.0), -2.5)] {
                if let Some(h) = ball6.profile((p - c).length()) {
                    want = want.min(z + h);
                }
            }
            let got = hf.top(i, j).unwrap();
            assert!(
                (got - want).abs() < 1e-12,
                "({i}, {j}) at {p}: {got} vs {want}"
            );
            lowered += usize::from(got < 0.0);
        }
    }
    assert!(lowered > 100, "{lowered}");
    assert_eq!(hf.height_at(p2(50.1, 30.1)), hf.top(100, 60));
    assert_eq!(hf.height_at(p2(100.0, 60.0)), hf.top(199, 119));
    assert_eq!(hf.height_at(p2(100.1, 30.0)), None);
    assert_eq!(hf.height_at(p2(f64::NAN, 30.0)), None);
}

#[test]
fn a_line_leaves_the_profile_across_it_in_the_heightfield() {
    let ip = material(vec![slot(ball(6.0), -3.0)]);
    let hf = ip.heightfield(UnitVec3::Z, 0.4, TOL).unwrap();
    let ball6 = ball(6.0);
    let (nx, ny) = hf.dims();
    for j in 0..ny {
        for i in 0..nx {
            let p = hf.centre(i, j).unwrap();
            let x = p.x.clamp(20.0, 80.0);
            let want = ball6
                .profile((p - p2(x, 30.0)).length())
                .map_or(0.0, |h| (h - 3.0).min(0.0));
            let got = hf.top(i, j).unwrap();
            assert!((got - want).abs() < 1e-12, "{p}: {got} vs {want}");
        }
    }
}

#[test]
fn a_sloped_move_is_within_the_tolerance_above_the_true_top() {
    // A flat end mill ramping from the top at x = 20 to −6 at x = 80: at a cell within the
    // radius of the path the lowest tip is at the far end of the path's stretch within reach.
    let ramp = cut(
        0,
        flat(6.0),
        vec![chain(vec![v(20.0, 30.0, 0.0), v(80.0, 30.0, -6.0)], vec![])],
    );
    let ip = material(vec![ramp]);
    let hf = ip.heightfield(UnitVec3::Z, 0.5, TOL).unwrap();
    let (nx, ny) = hf.dims();
    let mut checked = 0;
    for j in 0..ny {
        for i in 0..nx {
            let p = hf.centre(i, j).unwrap();
            let dy = (p.y - 30.0).abs();
            let got = hf.top(i, j).unwrap();
            if dy > 3.0 {
                assert_eq!(got, 0.0);
                continue;
            }
            let reach = (9.0 - dy * dy).sqrt();
            let lo = p.x - reach;
            if lo > 80.0 {
                assert_eq!(got, 0.0);
                continue;
            }
            let t = ((p.x + reach - 20.0) / 60.0).clamp(0.0, 1.0);
            let want = -6.0 * t;
            assert!(
                got >= want - 1e-9 && got <= want + TOL + 1e-9,
                "{p}: {got} vs {want}"
            );
            checked += 1;
        }
    }
    assert!(checked > 1000, "{checked}");
}

#[test]
fn an_arc_lowers_the_heightfield_along_its_circle() {
    // A quarter circle of radius 10 around (50, 30) from (60, 30) to (50, 40) at −2.
    let c = v(50.0, 30.0, -2.0);
    let quarter = cut(
        0,
        flat(4.0),
        vec![chain(
            vec![v(60.0, 30.0, -2.0), v(50.0, 40.0, -2.0)],
            vec![Bend::Arc {
                center: c,
                ccw: true,
            }],
        )],
    );
    let hf = material(vec![quarter])
        .heightfield(UnitVec3::Z, 0.5, TOL)
        .unwrap();
    let (nx, ny) = hf.dims();
    for j in 0..ny {
        for i in 0..nx {
            let p = hf.centre(i, j).unwrap();
            let q = p - p2(50.0, 30.0);
            let in_sweep = q.x >= 0.0 && q.y >= 0.0;
            let d = if in_sweep {
                (q.length() - 10.0).abs()
            } else {
                (p - p2(60.0, 30.0))
                    .length()
                    .min((p - p2(50.0, 40.0)).length())
            };
            let want = if d <= 2.0 { -2.0 } else { 0.0 };
            assert_eq!(hf.top(i, j).unwrap(), want, "{p}");
        }
    }
}

#[test]
fn the_heightfield_and_the_section_agree() {
    let ip = material(vec![
        slot(flat(6.0), -5.0),
        cut(
            1,
            ball(6.0),
            vec![chain(vec![v(50.0, 5.0, -2.0), v(50.0, 55.0, -2.0)], vec![])],
        ),
    ]);
    let hf = ip.heightfield(UnitVec3::Z, 1.0, TOL).unwrap();
    let z = -1.0;
    let regions = ip.regions_at(UnitVec3::Z, z, TOL).unwrap();
    let (nx, ny) = hf.dims();
    for j in 0..ny {
        for i in 0..nx {
            let p = hf.centre(i, j).unwrap();
            let top = hf.top(i, j).unwrap();
            // Away from the boundary (within the tolerances), material above z is in the
            // section and none is outside it.
            if top > z + 0.1 {
                assert!(holds(&regions, p), "{p}: top {top}");
            } else if top < z - 0.1 {
                assert!(!holds(&regions, p), "{p}: top {top}");
            }
        }
    }
}

#[test]
fn cells_above_a_surface_are_found() {
    let ip = material(vec![slot(flat(6.0), -5.0)]);
    let hf = ip.heightfield(UnitVec3::Z, 1.0, TOL).unwrap();
    let above = hf.above_height(-1.0, 0.0).unwrap();
    // 100 × 60 cells; the slot's cells (centres within 3 of the segment) are cut.
    let (nx, ny) = hf.dims();
    let cut_cells = (0..ny)
        .flat_map(|j| (0..nx).map(move |i| (i, j)))
        .filter(|&(i, j)| hf.top(i, j) == Some(-5.0))
        .count();
    assert_eq!(above.len() + cut_cells, nx * ny);
    assert!(above.iter().all(|a| a.top == 0.0 && a.excess == 1.0));
    assert_eq!((above[0].i, above[0].j, above[0].at), (0, 0, p2(0.5, 0.5)));
    // A sloped surface: only where the stock stands more than 0.5 over it.
    let some = hf.above(&|p| p.x / 50.0 - 1.0, 0.5).unwrap();
    assert!(
        some.iter()
            .all(|a| a.at.x < 25.0 && (a.excess - (a.top - (a.at.x / 50.0 - 1.0))).abs() < 1e-12)
    );
    assert!(!some.is_empty());
}

#[test]
fn a_cut_through_the_floor_leaves_no_material() {
    let deep = cut(
        0,
        flat(6.0),
        vec![chain(vec![v(50.0, 30.0, -25.0)], vec![])],
    );
    let ip = material(vec![deep]);
    let hf = ip.heightfield(UnitVec3::Z, 1.0, TOL).unwrap();
    assert_eq!(hf.height_at(p2(50.2, 30.2)), Some(-20.0));
    let regions = ip.regions_at(UnitVec3::Z, -20.0, TOL).unwrap();
    assert!(!holds(&regions, p2(50.0, 30.0)));
}

fn assert_err(e: StrategyError, code: &str, pointer: &str, says: &str) {
    assert_eq!(e.code, code, "{e}");
    assert_eq!(e.pointer, pointer, "{e}");
    assert!(e.message.contains(says), "{e}");
}

#[test]
fn another_tool_axis_is_unsupported() {
    let ip = material(vec![slot(flat(6.0), -5.0)]);
    let tilted = UnitVec3::new(v(0.0, 1.0, 1.0)).unwrap();
    for axis in [UnitVec3::X, tilted] {
        let at = format!("{OP}/tool_axis");
        assert_err(
            ip.regions_at(axis, -1.0, TOL).unwrap_err(),
            code::UNSUPPORTED_AXIS_MODE,
            &at,
            "+Z only",
        );
        assert_err(
            ip.heightfield(axis, 1.0, TOL).unwrap_err(),
            code::UNSUPPORTED_AXIS_MODE,
            &at,
            "+Z only",
        );
    }
    // An earlier cut along another axis is reported at that operation.
    let mut c = (*slot(flat(6.0), -5.0)).clone();
    c.toolpath.axis = UnitVec3::X;
    let ip = material(vec![Arc::new(c)]);
    let at = "/setups/0/operations/0/tool_axis";
    assert_err(
        ip.regions_at(UnitVec3::Z, -1.0, TOL).unwrap_err(),
        code::UNSUPPORTED_AXIS_MODE,
        at,
        "+Z only",
    );
    assert_err(
        ip.heightfield(UnitVec3::Z, 1.0, TOL).unwrap_err(),
        code::UNSUPPORTED_AXIS_MODE,
        at,
        "+Z only",
    );
}

#[test]
fn non_finite_input_is_an_error() {
    let ip = material(vec![]);
    for z in [f64::NAN, f64::INFINITY] {
        assert_err(
            ip.regions_at(UnitVec3::Z, z, TOL).unwrap_err(),
            code::INVALID_VALUE,
            OP,
            "height",
        );
    }
    for tol in [f64::NAN, 0.0, 1e-4, 11.0] {
        assert_err(
            ip.regions_at(UnitVec3::Z, -1.0, tol).unwrap_err(),
            code::INVALID_VALUE,
            OP,
            "tolerance",
        );
        assert_err(
            ip.heightfield(UnitVec3::Z, 1.0, tol).unwrap_err(),
            code::INVALID_VALUE,
            OP,
            "tolerance",
        );
    }
    for cell in [f64::NAN, 0.0, -1.0, f64::INFINITY] {
        assert_err(
            ip.heightfield(UnitVec3::Z, cell, TOL).unwrap_err(),
            code::INVALID_VALUE,
            OP,
            "cell size",
        );
    }
    let bad_stock = InProcess::new(
        OP,
        Aabb3 {
            min: v(0.0, 0.0, f64::NAN),
            max: v(1.0, 1.0, 0.0),
        },
        vec![],
    );
    assert_err(
        bad_stock.regions_at(UnitVec3::Z, -1.0, TOL).unwrap_err(),
        code::INVALID_VALUE,
        OP,
        "stock",
    );
    assert_err(
        bad_stock.heightfield(UnitVec3::Z, 1.0, TOL).unwrap_err(),
        code::INVALID_VALUE,
        OP,
        "stock",
    );

    let at = "/setups/0/operations/0";
    let nan = cut(
        0,
        flat(6.0),
        vec![chain(
            vec![v(1.0, 1.0, -1.0), v(f64::NAN, 1.0, -1.0)],
            vec![],
        )],
    );
    let ip = material(vec![nan]);
    assert_err(
        ip.regions_at(UnitVec3::Z, -1.0, TOL).unwrap_err(),
        code::INVALID_VALUE,
        at,
        "chain 0",
    );
    assert_err(
        ip.heightfield(UnitVec3::Z, 1.0, TOL).unwrap_err(),
        code::INVALID_VALUE,
        at,
        "not a finite",
    );
    let centre = Bend::Arc {
        center: v(f64::INFINITY, 0.0, 0.0),
        ccw: true,
    };
    let bad_arc = cut(
        0,
        flat(6.0),
        vec![chain(
            vec![v(1.0, 1.0, -1.0), v(2.0, 1.0, -1.0)],
            vec![centre],
        )],
    );
    assert_err(
        material(vec![bad_arc])
            .heightfield(UnitVec3::Z, 1.0, TOL)
            .unwrap_err(),
        code::INVALID_VALUE,
        at,
        "arc centre",
    );
    let misfit = cut(
        0,
        flat(6.0),
        vec![chain(
            vec![v(1.0, 1.0, -1.0), v(2.0, 1.0, -1.0)],
            vec![Bend::Straight; 3],
        )],
    );
    assert_err(
        material(vec![misfit])
            .regions_at(UnitVec3::Z, -1.0, TOL)
            .unwrap_err(),
        code::INVALID_VALUE,
        at,
        "bends",
    );
    let mut no_radius = flat(6.0);
    no_radius.measured_d = Some(f64::NAN);
    let ip = material(vec![cut(
        0,
        no_radius,
        vec![chain(vec![v(1.0, 1.0, -1.0)], vec![])],
    )]);
    assert_err(
        ip.heightfield(UnitVec3::Z, 1.0, TOL).unwrap_err(),
        code::INVALID_VALUE,
        &format!("{at}/tool"),
        "radius",
    );

    let hf = material(vec![]).heightfield(UnitVec3::Z, 1.0, TOL).unwrap();
    assert_err(
        hf.above(&|_| f64::NAN, 0.0).unwrap_err(),
        code::INVALID_VALUE,
        OP,
        "not a finite",
    );
    assert_err(
        hf.above_height(-1.0, f64::NAN).unwrap_err(),
        code::INVALID_VALUE,
        OP,
        "margin",
    );
}

#[test]
fn a_grid_past_its_cap_is_too_large() {
    let big = InProcess::new(
        OP,
        Aabb3 {
            min: v(0.0, 0.0, -1.0),
            max: v(3000.0, 3000.0, 0.0),
        },
        vec![],
    );
    assert_err(
        big.heightfield(UnitVec3::Z, 1.0, TOL).unwrap_err(),
        code::TOO_LARGE,
        OP,
        "cells",
    );
    assert_err(
        big.heightfield(UnitVec3::Z, 1e-300, TOL).unwrap_err(),
        code::TOO_LARGE,
        OP,
        "cells",
    );
    assert!(big.heightfield(UnitVec3::Z, 2.0, TOL).is_ok());
    // A move falling further than the piece cap allows.
    let fall = cut(
        0,
        flat(6.0),
        vec![chain(vec![v(10.0, 10.0, 1e6), v(20.0, 10.0, -1.0)], vec![])],
    );
    assert_err(
        material(vec![fall])
            .heightfield(UnitVec3::Z, 1.0, TOL)
            .unwrap_err(),
        code::TOO_LARGE,
        "/setups/0/operations/0",
        "falls",
    );
    // A tool too large for the tolerance's polygons.
    let huge = cut(0, flat(1e6), vec![chain(vec![v(10.0, 10.0, -1.0)], vec![])]);
    assert_err(
        material(vec![huge])
            .regions_at(UnitVec3::Z, -1.0, MIN_TOL)
            .unwrap_err(),
        code::TOO_LARGE,
        "/setups/0/operations/0",
        "half circle",
    );
}

#[test]
fn cells_fit_the_stock_exactly() {
    let ip = InProcess::new(
        OP,
        Aabb3 {
            min: v(-5.0, 2.0, -3.0),
            max: v(5.0, 9.0, 1.0),
        },
        vec![],
    );
    let hf = ip.heightfield(UnitVec3::Z, 3.0, TOL).unwrap();
    // 10 / 3 → 4 cells of 2.5; 7 / 3 → 3 cells of 7/3.
    assert_eq!(hf.dims(), (4, 3));
    assert_eq!(hf.cell_size(), p2(2.5, 7.0 / 3.0));
    assert_eq!(hf.origin(), p2(-5.0, 2.0));
    assert_eq!(hf.centre(0, 0), Some(p2(-3.75, 2.0 + 7.0 / 6.0)));
    assert_eq!(hf.centre(4, 0), None);
    assert_eq!(hf.top(3, 2), Some(1.0));
    assert_eq!(hf.top(0, 3), None);
    assert_eq!(hf.tol(), TOL);
}

/// A real pocket's toolpath (offset rings with arcs, links and several levels): the pocket's
/// area is cut, the island and everything outside the pocket stays.
#[test]
fn a_planned_pocket_leaves_its_island_and_its_surroundings() {
    use pathcraft_geom::Polyline;
    use pathcraft_geom::Vertex;
    use pathcraft_job::CutDirection;
    use pathcraft_job::Heights;
    use pathcraft_job::OpKind;
    use pathcraft_job::Pocket;
    use pathcraft_job::PocketPattern;
    use pathcraft_job::Selection;
    use pathcraft_job::ToolAxis;
    let outer = Polyline::new(
        [(20.0, 10.0), (80.0, 10.0), (80.0, 50.0), (20.0, 50.0)]
            .iter()
            .map(|&(x, y)| Vertex::line(p2(x, y)))
            .collect(),
        true,
    )
    .unwrap();
    let island = Polyline::new(
        vec![
            Vertex::arc(p2(58.0, 30.0), 1.0),
            Vertex::arc(p2(42.0, 30.0), 1.0),
        ],
        true,
    )
    .unwrap();
    let ctx = crate::Context {
        op_pointer: "/setups/0/operations/0".into(),
        setup_pointer: "/setups/0".into(),
        tool: flat(6.0),
        tool_axis: ToolAxis::default(),
        stock: stock(),
        wcs_origin: Vec3::ZERO,
        part_top: Some(0.0),
        heights: Heights {
            bottom: Some(-3.0),
            ..Heights::default()
        },
        min_core: pathcraft_job::MIN_CORE_DEFAULT,
        safe_z: 5.0,
        planar: Some(vec![outer, island]),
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
        part_edges: None,
    };
    for pattern in [PocketPattern::Offset, PocketPattern::Zigzag] {
        let kind = OpKind::Pocket(Pocket {
            clears: None,
            stepover: 0.4,
            pattern,
            angle: 0.0,
            direction: CutDirection::Climb,
            feed_modulation: false,
            rest: false,
        });
        let plan = crate::plan(&kind, &ctx).unwrap();
        let ip = material(vec![cut(0, flat(6.0), plan.toolpath.chains)]);
        let regions = ip.regions_at(UnitVec3::Z, -1.0, TOL).unwrap();
        // The pocket less the island: 2400 − 64π; its four corners keep (4 − π)·r² each.
        let pocket = 2400.0 - 64.0 * m::PI;
        let a = area(&regions);
        assert!(a >= 6000.0 - pocket - 1e-6, "{pattern:?}: {a}");
        assert!(
            a <= 6000.0 - pocket + 4.0 * (4.0 - m::PI) * 9.0 + TOL * 250.0,
            "{pattern:?}: {a}"
        );
        for (p, kept) in [
            (p2(50.0, 30.0), true),
            (p2(50.0, 37.9), true),
            (p2(50.0, 38.1), false),
            (p2(5.0, 5.0), true),
            (p2(81.0, 30.0), true),
            (p2(25.0, 15.0), false),
            (p2(50.0, 45.0), false),
            (p2(70.0, 30.0), false),
        ] {
            assert_eq!(holds(&regions, p), kept, "{pattern:?}: {p}");
        }
        // Below the pocket's floor nothing is cut; the heightfield agrees at its floor.
        let floor = ip.regions_at(UnitVec3::Z, -3.01, TOL).unwrap();
        assert!((area(&floor) - 6000.0).abs() < 1e-6);
        let hf = ip.heightfield(UnitVec3::Z, 0.5, TOL).unwrap();
        assert_eq!(hf.height_at(p2(70.1, 30.1)), Some(-3.0));
        assert_eq!(hf.height_at(p2(50.1, 30.1)), Some(0.0));
    }
}

#[test]
fn a_ball_ramp_cuts_with_the_radius_of_each_height() {
    // From the top at x = 20 to −6 at x = 80: at z = −3 the tip is h = (x − 50)/10 below it.
    let ramp = cut(
        0,
        ball(6.0),
        vec![chain(vec![v(20.0, 30.0, 0.0), v(80.0, 30.0, -6.0)], vec![])],
    );
    let regions = material(vec![ramp])
        .regions_at(UnitVec3::Z, -3.0, TOL)
        .unwrap();
    let sq = |x: f64| x * x;
    let rr = |h: f64| (9.0 - sq(3.0 - h.min(3.0))).max(0.0).sqrt();
    for x in [55.0, 60.0, 70.0, 80.0] {
        // The sweep's half width at x: the widest disc of a tip position reaching it.
        let w = (0..=30_000)
            .map(|i| {
                let xt = 50.0 + 30.0 * i as f64 / 30_000.0;
                let r = rr((xt - 50.0) / 10.0);
                (r * r - sq(xt - x)).max(0.0).sqrt()
            })
            .fold(0.0, f64::max);
        assert!(holds(&regions, p2(x, 30.0 + w + 0.05)), "x = {x}, w = {w}");
        assert!(!holds(&regions, p2(x, 30.0 + w - 0.1)), "x = {x}, w = {w}");
    }
    assert!(holds(&regions, p2(49.0, 30.0)));
}

/// The bounds of a bounded heightfield hold all the material in their cells: against a fine
/// heightfield (cells a tenth the size, at the smallest tolerance) for a ball slot, a ramp, a
/// plunge and an arc, every fine top inside a coarse cell lies at or below its bound, and the
/// bound over a disc at or above every fine top in it. Covered cells are bounded well below the
/// stock top.
#[test]
fn a_bounded_heightfield_holds_the_material_anywhere_in_its_cells() {
    let ramp = cut(
        1,
        flat(6.0),
        vec![chain(vec![v(10.0, 10.0, 0.0), v(90.0, 50.0, -6.0)], vec![])],
    );
    let plunge = cut(2, ball(8.0), vec![chain(vec![v(70.0, 15.0, -4.0)], vec![])]);
    let arc = cut(
        3,
        ball(4.0),
        vec![chain(
            vec![v(40.0, 30.0, -3.0), v(20.0, 30.0, -2.0)],
            vec![Bend::Arc {
                center: v(30.0, 30.0, 0.0),
                ccw: true,
            }],
        )],
    );
    let ip = material(vec![slot(ball(6.0), -3.0), ramp, plunge, arc]);
    let coarse = ip.heightfield_bounded(UnitVec3::Z, 1.0, TOL).unwrap();
    let fine = ip.heightfield(UnitVec3::Z, 0.1, MIN_TOL).unwrap();
    // Without bounds there are none.
    assert_eq!(
        ip.heightfield(UnitVec3::Z, 1.0, TOL).unwrap().bound(0, 0),
        None
    );
    assert_eq!(coarse.bound(1000, 0), None);
    let (cx, cy) = coarse.dims();
    let (fx, fy) = fine.dims();
    let mut low = 0;
    for j in 0..cy {
        for i in 0..cx {
            let b = coarse.bound(i, j).unwrap();
            assert!(b >= coarse.top(i, j).unwrap());
            assert!(b <= 0.0);
            if b < -1.0 {
                low += 1;
            }
        }
    }
    assert!(low > 300, "{low}");
    for j in 0..fy {
        for i in 0..fx {
            let p = fine.centre(i, j).unwrap();
            let t = fine.top(i, j).unwrap();
            let (ci, cj) = ((p.x / 1.0) as usize, (p.y / 1.0) as usize);
            let b = coarse.bound(ci, cj).unwrap();
            assert!(t <= b + MIN_TOL, "{p}: {t} above the bound {b}");
        }
    }
    for c in [
        p2(30.0, 30.0),
        p2(70.0, 15.0),
        p2(50.5, 30.2),
        p2(99.0, 1.0),
    ] {
        for r in [0.0, 1.5, 4.0] {
            let b = coarse.bound_in_disc(c, r).unwrap();
            for j in 0..fy {
                for i in 0..fx {
                    let p = fine.centre(i, j).unwrap();
                    if (p - c).length() <= r {
                        assert!(fine.top(i, j).unwrap() <= b + MIN_TOL, "{c} {r}: {p}");
                    }
                }
            }
        }
    }
    // A disc beside the stock meets no cell: no material there.
    assert_eq!(coarse.bound_in_disc(p2(-10.0, 30.0), 2.0), Some(-20.0));
    assert_eq!(coarse.bound_in_disc(p2(f64::NAN, 30.0), 2.0), None);
}

/// A trochoidal pass: 400 circles of radius 2 whose centres advance 0.05 mm along y = 30, each
/// in two half arcs and joined by a short line, cut with a 6 mm flat end mill. Every point of
/// the stock is many times inside the stadiums and sectors the pass sweeps; the section reads
/// and holds exactly the stock less the swept area within the tolerance: every point farther
/// than the tool's radius from the path is held, none nearer than the radius less the
/// tolerance.
#[test]
fn a_trochoidal_pass_is_read_within_the_tolerance() {
    let (r, step, n, z) = (2.0, 0.05, 400usize, -3.0);
    let centre = |k: usize| p2(30.0 + step * k as f64, 30.0);
    let mut points = Vec::new();
    let mut bends = Vec::new();
    for k in 0..n {
        let c = centre(k);
        let arc = Bend::Arc {
            center: v(c.x, c.y, z),
            ccw: true,
        };
        if k > 0 {
            bends.push(Bend::Straight);
        }
        points.push(v(c.x + r, c.y, z));
        points.push(v(c.x - r, c.y, z));
        points.push(v(c.x + r, c.y, z));
        bends.push(arc);
        bends.push(arc);
    }
    let path = chain(points, bends);
    let ip = material(vec![cut(0, flat(6.0), vec![path])]);
    // The distance from p to the path: the circles and the lines between them.
    let dist = |p: Vec2| {
        let mut d = f64::INFINITY;
        for k in 0..n {
            d = d.min(((p - centre(k)).length() - r).abs());
        }
        // The joining lines lie on y = 30 from x = 32 + step·k to 32 + step·(k+1).
        let (x0, x1) = (30.0 + r, 30.0 + r + step * (n - 1) as f64);
        let x = p.x.clamp(x0, x1);
        d.min((p - p2(x, 30.0)).length())
    };
    for tol in [TOL, 0.05] {
        let regions = ip.regions_at(UnitVec3::Z, -1.0, tol).unwrap();
        let mut checked = (0, 0);
        for i in 0..=220 {
            for j in 0..=120 {
                let p = p2(22.0 + 0.1 * i as f64, 24.0 + 0.1 * j as f64);
                let d = dist(p);
                if d > 3.0 {
                    assert!(holds(&regions, p), "tol {tol}: {p} at {d}");
                    checked.0 += 1;
                } else if d < 3.0 - tol {
                    assert!(!holds(&regions, p), "tol {tol}: {p} at {d}");
                    checked.1 += 1;
                }
            }
        }
        assert!(checked.0 > 5_000 && checked.1 > 10_000, "{checked:?}");
    }
}

/// A thread mill's teeth are wider than its neck (M5.43): neither view takes the space above its
/// lower envelope for cut, both refuse it at the cut's tool, and its swept radius is none.
#[test]
fn a_cut_with_a_thread_mill_is_unsupported_in_both_views() {
    let mill = tool(Cutter::ThreadMill {
        d: 4.8,
        form_angle: 60.0,
        crest_flat: Some(0.125),
        crest_r: None,
        teeth: 1,
        pitch: None,
        neck_d: 3.4,
        neck_len: 12.0,
    });
    assert_eq!(swept_radius(&mill, 0.2), None);
    let ip = material(vec![
        slot(flat(6.0), -1.0),
        cut(1, mill, slot(flat(6.0), -5.0).toolpath.chains.clone()),
    ]);
    for e in [
        ip.regions_at(UnitVec3::Z, -2.0, TOL).unwrap_err(),
        ip.heightfield(UnitVec3::Z, 1.0, TOL).unwrap_err(),
        ip.heightfield_bounded(UnitVec3::Z, 1.0, TOL).unwrap_err(),
    ] {
        assert_eq!(e.code, code::UNSUPPORTED);
        assert_eq!(e.pointer, "/setups/0/operations/1/tool");
        assert!(e.message.contains("thread mill"), "{}", e.message);
    }
}

/// Round stock (D117): a cylinder of radius 10 about an axis along x at y = 30, z = −10, 100 mm
/// long, inside the stock box (z −20 to 0).
fn round() -> Round {
    Round {
        center: v(50.0, 30.0, -10.0),
        axis: UnitVec3::X,
        radius: 10.0,
        length: 100.0,
    }
}

/// Round stock's section at a height is the rectangle the plane cuts from the cylinder, minus
/// what the cuts swept; above or below the cylinder it is empty.
#[test]
fn round_stock_is_read_in_its_round_section() {
    let ip = material(vec![]).with_round(round());
    assert_eq!(ip.round(), Some(round()));
    for (z, half) in [(-10.0, 10.0), (-4.0, 8.0), (-18.0, 6.0)] {
        let regions = ip.regions_at(UnitVec3::Z, z, TOL).unwrap();
        assert!(
            (area(&regions) - 100.0 * 2.0 * half).abs() < 1e-6,
            "z = {z}: {}",
            area(&regions)
        );
        assert!(holds(&regions, p2(50.0, 30.0 + half - 0.01)), "z = {z}");
        assert!(!holds(&regions, p2(50.0, 30.0 + half + 0.01)), "z = {z}");
    }
    // The planes that only touch it, its top and bottom, hold no material.
    assert!(ip.regions_at(UnitVec3::Z, 0.0, TOL).unwrap().is_empty());
    assert!(ip.regions_at(UnitVec3::Z, -20.0, TOL).unwrap().is_empty());
    // A slot through its top at z = −4 leaves its section there minus the stadium.
    let ip = material(vec![slot(flat(6.0), -4.0)]).with_round(round());
    let a = area(&ip.regions_at(UnitVec3::Z, -4.0, TOL).unwrap());
    let stadium = 60.0 * 6.0 + m::PI * 9.0;
    assert!(
        a >= 1600.0 - stadium - 1e-6 && a <= 1600.0 - stadium + 1.0,
        "{a}"
    );
}

/// Round stock's heightfield starts from its round top at each cell's centre, the stock's
/// bottom (no material) beside it; a cut lowers it as on a box.
#[test]
fn round_stock_has_its_round_top_in_the_heightfield() {
    let ip = material(vec![]).with_round(round());
    let hf = ip.heightfield(UnitVec3::Z, 1.0, TOL).unwrap();
    for (y, top) in [
        (30.5, -10.0 + (100.0f64 - 0.25).sqrt()),
        (36.5, -10.0 + (100.0f64 - 42.25).sqrt()),
    ] {
        let h = hf.height_at(p2(50.5, y)).unwrap();
        assert!((h - top).abs() < 1e-9, "y = {y}: {h} vs {top}");
    }
    // Beside the cylinder: the stock's bottom.
    assert_eq!(hf.height_at(p2(50.5, 5.5)), Some(-20.0));
    // A slot at −4 lowers the top along it to −4.
    let ip = material(vec![slot(flat(6.0), -4.0)]).with_round(round());
    let hf = ip.heightfield(UnitVec3::Z, 1.0, TOL).unwrap();
    assert!(hf.height_at(p2(50.5, 30.5)).unwrap() <= -4.0 + TOL);
}

/// Round stock whose axis is not across the tool axis is `unsupported_axis_mode`; a bad radius
/// is an error, never a box in its place.
#[test]
fn round_stock_along_the_tool_axis_or_bad_is_refused() {
    let upright = Round {
        axis: UnitVec3::Z,
        ..round()
    };
    let e = material(vec![])
        .with_round(upright)
        .regions_at(UnitVec3::Z, -5.0, TOL)
        .unwrap_err();
    assert_eq!(e.code, code::UNSUPPORTED_AXIS_MODE);
    let bad = Round {
        radius: f64::NAN,
        ..round()
    };
    let e = material(vec![])
        .with_round(bad)
        .heightfield(UnitVec3::Z, 1.0, TOL)
        .unwrap_err();
    assert_eq!(e.code, code::INVALID_VALUE);
}

/// M2h.16: a bounded heightfield built from the first cuts and then lowered by the later ones,
/// one at a time ([`Heightfield::cut`], as linking lowers it by an operation's own chains), is
/// the heightfield built from all of them at once, cell for cell, tops and bounds alike.
#[test]
fn cutting_a_heightfield_one_cut_at_a_time_is_building_it_at_once() {
    let ramp = cut(
        1,
        flat(6.0),
        vec![chain(vec![v(10.0, 10.0, 0.0), v(90.0, 50.0, -6.0)], vec![])],
    );
    let plunge = cut(2, ball(8.0), vec![chain(vec![v(70.0, 15.0, -4.0)], vec![])]);
    let arc = cut(
        3,
        ball(4.0),
        vec![chain(
            vec![v(40.0, 30.0, -3.0), v(20.0, 30.0, -2.0)],
            vec![Bend::Arc {
                center: v(30.0, 30.0, 0.0),
                ccw: true,
            }],
        )],
    );
    let all = vec![slot(ball(6.0), -3.0), ramp, plunge, arc];
    let whole = material(all.clone())
        .heightfield_bounded(UnitVec3::Z, 1.0, TOL)
        .unwrap();
    let mut step = material(all[..1].to_vec())
        .heightfield_bounded(UnitVec3::Z, 1.0, TOL)
        .unwrap();
    for c in &all[1..] {
        step.cut(c).unwrap();
    }
    assert_eq!(step.dims(), whole.dims());
    let (nx, ny) = whole.dims();
    for j in 0..ny {
        for i in 0..nx {
            assert_eq!(step.top(i, j), whole.top(i, j), "({i}, {j})");
            assert_eq!(step.bound(i, j), whole.bound(i, j), "({i}, {j})");
        }
    }
    // Without bounds, the tops alike.
    let mut plain = material(Vec::new())
        .heightfield(UnitVec3::Z, 1.0, TOL)
        .unwrap();
    for c in &all {
        plain.cut(c).unwrap();
    }
    let at_once = material(all).heightfield(UnitVec3::Z, 1.0, TOL).unwrap();
    assert_eq!(plain, at_once);
}

/// M2h.16: after cuts made one at a time, a cell's bound is never below the true material
/// anywhere in the cell, and its top never below the true top at its centre: the true top,
/// worked out exactly for a ball slot and a flat slot (the stock's top less the deepest the
/// cutter's profile reaches over the point), sampled on 11 × 11 points of every cell, corners
/// and edges included. The bounds are not slack either: a cell the slots cover whole lies well
/// below the stock's top.
#[test]
fn a_cut_cell_is_never_below_the_true_material() {
    let ball_r = 3.0;
    let flat_r = 2.5;
    // A ball slot along y = 30.37 at z = −3 and a flat slot along x = 50.21 at z = −5.
    let ball_slot = cut(
        0,
        ball(2.0 * ball_r),
        vec![chain(
            vec![v(10.0, 30.37, -3.0), v(90.0, 30.37, -3.0)],
            vec![],
        )],
    );
    let flat_slot = cut(
        1,
        flat(2.0 * flat_r),
        vec![chain(
            vec![v(50.21, 5.0, -5.0), v(50.21, 55.0, -5.0)],
            vec![],
        )],
    );
    let seg = |p: Vec2, a: Vec2, b: Vec2| {
        let d = b - a;
        let t = ((p - a).dot(d) / d.dot(d)).clamp(0.0, 1.0);
        (p - (a + d * t)).length()
    };
    let truth = |p: Vec2| {
        let mut top: f64 = 0.0;
        let d = seg(p, p2(10.0, 30.37), p2(90.0, 30.37));
        if d <= ball_r {
            top = top.min(-3.0 + ball_r - (ball_r * ball_r - d * d).sqrt());
        }
        if seg(p, p2(50.21, 5.0), p2(50.21, 55.0)) <= flat_r {
            top = top.min(-5.0);
        }
        top
    };
    let mut hf = material(Vec::new())
        .heightfield_bounded(UnitVec3::Z, 0.7, TOL)
        .unwrap();
    hf.cut(&ball_slot).unwrap();
    hf.cut(&flat_slot).unwrap();
    let (nx, ny) = hf.dims();
    let (o, c) = (hf.origin(), hf.cell_size());
    let mut covered = 0;
    for j in 0..ny {
        for i in 0..nx {
            let bound = hf.bound(i, j).unwrap();
            let top = hf.top(i, j).unwrap();
            assert!(top >= truth(hf.centre(i, j).unwrap()) - 1e-9, "({i}, {j})");
            for sy in 0..=10 {
                for sx in 0..=10 {
                    let p = o + Vec2::new(
                        (i as f64 + sx as f64 / 10.0) * c.x,
                        (j as f64 + sy as f64 / 10.0) * c.y,
                    );
                    let t = truth(p);
                    assert!(
                        bound >= t - 1e-9,
                        "({i}, {j}) at {p}: bound {bound} below {t}"
                    );
                }
            }
            if bound < -2.0 {
                covered += 1;
            }
        }
    }
    assert!(covered > 300, "{covered}");
}

/// M2h.16: a cut the heightfield cannot take leaves it as it was: an undercut cutter is
/// `unsupported` at its tool, a move past the piece cap `too_large` at its operation.
#[test]
fn a_refused_cut_leaves_the_heightfield_unchanged() {
    let mut hf = material(vec![slot(flat(6.0), -1.0)])
        .heightfield_bounded(UnitVec3::Z, 1.0, TOL)
        .unwrap();
    let before = hf.clone();
    let mill = tool(Cutter::ThreadMill {
        d: 4.8,
        form_angle: 60.0,
        crest_flat: Some(0.125),
        crest_r: None,
        teeth: 1,
        pitch: None,
        neck_d: 3.4,
        neck_len: 12.0,
    });
    let e = hf
        .cut(&cut(4, mill, slot(flat(6.0), -5.0).toolpath.chains.clone()))
        .unwrap_err();
    assert_err(
        e,
        code::UNSUPPORTED,
        "/setups/0/operations/4/tool",
        "thread mill",
    );
    assert_eq!(hf, before);
    // A slot first lowers some cells, then a steep move past the cap fails: nothing of either.
    let steep = cut(
        5,
        flat(6.0),
        vec![
            chain(vec![v(20.0, 10.0, -8.0), v(80.0, 10.0, -8.0)], vec![]),
            chain(vec![v(10.0, 50.0, -10.0), v(12.0, 50.0, 1000.0)], vec![]),
        ],
    );
    let e = hf.cut(&steep).unwrap_err();
    assert_err(
        e,
        code::TOO_LARGE,
        "/setups/0/operations/5",
        "steps of the tolerance",
    );
    assert_eq!(hf, before);
}

/// M2h.16: the bound over a box is the highest bound of the cells it meets, cells it only
/// touches at an edge included; the stock's bottom beside the stock; `None` without bounds or
/// for a box that is not one.
#[test]
fn the_bound_over_a_box_is_its_cells_highest() {
    let ip = material(vec![slot(flat(6.0), -4.0)]);
    let hf = ip.heightfield_bounded(UnitVec3::Z, 1.0, TOL).unwrap();
    // Inside the slot (y from 27 to 33, x from 17 to 83, less the cover slack): cut.
    assert_eq!(hf.bound_in_box(p2(30.2, 29.2), p2(60.8, 30.8)), Some(-4.0));
    // A box reaching the cell row beside the slot meets stock that is not cut.
    assert_eq!(hf.bound_in_box(p2(30.2, 29.2), p2(60.8, 33.0)), Some(0.0));
    // Every cell it meets, against the cells' own bounds.
    let (lo, hi) = (p2(14.5, 25.5), p2(40.0, 31.0));
    let mut want = f64::NEG_INFINITY;
    for j in 25..=31 {
        for i in 14..=40 {
            want = want.max(hf.bound(i, j).unwrap());
        }
    }
    assert_eq!(hf.bound_in_box(lo, hi), Some(want));
    assert_eq!(
        hf.bound_in_box(p2(-30.0, 10.0), p2(-5.0, 20.0)),
        Some(-20.0)
    );
    assert_eq!(hf.bound_in_box(p2(10.0, 10.0), p2(5.0, 20.0)), None);
    assert_eq!(hf.bound_in_box(p2(f64::NAN, 10.0), p2(5.0, 20.0)), None);
    let plain = ip.heightfield(UnitVec3::Z, 1.0, TOL).unwrap();
    assert_eq!(plain.bound_in_box(p2(10.0, 10.0), p2(20.0, 20.0)), None);
}

/// M2h.16 (review on #611): a cut's undo log holds each top and each bound at most once, however
/// often its moves pass over a cell: a raster of 61 passes 1 mm apart over 1 mm cells, each
/// cell under about seven of them, logs no more than twice the grid's cells, and no cell twice.
#[test]
fn a_cuts_undo_log_holds_each_cell_at_most_once() {
    let mut hf = material(vec![])
        .heightfield_bounded(UnitVec3::Z, 1.0, TOL)
        .unwrap();
    let (nx, ny) = hf.dims();
    let cells = nx * ny;
    let mut pts = Vec::new();
    for k in 0..=60 {
        let y = 5.0 + k as f64;
        let (a, b) = if k % 2 == 0 { (5.0, 85.0) } else { (85.0, 5.0) };
        pts.push(v(a, y, -2.0));
        pts.push(v(b, y, -2.0));
    }
    let raster = cut(3, flat(6.0), vec![chain(pts, vec![])]);
    let mut undo = heightfield::Undo::new(cells);
    hf.apply(&raster, Some(&mut undo)).unwrap();
    assert!(undo.log.len() > cells / 2, "{} of {cells}", undo.log.len());
    assert!(undo.log.len() <= 2 * cells, "{} of {cells}", undo.log.len());
    let mut seen = std::collections::BTreeSet::new();
    for &(k, bound, _) in &undo.log {
        assert!(seen.insert((k, bound)), "cell {k} ({bound}) logged twice");
    }
}
