use super::*;
use crate::dense;
use pathcraft_geom::Aabb3;
use pathcraft_geom::UnitVec3;
use pathcraft_geom::m;
use pathcraft_job::Heights;
use pathcraft_job::ToolAxis;
use pathcraft_mesh::DropCutter;
use pathcraft_tool::Tool;

pub(super) fn v3(x: f64, y: f64, z: f64) -> Vec3 {
    Vec3::new(x, y, z)
}

pub(super) fn tool(cutter: Cutter) -> Tool {
    let d = cutter.diameter();
    Tool {
        number: 1,
        name: "finisher".into(),
        cutter,
        measured_d: None,
        flute_length: 40.0,
        shank_d: d,
        stickout: 50.0,
        gauge_length: 90.0,
        flutes: 2,
        center_cutting: true,
        max_ramp_angle: None,
        holder: vec![],
    }
}

pub(super) fn ctx(stock: Aabb3, cutter: Cutter, heights: Heights) -> Context {
    Context {
        op_pointer: "/setups/0/operations/0".into(),
        setup_pointer: "/setups/0".into(),
        tool: tool(cutter),
        tool_axis: ToolAxis::default(),
        stock,
        wcs_origin: Vec3::ZERO,
        part_top: Some(stock.max.z),
        heights,
        safe_z: stock.max.z + 5.0,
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
        part_edges: None,
    }
}

pub(super) fn stock(half: f64, top: f64) -> Aabb3 {
    Aabb3 {
        min: v3(-half, -half, 0.0),
        max: v3(half, half, top),
    }
}

pub(super) fn step(s: f64) -> Heights {
    Heights {
        step_down: Some(s),
        ..Heights::default()
    }
}

/// Builds a mesh from quads and triangles given counter-clockwise seen from outside.
#[derive(Default)]
pub(super) struct Builder {
    vertices: Vec<Vec3>,
    triangles: Vec<[u32; 3]>,
}

impl Builder {
    pub(super) fn v(&mut self, p: Vec3) -> u32 {
        self.vertices.push(p);
        (self.vertices.len() - 1) as u32
    }
    pub(super) fn tri(&mut self, a: u32, b: u32, c: u32) {
        self.triangles.push([a, b, c]);
    }
    pub(super) fn quad(&mut self, a: u32, b: u32, c: u32, d: u32) {
        self.tri(a, b, c);
        self.tri(a, c, d);
    }
    pub(super) fn mesh(self) -> Mesh {
        Mesh::new(self.vertices, self.triangles).unwrap()
    }
}

/// A hemisphere of radius `r` on z = 0 (closed by its base disc), `n` segments around and
/// `rings` rings from the equator to the apex, faces outwards.
fn hemisphere(r: f64, n: usize, rings: usize) -> Mesh {
    let mut b = Builder::default();
    let ang = |i: usize| 2.0 * m::PI * (i % n) as f64 / n as f64;
    let ring: Vec<Vec<u32>> = (0..rings)
        .map(|k| {
            let phi = m::PI / 2.0 * k as f64 / rings as f64;
            let (rr, z) = (r * m::cos(phi), r * m::sin(phi));
            (0..n)
                .map(|i| b.v(v3(rr * m::cos(ang(i)), rr * m::sin(ang(i)), z)))
                .collect()
        })
        .collect();
    let apex = b.v(v3(0.0, 0.0, r));
    let centre = b.v(v3(0.0, 0.0, 0.0));
    for i in 0..n {
        let j = (i + 1) % n;
        for k in 0..rings - 1 {
            b.quad(ring[k][i], ring[k][j], ring[k + 1][j], ring[k + 1][i]);
        }
        b.tri(ring[rings - 1][i], ring[rings - 1][j], apex);
        b.tri(centre, ring[0][j], ring[0][i]);
    }
    b.mesh()
}

/// A box with outward faces.
pub(super) fn cuboid(b: &mut Builder, min: Vec3, max: Vec3) {
    let c: Vec<u32> = (0..8)
        .map(|i| {
            b.v(v3(
                if i & 1 == 0 { min.x } else { max.x },
                if i & 2 == 0 { min.y } else { max.y },
                if i & 4 == 0 { min.z } else { max.z },
            ))
        })
        .collect();
    b.quad(c[0], c[2], c[3], c[1]);
    b.quad(c[4], c[5], c[7], c[6]);
    b.quad(c[0], c[1], c[5], c[4]);
    b.quad(c[2], c[6], c[7], c[3]);
    b.quad(c[0], c[4], c[6], c[2]);
    b.quad(c[1], c[3], c[7], c[5]);
}

/// A closed height field over `[-half, half]²` on `n × n` cells, from z = 0 up to `f`.
pub(super) fn height_field(half: f64, n: usize, f: impl Fn(f64, f64) -> f64) -> Mesh {
    let mut b = Builder::default();
    let at = |i: usize| -half + 2.0 * half * i as f64 / n as f64;
    let top: Vec<Vec<u32>> = (0..=n)
        .map(|j| {
            (0..=n)
                .map(|i| b.v(v3(at(i), at(j), f(at(i), at(j)))))
                .collect()
        })
        .collect();
    let low: Vec<Vec<u32>> = (0..=n)
        .map(|j| (0..=n).map(|i| b.v(v3(at(i), at(j), 0.0))).collect())
        .collect();
    for j in 0..n {
        for i in 0..n {
            b.quad(top[j][i], top[j][i + 1], top[j + 1][i + 1], top[j + 1][i]);
            b.quad(low[j][i], low[j + 1][i], low[j + 1][i + 1], low[j][i + 1]);
        }
    }
    for k in 0..n {
        // −y, +x, +y, −x sides.
        b.quad(low[0][k], low[0][k + 1], top[0][k + 1], top[0][k]);
        b.quad(low[k][n], low[k + 1][n], top[k + 1][n], top[k][n]);
        b.quad(low[n][k + 1], low[n][k], top[n][k], top[n][k + 1]);
        b.quad(low[k + 1][0], low[k][0], top[k][0], top[k + 1][0]);
    }
    b.mesh()
}

/// The chains of the plan grouped by their height (top-down), as XY rings without the closing
/// point.
pub(super) fn rings_by_level(plan: &Plan) -> Vec<(f64, Vec<Vec<Vec2>>)> {
    let mut out: Vec<(f64, Vec<Vec<Vec2>>)> = Vec::new();
    for c in &plan.toolpath.chains {
        let z = c.points[0].z;
        // The loop at one height, closed, then the exit straight up to the stock top.
        let n = c.points.len();
        let (exit, rest) = c.points.split_last().unwrap();
        assert_eq!(*exit, v3(c.points[0].x, c.points[0].y, c.material_top));
        assert!(rest.iter().all(|p| p.z == z), "a loop at one height");
        assert_eq!(rest.first(), rest.last(), "closed");
        let ring: Vec<Vec2> = c.points[..n - 2].iter().map(|p| p.xy()).collect();
        match out.last_mut() {
            Some((lz, rs)) if *lz == z => rs.push(ring),
            _ => out.push((z, vec![ring])),
        }
    }
    out
}

pub(super) fn area(ring: &[Vec2]) -> f64 {
    slice::ring_area(ring)
}

/// Checks every chain of `plan` against the tool `cutter` with `dense` samples: at every
/// sample (and around it within the posts' rounding) the cutter stays out of the part, and every
/// vertex lies within `3·WALL_MARGIN` (plus the allowance) of a position where it would not.
pub(super) fn assert_safe_and_tight(part: &Mesh, cutter: &Cutter, plan: &Plan, slack: f64) {
    let bvh = Bvh::new(part).unwrap();
    let dc = DropCutter::new(&bvh, cutter, UnitVec3::Z).unwrap();
    let h = |p: Vec2| net::height(&dc, p).unwrap();
    for c in &plan.toolpath.chains {
        let z = c.points[0].z;
        let pts: Vec<Vec2> = c.points.iter().map(|p| p.xy()).collect();
        for w in pts.windows(2) {
            let (a, b) = (w[0], w[1]);
            for k in 0..8 {
                let p = a + (b - a) * (k as f64 / 8.0);
                for e in [
                    Vec2::ZERO,
                    Vec2::new(0.0007, 0.0),
                    Vec2::new(-0.0007, 0.0),
                    Vec2::new(0.0, 0.0007),
                    Vec2::new(0.0, -0.0007),
                ] {
                    let got = h(p + e);
                    assert!(got <= z - Z_MARGIN + 1e-9, "{p} at z = {z}: {got}");
                }
            }
            // The move as a whole, exactly.
            assert!(dc.above_along(a, b, z - Z_MARGIN + 1e-9).unwrap().is_none());
        }
        for &p in &pts {
            let r = 3.0 * WALL_MARGIN + slack;
            let near = (0..32).any(|k| {
                let a = 2.0 * m::PI * k as f64 / 32.0;
                h(p + Vec2::new(m::cos(a), m::sin(a)) * r) > z - Z_MARGIN
            });
            assert!(
                near,
                "{p} at z = {z} is more than {r} mm from the part's contour"
            );
        }
    }
}

