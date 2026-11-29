//! The tool above its flutes: the shank and the holder keep off the part, the flutes' leftover
//! is reported, and a part shallower than the flutes plans exactly as without them.

use super::*;
use crate::dropcutter::body::HeightGrid;
use crate::dropcutter::body::Kind;
use crate::dropcutter::body::MAX_HOLDER_SECTIONS;
use crate::dropcutter::body::coarsened;
use crate::dropcutter::body::pieces;
use crate::dropcutter::surface::BODY_CLEARANCE;
use crate::dropcutter::surface::Surface;
use pathcraft_tool::HolderSection;

/// Every point of the plan's moves, `k` per move.
fn samples(plan: &Plan, k: usize) -> Vec<Vec3> {
    let mut out = Vec::new();
    for c in &plan.toolpath.chains {
        for w in c.points.windows(2) {
            for i in 0..=k {
                out.push(w[0] + (w[1] - w[0]) * (i as f64 / k as f64));
            }
        }
    }
    out
}

fn diagnostic<'a>(plan: &'a Plan, code: &str) -> Option<&'a Diagnostic> {
    plan.diagnostics.iter().find(|d| d.code == code)
}

/// The block section of a slot `|x| < 4` from z = 20 down to z = 5, swept along Y over
/// `[-10, 10]` (the part's top surface only).
fn slot() -> Mesh {
    let mut b = Builder::default();
    b.sweep(
        &[
            (-20.0, 20.0),
            (-4.0, 20.0),
            (-4.0, 5.0),
            (4.0, 5.0),
            (4.0, 20.0),
            (20.0, 20.0),
        ],
        -10.0,
        10.0,
    );
    b.mesh()
}

#[test]
fn a_shank_wider_than_a_slot_holds_the_ball_above_its_walls() {
    // A 4 mm ball on a 10 mm shank 6 mm above its tip, across an 8 mm slot 15 mm deep: the
    // ball alone would reach the floor (z = 5) with the shank 9 mm into the walls. Every move
    // stays on or above the surface of the whole tool (the ball's and the shank's, less the
    // flute length, raised by the body's clearance) within the chord tolerance, so the shank
    // never touches the part; the tip never goes below the walls' top less the flute length
    // where the shank overlaps them, and the lift is reported where it starts. The stock's top
    // is the part's: the bare stock asks for no more.
    let part = slot();
    let stock = Aabb3 {
        min: v3(-20.0, -10.0, 0.0),
        max: v3(20.0, 10.0, 20.0),
    };
    let ball = Cutter::Ball { d: 4.0 };
    let mut c = ctx(stock, ball);
    c.tool.flute_length = 6.0;
    c.tool.shank_d = 10.0;
    let mut r = raster(1.5);
    r.boundary = rect(v2(-18.0, -8.0), v2(18.0, 8.0));
    let plan = plan(&r, &c, &part).unwrap();
    let cutter = cl(&part, ball, stock.min.z);
    let shank = cl(&part, Cutter::Flat { d: 10.0 }, f64::NEG_INFINITY);
    let whole = |p: Vec2| match (cutter(p), shank(p)) {
        (Some(a), Some(b)) => Some(a.max(b - 6.0 + BODY_CLEARANCE)),
        (a, _) => a,
    };
    let (dip, moves) = worst_dip(&plan, &whole, 16);
    assert!(dip <= CHORD_TOL, "{dip} over {moves} moves");
    for p in samples(&plan, 16) {
        if p.x.abs() < 9.0 - 1e-6 {
            assert!(p.z >= 14.0 + BODY_CLEARANCE - CHORD_TOL, "{p}");
        }
    }
    let d = diagnostic(&plan, SHANK_LIFT).expect("the lift is reported");
    assert_eq!(d.severity, Severity::Warning);
    assert_eq!(d.pointer, "/setups/0/operations/0/tool");
    assert!(d.message.contains("up to 9.01 mm"), "{}", d.message);
    assert!(diagnostic(&plan, HOLDER_LIFT).is_none());
}

/// The radius of the holder of `holder_tool` at height `h` above the tip (0 up to its face: a
/// part point on the face touches it without entering).
fn holder_radius(h: f64) -> f64 {
    if h <= 20.0 {
        0.0
    } else if h <= 30.0 {
        10.0 + (h - 20.0)
    } else {
        20.0
    }
}

/// A 6 mm ball 20 mm out of a holder that widens from 20 mm to 40 mm over its first 10 mm.
fn holder_tool(c: &mut Context) {
    c.tool.flute_length = 10.0;
    c.tool.stickout = 20.0;
    c.tool.holder = vec![
        HolderSection {
            z0: 20.0,
            z1: 30.0,
            d0: 20.0,
            d1: 40.0,
        },
        HolderSection {
            z0: 30.0,
            z1: 60.0,
            d0: 40.0,
            d1: 40.0,
        },
    ];
}

