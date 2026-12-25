//! The loops reach the inside corners of the free space (`tighten`).

use super::net::Cutters;
use super::refine;
use super::refine::Probe;
use super::tests::*;
use super::tighten::Around;
use super::tighten::TIGHT;
use super::*;
use pathcraft_geom::UnitVec3;
use pathcraft_geom::m;
use pathcraft_job::Heights;
use pathcraft_mesh::DropCutter;

/// The corners of the regular polygon of `n` sides with the inradius `rho` about `centre`,
/// turned by `deg`, counter-clockwise.
fn polygon(n: usize, rho: f64, centre: Vec2, deg: f64) -> Vec<Vec2> {
    let big = rho / m::cos(m::PI / n as f64);
    (0..n)
        .map(|k| {
            let a = deg.to_radians() + 2.0 * m::PI * k as f64 / n as f64;
            centre + Vec2::new(m::cos(a), m::sin(a)) * big
        })
        .collect()
}

/// A plate `[-20, 20]² × [0, 2]` under a block up to z = 10 with a pocket over the convex
/// polygon `poly` (counter-clockwise, around `centre`) down to the plate: one wall per side,
/// out to `grow` times the polygon.
fn pocket(poly: &[Vec2], centre: Vec2, grow: f64) -> Mesh {
    let mut b = Builder::default();
    cuboid(&mut b, v3(-20.0, -20.0, 0.0), v3(20.0, 20.0, 2.0));
    let out = |p: Vec2| centre + (p - centre) * grow;
    for (k, &p) in poly.iter().enumerate() {
        let q = poly[(k + 1) % poly.len()];
        prism(&mut b, &[p, out(p), out(q), q], 2.0, 10.0);
    }
    b.mesh()
}

/// The distance from `p` to the closed polyline `ring`.
fn dist_to(ring: &[Vec2], p: Vec2) -> f64 {
    (0..ring.len())
        .map(|k| {
            let (a, b) = (ring[k], ring[(k + 1) % ring.len()]);
            let d = b - a;
            let t = ((p - a).dot(d) / d.dot(d).max(1e-300)).clamp(0.0, 1.0);
            (a + d * t - p).length()
        })
        .fold(f64::INFINITY, f64::min)
}

/// The loops of `plan` at height `z` that lie within `within` of `centre`.
fn loops_at(plan: &Plan, z: f64, centre: Vec2, within: f64) -> Vec<Vec<Vec2>> {
    let levels = rings_by_level(plan);
    let (_, rings) = levels.iter().find(|l| (l.0 - z).abs() < 1e-9).unwrap();
    rings
        .iter()
        .filter(|r| r.iter().all(|&p| (p - centre).length() < within))
        .cloned()
        .collect()
}

/// How far the loop passes the corners of the tool centres' polygon at most, for a pocket over
/// the regular polygon of `n` sides and inradius `rho` and a tool of radius `r`; and the loop's
/// area short of that polygon's.
fn corner_miss(plan: &Plan, n: usize, rho: f64, centre: Vec2, deg: f64, r: f64) -> (f64, f64) {
    let centres = polygon(n, rho - r, centre, deg);
    let mut worst: (f64, f64) = (0.0, 0.0);
    for z in [6.0, 2.0 + Z_MARGIN] {
        let loops = loops_at(plan, z, centre, rho / m::cos(m::PI / n as f64));
        assert_eq!(loops.len(), 1, "n = {n} rho = {rho} deg = {deg} z = {z}");
        let miss = centres
            .iter()
            .map(|&c| dist_to(&loops[0], c))
            .fold(0.0, f64::max);
        let short = area(&centres).abs() - area(&loops[0]).abs();
        assert!(
            short > 0.0,
            "the loop lies inside the tool centres' polygon"
        );
        worst = (worst.0.max(miss), worst.1.max(short));
    }
    worst
}

/// What a loop may miss a corner of the interior angle of a regular polygon of `n` sides by:
/// the margins (the vertex cutter is 2·WALL_MARGIN wider than the tool) and `tighten`'s bound.
fn bound(n: usize) -> f64 {
    let theta = m::PI - 2.0 * m::PI / n as f64;
    let tight = if n > 4 { 1.0 } else { 1.0 / m::sin(theta) };
    2.0 * WALL_MARGIN / m::sin(theta / 2.0) + 2.0 * TIGHT * tight + 1e-4
}