#[test]
fn hemisphere_loop_radii_match_the_analytic_circles() {
    // The M3 exit criterion: a hemisphere R25, a ball R3 and a flat end mill of the same
    // radius, 10 levels; each level's loop against the circle of the cutter's contour (a ball:
    // its centre on the sphere of radius R + r; a flat end mill: the section's circle grown by
    // r), over its vertices and its moves between them.
    let big_r = 25.0;
    let part = hemisphere(big_r, 256, 64);
    let st = stock(35.0, 26.0);
    for cutter in [Cutter::Ball { d: 6.0 }, Cutter::Flat { d: 6.0 }] {
        let c = ctx(st, cutter, step(2.5));
        let plan = super::plan(&Waterline::default(), &c, &part).unwrap();
        let levels = rings_by_level(&plan);
        assert_eq!(levels.len(), 10, "{cutter:?}");
        let r = 3.0;
        let mut worst: f64 = 0.0;
        for (k, (z, rings)) in levels.iter().enumerate() {
            assert!((z - (22.5 - 2.5 * k as f64)).abs() < 1e-9, "{z}");
            assert_eq!(rings.len(), 1, "{cutter:?} at {z}");
            let analytic = match cutter {
                Cutter::Ball { .. } => ((big_r + r) * (big_r + r) - (z + r) * (z + r)).sqrt(),
                _ => (big_r * big_r - z * z).sqrt() + r,
            };
            let ring = &rings[0];
            // Climb: the part on the right, so the loop runs clockwise.
            assert!(area(ring) < 0.0);
            let mut chain = plan.toolpath.chains[k].clone();
            chain.bends.clear();
            for p in dense(&chain) {
                let err = p.xy().length() - analytic;
                worst = worst.max(err.abs());
                assert!(
                    err.abs() <= 0.005,
                    "{cutter:?} z = {z}: {} vs {analytic}",
                    p.xy().length()
                );
            }
        }
        eprintln!("{cutter:?}: largest radius error {worst:.5} mm");
    }
}

#[test]
fn a_vertical_wall_is_followed_at_the_radius_and_its_top_edge_by_the_ball() {
    let mut b = Builder::default();
    cuboid(&mut b, v3(-10.0, -10.0, 0.0), v3(10.0, 10.0, 10.0));
    let part = b.mesh();
    let st = stock(20.0, 10.0);
    let rect = |p: Vec2| rect_dist(p, Vec2::new(-10.0, -10.0), Vec2::new(10.0, 10.0));
    for cutter in [
        Cutter::Flat { d: 6.0 },
        Cutter::Ball { d: 6.0 },
        Cutter::Bull { d: 6.0, r: 1.0 },
    ] {
        let c = ctx(st, cutter, step(2.0));
        let plan = super::plan(&Waterline::default(), &c, &part).unwrap();
        let levels = rings_by_level(&plan);
        assert_eq!(levels.len(), 5);
        for (z, rings) in &levels {
            assert_eq!(rings.len(), 1);
            // The cutter's reach at the wall: its full radius, or less where the corner meets
            // the top edge (the check cutter's tip is `Z_MARGIN` lower).
            let rc = cutter.corner_radius().unwrap();
            let above = z - Z_MARGIN + rc - 10.0;
            let reach = if above > 0.0 {
                3.0 - rc + (rc * rc - above * above).max(0.0).sqrt()
            } else {
                3.0
            };
            let mut chain = Chain {
                points: rings[0].iter().map(|p| v3(p.x, p.y, *z)).collect(),
                ..plan.toolpath.chains[0].clone()
            };
            chain.points.push(chain.points[0]);
            chain.bends.clear();
            for p in dense(&chain) {
                let d = rect(p.xy());
                assert!(
                    d >= reach + WALL_MARGIN - 1e-6 && d <= reach + 2.03 * WALL_MARGIN,
                    "{cutter:?} z = {z}: {d} vs {reach}"
                );
            }
        }
        assert_safe_and_tight(&part, &cutter, &plan, 0.0);
    }
}

#[test]
fn a_freeform_bump_is_finished_without_entering_it() {
    let part = height_field(15.0, 40, |x, y| {
        2.0 + 8.0 / (1.0 + (x * x + 0.5 * y * y) / 25.0) + 0.6 * m::sin(0.5 * x) * m::cos(0.4 * y)
    });
    let st = stock(16.0, 11.0);
    for cutter in [Cutter::Ball { d: 4.0 }, Cutter::Bull { d: 6.0, r: 1.5 }] {
        let c = ctx(st, cutter, step(1.0));
        let plan = super::plan(&Waterline::default(), &c, &part).unwrap();
        assert!(plan.toolpath.chains.len() >= 6);
        assert_safe_and_tight(&part, &cutter, &plan, 0.0);
    }
}

/// A block `[-20, 20]² × [0, 10]` with a pocket (floor 4, walls from |x|, |y| = 9 to 10) and a
/// boss in it (top 8, walls from 3 to 4), as a height field on 1 mm cells.
pub(super) fn pocket_with_island() -> Mesh {
    height_field(20.0, 40, |x, y| {
        let r = x.abs().max(y.abs());
        if r <= 3.0 + 1e-9 {
            8.0
        } else if r <= 9.0 + 1e-9 {
            4.0
        } else {
            10.0
        }
    })
}

#[test]
fn a_pocket_with_an_island_gives_nested_loops_running_the_climb_way() {
    let part = pocket_with_island();
    let st = stock(25.0, 10.0);
    let c = ctx(st, Cutter::Flat { d: 4.0 }, step(2.0));
    let plan = super::plan(&Waterline::default(), &c, &part).unwrap();
    let levels = rings_by_level(&plan);
    let zs: Vec<f64> = levels.iter().map(|l| l.0).collect();
    // The even levels and the two floors (plus the margin): the boss top and the pocket floor.
    assert_eq!(zs, vec![8.0005, 8.0, 6.0, 4.0005, 4.0, 2.0, 0.0]);
    let counts: Vec<usize> = levels.iter().map(|l| l.1.len()).collect();
    // On the boss top the boss is free; on the pocket floor's own height the floor is not.
    assert_eq!(counts, vec![2, 3, 3, 3, 1, 1, 1]);
    for (z, rings) in &levels {
        if rings.len() != 3 {
            continue;
        }
        let mut by_size: Vec<&Vec<Vec2>> = rings.iter().collect();
        by_size.sort_by(|a, b| area(b).abs().total_cmp(&area(a).abs()));
        let (outer, wall, boss) = (by_size[0], by_size[1], by_size[2]);
        // Climb: the part on the right of the travel. Round the block and the boss that is
        // clockwise, inside the pocket counter-clockwise.
        assert!(
            area(outer) < 0.0 && area(wall) > 0.0 && area(boss) < 0.0,
            "{z}"
        );
        let inside =
            |ring: &Vec<Vec2>, p: Vec2| slice::inside_even_odd(std::slice::from_ref(ring), p);
        assert!(inside(outer, wall[0]) && inside(wall, boss[0]) && !inside(boss, wall[0]));
        // The pocket loop keeps the radius from the wall's slope, which rises above the
        // check cutter's tip from 9 + (z − 4)/6 out.
        for p in wall.iter() {
            let r = p.x.abs().max(p.y.abs());
            let foot = 9.0 + (z - Z_MARGIN - 4.0) / 6.0;
            assert!(r <= foot - 2.0 - WALL_MARGIN + 1e-6, "{z}: {p}");
        }
    }
    assert_safe_and_tight(&part, &Cutter::Flat { d: 4.0 }, &plan, 0.0);

    // Conventional: every loop the other way round, the waste on the other side.
    let conv = Waterline {
        direction: CutDirection::Conventional,
        ..Waterline::default()
    };
    let p2 = super::plan(&conv, &c, &part).unwrap();
    assert_eq!(p2.toolpath.chains.len(), plan.toolpath.chains.len());
    for (a, b) in p2.toolpath.chains.iter().zip(&plan.toolpath.chains) {
        let ring = |c: &Chain| c.points.iter().map(|p| p.xy()).collect::<Vec<_>>();
        assert!(area(&ring(a)) * area(&ring(b)) < 0.0);
        assert_eq!(a.waste, Some(Side::Right));
        assert_eq!(b.waste, Some(Side::Left));
    }
}

#[test]
fn the_allowance_keeps_the_tool_off_walls_and_floors() {
    let part = pocket_with_island();
    let st = stock(25.0, 10.0);
    let a = 0.5;
    let heights = Heights {
        step_down: Some(2.0),
        allowance_xy: Some(a),
        allowance_z: Some(a),
        ..Heights::default()
    };
    let c = ctx(st, Cutter::Flat { d: 4.0 }, heights);
    let plan = super::plan(&Waterline::default(), &c, &part).unwrap();
    let zs: Vec<f64> = rings_by_level(&plan).iter().map(|l| l.0).collect();
    // The floors' levels keep the allowance above them.
    assert!(zs.contains(&(8.0 + a + Z_MARGIN)) && zs.contains(&(4.0 + a + Z_MARGIN)));
    // The tool grown by the allowance (a ball of 0.5: a bull-nose of radius 2.5, corner 0.5,
    // its tip 0.5 lower) stays out of the part.
    let grown = Cutter::Bull { d: 5.0, r: a };
    let shifted = Plan {
        toolpath: Toolpath {
            chains: plan
                .toolpath
                .chains
                .iter()
                .map(|ch| Chain {
                    points: ch.points.iter().map(|p| v3(p.x, p.y, p.z - a)).collect(),
                    ..ch.clone()
                })
                .collect(),
            ..plan.toolpath.clone()
        },
        diagnostics: vec![],
    };
    assert_safe_and_tight(&part, &grown, &shifted, 0.0);
    // Round the outside of the block, below its top less the allowance: the radius plus the
    // allowance from the wall.
    for ch in &plan.toolpath.chains {
        let z = ch.points[0].z;
        if z > 9.0 {
            continue;
        }
        let outer: Vec<Vec2> = ch.points.iter().map(|p| p.xy()).collect();
        if area(&outer) > -1500.0 {
            continue;
        }
        for p in outer {
            let d = rect_dist(p, Vec2::new(-20.0, -20.0), Vec2::new(20.0, 20.0));
            assert!(
                (2.5 + WALL_MARGIN - 1e-6..=2.5 + 2.03 * WALL_MARGIN).contains(&d),
                "{z}: {d}"
            );
        }
    }
}