#[test]
fn a_short_stickout_holds_the_ball_where_the_holder_would_reach_a_boss() {
    // A boss 30 mm high on a floor: within the holder's reach of it the tip stays high enough
    // that no point of the holder (its cone, then its cylinder) reaches the boss's top, the
    // lift is reported, and away from it the ball rides on the floor. The stock's top lies
    // below the holder's reach from the floor (a bare stock up to the boss's top would hold the
    // holder above it everywhere): only the part counts here.
    let mut b = Builder::default();
    b.field((-30.0, 30.0), (-30.0, 30.0), 6, &|_, _| 0.0);
    b.cuboid(v3(10.0, -5.0, -1.0), v3(20.0, 5.0, 30.0));
    let part = b.mesh();
    let stock = Aabb3 {
        min: v3(-30.0, -30.0, 0.0),
        max: v3(30.0, 30.0, 9.0),
    };
    let mut c = ctx(stock, BALL);
    holder_tool(&mut c);
    let mut r = raster(3.0);
    r.boundary = rect(v2(-28.0, -28.0), v2(28.0, 28.0));
    let plan = plan(&r, &c, &part).unwrap();
    let to_boss = |p: Vec2| {
        let dx = (10.0 - p.x).max(p.x - 20.0).max(0.0);
        let dy = (p.y.abs() - 5.0).max(0.0);
        (dx * dx + dy * dy).sqrt()
    };
    let mut floor = 0;
    for p in samples(&plan, 8) {
        // Within the chord tolerance along the axis, as the cutter.
        let reach = holder_radius(30.0 - p.z - CHORD_TOL);
        assert!(to_boss(p.xy()) >= reach, "{p}: the holder reaches {reach}");
        if p.z < 1e-9 && to_boss(p.xy()) > 21.0 {
            floor += 1;
        }
    }
    assert!(floor > 0);
    let d = diagnostic(&plan, HOLDER_LIFT).expect("the lift is reported");
    assert_eq!(d.severity, Severity::Warning);
    // The deepest lift: the tip at 10 (and the clearance) instead of the floor.
    assert!(d.message.contains("up to 10.01 mm"), "{}", d.message);
}

#[test]
fn a_part_shallower_than_the_flutes_plans_as_without_shank_and_holder() {
    // A dome 10 mm high under a ball with 15 mm flutes, a 20 mm shank and a wide holder, the
    // floor 10 mm below the dome's base so that the pieces are not left out up front: the
    // height grid skips them everywhere, and the plan is the one without them.
    let part = cap(10.0, 12.0, 0.0, 48);
    let stock = Aabb3 {
        min: v3(-12.0, -12.0, -10.0),
        max: v3(12.0, 12.0, 11.0),
    };
    let r = raster(1.5);
    let plain = ctx(stock, BALL);
    let mut wide = ctx(stock, BALL);
    wide.tool.flute_length = 15.0;
    wide.tool.shank_d = 20.0;
    wide.tool.stickout = 25.0;
    wide.tool.holder = vec![HolderSection {
        z0: 25.0,
        z1: 40.0,
        d0: 30.0,
        d1: 60.0,
    }];
    let a = plan(&r, &plain, &part).unwrap();
    let b = plan(&r, &wide, &part).unwrap();
    assert_eq!(a, b);
}

#[test]
fn the_staircase_holds_the_holder_frustum() {
    // Every point of a widening frustum lies above a piece at least as wide (the pieces'
    // envelope is never above the holder's), and a narrowing one is its bottom face.
    let mut t = tool(BALL);
    t.holder = vec![
        HolderSection {
            z0: 50.0,
            z1: 62.0,
            d0: 20.0,
            d1: 43.0,
        },
        HolderSection {
            z0: 62.0,
            z1: 70.0,
            d0: 43.0,
            d1: 30.0,
        },
    ];
    let ps = pieces(&t).unwrap();
    assert_eq!(ps[0].kind, Kind::Shank);
    assert_eq!(ps[0].offset, t.flute_length);
    assert_eq!(ps[0].cutter, Cutter::Flat { d: t.shank_d });
    for k in 0..=1000 {
        let h = 50.0 + 12.0 * k as f64 / 1000.0;
        let r = 10.0 + 11.5 * (h - 50.0) / 12.0;
        assert!(
            ps.iter().any(|p| p.kind == Kind::Holder
                && p.offset <= h
                && p.cutter.diameter() / 2.0 >= r - 1e-12),
            "{h}"
        );
    }
    let last = ps.last().unwrap();
    assert_eq!((last.offset, last.cutter), (62.0, Cutter::Flat { d: 43.0 }));
    // The staircase steps at most 1 mm in radius (12 slabs for 11.5 mm).
    assert_eq!(ps.len(), 1 + 12 + 1);
    t.holder = vec![
        HolderSection {
            z0: 50.0,
            z1: 51.0,
            d0: 20.0,
            d1: 20.0
        };
        MAX_HOLDER_SECTIONS + 1
    ];
    assert!(pieces(&t).is_err());
}