/// The warnings of `plan` about a loop that stays inside the space the tool could reach.
fn slack(plan: &Plan) -> Vec<&Diagnostic> {
    warnings(plan)
        .into_iter()
        .filter(|d| d.message.contains("inside the space the tool could reach"))
        .collect()
}

fn heights() -> Heights {
    slot_heights()
}

#[test]
fn the_loop_of_a_square_pocket_reaches_its_corners() {
    // Measured before `tighten`, in the pocket of 20.3 mm: the loop passed the corners of the
    // tool centres' square at 0.460 mm with the 6 mm flat end mill (net spacing 0.75 mm, the
    // loop's area 204.06 of 204.49 mm²) and at 0.194 mm with the 3 mm one (0.375 mm), and
    // nothing said so. With it: at 0.0028 mm, the vertex cutter's margin at a right angle.
    for (d, was) in [(6.0, 0.46), (3.0, 0.19)] {
        let side = 20.3;
        let part = square_pocket(side);
        let cutter = Cutter::Flat { d };
        let c = ctx(stock(20.0, 10.0), cutter, heights());
        let plan = super::plan(&Waterline::default(), &c, &part).unwrap();
        let (miss, short) = corner_miss(&plan, 4, side / 2.0, Vec2::ZERO, 45.0, d / 2.0);
        assert!(
            miss < bound(4) && bound(4) < 0.013 && miss < was / 20.0,
            "{d}: {miss}"
        );
        // The area of the tool centres' square less the margins' strip and the corners.
        let strip = 4.0 * (side - d) * 2.0 * WALL_MARGIN;
        assert!(short < strip + 0.005, "{d}: {short}");
        assert!(slack(&plan).is_empty(), "{:?}", plan.diagnostics);
        assert_safe_and_tight(&part, &cutter, &plan, 0.0);
    }
}

#[test]
fn corners_of_60_90_and_120_degrees_are_reached_by_every_cutter() {
    // Pockets over a triangle, a square, a hexagon and a polygon of 64 sides (a round pocket
    // of 10 mm, the tool centres on a circle of 2 mm), off the net's lines. Measured before
    // `tighten`: corners missed by 0.489, 0.319, 0.220 and 0.050 mm; with it by 0.0040, 0.0030,
    // 0.0023 and 0.0076 mm.
    for (n, rho) in [(3, 5.5), (4, 7.0), (6, 9.0), (64, 5.0)] {
        for cutter in [
            Cutter::Flat { d: 6.0 },
            Cutter::Ball { d: 6.0 },
            Cutter::Bull { d: 6.0, r: 1.0 },
        ] {
            let centre = Vec2::new(0.4, -0.3);
            let deg = 17.0;
            let part = pocket(&polygon(n, rho, centre, deg), centre, 1.6);
            let c = ctx(stock(20.0, 10.0), cutter, heights());
            let plan = super::plan(&Waterline::default(), &c, &part).unwrap();
            let (miss, _) = corner_miss(&plan, n, rho, centre, deg, 3.0);
            assert!(miss < bound(n), "n = {n} {cutter:?}: {miss}");
            assert!(slack(&plan).is_empty(), "{:?}", plan.diagnostics);
            assert_safe_and_tight(&part, &cutter, &plan, 0.0);
        }
    }
}

#[test]
fn pockets_of_any_size_and_orientation_get_their_corners() {
    // A deterministic sweep (a linear congruential generator, D. E. Knuth's MMIX constants).
    let mut state = 0x9E37_79B9_7F4A_7C15u64;
    let mut unit = || {
        state = state
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (state >> 11) as f64 / (1u64 << 53) as f64
    };
    let mut plans = 0;
    for k in 0..36 {
        let n = [3, 4, 6][k % 3];
        let (d, cutter) = match (k / 3) % 4 {
            0 => (6.0, Cutter::Flat { d: 6.0 }),
            1 => (3.0, Cutter::Flat { d: 3.0 }),
            2 => (6.0, Cutter::Ball { d: 6.0 }),
            _ => (4.0, Cutter::Bull { d: 4.0, r: 0.5 }),
        };
        // From a pocket the tool fits with little room to one of several net spacings.
        let rho = d / 2.0 + 0.6 + 3.5 * unit();
        let deg = 360.0 * unit();
        let centre = Vec2::new(unit() - 0.5, unit() - 0.5);
        let part = pocket(&polygon(n, rho, centre, deg), centre, 1.5);
        let c = ctx(stock(20.0, 10.0), cutter, heights());
        let plan = match super::plan(&Waterline::default(), &c, &part) {
            Ok(plan) => plan,
            Err(e) => panic!("n = {n} rho = {rho} deg = {deg} {cutter:?}: {e:?}"),
        };
        let (miss, _) = corner_miss(&plan, n, rho, centre, deg, d / 2.0);
        assert!(
            miss < bound(n),
            "n = {n} rho = {rho} deg = {deg} {cutter:?}: {miss}"
        );
        assert!(slack(&plan).is_empty(), "{:?}", plan.diagnostics);
        assert_simple(
            &plan,
            &format!("n = {n} rho = {rho} deg = {deg} {cutter:?}"),
        );
        if k % 4 == 0 {
            assert_safe_and_tight(&part, &cutter, &plan, 0.0);
        }
        plans += 1;
    }
    assert_eq!(plans, 36);
}