#[test]
fn leads_get_the_room_the_part_leaves() {
    let mut b = Builder::default();
    cuboid(&mut b, v3(-10.0, -10.0, 0.0), v3(10.0, 10.0, 10.0));
    let part = b.mesh();
    let mut c = ctx(stock(25.0, 10.0), Cutter::Ball { d: 6.0 }, step(5.0));
    c.wants_leads = true;
    let plan = super::plan(&Waterline::default(), &c, &part).unwrap();
    let bvh = Bvh::new(&part).unwrap();
    let dc = DropCutter::new(&bvh, &Cutter::Ball { d: 6.0 }, UnitVec3::Z).unwrap();
    for ch in &plan.toolpath.chains {
        let z = ch.points[0].z;
        // Free space all round the block: the full room.
        // A lead-in only: the chain ends on its exit along the axis.
        assert_eq!(ch.lead_room, [refine::LEAD_ROOM_MAX, 0.0]);
        assert_eq!(ch.line_room, [refine::LEAD_ROOM_MAX, 0.0]);
        // A quarter-circle lead-in of the full radius on the waste side stays off the part.
        let (p, q) = (ch.points[0].xy(), ch.points[1].xy());
        let u = (q - p) * (1.0 / (q - p).length());
        let n = u.perp(); // waste on the left
        let r = refine::LEAD_ROOM_MAX;
        let centre = p + n * r;
        for k in 0..=64 {
            let th = m::PI / 2.0 * k as f64 / 64.0;
            let at = centre + (n * -m::cos(th) + u * -m::sin(th)) * r;
            assert!(net::height(&dc, at).unwrap() <= z - Z_MARGIN + 1e-9);
        }
    }
    // Inside a narrow pocket the room is what fits.
    let part = pocket_with_island();
    let mut c = ctx(stock(25.0, 10.0), Cutter::Flat { d: 4.0 }, step(2.0));
    c.wants_leads = true;
    let plan = super::plan(&Waterline::default(), &c, &part).unwrap();
    let bvh = Bvh::new(&part).unwrap();
    let dc = DropCutter::new(&bvh, &Cutter::Flat { d: 4.0 }, UnitVec3::Z).unwrap();
    let mut narrow = 0;
    for ch in &plan.toolpath.chains {
        let z = ch.points[0].z;
        let [arc, line] = [ch.lead_room[0], ch.line_room[0]];
        if arc < refine::LEAD_ROOM_MAX {
            narrow += 1;
        }
        let (p, q) = (ch.points[0].xy(), ch.points[1].xy());
        let u = (q - p) * (1.0 / (q - p).length());
        let n = u.perp();
        for k in 0..=64 {
            let th = m::PI / 2.0 * k as f64 / 64.0;
            for r in [arc, arc / 2.0] {
                let at = p + n * r + (n * -m::cos(th) + u * -m::sin(th)) * r;
                assert!(
                    net::height(&dc, at).unwrap() <= z - Z_MARGIN + 1e-9,
                    "{z} {r}"
                );
            }
            let at = p - u * (line * k as f64 / 64.0);
            assert!(
                net::height(&dc, at).unwrap() <= z - Z_MARGIN + 1e-9,
                "{z} {line}"
            );
        }
    }
    assert!(narrow >= 4, "{narrow}");
}

#[test]
fn open_degenerate_and_bad_input_are_errors() {
    let mut b = Builder::default();
    cuboid(&mut b, v3(-10.0, -10.0, 0.0), v3(10.0, 10.0, 10.0));
    let good = Mesh::new(b.vertices.clone(), b.triangles.clone()).unwrap();
    let st = stock(20.0, 10.0);
    let c = ctx(st, Cutter::Ball { d: 6.0 }, step(2.0));
    let w = Waterline::default();
    let code_at = |r: Result<Plan, StrategyError>| {
        let e = r.unwrap_err();
        (e.code, e.pointer)
    };
    let op = "/setups/0/operations/0";

    // An open mesh: one triangle less.
    let open = Mesh::new(b.vertices.clone(), b.triangles[1..].to_vec()).unwrap();
    assert_eq!(
        code_at(super::plan(&w, &c, &open)),
        (code::INVALID_VALUE, format!("{op}/geometry/part"))
    );
    // Nothing with area.
    let flat = Mesh::new(vec![v3(0.0, 0.0, 1.0); 3], vec![[0, 1, 2]]).unwrap();
    assert_eq!(code_at(super::plan(&w, &c, &flat)).0, code::INVALID_VALUE);

    // Another tool axis.
    let mut tilted = c.clone();
    tilted.tool_axis = ToolAxis::Fixed([1.0, 0.0, 0.0]);
    assert_eq!(
        code_at(super::plan(&w, &tilted, &good)).0,
        code::UNSUPPORTED_AXIS_MODE
    );
    // A face selection whose faces the caller did not give (M2h.12, `tests_faces`), and a
    // selection of 2D geometry.
    let mut sel = c.clone();
    sel.select = Selection::Faces(vec![0]);
    assert_eq!(
        code_at(super::plan(&w, &sel, &good)),
        (code::INVALID_VALUE, format!("{op}/geometry/select/faces"))
    );
    sel.select = Selection::Curves(vec![0]);
    assert_eq!(
        code_at(super::plan(&w, &sel, &good)),
        (code::UNSUPPORTED, format!("{op}/geometry/select/curves"))
    );
    // Bad heights.
    for (heights, field) in [
        (step(0.0), "/heights/step_down"),
        (step(f64::NAN), "/heights/step_down"),
        (step(41.0), "/heights/step_down"),
        (
            Heights {
                allowance_xy: Some(f64::NAN),
                ..step(2.0)
            },
            "/heights/allowance_xy",
        ),
        (
            Heights {
                allowance_z: Some(-1.0),
                ..step(2.0)
            },
            "/heights/allowance_z",
        ),
        (
            Heights {
                bottom: Some(-1.0),
                ..step(2.0)
            },
            "/heights/bottom",
        ),
        (
            Heights {
                bottom: Some(5.0),
                top: Some(4.0),
                ..step(2.0)
            },
            "/heights/bottom",
        ),
        (
            Heights {
                top: Some(f64::INFINITY),
                ..step(2.0)
            },
            "/heights/top",
        ),
    ] {
        let mut bad = c.clone();
        bad.heights = heights;
        assert_eq!(
            code_at(super::plan(&w, &bad, &good)),
            (code::INVALID_VALUE, format!("{op}{field}")),
            "{heights:?}"
        );
    }
    // Deeper than the stickout; deeper than the flutes with a wider shank.
    let mut deep = c.clone();
    deep.tool.stickout = 8.0;
    assert_eq!(
        code_at(super::plan(&w, &deep, &good)).0,
        code::INVALID_VALUE
    );
    let mut shank = c.clone();
    shank.tool.flute_length = 8.0;
    shank.tool.shank_d = 8.0;
    assert_eq!(
        code_at(super::plan(&w, &shank, &good)),
        (code::UNSUPPORTED, format!("{op}/tool"))
    );
    // A part beside the stock: no loop meets it.
    let mut far = Builder::default();
    cuboid(&mut far, v3(100.0, 100.0, 0.0), v3(110.0, 110.0, 5.0));
    assert_eq!(
        code_at(super::plan(&w, &c, &far.mesh())),
        (code::NOTHING_TO_CUT, format!("{op}/geometry"))
    );
}

/// A plate `[-20, 20]² × [0, 2]` with a square pocket of `side` in a block up to z = 10.
pub(super) fn square_pocket(side: f64) -> Mesh {
    let s = side / 2.0;
    let mut b = Builder::default();
    cuboid(&mut b, v3(-20.0, -20.0, 0.0), v3(20.0, 20.0, 2.0));
    for (x0, x1, y0, y1) in [
        (-18.0, -s, -18.0, 18.0),
        (s, 18.0, -18.0, 18.0),
        (-s, s, -18.0, -s),
        (-s, s, s, 18.0),
    ] {
        cuboid(&mut b, v3(x0, y0, 2.0), v3(x1, y1, 10.0));
    }
    b.mesh()
}

/// The loop of `plan` at height `z` that lies inside the square pocket of `side`.
pub(super) fn pocket_loop(plan: &Plan, z: f64, side: f64) -> Vec<Vec2> {
    let levels = rings_by_level(plan);
    let (_, rings) = levels.iter().find(|l| (l.0 - z).abs() < 1e-9).unwrap();
    let inner: Vec<&Vec<Vec2>> = rings
        .iter()
        .filter(|r| {
            r.iter()
                .all(|p| p.x.abs() < side / 2.0 && p.y.abs() < side / 2.0)
        })
        .collect();
    assert_eq!(inner.len(), 1, "side {side} z = {z}");
    inner[0].clone()
}

#[test]
fn a_wall_the_vertex_cutters_width_from_a_line_of_the_net_is_followed() {
    // A 20 mm pocket under a 6 mm flat end mill in a 40 mm stock: the net's line y = 6.998 is
    // free for the tool, whose centre may go up to 7, but lies on the boundary of the vertex
    // cutter (radius 3.002) against the wall at y = 10. A vertex for the crossing of that line
    // with the wall at x = -10 was searched along the line only, where no step leaves that
    // boundary, and the plan was refused as "finer than the margin".
    let part = square_pocket(20.0);
    let heights = Heights {
        top: Some(10.0),
        bottom: Some(2.0),
        step_down: Some(4.0),
        ..Heights::default()
    };
    let c = ctx(stock(20.0, 10.0), Cutter::Flat { d: 6.0 }, heights);
    let plan = super::plan(&Waterline::default(), &c, &part).unwrap();
    for z in [6.0, 2.0 + Z_MARGIN] {
        // Each wall is followed at the radius and the margins.
        let ring = pocket_loop(&plan, z, 20.0);
        for wall in [
            Vec2::new(1.0, 0.0),
            Vec2::new(-1.0, 0.0),
            Vec2::new(0.0, 1.0),
            Vec2::new(0.0, -1.0),
        ] {
            let far = ring.iter().map(|p| p.dot(wall)).fold(f64::MIN, f64::max);
            assert!((far - 6.9975).abs() < 0.001, "z = {z} {wall}: {far}");
        }
    }
    assert_safe_and_tight(&part, &Cutter::Flat { d: 6.0 }, &plan, 0.0);
}