#[test]
fn too_many_holder_sections_are_an_error() {
    let part = cuboid(v3(0.0, 0.0, 0.0), v3(40.0, 30.0, 10.0));
    let stock = Aabb3 {
        min: v3(0.0, 0.0, 0.0),
        max: v3(40.0, 30.0, 12.0),
    };
    let mut c = ctx(stock, BALL);
    c.tool.holder = (0..=MAX_HOLDER_SECTIONS)
        .map(|i| HolderSection {
            z0: 50.0 + i as f64,
            z1: 51.0 + i as f64,
            d0: 20.0,
            d1: 20.0,
        })
        .collect();
    let e = plan(&raster(2.0), &c, &part).unwrap_err();
    assert_eq!(e.code, code::TOO_LARGE);
    assert_eq!(e.pointer, "/setups/0/operations/0/tool/holder");
}

#[test]
fn the_height_grid_bounds_the_part_within_any_radius() {
    // Against the highest vertex within the radius, at points on and off the part, for radii
    // from a fraction of a cell to wider than the part.
    let part = rough_floor();
    let grid = HeightGrid::new(&part);
    assert_eq!(grid.max, 12.0);
    let mut seed = 7u64;
    let mut rnd = |lo: f64, hi: f64| {
        seed = seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        lo + (hi - lo) * ((seed >> 11) as f64 / (1u64 << 53) as f64)
    };
    for _ in 0..2000 {
        let p = v2(rnd(-25.0, 25.0), rnd(-25.0, 25.0));
        let r = rnd(0.01, 30.0);
        let highest = part
            .vertices()
            .iter()
            .filter(|v| (v.xy() - p).length() <= r)
            .map(|v| v.z)
            .fold(f64::NEG_INFINITY, f64::max);
        match grid.max_within(p, r) {
            Some(top) => assert!(top >= highest, "{p} {r}: {top} < {highest}"),
            None => assert_eq!(highest, f64::NEG_INFINITY, "{p} {r}"),
        }
    }
    // The disc query is closer and still a bound.
    for _ in 0..2000 {
        let p = v2(rnd(-25.0, 25.0), rnd(-25.0, 25.0));
        let r = rnd(0.01, 30.0);
        let highest = part
            .vertices()
            .iter()
            .filter(|v| (v.xy() - p).length() <= r)
            .map(|v| v.z)
            .fold(f64::NEG_INFINITY, f64::max);
        if let (Some(disc), Some(square)) = (grid.max_in_disc(p, r), grid.max_within(p, r)) {
            assert!(
                disc >= highest && disc <= square,
                "{p} {r}: {disc} {square} {highest}"
            );
        }
    }
    // Far off the part: nothing.
    assert_eq!(grid.max_within(v2(100.0, 0.0), 1.0), None);
    assert_eq!(grid.max_in_disc(v2(100.0, 0.0), 1.0), None);
}

#[test]
fn the_shank_clears_the_bare_stock_above_the_part() {
    // The slot under a stock 2 mm above the part, with no earlier operation: the bare stock
    // stands over the whole slot, so wherever the shank overlaps the stock's plan the tip stays
    // the flute length (and the clearance) below the stock's top, also over the walls' top.
    let part = slot();
    let stock = Aabb3 {
        min: v3(-20.0, -10.0, 0.0),
        max: v3(20.0, 10.0, 22.0),
    };
    let ball = Cutter::Ball { d: 4.0 };
    let mut c = ctx(stock, ball);
    c.tool.flute_length = 6.0;
    c.tool.shank_d = 10.0;
    let mut r = raster(1.5);
    r.boundary = rect(v2(-18.0, -8.0), v2(18.0, 8.0));
    let plan = plan(&r, &c, &part).unwrap();
    for p in samples(&plan, 16) {
        assert!(p.z >= 22.0 - 6.0 + BODY_CLEARANCE - CHORD_TOL, "{p}");
    }
    assert!(diagnostic(&plan, SHANK_LIFT).is_some());
}