/// The cutters of a level at `limit` for the tool `d` (flat) over `bvh`, as the plan makes them.
fn probe<'a>(bvh: &'a Bvh, d: f64, cancel: &'a pathcraft_geom::Cancel) -> Probe<'a> {
    let new =
        |grow: f64| DropCutter::new(bvh, &Cutter::Flat { d: d + 2.0 * grow }, UnitVec3::Z).unwrap();
    Probe {
        cut: Cutters {
            base: new(0.0),
            vertex: new(2.0 * WALL_MARGIN),
            gap: 2.0 * WALL_MARGIN,
            reach: 3.0,
        },
        check: new(WALL_MARGIN),
        arc: new(WALL_MARGIN + refine::ARC_SAG),
        bvh,
        w: WALL_MARGIN,
        cancel,
        stock: (Vec2::new(-20.0, -20.0), Vec2::new(20.0, 20.0)),
        radius: d / 2.0,
    }
}

/// A loop in the square pocket of 20.3 mm for the 6 mm tool, on the vertex cutter's boundary
/// along the walls, that cuts every corner short by a chord from 1 mm before it to 1 mm after
/// (the blocked side on the left: clockwise).
fn chamfered() -> Vec<Vec2> {
    let s = 10.15 - 3.002 - 1e-6;
    let t = s - 1.0;
    [
        (-t, s),
        (t, s),
        (s, t),
        (s, -t),
        (t, -s),
        (-t, -s),
        (-s, -t),
        (-s, t),
    ]
    .iter()
    .map(|&(x, y)| Vec2::new(x, y))
    .collect()
}

#[test]
fn a_chord_across_a_corner_gets_the_corner_as_a_vertex() {
    let part = square_pocket(20.3);
    let bvh = Bvh::new(&part).unwrap();
    let cancel = Default::default();
    let probe = probe(&bvh, 6.0, &cancel);
    let ring = chamfered();
    let (tight, slack) = probe.tighten(&ring, 6.0, Around::default()).unwrap();
    assert!(slack.is_empty(), "{slack:?}");
    // One vertex per corner, and the loop's own vertices in their order.
    assert_eq!(tight.len(), 12, "{tight:?}");
    for (k, &p) in ring.iter().enumerate() {
        assert_eq!(tight[k + k / 2], p);
    }
    let s = 10.15 - 3.002;
    for (x, y) in [(s, s), (s, -s), (-s, -s), (-s, s)] {
        let miss = tight
            .iter()
            .map(|&p| (p - Vec2::new(x, y)).length())
            .fold(f64::INFINITY, f64::min);
        assert!(miss < 1e-4, "({x}, {y}): {miss}");
    }
    // Every vertex is free for the vertex cutter and every move passes the check cutter.
    for (k, &p) in tight.iter().enumerate() {
        assert!(net::height(&probe.cut.vertex, p).unwrap() <= 6.0);
        let q = tight[(k + 1) % tight.len()];
        assert!(probe.check.above_along(p, q, 6.0).unwrap().is_none());
    }
    // Tightening a tight loop changes nothing.
    assert_eq!(
        probe.tighten(&tight, 6.0, Around::default()).unwrap(),
        (tight, vec![])
    );
}