#[test]
fn pockets_with_walls_on_and_beside_the_nets_lines_all_get_their_loop() {
    // Pocket sizes in steps of 0.5 µm across the 4 µm in which a line of the net lies between
    // the tool's boundary and the vertex cutter's (sides from 19.9965 to 20 mm were refused),
    // and one spacing further, where the next line does; three cutters. Every plan has the
    // pocket's loop on both levels, of the area of the vertex cutter's square (the loop
    // reaches its corners, `tests_corners`).
    let heights = Heights {
        top: Some(10.0),
        bottom: Some(2.0),
        step_down: Some(4.0),
        ..Heights::default()
    };
    let mut plans = 0;
    for base in [20.0, 21.5] {
        for k in -10..=3 {
            let side = base + k as f64 * 0.0005;
            let part = square_pocket(side);
            for cutter in [
                Cutter::Flat { d: 6.0 },
                Cutter::Ball { d: 6.0 },
                Cutter::Bull { d: 6.0, r: 1.0 },
            ] {
                let c = ctx(stock(20.0, 10.0), cutter, heights);
                let plan = match super::plan(&Waterline::default(), &c, &part) {
                    Ok(plan) => plan,
                    Err(e) => panic!("side {side} {cutter:?}: {e:?}"),
                };
                let full = (side - 6.004) * (side - 6.004);
                for z in [6.0, 2.0 + Z_MARGIN] {
                    let a = area(&pocket_loop(&plan, z, side)).abs();
                    assert!(
                        a <= full + 1e-6 && a > full - 0.01,
                        "side {side} {cutter:?}: {a}"
                    );
                }
                if k % 5 == 0 {
                    assert_safe_and_tight(&part, &cutter, &plan, 0.0);
                }
                plans += 1;
            }
        }
    }
    assert_eq!(plans, 84);
}

#[test]
fn the_plan_is_deterministic() {
    let part = height_field(15.0, 30, |x, y| {
        2.0 + 6.0 / (1.0 + (x * x + y * y) / 30.0) + 0.5 * m::cos(0.6 * x + 0.3 * y)
    });
    let st = stock(16.0, 9.0);
    for cutter in [
        Cutter::Flat { d: 6.0 },
        Cutter::Ball { d: 6.0 },
        Cutter::Bull { d: 6.0, r: 1.0 },
    ] {
        let mut c = ctx(st, cutter, step(1.5));
        c.wants_leads = true;
        let a = super::plan(&Waterline::default(), &c, &part).unwrap();
        let copy = Mesh::new(part.vertices().to_vec(), part.triangles().to_vec()).unwrap();
        let b = super::plan(&Waterline::default(), &c.clone(), &copy).unwrap();
        assert_eq!(a, b);
        assert!(!a.toolpath.chains.is_empty());
    }
}

#[test]
fn a_peak_finer_than_the_net_gets_a_loop_or_an_info_never_nothing() {
    // A plate with a peak 0.01 mm high on 0.5 mm cells; at a level 0.006 below the peak the ball
    // is blocked within 0.2 mm of it only, less than the net's spacing.
    let (mut looped, mut told_some) = (0, 0);
    for (px, py) in [(0.0, 0.0), (0.5, 0.0), (0.5, 0.5), (-3.0, 2.5), (4.5, -1.0)] {
        let part = height_field(10.0, 40, |x, y| {
            if (x - px).abs() < 1e-9 && (y - py).abs() < 1e-9 {
                10.01
            } else if x >= 7.0 {
                // A plateau the level has a loop round, so the plan has something to cut.
                10.5
            } else {
                10.0
            }
        });
        let heights = Heights {
            top: Some(10.01),
            bottom: Some(10.004),
            step_down: Some(0.5),
            ..Heights::default()
        };
        let c = ctx(stock(11.0, 10.6), Cutter::Ball { d: 6.0 }, heights);
        match super::plan(&Waterline::default(), &c, &part) {
            Ok(plan) => {
                let around = plan.toolpath.chains.iter().any(|ch| {
                    let ring: Vec<Vec2> = ch.points.iter().map(|p| p.xy()).collect();
                    slice::inside_even_odd(&[ring], Vec2::new(px, py))
                });
                let told = plan.diagnostics.iter().any(|d| {
                    d.code == code::SMALL_FEATURE
                        && d.severity == Severity::Info
                        && d.message.contains(&format!("({}, {})", num(px), num(py)))
                });
                assert!(around || told, "({px}, {py}): {:?}", plan.diagnostics);
                looped += usize::from(around);
                told_some += usize::from(told);
                assert_safe_and_tight(&part, &Cutter::Ball { d: 6.0 }, &plan, 0.0);
            }
            Err(e) => panic!("{e:?}"),
        }
    }
    // Both cases occur among these placements of the peak against the net.
    assert!(looped > 0 && told_some > 0, "{looped} {told_some}");
}

#[test]
fn a_loop_leaving_the_slope_region_becomes_open_pieces_with_the_crossing_moves() {
    let ring: Vec<Vec2> = (0..8).map(|i| Vec2::new(i as f64, 0.0)).collect();
    let p = |ix: &[usize]| -> Vec<Vec2> { ix.iter().map(|&i| ring[i]).collect() };
    let flags = |s: &str| s.chars().map(|c| c == 'x').collect::<Vec<bool>>();
    assert_eq!(
        pieces(&ring, &flags("xxxxxxxx")),
        vec![(ring.clone(), true)]
    );
    assert!(pieces(&ring, &flags("........")).is_empty());
    // One run in the middle: with its neighbours, in the loop's direction.
    assert_eq!(
        pieces(&ring, &flags("..xx....")),
        vec![(p(&[1, 2, 3, 4]), false)]
    );
    // A run across the loop's start is one piece, and a single vertex inside keeps both moves.
    assert_eq!(
        pieces(&ring, &flags("x....x.x")),
        vec![(p(&[4, 5, 6]), false), (p(&[6, 7, 0, 1]), false)]
    );
}

#[test]
fn a_slope_limit_keeps_the_levels_whose_loops_touch_steep_facets() {
    // A hemisphere R25, a ball R3: a loop's ball touches the sphere where the line from the
    // centre to the ball's centre meets it, at the angle φ from the pole with
    // sin φ = r / 28 (r the loop's radius about the axis). From 45° on, a loop is kept when its
    // ball comes within the face band (the step down, 2.5 mm) of a facet at 45° or steeper
    // (D160): on this sphere down to about φ = 36.6° (the ball and the sphere part by about
    // 28 · 25 / (2 · 3) · Δφ² at Δφ from the contact). The kept loops are the unlimited plan's,
    // unchanged, and a loop that touches only shallow facets is left out, as a footprint over
    // the steep facets kept it.
    let part = hemisphere(25.0, 64, 16);
    let c = ctx(stock(30.0, 26.0), Cutter::Ball { d: 6.0 }, step(2.5));
    let full = super::plan(&Waterline::default(), &c, &part).unwrap();
    let steep = Waterline {
        slope: Some(Slope {
            min_deg: Some(45.0),
            max_deg: None,
        }),
        ..Waterline::default()
    };
    let p = super::plan(&steep, &c, &part).unwrap();
    assert!(p.toolpath.chains.len() < full.toolpath.chains.len());
    assert!(!p.toolpath.chains.is_empty());
    // The same loop, perhaps entered at another vertex (the first kept loop starts where no
    // loop ended before it).
    // (Its vertices: every point but the closing one and the exit.)
    let same = |a: &Chain, b: &Chain| {
        a.points.len() == b.points.len()
            && a.points[..a.points.len() - 2]
                .iter()
                .all(|q| b.points.contains(q))
    };
    // The angle of a loop's contact from the pole, in degrees.
    let phi = |ch: &Chain| {
        let s = (ch.points[0].xy().length() / 28.0).min(1.0);
        m::atan2(s, (1.0 - s * s).sqrt()).to_degrees()
    };
    for ch in &p.toolpath.chains {
        assert!(
            full.toolpath.chains.iter().any(|f| same(ch, f)),
            "{:?}",
            ch.points.first()
        );
        assert!(phi(ch) >= 36.0, "{}", phi(ch));
    }
    // The full plan's loops that touch steep facets are all kept; those that touch the sphere
    // more than the band above 45° are not.
    let mut dropped = 0;
    for ch in &full.toolpath.chains {
        let kept = p.toolpath.chains.iter().any(|q| same(q, ch));
        if phi(ch) >= 45.0 {
            assert!(kept, "{}", phi(ch));
        }
        if phi(ch) < 35.0 {
            assert!(!kept, "{}", phi(ch));
            dropped += 1;
        }
    }
    assert!(dropped >= 2, "{dropped}");
    // No facet is vertical (the base disc faces down): a range without facets is an error.
    let none = Waterline {
        slope: Some(Slope {
            min_deg: Some(90.0),
            max_deg: None,
        }),
        ..Waterline::default()
    };
    let e = super::plan(&none, &c, &part).unwrap_err();
    assert_eq!(e.code, code::NOTHING_TO_CUT, "{e:?}");
}