#[test]
fn the_upper_bound_keeps_the_body_where_the_widened_cutter_has_no_part() {
    // A fin 30 mm high 5 mm beside the point: the 2 mm ball widened by 0.5 mm reaches nothing,
    // the 20 mm shank 6 mm above the tip does. The bound over the disc is the shank's, not
    // "no contact" (a move between two samples with contact is then still held by it).
    let mut b = Builder::default();
    b.cuboid(v3(5.0, -1.0, 0.0), v3(6.0, 1.0, 30.0));
    let part = b.mesh();
    let bvh = Bvh::new(&part).unwrap();
    let grid = HeightGrid::new(&part);
    let mut t = tool(Cutter::Ball { d: 2.0 });
    t.flute_length = 6.0;
    t.shank_d = 20.0;
    let ps = pieces(&t).unwrap();
    let mut surf = Surface::new(&bvh, t.cutter, 0.0, 0.0, 0.0, 1000)
        .unwrap()
        .with_body(&ps, 0.0, &grid, None)
        .unwrap();
    let bound = surf.upper(v2(0.0, 0.0), 0.5).unwrap();
    assert_eq!(bound, Some(30.0 + BODY_CLEARANCE - 6.0));
    // The point itself: the cutter has no part beneath it, so no contact.
    assert_eq!(surf.at(v2(0.0, 0.0)).unwrap(), None);
}

#[test]
fn a_gap_narrower_than_the_spacing_keeps_the_holder_off_a_tall_block() {
    // Low blocks (top 2) on either side of a gap |x| < 3.05, a tall block (top 30) from x = 10:
    // a 6 mm flat end mill loses the part only for |x| < 0.05, narrower than the sample
    // spacing, so the refinement meets the gap only at a mid-point without contact. The holder
    // (20 mm from 5 mm above the tip) reaches the tall block from x = 0 on, and the points
    // there rise to its height: no point of any move lets it into the block.
    let mut b = Builder::default();
    b.cuboid(v3(-20.0, -10.0, 0.0), v3(-3.05, 10.0, 2.0));
    b.cuboid(v3(3.05, -10.0, 0.0), v3(9.0, 10.0, 2.0));
    b.cuboid(v3(10.0, -10.0, 0.0), v3(20.0, 10.0, 30.0));
    let part = b.mesh();
    let bvh = Bvh::new(&part).unwrap();
    let grid = HeightGrid::new(&part);
    let mut t = tool(FLAT);
    t.flute_length = 5.0;
    t.stickout = 5.0;
    t.holder = vec![HolderSection {
        z0: 5.0,
        z1: 40.0,
        d0: 20.0,
        d1: 20.0,
    }];
    let ps = pieces(&t).unwrap();
    let mut surf = Surface::new(&bvh, FLAT, 0.0, 0.0, 0.0, 1_000_000)
        .unwrap()
        .with_body(&ps, 0.0, &grid, None)
        .unwrap();
    let traced = surf.trace(v2(-8.0, 0.0), v2(6.0, 0.0), 0.2191).unwrap();
    assert!(!traced.runs.is_empty());
    let mut near = 0;
    for run in &traced.runs {
        for w in run.windows(2) {
            for i in 0..=64 {
                let p = w[0] + (w[1] - w[0]) * (i as f64 / 64.0);
                // Within the holder's radius of the tall block, the holder's face must stay
                // above its top.
                if 10.0 - p.x < 10.0 - 1e-9 {
                    near += 1;
                    assert!(
                        p.z + 5.0 >= 30.0 + BODY_CLEARANCE - CHORD_TOL,
                        "{p} on {} -> {}",
                        w[0],
                        w[1]
                    );
                }
            }
        }
    }
    assert!(near > 0);
}

#[test]
fn a_material_too_large_to_build_is_built_on_coarser_cells_or_taken_as_the_stock() {
    // A builder that is `too_large` below 0.4 mm: the third try (0.1, 0.2, 0.4) succeeds.
    let too_large = |c: f64| StrategyError::new(code::TOO_LARGE, "", format!("{c}"));
    let mut tried = Vec::new();
    let got = coarsened(0.1, |c| {
        tried.push(c);
        if c < 0.4 { Err(too_large(c)) } else { Ok(c) }
    })
    .unwrap();
    assert_eq!(got, Some(0.4));
    assert_eq!(tried, vec![0.1, 0.2, 0.4]);
    // Always too large: no material after four tries (the caller takes the bare stock box).
    let mut n = 0;
    let none: Option<f64> = coarsened(0.1, |c| {
        n += 1;
        Err(too_large(c))
    })
    .unwrap();
    assert_eq!((none, n), (None, 4));
    // Any other error is the caller's.
    let e = coarsened(0.1, |_| -> Result<f64, _> {
        Err(StrategyError::new(code::INVALID_VALUE, "/x", "bad"))
    })
    .unwrap_err();
    assert_eq!(e.code, code::INVALID_VALUE);
}