#[test]
fn a_move_left_slack_is_returned_with_its_place_and_size() {
    // Without vertices to add, the four chords stay, each with the distance from its middle
    // to the corner it cuts short: half of 1 mm · √2.
    let part = square_pocket(20.3);
    let bvh = Bvh::new(&part).unwrap();
    let cancel = Default::default();
    let probe = probe(&bvh, 6.0, &cancel);
    let ring = chamfered();
    let (same, slack) = probe
        .tighten_within(&ring, 6.0, 0, Around::default())
        .unwrap();
    assert_eq!(same, ring);
    assert_eq!(slack.len(), 4);
    for (k, s) in slack.iter().enumerate() {
        let (a, b) = (ring[2 * k + 1], ring[(2 * k + 2) % 8]);
        assert!((s.at - (a + b) * 0.5).length() < 1e-9, "{s:?}");
        assert!((s.by - 0.5 * 2.0f64.sqrt()).abs() < 1e-3, "{s:?}");
    }
    // The plan words them as `unreachable` warnings with the place, the levels and the size.
    let spots: Vec<Spot> = [6.0, 4.0]
        .iter()
        .flat_map(|&z| {
            slack.iter().map(move |s| Spot {
                at: s.at,
                z,
                size: s.by,
            })
        })
        .collect();
    let warnings = slack_warnings(&spots, 3.0, "/setups/0/operations/0/geometry");
    assert_eq!(warnings.len(), 4);
    let w = &warnings[0];
    assert_eq!(
        (w.severity, w.code, w.pointer.as_str()),
        (
            Severity::Warning,
            code::UNREACHABLE,
            "/setups/0/operations/0/geometry"
        )
    );
    assert!(
        w.message.starts_with(
            "the loop near (6.648, 6.648) on the levels from z = 6 to 4 stays at least 0.707 mm \
             inside the space the tool could reach"
        ),
        "{}",
        w.message
    );
}

#[test]
fn a_move_past_open_space_is_left_alone() {
    // A move along the end of two blocks, past the mouth of the 6.4 mm slot between them
    // (20 mm deep and open at its far end): the vertex cutter fits the slot, so no boundary
    // lies on the move's left as far as the search goes. That space is `narrow`'s.
    let part = slotted(6.4, 0.0);
    let bvh = Bvh::new(&part).unwrap();
    let cancel = Default::default();
    let probe = probe(&bvh, 6.0, &cancel);
    let y = -10.0 - 3.002 - 1e-6;
    let (a, b) = (Vec2::new(-6.0, y), Vec2::new(6.0, y));
    let mut slack = Vec::new();
    let step = Vec2::new(1.0, 0.0);
    let added = probe
        .bulge(a - step, a, b, b + step, 6.0, &mut slack)
        .unwrap();
    assert_eq!((added, slack), (None, vec![]));
    // Beside the blocks the same move is tight.
    let (a, b) = (Vec2::new(-11.0, y), Vec2::new(-4.0, y));
    let added = probe
        .bulge(a - step, a, b, b + step, 6.0, &mut Vec::new())
        .unwrap();
    assert_eq!(added, None);
}

#[test]
fn moves_the_tool_does_not_meet_the_stock_on_are_left_alone() {
    // The same chords, with the stock far away: they cut air.
    let part = square_pocket(20.3);
    let bvh = Bvh::new(&part).unwrap();
    let cancel = Default::default();
    let mut probe = probe(&bvh, 6.0, &cancel);
    probe.stock = (Vec2::new(30.0, 30.0), Vec2::new(40.0, 40.0));
    let ring = chamfered();
    assert_eq!(
        probe.tighten(&ring, 6.0, Around::default()).unwrap(),
        (ring, vec![])
    );
}

/// Whether the moves `p → q` and `r → s` cross or touch.
fn meet_moves(p: Vec2, q: Vec2, r: Vec2, s: Vec2) -> bool {
    let side = |a: Vec2, b: Vec2, c: Vec2| (b - a).x * (c - a).y - (b - a).y * (c - a).x;
    let (d1, d2) = (side(r, s, p), side(r, s, q));
    let (d3, d4) = (side(p, q, r), side(p, q, s));
    d1 * d2 <= 0.0 && d3 * d4 <= 0.0 && (d1 != 0.0 || d2 != 0.0 || d3 != 0.0 || d4 != 0.0)
}