/// The owner's ruler (D160): a bar 10 mm long, flat on top at z = 3 for |x| < 7, two planar
/// slopes of about 16° down to z = 1 at |x| = 14, vertical sides to its base. A waterline up to
/// 45° keeps the loops whose ball touches the slopes; beside the sides the ball touches only the
/// slopes' foot edge, which the sides share, and is left out. A footprint over the slopes kept
/// those loops down to the stock bottom: a slot round the bar.
#[test]
fn a_slope_limited_waterline_cuts_no_slot_beside_the_part() {
    let section = [
        (14.0, 0.0),
        (-14.0, 0.0),
        (-14.0, 1.0),
        (-7.0, 3.0),
        (7.0, 3.0),
        (14.0, 1.0),
    ];
    let mut b = Builder::default();
    let a: Vec<u32> = section.iter().map(|&(x, z)| b.v(v3(x, 0.0, z))).collect();
    let e: Vec<u32> = section.iter().map(|&(x, z)| b.v(v3(x, 10.0, z))).collect();
    for k in 0..6 {
        let j = (k + 1) % 6;
        b.quad(a[k], a[j], e[j], e[k]);
    }
    for k in 1..5 {
        b.tri(a[0], a[k + 1], a[k]);
        b.tri(e[0], e[k], e[k + 1]);
    }
    let part = b.mesh();
    let stock = Aabb3 {
        min: v3(-16.0, -2.0, 0.0),
        max: v3(16.0, 12.0, 3.0),
    };
    let c = ctx(stock, Cutter::Ball { d: 6.0 }, step(0.5));
    let shallow = Waterline {
        slope: Some(Slope {
            min_deg: None,
            max_deg: Some(45.0),
        }),
        ..Waterline::default()
    };
    let full = super::plan(&Waterline::default(), &c, &part).unwrap();
    assert!(
        full.toolpath
            .chains
            .iter()
            .any(|ch| ch.points.iter().any(|q| q.z < 0.5)),
        "the whole part's waterline runs round the sides"
    );
    let p = super::plan(&shallow, &c, &part).unwrap();
    let theta = m::atan2(2.0, 7.0);
    let low = 1.0 - 3.0 * (1.0 - m::cos(theta));
    let mut cut = 0;
    for ch in &p.toolpath.chains {
        // The cuts: every point but the exit up.
        for q in &ch.points[..ch.points.len() - 1] {
            assert!(
                q.z >= low - 0.01,
                "{q} below the foot of the slopes ({low})"
            );
            cut += 1;
        }
    }
    assert!(cut > 0);
}

/// A vertical wall above a slope in the range (D160): a prism whose section rises from a 15°
/// slope (z 0.64 at x = −20 to 6 at x = 0) up a vertical wall to a flat top at z = 15. Limited to
/// 10°–20°, the waterline finishes the wall only within its band (the step down) above the
/// slope, where its cutter comes within the band of the slope's facets; above that the wall's
/// loops are left out, as is the top.
/// D166: in a stock no wider than the ruler bar, the waterline's loops whose ball rolls over
/// the slopes' foot edge beside the walls are over air, and kept.
#[test]
fn a_waterline_roll_off_over_air_is_kept() {
    let section = [
        (14.0, 0.0),
        (-14.0, 0.0),
        (-14.0, 1.0),
        (-7.0, 3.0),
        (7.0, 3.0),
        (14.0, 1.0),
    ];
    let mut b = Builder::default();
    let a: Vec<u32> = section.iter().map(|&(x, z)| b.v(v3(x, 0.0, z))).collect();
    let e: Vec<u32> = section.iter().map(|&(x, z)| b.v(v3(x, 10.0, z))).collect();
    for k in 0..6 {
        let j = (k + 1) % 6;
        b.quad(a[k], a[j], e[j], e[k]);
    }
    for k in 1..5 {
        b.tri(a[0], a[k + 1], a[k]);
        b.tri(e[0], e[k], e[k + 1]);
    }
    let part = b.mesh();
    let stock = Aabb3 {
        min: v3(-14.0, 0.0, 0.0),
        max: v3(14.0, 10.0, 3.0),
    };
    let c = ctx(stock, Cutter::Ball { d: 6.0 }, step(0.5));
    let shallow = Waterline {
        slope: Some(Slope {
            min_deg: None,
            max_deg: Some(45.0),
        }),
        ..Waterline::default()
    };
    let full = super::plan(&Waterline::default(), &c, &part).unwrap();
    assert!(
        full.toolpath
            .chains
            .iter()
            .any(|ch| ch.points.iter().any(|q| q.z < 0.5)),
        "the whole part's waterline runs round the sides"
    );
    let p = super::plan(&shallow, &c, &part).unwrap();
    let theta = m::atan2(2.0, 7.0);
    let low = 1.0 - 3.0 * (1.0 - m::cos(theta));
    // Beside the walls the ball rolls over the slopes' foot edge, over air (D166): kept below
    // the foot of the slopes.
    let rolled = p
        .toolpath
        .chains
        .iter()
        .flat_map(|ch| ch.points[..ch.points.len() - 1].iter().copied())
        .filter(|q| q.z < low - 0.01)
        .count();
    assert!(rolled > 0);
}

#[test]
fn a_wall_above_a_slope_in_range_is_finished_only_within_the_band() {
    let section = [
        (20.0, 0.0),
        (-20.0, 0.0),
        (-20.0, 6.0 - 20.0 * m::tan(m::deg_to_rad(15.0))),
        (0.0, 6.0),
        (0.0, 15.0),
        (20.0, 15.0),
    ];
    let mut b = Builder::default();
    let a: Vec<u32> = section.iter().map(|&(x, z)| b.v(v3(x, 0.0, z))).collect();
    let e: Vec<u32> = section.iter().map(|&(x, z)| b.v(v3(x, 10.0, z))).collect();
    for k in 0..6 {
        let j = (k + 1) % 6;
        b.quad(a[k], a[j], e[j], e[k]);
    }
    for k in 1..5 {
        b.tri(a[0], a[k + 1], a[k]);
        b.tri(e[0], e[k], e[k + 1]);
    }
    let part = b.mesh();
    let stock = Aabb3 {
        min: v3(-20.0, 0.0, 0.0),
        max: v3(20.0, 10.0, 15.0),
    };
    let c = ctx(stock, Cutter::Ball { d: 6.0 }, step(0.5));
    let w = Waterline {
        slope: Some(Slope {
            min_deg: Some(10.0),
            max_deg: Some(20.0),
        }),
        ..Waterline::default()
    };
    let p = super::plan(&w, &c, &part).unwrap();
    let band = super::faces::band(0.5, 3.0);
    let (mut on_wall, mut on_slope) = (0, 0);
    for ch in &p.toolpath.chains {
        for q in &ch.points[..ch.points.len() - 1] {
            // Beside the wall: the ball's centre within its radius (and the loops' margins)
            // of the wall's plane, the slope's top at z = 6 below it.
            if q.x > -3.1 && q.x < 0.0 && q.y > 0.5 && q.y < 9.5 {
                assert!(q.z <= 6.0 + band + 1e-6, "{q} on the wall above the band");
                on_wall += 1;
            } else if q.x < -4.0 {
                on_slope += 1;
            }
        }
    }
    assert!(on_slope > 0 && on_wall > 0, "{on_slope} {on_wall}");
}

#[test]
fn a_slope_limit_up_to_vertical_keeps_the_loops_around_vertical_walls() {
    // A box: its walls are vertical, 90° by D53 and so in every range that reaches 90°. A
    // cutter beside a vertical wall touches it on the rim of its footprint, and its loop lies
    // up to two wall margins outside the exact contour (the module note), where a drop of the
    // cutter lands below the level: the face band's test reads the wall (`crate::slope`), so
    // the walls are finished, never `nothing_to_cut`.
    let mut b = Builder::default();
    cuboid(&mut b, v3(-10.0, -10.0, 0.0), v3(10.0, 10.0, 10.0));
    let part = b.mesh();
    for (cutter, a) in [
        (Cutter::Flat { d: 6.0 }, None),
        (Cutter::Flat { d: 6.0 }, Some(0.3)),
        (Cutter::Ball { d: 6.0 }, None),
        (Cutter::Bull { d: 6.0, r: 1.0 }, None),
    ] {
        let heights = Heights {
            allowance_xy: a,
            allowance_z: a,
            ..step(2.0)
        };
        let c = ctx(stock(20.0, 10.0), cutter, heights);
        let full = super::plan(&Waterline::default(), &c, &part).unwrap();
        for min in [0.0, 45.0, 90.0] {
            let steep = Waterline {
                slope: Some(Slope {
                    min_deg: Some(min),
                    max_deg: None,
                }),
                ..Waterline::default()
            };
            let p = super::plan(&steep, &c, &part).unwrap();
            // Each level's loop, the same points whichever vertex enters it (each but the
            // closing one and the exit). A ball whose centre lies above the box's top touches
            // only the top's edge, which the top (0°) shares: that level's loop is out of every
            // range above 0° (D160); the others touch the walls.
            let loops = |plan: &Plan| -> Vec<(i64, Vec<Vec3>)> {
                let mut v: Vec<(i64, Vec<Vec3>)> = plan
                    .toolpath
                    .chains
                    .iter()
                    .map(|ch| {
                        let mut pts = ch.points[..ch.points.len() - 2].to_vec();
                        pts.sort_by(|a, b| a.x.total_cmp(&b.x).then(a.y.total_cmp(&b.y)));
                        ((ch.points[0].z * 1000.0).round() as i64, pts)
                    })
                    .collect();
                v.sort_by_key(|l| l.0);
                v
            };
            let mut expected = loops(&full);
            if matches!(cutter, Cutter::Ball { .. }) && min > 0.0 {
                expected.retain(|l| l.0 != 8000);
            }
            assert_eq!(loops(&p), expected, "{cutter:?} {min}");
        }
        // A range that ends below vertical holds only the top (0°): the walls' loops go.
        let shallow = Waterline {
            slope: Some(Slope {
                min_deg: None,
                max_deg: Some(45.0),
            }),
            ..Waterline::default()
        };
        if let Ok(p) = super::plan(&shallow, &c, &part) {
            assert!(p.toolpath.chains.len() <= full.toolpath.chains.len());
        }
    }
}

// ---- Several cores (M2e.12) ----

