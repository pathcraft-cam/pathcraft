//! The material carried across index positions (`carried`): what a position cut, read from
//! other angles, always holding at least the real material.

use super::carried::MIN_CELL;
use super::*;
use pathcraft_geom::Cancel;
use pathcraft_geom::Iso3;
use pathcraft_tool::Cutter;

const OP: &str = "/setups/0/operations/3";

fn flat(d: f64) -> Tool {
    Tool {
        number: 1,
        name: "t".into(),
        shank_d: d,
        cutter: Cutter::Flat { d },
        measured_d: None,
        flute_length: 30.0,
        stickout: 40.0,
        gauge_length: 70.0,
        flutes: 2,
        center_cutting: true,
        max_ramp_angle: None,
        holder: vec![],
    }
}

fn v(x: f64, y: f64, z: f64) -> Vec3 {
    Vec3::new(x, y, z)
}

fn chain(points: Vec<Vec3>) -> Chain {
    Chain {
        points,
        bends: Vec::new(),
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

fn cut(tool: Tool, chains: Vec<Chain>) -> Arc<Cut> {
    Arc::new(Cut {
        op_pointer: "/setups/0/operations/0".to_owned(),
        tool,
        toolpath: Toolpath {
            axis: UnitVec3::Z,
            chains,
            reorder: false,
            links: Vec::new(),
        },
    })
}

/// The joint: A about +X through the origin.
fn axis() -> JointAxis {
    JointAxis {
        point: Vec3::ZERO,
        dir: UnitVec3::X,
    }
}

/// The operation frame at `deg`: the workpiece frame turned about the joint's axis.
fn frame(deg: f64) -> Iso3 {
    Iso3::rotation_about(UnitVec3::X, Vec3::ZERO, deg.to_radians())
}

/// A square bar on the axis: x 0 to 40, 20 mm square (the same box at every quarter turn).
fn bar() -> Aabb3 {
    Aabb3 {
        min: v(0.0, -10.0, -10.0),
        max: v(40.0, 10.0, 10.0),
    }
}

/// The bar's box at `deg`: the bounding box of the turned bar.
fn bar_at(deg: f64) -> Aabb3 {
    let f = frame(deg);
    let b = bar();
    let corners = (0..8).map(|i| {
        f.point(v(
            if i & 1 == 0 { b.min.x } else { b.max.x },
            if i & 2 == 0 { b.min.y } else { b.max.y },
            if i & 4 == 0 { b.min.z } else { b.max.z },
        ))
    });
    Aabb3::from_points(corners).unwrap()
}

fn position(deg: f64, cuts: Vec<Arc<Cut>>) -> Arc<Position> {
    Arc::new(Position::new(frame(deg), bar_at(deg), None, cuts))
}

fn carried(reader: f64, positions: Vec<Arc<Position>>) -> Arc<Carried> {
    Arc::new(Carried::new(axis(), frame(reader), positions))
}

fn reader(deg: f64, positions: Vec<Arc<Position>>) -> InProcess {
    InProcess::new(OP, bar_at(deg), Vec::new()).with_carried(carried(deg, positions))
}

/// A slot along x from 10 to 30 at y = `y`, 4 mm wide, its floor at `z`.
fn slot(y: f64, z: f64) -> Arc<Cut> {
    cut(flat(4.0), vec![chain(vec![v(10.0, y, z), v(30.0, y, z)])])
}

fn area(regions: &[Region]) -> f64 {
    regions.iter().map(Region::area).sum()
}

fn holds(regions: &[Region], p: Vec2) -> bool {
    regions.iter().any(|r| r.contains(p))
}

/// The column of `slices` that holds the plane point `p`.
fn spans_at(slices: &Slices, p: Vec2) -> Vec<[f64; 2]> {
    for k in 0..slices.stations() {
        for j in 0..slices.columns() {
            let c = slices.centre(k, j).unwrap();
            if (c.x - p.x).abs() <= slices.cell() / 2.0 + 1e-9
                && (c.y - p.y).abs() <= slices.cell() / 2.0 + 1e-9
            {
                return slices.spans(k, j).to_vec();
            }
        }
    }
    panic!("no column at {p:?}");
}

#[test]
fn a_slot_from_the_other_side_is_gone_from_below() {
    // At 0° a slot from the top (z = 10) down to z = 2, at y = 3. From 180° the frame is
    // (x, −y, −z): the slot is at y = −3 and took everything below z = −2.
    let c = carried(180.0, vec![position(0.0, vec![slot(3.0, 2.0)])]);
    let slices = c.slices(OP, bar_at(180.0)).unwrap();
    assert!(!slices.is_untouched());
    assert!(
        (slices.cell() - MIN_CELL).abs() < 1e-12,
        "{}",
        slices.cell()
    );
    // In the slot the material starts at the slot's floor, exactly: the grids line up.
    let inside = spans_at(&slices, Vec2::new(20.1, -3.1));
    assert_eq!(inside.len(), 1, "{inside:?}");
    assert!((inside[0][0] + 2.0).abs() < 1e-6 && (inside[0][1] - 10.0).abs() < 1e-6);
    // Beside it nothing was taken.
    let beside = spans_at(&slices, Vec2::new(20.1, 3.1));
    assert!((beside[0][0] + 10.0).abs() < 1e-6 && (beside[0][1] - 10.0).abs() < 1e-6);
    // The top is still the stock's: a heightfield from this side is the bare stock's.
    let ip = reader(180.0, vec![position(0.0, vec![slot(3.0, 2.0)])]);
    let hf = ip.heightfield_bounded(UnitVec3::Z, 0.5, 0.02).unwrap();
    let top = bar_at(180.0).max.z;
    assert_eq!(hf.height_at(Vec2::new(20.0, -3.0)), Some(top));
    assert_eq!(hf.bound_in_disc(Vec2::new(20.0, -3.0), 1.0), Some(top));
    // The section above the slot's floor is whole, the one below it has the slot.
    assert!((area(&ip.regions_at(UnitVec3::Z, 0.0, 0.01).unwrap()) - 800.0).abs() < 1e-6);
}

#[test]
fn a_through_slot_opens_the_other_side() {
    // The slot cut through the bar: nothing is left in it at any height.
    let through = || vec![position(0.0, vec![slot(3.0, -10.0)])];
    let ip = reader(180.0, through());
    let hf = ip.heightfield_bounded(UnitVec3::Z, 0.5, 0.02).unwrap();
    let (floor, top) = (bar_at(180.0).min.z, bar_at(180.0).max.z);
    assert_eq!(hf.height_at(Vec2::new(20.0, -3.0)), Some(floor));
    assert_eq!(hf.bound_in_disc(Vec2::new(20.0, -3.0), 1.0), Some(floor));
    assert_eq!(hf.height_at(Vec2::new(20.0, 3.0)), Some(top));
    // The section has the slot at every height: the stadium of 20 by 4 mm and two half
    // discs, less at most the cells its edge passes through (the model keeps those).
    let slot_area = 20.0 * 4.0 + std::f64::consts::PI * 4.0;
    for z in [-9.0, 0.0, 9.0] {
        let regions = ip.regions_at(UnitVec3::Z, z, 0.01).unwrap();
        let cut = 800.0 - area(&regions);
        assert!(
            cut <= slot_area + 1e-6 && cut >= slot_area - 60.0 * 2.0 * MIN_CELL,
            "z = {z}: {cut} of {slot_area}"
        );
        assert!(!holds(&regions, Vec2::new(20.0, -3.0)));
        assert!(holds(&regions, Vec2::new(20.0, 3.0)));
        // A hair inside the slot's wall the material may stand; a hair outside it must.
        assert!(holds(&regions, Vec2::new(20.0, -0.99)));
        assert!(holds(&regions, Vec2::new(20.0, -5.01)));
    }
}

#[test]
fn a_face_cut_at_a_quarter_turn_narrows_the_stock() {
    // At 0° the top is faced down to z = 6 (passes 3 mm apart with a 4 mm cutter, past the
    // ends). At +90° the frame is (x, −z, y): everything at y < −6 is gone.
    let passes: Vec<Chain> = (-4..=4)
        .map(|i| {
            let y = f64::from(i) * 3.0;
            chain(vec![v(-3.0, y, 6.0), v(43.0, y, 6.0)])
        })
        .collect();
    let ip = reader(90.0, vec![position(0.0, vec![cut(flat(4.0), passes)])]);
    let hf = ip.heightfield_bounded(UnitVec3::Z, 0.5, 0.02).unwrap();
    assert_eq!(hf.height_at(Vec2::new(20.0, -8.0)), Some(-10.0));
    assert_eq!(hf.height_at(Vec2::new(20.0, -5.0)), Some(10.0));
    for z in [-9.0, 0.0, 9.0] {
        let a = area(&ip.regions_at(UnitVec3::Z, z, 0.01).unwrap());
        // 40 by 16 mm are left, and at most one column more.
        assert!(
            (640.0 - 1e-6..=640.0 + 40.0 * 2.0 * MIN_CELL).contains(&a),
            "z = {z}: {a}"
        );
    }
}

/// Whether the workpiece point `q` is still there after flat cutters of radius `r` ran along
/// the segments `cuts` (each in the frame at its angle, tip height its z).
fn stands(q: Vec3, cuts: &[(f64, Vec3, Vec3, f64)], margin: f64) -> bool {
    let b = bar();
    let inside = |p: Vec3| {
        p.x >= b.min.x
            && p.x <= b.max.x
            && p.y >= b.min.y
            && p.y <= b.max.y
            && p.z >= b.min.z
            && p.z <= b.max.z
    };
    if !inside(q) {
        return false;
    }
    cuts.iter().all(|&(deg, a, c, r)| {
        let p = frame(deg).point(q);
        let d = c.xy() - a.xy();
        let t = ((p.xy() - a.xy()).dot(d) / d.dot(d)).clamp(0.0, 1.0);
        let dist = (p.xy() - (a.xy() + d * t)).length();
        dist >= r - margin || p.z <= a.z + margin
    })
}

#[test]
fn the_model_never_holds_less_than_the_material_at_any_angle() {
    // Cuts at three angles, none a quarter turn from the reader's; a bar's box turned by an
    // odd angle is larger than the bar, which only adds material.
    let segs = [
        (0.0, v(5.0, -6.0, 3.0), v(35.0, 4.0, 3.0), 3.0),
        (0.0, v(8.0, 7.0, -2.0), v(30.0, 7.0, -2.0), 2.0),
        (50.0, v(12.0, 2.0, 1.0), v(28.0, -5.0, 1.0), 3.0),
        (200.0, v(2.0, 0.0, 5.0), v(38.0, 1.0, 5.0), 4.0),
    ];
    let positions = |skip: f64| -> Vec<Arc<Position>> {
        [0.0, 50.0, 200.0]
            .into_iter()
            .filter(|d| *d != skip)
            .map(|deg| {
                let cuts = segs
                    .iter()
                    .filter(|s| s.0 == deg)
                    .map(|&(_, a, c, r)| cut(flat(2.0 * r), vec![chain(vec![a, c])]))
                    .collect();
                position(deg, cuts)
            })
            .collect()
    };
    for at in [17.0, 90.0, 133.0, 200.0, 291.0] {
        let c = carried(at, positions(at));
        let slices = c.slices(OP, bar_at(at)).unwrap();
        // The cuts the model holds: all but the reader's own angle's.
        let seen: Vec<_> = segs.iter().copied().filter(|s| s.0 != at).collect();
        let back = frame(at).inverse();
        let (mut kept, mut gone, mut truly_gone) = (0usize, 0usize, 0usize);
        for k in (0..slices.stations()).step_by(3) {
            for j in 0..slices.columns() {
                let c = slices.centre(k, j).unwrap();
                let spans = slices.spans(k, j);
                for i in 0..80 {
                    let z = -14.0 + 28.0 * (f64::from(i) + 0.5) / 80.0;
                    let q = back.point(v(c.x, c.y, z));
                    let held = spans.iter().any(|s| s[0] <= z && z <= s[1]);
                    // Material, with a hair to spare from every cut's surface, is held.
                    if stands(q, &seen, 1e-6) {
                        assert!(held, "at {at}°: {q:?} stands and the model lost it");
                    }
                    let b = bar();
                    let in_bar = q.y.abs() <= b.max.y && q.z.abs() <= b.max.z;
                    if in_bar && !stands(q, &seen, 0.0) {
                        truly_gone += 1;
                        if !held {
                            gone += 1;
                        }
                    } else if in_bar {
                        kept += 1;
                    }
                }
            }
        }
        assert!(kept > 1000 && truly_gone > 1000, "{kept} {truly_gone}");
        // And it is close: most of what the cuts took is gone from the model too.
        assert!(
            gone as f64 >= 0.8 * truly_gone as f64,
            "at {at}°: only {gone} of {truly_gone} cut samples are gone"
        );
    }
}

#[test]
fn material_under_a_gap_counts_up_to_the_top_of_its_column() {
    // At 90° a slot through the side: from 0° a gap under a roof. The column holds two
    // intervals, the heightfield its top, and the sections only shrink upwards.
    // At +90° the frame is (x, −z, y): a slot at its y = 0 down to its z = −10 clears the
    // workpiece's z within ±2 over all y.
    let side = cut(
        flat(4.0),
        vec![chain(vec![v(10.0, 0.0, -10.0), v(30.0, 0.0, -10.0)])],
    );
    let c = carried(0.0, vec![position(90.0, vec![side.clone()])]);
    let slices = c.slices(OP, bar()).unwrap();
    let spans = spans_at(&slices, Vec2::new(20.1, 0.1));
    assert_eq!(spans.len(), 2, "{spans:?}");
    // The slot is 4 mm wide; the cell at each wall stays (a wall stands a cell proud).
    let wall = 2.0 - MIN_CELL - 1e-6;
    assert!(
        (-2.0..=-wall).contains(&spans[0][1]) && (wall..=2.0).contains(&spans[1][0]),
        "{spans:?}"
    );
    let ip = reader(0.0, vec![position(90.0, vec![side])]);
    let hf = ip.heightfield(UnitVec3::Z, 0.5, 0.02).unwrap();
    assert_eq!(hf.height_at(Vec2::new(20.0, 0.0)), Some(10.0));
    // In the gap's heights the section is still whole: the roof stands above it.
    for z in [-5.0, 0.0, 5.0] {
        let regions = ip.regions_at(UnitVec3::Z, z, 0.01).unwrap();
        assert!((area(&regions) - 800.0).abs() < 1e-6, "z = {z}");
    }
}

#[test]
fn two_positions_take_off_what_each_cut() {
    // A face at 0° down to z = 6 and a through slot at 90° read from 180°.
    let passes: Vec<Chain> = (-4..=4)
        .map(|i| {
            let y = f64::from(i) * 3.0;
            chain(vec![v(-3.0, y, 6.0), v(43.0, y, 6.0)])
        })
        .collect();
    let side = cut(
        flat(4.0),
        vec![chain(vec![v(10.0, 0.0, -10.0), v(30.0, 0.0, -10.0)])],
    );
    let ip = reader(
        180.0,
        vec![
            position(0.0, vec![cut(flat(4.0), passes)]),
            position(90.0, vec![side]),
        ],
    );
    let slices = ip.carried().unwrap().slices(OP, bar_at(180.0)).unwrap();
    // 180°: (x, −y, −z). The face took z < −6; the slot took |z| < 2 between x = 8 and 32.
    let spans = spans_at(&slices, Vec2::new(20.1, 5.1));
    assert_eq!(spans.len(), 2, "{spans:?}");
    assert!(
        (spans[0][0] + 6.0).abs() < 1e-6 && (-2.0..=-1.8 + 1e-6).contains(&spans[0][1]),
        "{spans:?}"
    );
    assert!(
        (1.8 - 1e-6..=2.0).contains(&spans[1][0]) && (spans[1][1] - 10.0).abs() < 1e-6,
        "{spans:?}"
    );
    let ends = spans_at(&slices, Vec2::new(2.1, 5.1));
    assert_eq!(ends.len(), 1);
    assert!((ends[0][0] + 6.0).abs() < 1e-6 && (ends[0][1] - 10.0).abs() < 1e-6);
}

#[test]
fn cuts_that_reach_nothing_leave_the_views_as_they_were() {
    // A move above the stock cuts nothing: the views are the bare stock's, bit for bit.
    let above = cut(
        flat(4.0),
        vec![chain(vec![v(10.0, 0.0, 12.0), v(30.0, 0.0, 12.0)])],
    );
    let ip = reader(90.0, vec![position(0.0, vec![above])]);
    let bare = InProcess::new(OP, bar_at(90.0), Vec::new());
    assert!(ip.is_cut() && !bare.is_cut());
    assert!(
        ip.carried()
            .unwrap()
            .slices(OP, bar_at(90.0))
            .unwrap()
            .is_untouched()
    );
    assert_eq!(
        ip.regions_at(UnitVec3::Z, 0.0, 0.01).unwrap(),
        bare.regions_at(UnitVec3::Z, 0.0, 0.01).unwrap()
    );
    let (a, b) = (
        ip.heightfield_bounded(UnitVec3::Z, 0.5, 0.02).unwrap(),
        bare.heightfield_bounded(UnitVec3::Z, 0.5, 0.02).unwrap(),
    );
    for j in 0..a.dims().1 {
        for i in 0..a.dims().0 {
            assert_eq!(a.top(i, j), b.top(i, j));
            assert_eq!(a.bound(i, j), b.bound(i, j));
        }
    }
}

#[test]
fn a_cutter_with_a_neck_is_left_out() {
    // A tool whose shank is narrower than its cutter does not clear what is above its
    // cutter: its cut is not carried (more material, never less).
    let mut necked = flat(4.0);
    necked.shank_d = 2.0;
    let c = carried(
        180.0,
        vec![position(
            0.0,
            vec![cut(
                necked,
                vec![chain(vec![v(10.0, 3.0, 2.0), v(30.0, 3.0, 2.0)])],
            )],
        )],
    );
    assert!(c.slices(OP, bar_at(180.0)).unwrap().is_untouched());
}

#[test]
fn the_same_cuts_give_the_same_slices() {
    let build = || {
        carried(
            133.0,
            vec![
                position(0.0, vec![slot(3.0, 2.0)]),
                position(50.0, vec![slot(-2.0, 4.0)]),
            ],
        )
        .slices(OP, bar_at(133.0))
        .unwrap()
    };
    assert_eq!(*build(), *build());
    // And a second reader of the same positions shares their bounds.
    let shared = vec![position(0.0, vec![slot(3.0, 2.0)])];
    let a = carried(180.0, shared.clone())
        .slices(OP, bar_at(180.0))
        .unwrap();
    let b = carried(180.0, shared).slices(OP, bar_at(180.0)).unwrap();
    assert_eq!(*a, *b);
}

#[test]
fn a_set_token_stops_the_build() {
    let c = Carried::new(
        axis(),
        frame(180.0),
        vec![position(0.0, vec![slot(3.0, 2.0)])],
    )
    .with_cancel(Cancel::after(0));
    let e = c.slices(OP, bar_at(180.0)).unwrap_err();
    assert_eq!(e.code, code::CANCELLED, "{e:?}");
    assert_eq!(e.pointer, OP);
    // Later in the build as well: between the slices.
    let c = Carried::new(
        axis(),
        frame(180.0),
        vec![position(0.0, vec![slot(3.0, 2.0)])],
    )
    .with_cancel(Cancel::after(20));
    assert_eq!(
        c.slices(OP, bar_at(180.0)).unwrap_err().code,
        code::CANCELLED
    );
}

#[test]
fn a_joint_along_the_tool_axis_is_refused() {
    let along = JointAxis {
        point: Vec3::ZERO,
        dir: UnitVec3::Z,
    };
    let c = Carried::new(
        along,
        Iso3::IDENTITY,
        vec![position(0.0, vec![slot(3.0, 2.0)])],
    );
    let e = c.slices(OP, bar()).unwrap_err();
    assert_eq!(e.code, code::UNSUPPORTED_AXIS_MODE, "{e:?}");
}

#[test]
fn a_bad_stock_box_is_an_error_not_a_panic() {
    let c = carried(180.0, vec![position(0.0, vec![slot(3.0, 2.0)])]);
    let mut bad = bar();
    bad.max.x = f64::NAN;
    assert_eq!(c.slices(OP, bad).unwrap_err().code, code::INVALID_VALUE);
    bad.max.x = bad.min.x;
    assert_eq!(c.slices(OP, bad).unwrap_err().code, code::INVALID_VALUE);
}

#[test]
fn large_stock_grows_the_cell_and_stays_bounded() {
    // A metre of 400 mm square stock, cut at five angles: the cells grow so that the work
    // stays bounded, and the model still takes the cuts off.
    let stock = |deg: f64| {
        let f = frame(deg);
        Aabb3::from_points((0..8).map(|i| {
            f.point(v(
                if i & 1 == 0 { 0.0 } else { 1000.0 },
                if i & 2 == 0 { -200.0 } else { 200.0 },
                if i & 4 == 0 { -200.0 } else { 200.0 },
            ))
        }))
        .unwrap()
    };
    let positions: Vec<Arc<Position>> = [0.0, 40.0, 80.0, 120.0, 160.0]
        .into_iter()
        .map(|deg| {
            let c = cut(
                flat(40.0),
                vec![chain(vec![v(100.0, 0.0, 50.0), v(900.0, 0.0, 50.0)])],
            );
            Arc::new(Position::new(frame(deg), stock(deg), None, vec![c]))
        })
        .collect();
    let c = Carried::new(axis(), frame(270.0), positions);
    let slices = c.slices(OP, stock(270.0)).unwrap();
    assert!(
        slices.cell() > 1.0 && slices.cell() < 10.0,
        "{}",
        slices.cell()
    );
    assert!(slices.stations() * slices.columns() <= MAX_CELLS);
    assert!(!slices.is_untouched());
}

#[test]
fn a_level_takes_only_the_material_between_it_and_the_level_above() {
    // From 180° the slot of the first test took everything below z = −2 at y = −3: under a
    // slab that the upper levels take, a lower level has nothing in the slot.
    let ip = reader(180.0, vec![position(0.0, vec![slot(3.0, 2.0)])]);
    let in_slot = Vec2::new(20.0, -3.0);
    let beside = Vec2::new(20.0, 3.0);
    // A section counts the slab above: whole at every height.
    assert!(holds(
        &ip.regions_at(UnitVec3::Z, -4.0, 0.01).unwrap(),
        in_slot
    ));
    // The first level takes whatever stands above it.
    let first = ip.regions_between(UnitVec3::Z, -4.0, None, 0.01).unwrap();
    assert!(holds(&first, in_slot) && holds(&first, beside));
    // A level below the slot's floor, the one above it below the floor too: nothing there.
    let low = ip
        .regions_between(UnitVec3::Z, -4.0, Some(-3.0), 0.01)
        .unwrap();
    assert!(!holds(&low, in_slot) && holds(&low, beside));
    assert!(area(&low) < 800.0 - 60.0 && area(&low) > 800.0 - 93.0);
    // The floor between the two levels: the level has the slot's last material to take.
    let at_floor = ip
        .regions_between(UnitVec3::Z, -2.5, Some(-1.0), 0.01)
        .unwrap();
    assert!(holds(&at_floor, in_slot));
    // The floor exactly at the upper level was that level's.
    let under = ip
        .regions_between(UnitVec3::Z, -4.0, Some(-2.0), 0.01)
        .unwrap();
    assert!(!holds(&under, in_slot));
    // An upper level that is not above the level is an error.
    let e = ip
        .regions_between(UnitVec3::Z, -4.0, Some(-4.0), 0.01)
        .unwrap_err();
    assert_eq!(e.code, code::INVALID_VALUE);
    // Without carried material it is the section.
    let bare = InProcess::new(OP, bar(), vec![slot(3.0, 2.0)]);
    assert_eq!(
        bare.regions_between(UnitVec3::Z, 5.0, Some(6.0), 0.01)
            .unwrap(),
        bare.regions_at(UnitVec3::Z, 5.0, 0.01).unwrap()
    );
}

#[test]
fn the_skin_is_two_cells_where_something_was_carried_off() {
    let cut_ip = reader(180.0, vec![position(0.0, vec![slot(3.0, 2.0)])]);
    assert!((cut_ip.carried_skin().unwrap() - 2.0 * MIN_CELL).abs() < 1e-12);
    let above = cut(
        flat(4.0),
        vec![chain(vec![v(10.0, 0.0, 12.0), v(30.0, 0.0, 12.0)])],
    );
    assert_eq!(
        reader(90.0, vec![position(0.0, vec![above])])
            .carried_skin()
            .unwrap(),
        0.0
    );
    assert_eq!(
        InProcess::new(OP, bar(), Vec::new())
            .carried_skin()
            .unwrap(),
        0.0
    );
}

#[test]
fn sections_at_an_odd_angle_hold_the_material_and_stay_regions() {
    // Through cuts at an odd angle give the sections stair-stepped holes, cells that touch by
    // their corners among them; every section is still a set of regions that holds the
    // material which stands at or above its height.
    let segs = [
        (0.0, v(5.0, -6.0, -10.0), v(35.0, 4.0, -10.0), 2.0),
        (0.0, v(8.0, 7.0, 0.0), v(30.0, 7.0, 0.0), 2.0),
        (50.0, v(12.0, 2.0, -20.0), v(28.0, -5.0, -20.0), 1.5),
    ];
    let positions: Vec<Arc<Position>> = [0.0, 50.0]
        .into_iter()
        .map(|deg| {
            let cuts = segs
                .iter()
                .filter(|s| s.0 == deg)
                .map(|&(_, a, c, r)| cut(flat(2.0 * r), vec![chain(vec![a, c])]))
                .collect();
            position(deg, cuts)
        })
        .collect();
    for at in [17.0, 133.0] {
        let ip = reader(at, positions.clone());
        let back = frame(at).inverse();
        let stock = bar_at(at);
        let mut holes = 0usize;
        for z in [-6.0, -1.0, 3.0, 8.0] {
            let regions = ip.regions_at(UnitVec3::Z, z, 0.01).unwrap();
            for i in 0..80 {
                for j in 0..60 {
                    let p = Vec2::new(
                        stock.min.x + (stock.max.x - stock.min.x) * (f64::from(i) + 0.5) / 80.0,
                        stock.min.y + (stock.max.y - stock.min.y) * (f64::from(j) + 0.5) / 60.0,
                    );
                    // Material at or above z on the line up from p.
                    let stands_above = (0..60).any(|k| {
                        let h = z + (stock.max.z - z) * f64::from(k) / 59.0;
                        stands(back.point(v(p.x, p.y, h)), &segs, 1e-6)
                    });
                    let held = holds(&regions, p);
                    if stands_above {
                        assert!(held, "at {at}°, z = {z}: {p:?} stands and is not held");
                    }
                    if !held {
                        holes += 1;
                    }
                }
            }
        }
        assert!(holes > 100, "at {at}°: only {holes} samples fell in a hole");
    }
}

/// A small deterministic generator (xorshift64*): the same numbers on every run and platform.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    /// A number in [lo, hi).
    fn range(&mut self, lo: f64, hi: f64) -> f64 {
        lo + (hi - lo) * ((self.next() >> 11) as f64 / (1u64 << 53) as f64)
    }

    fn pick<T: Copy>(&mut self, of: &[T]) -> T {
        of[(self.next() % of.len() as u64) as usize]
    }
}

/// One random cut: its index angle, its cutter (a ball or a flat end mill of radius `r`) and
/// its tool positions, sampled every `STEP` along its polyline.
struct RandomCut {
    deg: f64,
    ball: bool,
    r: f64,
    points: Vec<Vec3>,
    samples: Vec<Vec3>,
}

/// How far apart a random cut's tool positions are sampled, and how far a point must stay
/// clear of every sampled position to count as standing (more than the sampling can miss).
const STEP: f64 = 0.1;
const CLEAR: f64 = 0.15;

impl RandomCut {
    fn new(rng: &mut Rng) -> Self {
        let n = 2 + (rng.next() % 3) as usize;
        let points: Vec<Vec3> = (0..n)
            .map(|_| {
                v(
                    rng.range(-2.0, 42.0),
                    rng.range(-12.0, 12.0),
                    rng.range(-9.0, 11.0),
                )
            })
            .collect();
        let mut samples = Vec::new();
        for w in points.windows(2) {
            let k = ((w[1] - w[0]).length() / STEP).ceil().max(1.0) as usize;
            samples.extend((0..=k).map(|i| w[0] + (w[1] - w[0]) * (i as f64 / k as f64)));
        }
        RandomCut {
            deg: rng.pick(&[0.0, 50.0, 90.0, 200.0]),
            ball: rng.next().is_multiple_of(2),
            r: rng.pick(&[1.0, 1.5, 2.0, 3.0]),
            points,
            samples,
        }
    }

    fn cut(&self) -> Arc<Cut> {
        let mut t = flat(2.0 * self.r);
        if self.ball {
            t.cutter = Cutter::Ball { d: 2.0 * self.r };
        }
        cut(t, vec![chain(self.points.clone())])
    }

    /// Whether the workpiece point `q` is clear of the cutter, grown by [`CLEAR`], at every
    /// sampled position.
    fn clear_of(&self, q: Vec3) -> bool {
        let p = frame(self.deg).point(q);
        let grown = self.r + CLEAR;
        self.samples.iter().all(|t| {
            let d = (p.xy() - t.xy()).length();
            if d >= grown {
                return true;
            }
            // The grown cutter's lower envelope above its tip.
            let under = if self.ball {
                grown - (grown * grown - d * d).sqrt()
            } else {
                0.0
            };
            p.z <= t.z - CLEAR + under
        })
    }
}

/// The reviewer's invariant on random cuts: sloped moves, ball and flat cutters of several
/// radii, at several index angles, read at angles that line up with some of them and at odd
/// ones. Every random point that clearly stands is in the reader's slices and does not stand
/// above the reader's heightfield.
#[test]
fn random_sloped_and_ball_cuts_never_lose_standing_material() {
    let mut rng = Rng(0x00C0_FFEE_D174_0736);
    let (mut standing, mut cut_away) = (0usize, 0usize);
    for trial in 0..12 {
        let n = 2 + (rng.next() % 4) as usize;
        let cuts: Vec<RandomCut> = (0..n).map(|_| RandomCut::new(&mut rng)).collect();
        let positions: Vec<Arc<Position>> = [0.0, 50.0, 90.0, 200.0]
            .into_iter()
            .filter(|deg| cuts.iter().any(|c| c.deg == *deg))
            .map(|deg| {
                position(
                    deg,
                    cuts.iter()
                        .filter(|c| c.deg == deg)
                        .map(RandomCut::cut)
                        .collect(),
                )
            })
            .collect();
        for at in [17.0, 133.0, 180.0, 270.0] {
            let stock = bar_at(at);
            let ip = reader(at, positions.clone());
            let slices = ip.carried().unwrap().slices(OP, stock).unwrap();
            let hf = ip.heightfield_bounded(UnitVec3::Z, 0.5, 0.02).unwrap();
            let back = frame(at).inverse();
            let b = bar();
            for _ in 0..600 {
                let p = v(
                    rng.range(stock.min.x, stock.max.x),
                    rng.range(stock.min.y, stock.max.y),
                    rng.range(stock.min.z, stock.max.z),
                );
                let q = back.point(p);
                let inside = q.x >= b.min.x
                    && q.x <= b.max.x
                    && q.y.abs() <= b.max.y
                    && q.z.abs() <= b.max.z;
                if !inside {
                    continue;
                }
                if !cuts.iter().all(|c| c.clear_of(q)) {
                    cut_away += 1;
                    continue;
                }
                standing += 1;
                let spans = slices.spans_at(p.xy());
                assert!(
                    spans.iter().any(|s| s[0] <= p.z && p.z <= s[1]),
                    "trial {trial}, at {at}°: {p:?} stands and is not in {spans:?}"
                );
                let bound = hf.bound_in_disc(p.xy(), 0.0).unwrap();
                assert!(
                    bound >= p.z,
                    "trial {trial}, at {at}°: {p:?} stands above the heightfield's {bound}"
                );
            }
        }
    }
    // The cuts took a real share of the samples, and most samples stand.
    assert!(
        standing > 10_000 && cut_away > 1_000,
        "{standing} {cut_away}"
    );
}