/// How many pairs of moves of the closed loop `ring` that do not follow each other cross.
fn self_crossings(ring: &[Vec2]) -> usize {
    let n = ring.len();
    let mv = |k: usize| (ring[k], ring[(k + 1) % n]);
    let mut count = 0;
    for k in 0..n {
        for l in k + 2..n {
            if k == 0 && l == n - 1 {
                continue;
            }
            let ((p, q), (r, s)) = (mv(k), mv(l));
            if meet_moves(p, q, r, s) {
                count += 1;
            }
        }
    }
    count
}

/// How many vertices of the closed loop `ring` lie within `TIGHT` of one of its moves more than
/// 1 mm away along the loop: a stretch of wall the loop follows twice.
fn doubled(ring: &[Vec2]) -> usize {
    let n = ring.len();
    let mut s = vec![0.0];
    for k in 0..n {
        s.push(s[k] + (ring[(k + 1) % n] - ring[k]).length());
    }
    let total = s[n];
    let apart = |a: f64, b: f64| (a - b).abs().min(total - (a - b).abs());
    (0..n)
        .filter(|&k| {
            (0..n).any(|l| {
                apart(s[k], s[l]).min(apart(s[k], s[l + 1])) > 1.0
                    && dist_to(&[ring[l], ring[(l + 1) % n]], ring[k]) < TIGHT
            })
        })
        .count()
}

/// Asserts that every loop of `plan` is simple and follows no wall twice.
fn assert_simple(plan: &Plan, what: &str) {
    for (z, rings) in rings_by_level(plan) {
        for r in &rings {
            assert_eq!(self_crossings(r), 0, "{what} z = {z}");
            assert_eq!(doubled(r), 0, "{what} z = {z}");
        }
    }
}

/// The pocket over the convex polygon `poly` (as [`pocket`], out to `grow` times it) with a
/// round island (32 sides, inradius `r`) about `at`.
fn pocket_with_island_at(poly: &[Vec2], centre: Vec2, at: Vec2, r: f64, grow: f64) -> Mesh {
    let mut b = Builder::default();
    cuboid(&mut b, v3(-20.0, -20.0, 0.0), v3(20.0, 20.0, 2.0));
    let out = |p: Vec2| centre + (p - centre) * grow;
    for (k, &p) in poly.iter().enumerate() {
        let q = poly[(k + 1) % poly.len()];
        prism(&mut b, &[p, out(p), out(q), q], 2.0, 10.0);
    }
    prism(&mut b, &polygon(32, r, at, 0.0), 2.0, 10.0);
    b.mesh()
}

#[test]
fn an_island_beside_a_wall_leaves_the_loops_simple() {
    // An island of 0.71 mm beside a wall of the square pocket of 20.3 mm, leaving the tool
    // centres a channel `w` wide, narrower than the net. Before the loops were kept clear of
    // themselves, tightening at each of the channel's mouths drove the loop down the whole
    // channel, so it ran each side twice, 0.005 mm apart, crossing itself (66 times with the
    // 3 mm ball at w = 0.06 mm, 46 times with the 6 mm flat end mill). The second mouth's move
    // stays slack and is named instead.
    let poly = polygon(4, 10.15, Vec2::ZERO, 45.0);
    for (cutter, d) in [
        (Cutter::Ball { d: 3.0 }, 3.0),
        (Cutter::Flat { d: 6.0 }, 6.0),
    ] {
        for w in [0.02, 0.06, 0.12, 0.3] {
            let r = 0.71;
            let at = Vec2::new(0.37, 10.15 - d - w - r);
            let part = pocket_with_island_at(&poly, Vec2::ZERO, at, r, 1.6);
            let c = ctx(stock(20.0, 10.0), cutter, heights());
            let plan = super::plan(&Waterline::default(), &c, &part).unwrap();
            assert_simple(&plan, &format!("{cutter:?} w = {w}"));
            if w == 0.06 {
                assert!(
                    !slack(&plan).is_empty(),
                    "{cutter:?}: {:?}",
                    plan.diagnostics
                );
            }
            assert_safe_and_tight(&part, &cutter, &plan, 0.0);
        }
    }
}