#[test]
fn the_loops_are_the_same_on_any_number_of_threads() {
    // A freeform bump with ripples, three cutters, leads, climb and conventional, levels at the
    // flats, a slope limit (open pieces), and a pocket with an island.
    let part = height_field(15.0, 30, |x, y| {
        2.0 + 6.0 / (1.0 + (x * x + y * y) / 30.0) + 0.5 * m::cos(0.6 * x + 0.3 * y)
    });
    let st = stock(16.0, 9.0);
    for (cutter, direction) in [
        (Cutter::Flat { d: 6.0 }, CutDirection::Climb),
        (Cutter::Ball { d: 6.0 }, CutDirection::Conventional),
        (Cutter::Bull { d: 6.0, r: 1.0 }, CutDirection::Climb),
    ] {
        let mut c = ctx(st, cutter, step(1.0));
        c.wants_leads = true;
        let mut w = Waterline {
            direction,
            ..Waterline::default()
        };
        let p = crate::par::testing::same_on_any_threads(|| super::plan(&w, &c, &part)).unwrap();
        assert!(p.toolpath.chains.len() > 5);
        w.slope = Some(Slope {
            min_deg: Some(30.0),
            max_deg: None,
        });
        crate::par::testing::same_on_any_threads(|| super::plan(&w, &c, &part)).unwrap();
        // With keep-down links (M2g.1).
        c.keep_down = true;
        let p = crate::par::testing::same_on_any_threads(|| super::plan(&w, &c, &part)).unwrap();
        assert!(!p.toolpath.links.is_empty());
    }
    let island = pocket_with_island();
    let c = ctx(stock(25.0, 10.0), Cutter::Flat { d: 4.0 }, step(2.0));
    let w = Waterline {
        flat_levels: true,
        ..Waterline::default()
    };
    crate::par::testing::same_on_any_threads(|| super::plan(&w, &c, &island)).unwrap();
    // Room between the net's nodes (a turned slot the tool just fits), and space out of reach.
    for width in [6.4, 5.0] {
        let slot = slotted(width, 30.0);
        let c = ctx(stock(20.0, 10.0), Cutter::Ball { d: 6.0 }, slot_heights());
        let p = crate::par::testing::same_on_any_threads(|| super::plan(&w, &c, &slot)).unwrap();
        assert_eq!(warnings(&p).len(), usize::from(width < 6.0));
    }
}

#[test]
fn on_one_thread_a_cancel_stops_the_waterline_at_its_checkpoint() {
    let part = hemisphere(10.0, 48, 12);
    let c = ctx(stock(14.0, 12.0), Cutter::Ball { d: 6.0 }, step(2.0));
    let n = crate::par::testing::cancels_where_counted(&c, |c| {
        super::plan(&Waterline::default(), c, &part)
    });
    assert!(n > 10, "{n}");
}

/// A level's contours check the token before each row of the net's cells and before each
/// crossing they locate: both checkpoints are reached, a cancel at a spread of them stops the
/// plan there, and the retry plans what an uncancelled run plans (M2e.9).
#[test]
fn a_cancel_inside_a_levels_contours_stops_the_waterline() {
    let part = hemisphere(10.0, 48, 12);
    let c = ctx(stock(14.0, 12.0), Cutter::Ball { d: 6.0 }, step(2.0));
    let inside = crate::par::testing::cancels_inside(&c, &["waterline/net.rs"], |c| {
        super::plan(&Waterline::default(), c, &part)
    });
    let mut lines = inside.clone();
    lines.sort();
    lines.dedup();
    // The row checkpoint and the crossing checkpoint.
    assert_eq!(lines.len(), 2, "{lines:?}");
    assert!(inside.len() > 100, "{}", inside.len());
}

/// A prism over the convex polygon `poly` (counter-clockwise) from `z0` to `z1`, faces outwards.
pub(super) fn prism(b: &mut Builder, poly: &[Vec2], z0: f64, z1: f64) {
    let n = poly.len();
    let low: Vec<u32> = poly.iter().map(|p| b.v(v3(p.x, p.y, z0))).collect();
    let top: Vec<u32> = poly.iter().map(|p| b.v(v3(p.x, p.y, z1))).collect();
    for k in 1..n - 1 {
        b.tri(top[0], top[k], top[k + 1]);
        b.tri(low[0], low[k + 1], low[k]);
    }
    for k in 0..n {
        let j = (k + 1) % n;
        b.quad(low[k], low[j], top[j], top[k]);
    }
}

/// The rectangle `[x0, x1] × [y0, y1]` turned by `deg` degrees about the origin.
fn turned(x0: f64, x1: f64, y0: f64, y1: f64, deg: f64) -> Vec<Vec2> {
    let (s, c) = (m::sin(deg.to_radians()), m::cos(deg.to_radians()));
    [(x0, y0), (x1, y0), (x1, y1), (x0, y1)]
        .iter()
        .map(|&(x, y)| Vec2::new(c * x - s * y, s * x + c * y))
        .collect()
}

/// A plate `[-20, 20]² × [0, 2]` with two blocks up to z = 10 that leave a slot `width` wide
/// along the y axis between them, 20 mm long and open at both ends, all turned by `deg`.
pub(super) fn slotted(width: f64, deg: f64) -> Mesh {
    let mut b = Builder::default();
    cuboid(&mut b, v3(-20.0, -20.0, 0.0), v3(20.0, 20.0, 2.0));
    prism(
        &mut b,
        &turned(-12.0, -width / 2.0, -10.0, 10.0, deg),
        2.0,
        10.0,
    );
    prism(
        &mut b,
        &turned(width / 2.0, 12.0, -10.0, 10.0, deg),
        2.0,
        10.0,
    );
    b.mesh()
}

pub(super) fn slot_heights() -> Heights {
    Heights {
        top: Some(10.0),
        bottom: Some(2.0),
        step_down: Some(4.0),
        ..Heights::default()
    }
}

/// The chain points of `plan` at height `z` whose position in the slot's frame (turned back by
/// `deg`) lies within `half` of the slot's axis and `along` of its middle.
fn in_slot(plan: &Plan, z: f64, deg: f64, half: f64, along: f64) -> Vec<Vec2> {
    let (s, c) = (m::sin(deg.to_radians()), m::cos(deg.to_radians()));
    plan.toolpath
        .chains
        .iter()
        .flat_map(|ch| ch.points.iter())
        .filter(|p| (p.z - z).abs() < 1e-9)
        .map(|p| Vec2::new(c * p.x + s * p.y, -s * p.x + c * p.y))
        .filter(|q| q.x.abs() <= half && q.y.abs() <= along)
        .collect()
}

#[test]
fn a_slot_narrower_than_the_net_spacing_gets_its_loops() {
    // The tool (6 mm) fits the 6.4 mm slot with 0.4 mm to spare, about half the net's spacing
    // (0.75 mm): along the axes no node of the net lies in that room, turned some do.
    for cutter in [
        Cutter::Flat { d: 6.0 },
        Cutter::Ball { d: 6.0 },
        Cutter::Bull { d: 6.0, r: 1.0 },
    ] {
        for deg in [0.0, 90.0, 30.0] {
            let part = slotted(6.4, deg);
            let c = ctx(stock(20.0, 10.0), cutter, slot_heights());
            let plan = super::plan(&Waterline::default(), &c, &part).unwrap();
            assert!(
                !plan
                    .diagnostics
                    .iter()
                    .any(|d| d.severity == Severity::Warning),
                "{cutter:?} {deg}: {:?}",
                plan.diagnostics
            );
            for z in [6.0, 2.0 + Z_MARGIN] {
                // Both walls are followed along the whole slot: at every millimetre along it a
                // point of a loop lies within 1 mm, on either side of the axis.
                let pts = in_slot(&plan, z, deg, 0.2, 10.5);
                assert!(!pts.is_empty(), "{cutter:?} {deg} z = {z}");
                for side in [-1.0, 1.0] {
                    for k in -9..=9 {
                        let y = k as f64;
                        assert!(
                            pts.iter()
                                .any(|q| (q.y - y).abs() <= 1.0
                                    && (q.x * side - 0.197).abs() < 0.002),
                            "{cutter:?} {deg} z = {z}: no loop at {y} on side {side}"
                        );
                    }
                }
            }
            assert_safe_and_tight(&part, &cutter, &plan, 0.0);
        }
    }
}

pub(super) fn warnings(plan: &Plan) -> Vec<&Diagnostic> {
    plan.diagnostics
        .iter()
        .filter(|d| d.severity == Severity::Warning)
        .collect()
}

#[test]
fn a_slot_the_tool_does_not_fit_is_a_warning_with_its_place_and_levels() {
    // 4 mm, the tool's exact 6 mm, and 6.003 mm, which the tool fits but not its margins: no
    // loop enters the slot, and one warning names it over both levels.
    for width in [4.0, 6.0, 6.003] {
        let part = slotted(width, 0.0);
        let c = ctx(stock(20.0, 10.0), Cutter::Flat { d: 6.0 }, slot_heights());
        let plan = super::plan(&Waterline::default(), &c, &part).unwrap();
        for z in [6.0, 2.0 + Z_MARGIN] {
            assert!(in_slot(&plan, z, 0.0, 1.0, 6.5).is_empty(), "{width}");
        }
        let w = warnings(&plan);
        assert_eq!(w.len(), 1, "{width}: {:?}", plan.diagnostics);
        assert_eq!(w[0].code, code::UNREACHABLE);
        assert_eq!(w[0].pointer, "/setups/0/operations/0/geometry");
        assert!(
            w[0].message.contains("narrower than the tool")
                && w[0].message.contains("on the levels from z = 6 to 2"),
            "{width}: {}",
            w[0].message
        );
        // The place lies in the slot.
        let at: Vec<f64> = w[0]
            .message
            .split(['(', ')'])
            .nth(1)
            .unwrap()
            .split(", ")
            .map(|v| v.parse().unwrap())
            .collect();
        assert!(at[0].abs() <= width / 2.0 && at[1].abs() <= 10.0, "{at:?}");
        assert_safe_and_tight(&part, &Cutter::Flat { d: 6.0 }, &plan, 0.0);
    }
}

