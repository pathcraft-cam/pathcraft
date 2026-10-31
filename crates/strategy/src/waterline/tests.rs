use super::*;
use crate::dense;
use pathcraft_geom::Aabb3;
use pathcraft_geom::UnitVec3;
use pathcraft_geom::m;
use pathcraft_job::Heights;
use pathcraft_job::ToolAxis;
use pathcraft_tool::Tool;

fn v3(x: f64, y: f64, z: f64) -> Vec3 {
    Vec3::new(x, y, z)
}

fn tool(cutter: Cutter) -> Tool {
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

fn ctx(stock: Aabb3, cutter: Cutter, heights: Heights) -> Context {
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
        select: Selection::All,
        wants_leads: false,
        helix_r: None,
    }
}

fn stock(half: f64, top: f64) -> Aabb3 {
    Aabb3 {
        min: v3(-half, -half, 0.0),
        max: v3(half, half, top),
    }
}

fn step(s: f64) -> Heights {
    Heights {
        step_down: Some(s),
        ..Heights::default()
    }
}

/// Builds a mesh from quads and triangles given counter-clockwise seen from outside.
#[derive(Default)]
struct Builder {
    vertices: Vec<Vec3>,
    triangles: Vec<[u32; 3]>,
}

impl Builder {
    fn v(&mut self, p: Vec3) -> u32 {
        self.vertices.push(p);
        (self.vertices.len() - 1) as u32
    }
    fn tri(&mut self, a: u32, b: u32, c: u32) {
        self.triangles.push([a, b, c]);
    }
    fn quad(&mut self, a: u32, b: u32, c: u32, d: u32) {
        self.tri(a, b, c);
        self.tri(a, c, d);
    }
    fn mesh(self) -> Mesh {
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
fn cuboid(b: &mut Builder, min: Vec3, max: Vec3) {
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
fn height_field(half: f64, n: usize, f: impl Fn(f64, f64) -> f64) -> Mesh {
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
fn rings_by_level(plan: &Plan) -> Vec<(f64, Vec<Vec<Vec2>>)> {
    let mut out: Vec<(f64, Vec<Vec<Vec2>>)> = Vec::new();
    for c in &plan.toolpath.chains {
        let z = c.points[0].z;
        assert!(c.points.iter().all(|p| p.z == z), "a loop at one height");
        assert_eq!(c.points.first(), c.points.last(), "closed");
        let ring: Vec<Vec2> = c.points[..c.points.len() - 1]
            .iter()
            .map(|p| p.xy())
            .collect();
        match out.last_mut() {
            Some((lz, rs)) if *lz == z => rs.push(ring),
            _ => out.push((z, vec![ring])),
        }
    }
    out
}

fn area(ring: &[Vec2]) -> f64 {
    slice::ring_area(ring)
}

/// Checks every chain of `plan` against the tool `cutter` with `dense` samples: at every
/// sample (and around it within the posts' rounding) the cutter stays out of the part, and every
/// vertex lies within `3·WALL_MARGIN` (plus the allowance) of a position where it would not.
fn assert_safe_and_tight(part: &Mesh, cutter: &Cutter, plan: &Plan, slack: f64) {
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
            assert!(dc.above_along(a, b, z - Z_MARGIN).unwrap().is_none());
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
        let plan = plan(&Waterline::default(), &c, &part).unwrap();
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
        let plan = plan(&Waterline::default(), &c, &part).unwrap();
        let levels = rings_by_level(&plan);
        assert_eq!(levels.len(), 5);
        for (z, rings) in &levels {
            assert_eq!(rings.len(), 1);
            // The cutter's reach at the wall: its full radius, or less where the corner meets
            // the top edge (the check cutter's tip is `Z_MARGIN` lower).
            let rc = cutter.corner_radius();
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
        let plan = plan(&Waterline::default(), &c, &part).unwrap();
        assert!(plan.toolpath.chains.len() >= 6);
        assert_safe_and_tight(&part, &cutter, &plan, 0.0);
    }
}