#[test]
fn islands_near_a_corner_leave_the_loops_simple() {
    // A deterministic sweep (as above) of pockets with a round island on a corner's bisector,
    // leaving the tool centres channels up to 0.4 mm wide to both walls.
    let mut state = 0x2545_F491_4F6C_DD1Du64;
    let mut unit = || {
        state = state
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (state >> 11) as f64 / (1u64 << 53) as f64
    };
    for k in 0..40 {
        let n = [3, 4, 6][k % 3];
        let (d, cutter) = match (k / 3) % 4 {
            0 => (6.0, Cutter::Flat { d: 6.0 }),
            1 => (3.0, Cutter::Ball { d: 3.0 }),
            2 => (3.0, Cutter::Flat { d: 3.0 }),
            _ => (4.0, Cutter::Bull { d: 4.0, r: 0.5 }),
        };
        // A triangle's corner holds the island only for a small tool.
        let (d, cutter) = if n == 3 && d > 4.0 {
            (3.0, Cutter::Ball { d: 3.0 })
        } else {
            (d, cutter)
        };
        let deg = 360.0 * unit();
        let centre = Vec2::new(unit() - 0.5, unit() - 0.5);
        let (r, w) = (0.5 + 0.5 * unit(), 0.4 * unit());
        // The island's centre lies `t` from the corner, within 0.7 of the way to the centre.
        let half = (m::PI - 2.0 * m::PI / n as f64) / 2.0;
        let t = (d + w + r) / m::sin(half);
        let cos = m::cos(m::PI / n as f64);
        let rho = (5.5 + 1.5 * unit()).max(t / 0.7 * cos);
        // The block's walls stay on the plate.
        let grow = (18.5 / (rho / cos)).min(1.3);
        assert!(grow > 1.1, "n = {n} {cutter:?}: rho = {rho}");
        let poly = polygon(n, rho, centre, deg);
        let corner = poly[k % n];
        let at = corner + (centre - corner) * (t / (centre - corner).length());
        let part = pocket_with_island_at(&poly, centre, at, r, grow);
        let c = ctx(stock(20.0, 10.0), cutter, heights());
        let what = format!("n = {n} rho = {rho} deg = {deg} r = {r} w = {w} {cutter:?}");
        let plan = match super::plan(&Waterline::default(), &c, &part) {
            Ok(plan) => plan,
            Err(e) => panic!("{what}: {e:?}"),
        };
        assert_simple(&plan, &what);
        if k % 4 == 0 {
            assert_safe_and_tight(&part, &cutter, &plan, 0.0);
        }
    }
}

#[test]
fn moves_along_the_border_of_a_finer_nets_mask_are_left_alone() {
    // The chords of `chamfered`, with the net real only on their right (a finer net of
    // `narrow` is blocked outside its mask): no vertex is added and nothing is named.
    let part = square_pocket(20.3);
    let bvh = Bvh::new(&part).unwrap();
    let cancel = Default::default();
    let probe = probe(&bvh, 6.0, &cancel);
    let ring = chamfered();
    let live = |p: Vec2| p.x.abs().max(p.y.abs()) < 6.0;
    let around = Around {
        border: Some((&live, 0.1)),
    };
    assert_eq!(probe.tighten(&ring, 6.0, around).unwrap(), (ring, vec![]));
}

#[test]
fn a_loop_that_folds_back_along_a_wall_is_unfolded_before_it_is_tightened() {
    // Down the right wall of the square pocket to 1 mm before the corner, back up 1.5 mm along
    // it (a net's contour does so where one of its lines lies on the boundary), then a chord to
    // the bottom wall: the fold goes and the corner is reached, with no move near another.
    let part = square_pocket(20.3);
    let bvh = Bvh::new(&part).unwrap();
    let cancel = Default::default();
    let probe = probe(&bvh, 6.0, &cancel);
    let s = 10.15 - 3.002 - 1e-6;
    let mut ring = chamfered();
    // After (s, -t) on the right wall, back up 1.5 mm.
    ring.insert(4, Vec2::new(s, 2.5 - s));
    let (tight, slack) = probe.tighten(&ring, 6.0, Around::default()).unwrap();
    assert!(slack.is_empty(), "{slack:?}");
    assert_eq!(self_crossings(&tight), 0);
    // Along the right wall the loop only goes down.
    let right: Vec<f64> = tight
        .iter()
        .filter(|p| (p.x - s).abs() < 1e-3)
        .map(|p| p.y)
        .collect();
    assert!(right.windows(2).all(|w| w[1] < w[0]), "{tight:?}");
    let corner = Vec2::new(s, -s);
    let miss = tight
        .iter()
        .map(|&p| (p - corner).length())
        .fold(f64::INFINITY, f64::min);
    assert!(miss < 1e-3, "{miss}");
}