#[test]
fn a_pocket_the_tool_just_fits_gets_a_closed_loop() {
    // A square pocket of 6.4 mm for the 6 mm tool: its free space, 0.4 mm a side, holds no
    // node of the net.
    let mut b = Builder::default();
    cuboid(&mut b, v3(-20.0, -20.0, 0.0), v3(20.0, 20.0, 2.0));
    for (x0, x1, y0, y1) in [
        (-12.0, -3.2, -12.0, 12.0),
        (3.2, 12.0, -12.0, 12.0),
        (-3.2, 3.2, -12.0, -3.2),
        (-3.2, 3.2, 3.2, 12.0),
    ] {
        prism(&mut b, &turned(x0, x1, y0, y1, 0.0), 2.0, 10.0);
    }
    let part = b.mesh();
    for cutter in [Cutter::Flat { d: 6.0 }, Cutter::Ball { d: 6.0 }] {
        let c = ctx(stock(20.0, 10.0), cutter, slot_heights());
        let plan = super::plan(&Waterline::default(), &c, &part).unwrap();
        assert!(warnings(&plan).is_empty(), "{:?}", plan.diagnostics);
        // (The level z = 2 lies below what the tool reaches on the floor at 2.)
        let levels = rings_by_level(&plan);
        for z in [6.0, 2.0 + Z_MARGIN] {
            let (_, rings) = levels.iter().find(|l| (l.0 - z).abs() < 1e-9).unwrap();
            let inner: Vec<&Vec<Vec2>> = rings
                .iter()
                .filter(|r| r.iter().all(|p| p.x.abs() < 1.0 && p.y.abs() < 1.0))
                .collect();
            assert_eq!(inner.len(), 1, "{cutter:?} z = {z}");
            // The square of the tool's centres, 0.4 mm less the margins a side, corners
            // included (the finer net alone left it 4 % small).
            let a = area(inner[0]).abs();
            assert!(
                a > 0.396 * 0.396 - 1e-4 && a < 0.396 * 0.396 + 1e-6,
                "{cutter:?} z = {z}: {a}"
            );
        }
        assert_safe_and_tight(&part, &cutter, &plan, 0.0);
    }
}

#[test]
fn a_search_that_runs_out_of_drops_says_where() {
    // A slot 6.0045 mm wide leaves the vertex cutter 0.0005 mm, less than the search resolves:
    // every cell along it is split down to the smallest squares, more than a level's budget.
    let part = slotted(6.0045, 0.0);
    let c = ctx(stock(20.0, 10.0), Cutter::Flat { d: 6.0 }, slot_heights());
    let plan = super::plan(&Waterline::default(), &c, &part).unwrap();
    let w = warnings(&plan);
    assert!(
        w.iter().any(|d| d.code == code::UNREACHABLE
            && d.message.contains("stopped near")
            && d.message
                .contains(&format!("{} drops", narrow::MAX_SEARCH_DROPS))),
        "{:?}",
        plan.diagnostics
    );
    assert_safe_and_tight(&part, &Cutter::Flat { d: 6.0 }, &plan, 0.0);
}

#[test]
fn parts_the_net_sees_whole_get_no_warning() {
    // Pockets with square corners, a boss, a dome and a freeform bump: nothing lies between
    // the net's nodes or out of the tool's reach, and nothing is said.
    let dome = hemisphere(10.0, 64, 24);
    let bump = height_field(15.0, 30, |x, y| {
        2.0 + 6.0 / (1.0 + (x * x + y * y) / 30.0) + 0.5 * m::cos(0.6 * x + 0.3 * y)
    });
    let island = pocket_with_island();
    for (part, st, heights) in [
        (&island, stock(25.0, 10.0), step(2.0)),
        (&dome, stock(14.0, 10.0), step(1.0)),
        (&bump, stock(16.0, 9.0), step(1.0)),
    ] {
        for cutter in [
            Cutter::Flat { d: 4.0 },
            Cutter::Ball { d: 4.0 },
            Cutter::Bull { d: 4.0, r: 1.0 },
        ] {
            let c = ctx(st, cutter, heights);
            let plan = super::plan(&Waterline::default(), &c, part).unwrap();
            assert!(
                warnings(&plan).is_empty(),
                "{cutter:?}: {:?}",
                plan.diagnostics
            );
        }
    }
    // The pocket's floor between the island and the walls is 5 mm wide: a 6 mm tool does not
    // reach it, and each side of it is named on the floor's level.
    let c = ctx(
        stock(25.0, 10.0),
        Cutter::Bull { d: 6.0, r: 1.0 },
        step(2.0),
    );
    let plan = super::plan(&Waterline::default(), &c, &island).unwrap();
    let w = warnings(&plan);
    assert_eq!(w.len(), 4, "{:?}", plan.diagnostics);
    assert!(w.iter().all(|d| {
        d.code == code::UNREACHABLE
            && d.message
                .contains("on the level z = 4 is narrower than the tool")
    }));
}

#[test]
fn keep_down_links_each_level_to_the_next_along_the_drop_cutter_surface() {
    // The hemisphere R25 and a ball R3 in 10 levels: each level starts at its vertex nearest to
    // where the level above ended, and a link along the drop-cutter surface joins them.
    let big_r = 25.0;
    let part = hemisphere(big_r, 256, 64);
    let mut c = ctx(stock(35.0, 26.0), Cutter::Ball { d: 6.0 }, step(2.5));
    let plain = super::plan(&Waterline::default(), &c, &part).unwrap();
    assert!(plain.toolpath.links.is_empty());
    c.keep_down = true;
    let plan = super::plan(&Waterline::default(), &c, &part).unwrap();
    assert_eq!(plan.toolpath.chains, plain.toolpath.chains);
    let chains = &plan.toolpath.chains;
    assert_eq!(chains.len(), 10);
    let after: Vec<usize> = plan.toolpath.links.iter().map(|l| l.after).collect();
    assert_eq!(after, (0..9).collect::<Vec<_>>());
    let bvh = Bvh::new(&part).unwrap();
    let ball = Cutter::Ball { d: 6.0 };
    let drop = DropCutter::new(&bvh, &ball, UnitVec3::Z).unwrap();
    let surface = |x: f64, y: f64| drop.drop_at(v3(x, y, 0.0)).unwrap().map(|c| c.tip.z);
    for l in &plan.toolpath.links {
        let chain = &chains[l.after];
        // The loop's exit up to the stock top is what the link replaces.
        assert_eq!(l.exit, 1);
        let from = chain.points[chain.points.len() - 2];
        let to = chains[l.after + 1].points[0];
        assert_eq!(l.points.last(), Some(&to));
        // The next level starts near: within the step down's run along the 37°–90° slopes and
        // a vertex spacing.
        assert!((to.xy() - from.xy()).length() < 5.0, "{from} to {to}");
        let mut a = from;
        for &b in &l.points {
            for i in 0..=16 {
                let q = a + (b - a) * (i as f64 / 16.0);
                if let Some(z) = surface(q.x, q.y) {
                    assert!(z - q.z <= 0.002, "{q}: surface at {z}");
                }
            }
            a = b;
        }
    }
}

/// Every link of `plan` stays above the lower of its ends (less the tolerance) and ends on the
/// next chain's start; the number of links.
fn links_bounded(plan: &Plan) -> usize {
    let chains = &plan.toolpath.chains;
    for l in &plan.toolpath.links {
        let c = &chains[l.after];
        let from = c.points[c.points.len() - 1 - l.exit];
        let to = chains[l.after + 1].points[0];
        assert_eq!(l.points.last(), Some(&to));
        let lowest = l.points.iter().map(|q| q.z).fold(f64::INFINITY, f64::min);
        assert!(
            lowest >= from.z.min(to.z) - crate::KEEP_DOWN_BELOW,
            "link after {}: down to {lowest} between {from} and {to}",
            l.after
        );
    }
    plan.toolpath.links.len()
}

#[test]
fn keep_down_never_links_a_wall_down_to_the_floor() {
    // A 16 x 16 x 15 mm boss on a 2 mm plate, step-down 2: beside the vertical walls the
    // drop-cutter surface is the plate, so a link along it from one level to the next would
    // plunge to the plate through the material the levels below have not cut. No link goes
    // below the lower of its ends: each level is linked to the next across at its own height
    // and down one step.
    let part = height_field(20.0, 40, |x, y| {
        if x.abs() < 8.0 && y.abs() < 8.0 {
            17.0
        } else {
            2.0
        }
    });
    for cutter in [Cutter::Ball { d: 6.0 }, Cutter::Flat { d: 6.0 }] {
        let mut c = ctx(stock(20.0, 17.0), cutter, step(2.0));
        c.keep_down = true;
        let plan = super::plan(&Waterline::default(), &c, &part).unwrap();
        assert!(plan.toolpath.chains.len() >= 7, "{cutter:?}");
        assert_eq!(
            links_bounded(&plan),
            plan.toolpath.chains.len() - 1,
            "{cutter:?}"
        );
        // Each link descends at most one step down, from its upper end.
        for l in &plan.toolpath.links {
            let a = plan.toolpath.chains[l.after].points[0].z;
            let b = plan.toolpath.chains[l.after + 1].points[0].z;
            let lowest = l.points.iter().map(|q| q.z).fold(f64::INFINITY, f64::min);
            assert!(
                a.max(b) - lowest <= 2.0 + crate::KEEP_DOWN_BELOW,
                "{cutter:?}: a link from level {a} to {b} down to {lowest}"
            );
        }
    }
}

#[test]
fn hemisphere_links_stay_between_their_levels() {
    let part = hemisphere(25.0, 256, 64);
    let mut c = ctx(stock(35.0, 26.0), Cutter::Ball { d: 6.0 }, step(2.5));
    c.keep_down = true;
    let plan = super::plan(&Waterline::default(), &c, &part).unwrap();
    // Near the equator the sphere is near vertical: the drop-cutter surface just outside the
    // loop at z = 2.5 lies more than the tolerance below it, so the link onto it runs across at
    // z = 5 and straight down instead of along the surface.
    assert_eq!(links_bounded(&plan), 9);
    let across = &plan.toolpath.links[7];
    assert_eq!(across.points.len(), 2);
    assert_eq!(across.points[0].z, plan.toolpath.chains[7].points[0].z);
    assert_eq!(across.points[1], plan.toolpath.chains[8].points[0]);
}

#[test]
fn keep_down_links_only_consecutive_levels_when_a_slope_limit_leaves_levels_out() {
    // A plateau with a steep rim (z 12 to 9 at r 4 to 5), a gentle slope (9 down to 4 at r 12)
    // and a steep foot (4 down to 1 at r 13). Steeper than 60° only, step 1: the loops on the
    // rim and on the foot are kept, the levels between have none, so the last rim loop and the
    // first foot loop are not consecutive levels and get no link, and the info says why.
    let part = height_field(16.0, 128, |x, y| {
        let r = (x * x + y * y).sqrt();
        if r < 4.0 {
            12.0
        } else if r < 5.0 {
            12.0 - 3.0 * (r - 4.0)
        } else if r < 12.0 {
            9.0 - 5.0 * (r - 5.0) / 7.0
        } else if r < 13.0 {
            4.0 - 3.0 * (r - 12.0)
        } else {
            1.0
        }
    });
    let mut c = ctx(stock(16.0, 12.0), Cutter::Ball { d: 2.0 }, step(1.0));
    c.keep_down = true;
    let w = Waterline {
        slope: Some(Slope {
            min_deg: Some(60.0),
            max_deg: None,
        }),
        flat_levels: false,
        ..Waterline::default()
    };
    let plan = super::plan(&w, &c, &part).unwrap();
    links_bounded(&plan);
    let chains = &plan.toolpath.chains;
    for l in &plan.toolpath.links {
        let a = chains[l.after].points[0].z;
        let b = chains[l.after + 1].points[0].z;
        assert!(a - b <= 1.0 + 1e-9, "a link from level {a} to {b}");
    }
    let zs: Vec<f64> = chains.iter().map(|c| c.points[0].z).collect();
    let gap = zs.windows(2).any(|w| w[0] - w[1] > 1.0 + 1e-9);
    assert!(
        gap,
        "the levels between the rim and the foot are kept: {zs:?}"
    );
    let note = plan
        .diagnostics
        .iter()
        .find(|d| d.code == crate::dropcutter::links::KEEP_DOWN_WITHHELD)
        .unwrap_or_else(|| panic!("{:?}", plan.diagnostics));
    assert!(
        note.message
            .contains("the link would descend by more than one level"),
        "{}",
        note.message
    );
}

/// Two bosses on a 40 × 20 plate 2 high (M2h.14): above the plate each boss has a loop on every
/// level; below its top one loop goes round the plate, around both. Level first takes each level's two
/// loops in turn; by region each boss is cut down to its bottom before the other, and the
/// plate's loops after both. The loops are the same, only their order differs; the order by
/// region is deterministic and the same on any number of threads.
#[test]
fn by_region_each_boss_is_cut_down_to_its_bottom_before_the_next() {
    let part = height_field(25.0, 50, |x, y| {
        let boss = |cx: f64| (x - cx).abs() <= 5.0 + 1e-9 && y.abs() <= 5.0 + 1e-9;
        let plate = x.abs() <= 20.0 + 1e-9 && y.abs() <= 10.0 + 1e-9;
        if boss(-12.0) || boss(12.0) {
            10.0
        } else if plate {
            2.0
        } else {
            0.0
        }
    });
    let c = ctx(stock(25.0, 10.0), Cutter::Flat { d: 4.0 }, step(2.0));
    let level = super::plan(&Waterline::default(), &c, &part).unwrap();
    let w = Waterline {
        order: WaterlineOrder::Region,
        ..Waterline::default()
    };
    let region = crate::par::testing::same_on_any_threads(|| super::plan(&w, &c, &part)).unwrap();
    assert_eq!(super::plan(&w, &c, &part).unwrap(), region);
    // Each chain: which stack it belongs to (the plate's goes round both bosses), and its z.
    let label = |ch: &Chain| {
        let (lo, hi) = ch
            .points
            .iter()
            .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), p| {
                (lo.min(p.x), hi.max(p.x))
            });
        let z = ch.points.first().map_or(f64::NAN, |p| p.z);
        let stack = if hi - lo > 30.0 {
            'P'
        } else if hi < 0.0 {
            'A'
        } else {
            'B'
        };
        (stack, z)
    };
    let runs = |plan: &Plan| {
        let labels: Vec<(char, f64)> = plan.toolpath.chains.iter().map(label).collect();
        let mut runs: Vec<Vec<f64>> = Vec::new();
        let mut names = String::new();
        for (l, z) in labels {
            if names.ends_with(l) {
                if let Some(r) = runs.last_mut() {
                    r.push(z);
                }
            } else {
                names.push(l);
                runs.push(vec![z]);
            }
        }
        (names, runs)
    };
    let (names, zs) = runs(&region);
    assert!(names == "ABP" || names == "BAP", "{names}");
    // Each stack downwards; each boss over several levels (the plate below spans two).
    for r in &zs {
        assert!(r.windows(2).all(|w| w[1] < w[0]), "{r:?}");
    }
    assert!(zs.iter().take(2).all(|r| r.len() >= 3), "{zs:?}");
    let (level_names, _) = runs(&level);
    assert!(
        level_names.len() > 3,
        "level first alternates: {level_names}"
    );
    // The same loops: as many chains on each level, the same points as sets.
    assert_eq!(region.toolpath.chains.len(), level.toolpath.chains.len());
    let mut a: Vec<(char, i64, usize)> = level
        .toolpath
        .chains
        .iter()
        .map(|c| {
            (
                label(c).0,
                (label(c).1 * 1000.0).round() as i64,
                c.points.len(),
            )
        })
        .collect();
    let mut b: Vec<(char, i64, usize)> = region
        .toolpath
        .chains
        .iter()
        .map(|c| {
            (
                label(c).0,
                (label(c).1 * 1000.0).round() as i64,
                c.points.len(),
            )
        })
        .collect();
    a.sort_unstable();
    b.sort_unstable();
    assert_eq!(a, b);
}

/// The order by region keeps a pocket's walls and the island in it apart (M2h.14): the loops
/// of a hollow run the other way round from those around material, so the island's loops are
/// not taken for the pocket's even where one lies inside the other.
#[test]
fn by_region_a_pocket_and_its_island_are_two_stacks() {
    let part = pocket_with_island();
    let c = ctx(stock(25.0, 10.0), Cutter::Flat { d: 4.0 }, step(1.0));
    let w = Waterline {
        order: WaterlineOrder::Region,
        ..Waterline::default()
    };
    let plan = super::plan(&w, &c, &part).unwrap();
    let level = super::plan(&Waterline::default(), &c, &part).unwrap();
    assert_eq!(plan.toolpath.chains.len(), level.toolpath.chains.len());
    // Each loop's level never rises within a run of loops that run the same way round.
    let way = |ch: &Chain| {
        let ring: Vec<Vec2> = ch.points.iter().map(|p| p.xy()).collect();
        super::signed_area(&ring) > 0.0
    };
    let mut last: Option<(bool, f64)> = None;
    for ch in &plan.toolpath.chains {
        let z = ch.points.first().map_or(f64::NAN, |p| p.z);
        if let Some((w0, z0)) = last
            && w0 == way(ch)
            && z > z0 + 1e-9
        {
            // A new stack starts higher: only where the run of one way round ends.
            assert!(
                plan.toolpath.chains.iter().any(|c| way(c) != w0),
                "{z} after {z0}"
            );
        }
        last = Some((way(ch), z));
    }
}

/// The region order honours a cancel between level pairs (the lead's review of M2h.14): with a
/// checkpoint that fails it returns the error, never a partial order; with one that passes it
/// orders every loop once.
#[test]
fn region_order_stops_at_a_cancel() {
    let square = |c: f64, r: f64| -> Piece {
        (
            vec![
                Vec2::new(c - r, -r),
                Vec2::new(c + r, -r),
                Vec2::new(c + r, r),
                Vec2::new(c - r, r),
                Vec2::new(c - r, -r),
            ],
            true,
        )
    };
    // Three levels, two stacks of squares growing downwards.
    let levels: Vec<(usize, f64, f64, Vec<Piece>)> = (0..3)
        .map(|k| {
            let r = 2.0 + f64::from(k);
            (
                k as usize,
                -f64::from(k),
                0.0,
                vec![square(-20.0, r), square(20.0, r)],
            )
        })
        .collect();
    let order = region_order(&levels, &|| Ok(())).unwrap();
    assert_eq!(order.len(), 6);
    let mut sorted = order.clone();
    sorted.sort_unstable();
    sorted.dedup();
    assert_eq!(sorted.len(), 6, "{order:?}");
    // Stack by stack: the first three loops are one stack's, top down.
    let first: Vec<usize> = order.iter().take(3).map(|n| n.1).collect();
    assert!(first.iter().all(|&i| i == first[0]), "{order:?}");
    assert_eq!(
        order.iter().take(3).map(|n| n.0).collect::<Vec<_>>(),
        [0, 1, 2]
    );
    let e = region_order(&levels, &|| Err(crate::context::cancelled("/op"))).unwrap_err();
    assert_eq!(e, crate::context::cancelled("/op"));
}

/// A loop's runs of vertices kept only as border contacts over air where the cutter removes
/// nothing are not kept; a run with one vertex that cuts is, whole, and so is a run that wraps
/// round the loop's end.
#[test]
fn runs_that_only_roll_over_air_are_dropped() {
    let (t, f) = (true, false);
    assert_eq!(
        super::busy_runs(&[f, t, t, f, t, t, f], &[f, t, t, f, t, f, f]),
        [f, f, f, f, t, t, f]
    );
    assert_eq!(super::busy_runs(&[t, f, t, t], &[t, f, f, t]), [t, f, t, t]);
    assert_eq!(super::busy_runs(&[t, f, t], &[t, f, t]), [f, f, f]);
    assert_eq!(super::busy_runs(&[t, t], &[t, t]), [f, f]);
    assert_eq!(super::busy_runs(&[t, t], &[t, f]), [t, t]);
    assert_eq!(super::busy_runs(&[], &[]), Vec::<bool>::new());
}
