use super::surface::CHORD_TOL;
use super::*;
use pathcraft_geom::Aabb3;
use pathcraft_geom::Polyline;
use pathcraft_geom::UnitVec3;
use pathcraft_geom::Vertex;
use pathcraft_job::Heights;
use pathcraft_job::ToolAxis;
use pathcraft_mesh::DropCutter;
use pathcraft_tool::Cutter;
use pathcraft_tool::Tool;

fn v3(x: f64, y: f64, z: f64) -> Vec3 {
    Vec3::new(x, y, z)
}

fn v2(x: f64, y: f64) -> Vec2 {
    Vec2::new(x, y)
}

fn tool(cutter: Cutter) -> Tool {
    let d = cutter.diameter();
    Tool {
        number: 2,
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

fn ctx(stock: Aabb3, cutter: Cutter) -> Context {
    Context {
        op_pointer: "/setups/0/operations/0".into(),
        setup_pointer: "/setups/0".into(),
        tool: tool(cutter),
        tool_axis: ToolAxis::default(),
        stock,
        wcs_origin: Vec3::ZERO,
        part_top: Some(stock.max.z),
        heights: Heights::default(),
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
        thread_faces: None,
        part_edges: None,
    }
}

fn raster(stepover: f64) -> Raster {
    Raster {
        stepover,
        angle: 0.0,
        pattern: FacingPattern::Zigzag,
        boundary: Boundary::Stock,
        slope: None,
        rest: false,
    }
}

fn rect(lo: Vec2, hi: Vec2) -> Boundary {
    let p = Polyline::new(
        vec![
            Vertex::line(lo),
            Vertex::line(v2(hi.x, lo.y)),
            Vertex::line(hi),
            Vertex::line(v2(lo.x, hi.y)),
        ],
        true,
    )
    .unwrap();
    Boundary::Regions(vec![Region::new(p, vec![]).unwrap()])
}

const BALL: Cutter = Cutter::Ball { d: 6.0 };
const FLAT: Cutter = Cutter::Flat { d: 6.0 };
const BULL: Cutter = Cutter::Bull { d: 10.0, r: 2.0 };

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
    fn quad(&mut self, a: u32, b: u32, c: u32, d: u32) {
        self.triangles.push([a, b, c]);
        self.triangles.push([a, c, d]);
    }
    /// A box `[min, max]` with outward faces.
    fn cuboid(&mut self, min: Vec3, max: Vec3) {
        let c: Vec<u32> = (0..8)
            .map(|i| {
                self.v(v3(
                    if i & 1 == 0 { min.x } else { max.x },
                    if i & 2 == 0 { min.y } else { max.y },
                    if i & 4 == 0 { min.z } else { max.z },
                ))
            })
            .collect();
        self.quad(c[0], c[2], c[3], c[1]);
        self.quad(c[4], c[5], c[7], c[6]);
        self.quad(c[0], c[1], c[5], c[4]);
        self.quad(c[2], c[6], c[7], c[3]);
        self.quad(c[0], c[4], c[6], c[2]);
        self.quad(c[1], c[3], c[7], c[5]);
    }
    /// The height field `f` over `[x0, x1] × [y0, y1]` on an `n × n` grid (an open surface).
    fn field(&mut self, x: (f64, f64), y: (f64, f64), n: usize, f: &dyn Fn(f64, f64) -> f64) {
        let mut id = vec![vec![0u32; n + 1]; n + 1];
        for (i, row) in id.iter_mut().enumerate() {
            for (j, slot) in row.iter_mut().enumerate() {
                let px = x.0 + (x.1 - x.0) * i as f64 / n as f64;
                let py = y.0 + (y.1 - y.0) * j as f64 / n as f64;
                *slot = self.v(v3(px, py, f(px, py)));
            }
        }
        for i in 0..n {
            for j in 0..n {
                self.quad(id[i][j], id[i + 1][j], id[i + 1][j + 1], id[i][j + 1]);
            }
        }
    }
    /// The curve `xz` (points in the XZ plane) swept along Y from `y0` to `y1` (an open strip).
    fn sweep(&mut self, xz: &[(f64, f64)], y0: f64, y1: f64) {
        let a: Vec<u32> = xz.iter().map(|&(x, z)| self.v(v3(x, y0, z))).collect();
        let b: Vec<u32> = xz.iter().map(|&(x, z)| self.v(v3(x, y1, z))).collect();
        for k in 0..xz.len() - 1 {
            self.quad(a[k], a[k + 1], b[k + 1], b[k]);
        }
    }
    fn mesh(self) -> Mesh {
        Mesh::new(self.vertices, self.triangles).unwrap()
    }
}

fn cuboid(min: Vec3, max: Vec3) -> Mesh {
    let mut b = Builder::default();
    b.cuboid(min, max);
    b.mesh()
}

/// A spherical cap of radius `r` about (0, 0, 0) over `[-w, w]²`, on a fine grid, on the
/// plane z = `base` where the sphere is lower.
fn cap(r: f64, w: f64, base: f64, n: usize) -> Mesh {
    let mut b = Builder::default();
    b.field((-w, w), (-w, w), n, &|x, y| {
        let q = r * r - x * x - y * y;
        if q > base * base { q.sqrt() } else { base }
    });
    b.mesh()
}

/// The drop-cutter height at `p` of `cutter` on `mesh`, never below `floor`.
fn cl(mesh: &Mesh, cutter: Cutter, floor: f64) -> impl Fn(Vec2) -> Option<f64> {
    let bvh = Bvh::new(mesh).unwrap();
    move |p| {
        let dc = DropCutter::new(&bvh, &cutter, UnitVec3::Z).unwrap();
        dc.drop_at(v3(p.x, p.y, 0.0))
            .unwrap()
            .map(|c| c.tip.z.max(floor))
    }
}

/// The deepest any move of the plan dips below the cutter-location surface, sampled at `k`
/// points per move, and the number of moves.
fn worst_dip(plan: &Plan, surface: &dyn Fn(Vec2) -> Option<f64>, k: usize) -> (f64, usize) {
    let mut worst = f64::NEG_INFINITY;
    let mut moves = 0;
    for c in &plan.toolpath.chains {
        for w in c.points.windows(2) {
            moves += 1;
            for i in 0..=k {
                let t = i as f64 / k as f64;
                let p = w[0] + (w[1] - w[0]) * t;
                if let Some(z) = surface(p.xy()) {
                    if z - p.z > worst && z - p.z > 0.002 {
                        println!("DBG dip {} at {p} on {} -> {}", z - p.z, w[0], w[1]);
                    }
                    worst = worst.max(z - p.z);
                }
            }
        }
    }
    (worst, moves)
}

#[test]
fn a_flat_cutter_on_a_flat_floor_rides_on_it_in_one_zigzag_chain() {
    let part = cuboid(v3(0.0, 0.0, 0.0), v3(40.0, 30.0, 10.0));
    let stock = Aabb3 {
        min: v3(0.0, 0.0, 0.0),
        max: v3(40.0, 30.0, 12.0),
    };
    let c = ctx(stock, FLAT);
    // The tool centre on the stock outline.
    let mut r = raster(2.5);
    r.boundary = rect(v2(0.0, 0.0), v2(40.0, 30.0));
    let plan = plan(&r, &c, &part).unwrap();
    assert!(plan.diagnostics.is_empty(), "{:?}", plan.diagnostics);
    assert_eq!(plan.toolpath.chains.len(), 1);
    let chain = &plan.toolpath.chains[0];
    // 13 passes (30 / 2.5 + 1), each one straight move, joined by 12 moves along the edge, and
    // the lift off the surface to the stock top.
    assert_eq!(chain.points.len(), 27);
    let (lift, cut) = chain.points.split_last().unwrap();
    assert!(cut.iter().all(|p| p.z == 10.0), "{:?}", chain.points);
    assert_eq!(*lift, v3(cut[25].x, cut[25].y, 12.0));
    let ys: Vec<f64> = cut.iter().step_by(2).map(|p| p.y).collect();
    for (k, y) in ys.iter().enumerate() {
        let want = (2.5 * k as f64).clamp(EDGE_NUDGE, 30.0 - EDGE_NUDGE);
        assert!((y - want).abs() < 1e-9, "{k}: {y}");
    }
    // Zigzag: the passes alternate.
    assert_eq!(chain.points[0].x, 0.0);
    assert_eq!(chain.points[1].x, 40.0);
    assert_eq!(chain.points[2].x, 40.0);
    assert_eq!(chain.points[3].x, 0.0);
    assert_eq!(chain.material_top, 12.0);
    assert!(chain.enters_material);
    assert!(chain.waste.is_none() && chain.entry_room == 0.0);
    assert!(!plan.toolpath.reorder);

    // The default boundary: the outline grown by the radius, so the passes reach 3 mm beyond
    // the stock, and the cutter still touches the part everywhere.
    let plan = super::plan(&raster(2.5), &c, &part).unwrap();
    assert!(plan.diagnostics.is_empty(), "{:?}", plan.diagnostics);
    assert_eq!(plan.toolpath.chains.len(), 1);
    let pts = &plan.toolpath.chains[0].points;
    let (lo, hi) = pts
        .iter()
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), p| {
            (lo.min(p.x), hi.max(p.x))
        });
    assert!(lo < -2.99 && hi > 42.99, "{lo} {hi}");
    assert!(pts.iter().all(|p| p.z == 10.0 || p.z == 12.0));

    // One-way: a chain per pass, every one from x = 0 to 40.
    let mut one = r.clone();
    one.pattern = FacingPattern::OneWay;
    let plan = super::plan(&one, &c, &part).unwrap();
    assert_eq!(plan.toolpath.chains.len(), 13);
    for ch in &plan.toolpath.chains {
        assert_eq!(ch.points.len(), 3);
        assert!(ch.points[0].x == 0.0 && ch.points[1].x == 40.0);
        assert_eq!(ch.points[2], v3(40.0, ch.points[1].y, 12.0));
    }
}

#[test]
fn a_ball_on_a_dome_rides_on_the_offset_sphere_within_the_chord_tolerance() {
    // The ball's tip on a sphere of radius 25 runs on the sphere of radius 28, 3 lower.
    let part = cap(25.0, 12.0, 0.0, 240);
    let stock = Aabb3 {
        min: v3(-8.0, -8.0, 0.0),
        max: v3(8.0, 8.0, 26.0),
    };
    let c = ctx(stock, BALL);
    let plan = plan(&raster(1.0), &c, &part).unwrap();
    let surface = cl(&part, BALL, 0.0);
    // The grid's facets lie below the sphere by at most (0.1)² / (8 · 25) ≈ 5e-5 per axis.
    let mut n = 0;
    for ch in &plan.toolpath.chains {
        // Every point but the lift off the surface at the end.
        for p in &ch.points[..ch.points.len() - 1] {
            let exact = (28.0f64 * 28.0 - p.x * p.x - p.y * p.y).sqrt() - 3.0;
            assert!(p.z <= exact + 1e-9 && p.z >= exact - 2e-4, "{p}: {exact}");
            n += 1;
        }
    }
    assert!(n > 1000, "{n}");
    let (dip, moves) = worst_dip(&plan, &surface, 16);
    assert!(dip <= CHORD_TOL, "{dip} over {moves} moves");
    // A concave surface: the deviation is the chord sag, and the mid-point rule keeps it at
    // half the tolerance.
    assert!(dip <= CHORD_TOL / 2.0 + 1e-6, "{dip}");
    assert!(dip > 0.0, "{dip}");
}

/// A floor at z = 0 with a box (a steep wall all round), a thin needle and a dome on it.
fn rough_floor() -> Mesh {
    let mut b = Builder::default();
    b.field((-20.0, 20.0), (-20.0, 20.0), 80, &|x, y| {
        let (dx, dy) = (x - 8.0, y + 6.0);
        let q = 36.0 - dx * dx - dy * dy;
        if q > 0.0 { q.sqrt() } else { 0.0 }
    });
    b.cuboid(v3(-12.0, -4.0, -1.0), v3(-4.0, 6.0, 9.0));
    // A needle: a thin square column 0.2 wide and 12 high.
    b.cuboid(v3(5.0, 7.0, -1.0), v3(5.2, 7.2, 12.0));
    b.mesh()
}

#[test]
fn every_move_stays_on_or_above_the_cutter_location_surface() {
    // The segment-above-part refinement: on walls, a needle and a dome, at two angles, for
    // the three cutters, every move sampled at 16 points dips at most the chord tolerance below
    // the surface, and walls are climbed by lifts, not by chords through them. One thread per
    // cutter.
    let part = rough_floor();
    let stock = Aabb3 {
        min: v3(-16.0, -16.0, -1.0),
        max: v3(16.0, 16.0, 13.0),
    };
    let part = &part;
    std::thread::scope(|s| {
        let runs: Vec<_> = [FLAT, BALL, BULL]
            .into_iter()
            .map(|cutter| {
                s.spawn(move || {
                    for angle in [0.0, 30.0] {
                        let c = ctx(stock, cutter);
                        let mut r = raster(1.5);
                        r.angle = angle;
                        let plan = plan(&r, &c, part).unwrap();
                        let surface = cl(part, cutter, stock.min.z);
                        let (dip, moves) = worst_dip(&plan, &surface, 16);
                        println!("{cutter:?} at {angle}°: {moves} moves, worst dip {dip:e}");
                        assert!(dip <= CHORD_TOL, "{cutter:?} at {angle}°: {dip}");
                        // The box top is reached, and the needle lifts the cutter above it.
                        let top = plan
                            .toolpath
                            .chains
                            .iter()
                            .flat_map(|c| &c.points)
                            .map(|p| p.z)
                            .fold(f64::NEG_INFINITY, f64::max);
                        assert!(top > 9.0, "{cutter:?}: {top}");
                    }
                })
            })
            .collect();
        for r in runs {
            r.join().unwrap();
        }
    });
}

#[test]
fn a_flat_cutter_climbs_a_steep_wall_without_cutting_into_it() {
    // A block whose wall the passes cross at right angles: the tip stays on the floor until the
    // cutter's rim reaches the wall, then rises vertically to its top (a lift, x within the
    // refinement's shortest move of the rim's contact).
    let mut b = Builder::default();
    b.cuboid(v3(-20.0, -10.0, -5.0), v3(20.0, 10.0, 0.0));
    b.cuboid(v3(5.0, -10.0, -5.0), v3(20.0, 10.0, 15.0));
    let part = b.mesh();
    let stock = Aabb3 {
        min: v3(-20.0, -10.0, -5.0),
        max: v3(20.0, 10.0, 16.0),
    };
    let c = ctx(stock, FLAT);
    let mut r = raster(2.0);
    r.boundary = rect(v2(-18.0, -8.0), v2(18.0, 8.0));
    let plan = plan(&r, &c, &part).unwrap();
    let surface = cl(&part, FLAT, stock.min.z);
    let (dip, _) = worst_dip(&plan, &surface, 64);
    assert!(dip <= 1e-9, "{dip}");
    let ch = &plan.toolpath.chains[0];
    // The first pass runs +X: on the floor up to x = 2 (rim at the wall), up, then on top.
    let up = ch
        .points
        .windows(2)
        .find(|w| w[1].z > w[0].z)
        .map(|w| (w[0], w[1]))
        .unwrap();
    assert_eq!(up.0.z, 0.0);
    assert_eq!(up.1.z, 15.0);
    assert!((up.0.x - 2.0).abs() <= surface::MIN_STEP, "{:?}", up);
    assert!(up.1.x - up.0.x <= surface::MIN_STEP, "{:?}", up);
}

#[test]
fn a_bull_nose_in_a_fillet_follows_its_corner_circle() {
    // A floor (z = 0) meeting a wall at x = 10 through a fillet of radius 4 about (6, 4): the
    // bull-nose (R 5, corner 2) runs across it, the passes along X. The cutter touches the
    // fillet in the plane of the pass, where its corner circle (radius 2, centre 3 towards the
    // wall from the tool centre x and 2 above the tip) rolls inside the fillet's circle: their
    // centres stay 4 − 2 = 2 apart, so the tip is 4 − √(2² − dx²) − 2 with dx = x + 3 − 6.
    let mut xz: Vec<(f64, f64)> = vec![(-20.0, 0.0)];
    let n = 400;
    for k in 0..=n {
        let a = -m::PI / 2.0 + (m::PI / 2.0) * k as f64 / n as f64;
        xz.push((6.0 + 4.0 * m::cos(a), 4.0 + 4.0 * m::sin(a)));
    }
    xz.push((10.0, 20.0));
    xz.push((30.0, 20.0));
    let mut b = Builder::default();
    b.sweep(&xz, -20.0, 20.0);
    let part = b.mesh();
    let stock = Aabb3 {
        min: v3(-20.0, -20.0, -1.0),
        max: v3(30.0, 20.0, 21.0),
    };
    let mut c = ctx(stock, BULL);
    c.heights.bottom = Some(-1.0);
    let mut r = raster(1.0);
    r.boundary = rect(v2(-10.0, -5.0), v2(4.9, 5.0));
    let plan = plan(&r, &c, &part).unwrap();
    let corner_centre_x = |x: f64| x + 3.0; // R − r = 3 towards the wall
    let mut checked = 0;
    for ch in &plan.toolpath.chains {
        for p in &ch.points[..ch.points.len() - 1] {
            let dx = corner_centre_x(p.x) - 6.0;
            let want = if dx <= 0.0 {
                0.0
            } else if dx < 2.0 {
                4.0 - (4.0 - dx * dx).sqrt() - 2.0
            } else {
                continue;
            };
            // The fillet is 400 chords of a radius-4 arc (sag 3e-5).
            assert!((p.z - want).abs() <= 1e-4, "x = {}: {} vs {want}", p.x, p.z);
            if dx > 0.0 {
                checked += 1;
            }
        }
    }
    assert!(checked > 50, "{checked}");
    let surface = cl(&part, BULL, -1.0);
    let (dip, _) = worst_dip(&plan, &surface, 32);
    assert!(dip <= CHORD_TOL, "{dip}");
}

#[test]
fn the_allowance_is_kept_on_floors_and_walls() {
    // The wall block of the steep-wall test with 0.5 mm in both directions: the tip 0.5 above
    // the floor, and the cutter's side 0.5 from the wall where it rises.
    let mut b = Builder::default();
    b.cuboid(v3(-20.0, -10.0, -5.0), v3(20.0, 10.0, 0.0));
    b.cuboid(v3(5.0, -10.0, -5.0), v3(20.0, 10.0, 15.0));
    let part = b.mesh();
    let stock = Aabb3 {
        min: v3(-20.0, -10.0, -5.0),
        max: v3(20.0, 10.0, 16.0),
    };
    for (a_xy, a_z) in [(0.5, 0.5), (0.5, 0.2), (0.2, 0.5)] {
        let mut c = ctx(stock, FLAT);
        c.heights.allowance_xy = Some(a_xy);
        c.heights.allowance_z = Some(a_z);
        let mut r = raster(2.0);
        r.boundary = rect(v2(-18.0, -8.0), v2(18.0, 8.0));
        let plan = plan(&r, &c, &part).unwrap();
        let ch = &plan.toolpath.chains[0];
        let floor: Vec<&Vec3> = ch.points.iter().filter(|p| p.x < 0.0).collect();
        assert!(floor.iter().all(|p| (p.z - a_z).abs() < 1e-12), "{floor:?}");
        let cut = &ch.points[..ch.points.len() - 1];
        let tops: Vec<&Vec3> = cut.iter().filter(|p| p.x > 6.0).collect();
        assert!(tops.iter().all(|p| (p.z - 15.0 - a_z).abs() < 1e-12));
        // Where the tip leaves the floor height, the side is a_xy from the wall: x = 5 − 3 − a.
        let up = ch
            .points
            .windows(2)
            .find(|w| w[1].z > w[0].z + 0.01)
            .unwrap();
        let rim = 2.0 - a_xy;
        assert!(up[0].x <= rim + 1e-9, "{a_xy}: {:?}", up);
        assert!(up[0].x >= rim - 0.25, "{a_xy}: {:?}", up);
    }
}

#[test]
fn the_cutter_off_the_part_lifts_and_is_reported() {
    // A boundary wider than the part: the passes stop where the cutter has no part within its
    // radius, start again beyond, and the stretches are reported.
    let part = cuboid(v3(-10.0, -10.0, -5.0), v3(10.0, 10.0, 0.0));
    let stock = Aabb3 {
        min: v3(-10.0, -10.0, -5.0),
        max: v3(10.0, 10.0, 1.0),
    };
    let mut c = ctx(stock, BALL);
    c.heights.bottom = Some(-2.0);
    let mut r = raster(2.0);
    r.boundary = rect(v2(-20.0, -5.0), v2(20.0, 5.0));
    let plan = plan(&r, &c, &part).unwrap();
    let w: Vec<_> = plan
        .diagnostics
        .iter()
        .filter(|d| d.code == OFF_PART)
        .collect();
    assert_eq!(w.len(), 1, "{:?}", plan.diagnostics);
    assert_eq!(w[0].severity, Severity::Warning);
    assert!(
        w[0].message.contains("along 12 stretches"),
        "{}",
        w[0].message
    );
    for ch in &plan.toolpath.chains {
        for p in &ch.points {
            // The ball reaches 3 beyond the part edge, within the bisection's step.
            assert!(p.x.abs() <= 13.0 + 1e-9, "{p}");
            assert!(p.z >= -2.0);
        }
    }
    // Beyond the part's top edge the ball rides down its side to the bottom edge: the last
    // points lie past x = 10 + 2.99.
    let far = plan
        .toolpath
        .chains
        .iter()
        .flat_map(|c| &c.points)
        .map(|p| p.x.abs())
        .fold(0.0, f64::max);
    assert!(far >= 13.0 - surface::MIN_STEP, "{far}");
    // The tip goes below the part bottom only to the bottom height.
    assert!(plan.diagnostics.iter().any(|d| d.code == HELD_AT_BOTTOM));
}

#[test]
fn a_region_boundary_with_a_hole_keeps_the_centre_inside() {
    let part = cuboid(v3(-20.0, -20.0, -5.0), v3(20.0, 20.0, 0.0));
    let stock = Aabb3 {
        min: v3(-20.0, -20.0, -5.0),
        max: v3(20.0, 20.0, 1.0),
    };
    let sq = |h: f64| {
        Polyline::new(
            vec![
                Vertex::line(v2(-h, -h)),
                Vertex::line(v2(h, -h)),
                Vertex::line(v2(h, h)),
                Vertex::line(v2(-h, h)),
            ],
            true,
        )
        .unwrap()
    };
    let mut r = raster(1.0);
    r.boundary = Boundary::Regions(vec![Region::new(sq(10.0), vec![sq(4.0)]).unwrap()]);
    let c = ctx(stock, FLAT);
    let plan = plan(&r, &c, &part).unwrap();
    for ch in &plan.toolpath.chains {
        for w in ch.points.windows(2) {
            for t in [0.0, 0.25, 0.5, 0.75, 1.0] {
                let p = (w[0] + (w[1] - w[0]) * t).xy();
                assert!(
                    p.x.abs() <= 10.0 + 1e-9 && p.y.abs() <= 10.0 + 1e-9,
                    "{p:?}"
                );
                assert!(p.x.abs() >= 4.0 - 1e-9 || p.y.abs() >= 4.0 - 1e-9, "{p:?}");
            }
        }
    }
    // Zigzag joins along the outer edge; across the hole the passes split, so there are
    // separate chains on both sides of it.
    assert!(
        plan.toolpath.chains.len() >= 3,
        "{}",
        plan.toolpath.chains.len()
    );
    assert!(plan.diagnostics.is_empty(), "{:?}", plan.diagnostics);
}

#[test]
fn hostile_parameters_are_errors() {
    let part = cuboid(v3(0.0, 0.0, 0.0), v3(40.0, 30.0, 10.0));
    let stock = Aabb3 {
        min: v3(0.0, 0.0, 0.0),
        max: v3(40.0, 30.0, 12.0),
    };
    let base = ctx(stock, BALL);
    let check = |r: &Raster, c: &Context, code: &str, at: &str| {
        let e = plan(r, c, &part).unwrap_err();
        assert_eq!(e.code, code, "{e:?}");
        assert_eq!(e.pointer, format!("/setups/0/operations/0{at}"), "{e:?}");
    };
    for s in [0.0, -1.0, f64::NAN, f64::INFINITY, 6.01] {
        check(
            &raster(s),
            &base,
            code::INVALID_VALUE,
            "/kind/dropcutter/stepover",
        );
    }
    check(
        &raster(1e-6),
        &base,
        code::TOO_LARGE,
        "/kind/dropcutter/stepover",
    );
    for a in [f64::NAN, f64::INFINITY] {
        let mut r = raster(1.0);
        r.angle = a;
        check(&r, &base, code::INVALID_VALUE, "/kind/dropcutter/angle");
    }
    for (field, set) in [("allowance_xy", 0usize), ("allowance_z", 1)] {
        for a in [-0.1, f64::NAN, f64::INFINITY, 1e6] {
            let mut c = base.clone();
            if set == 0 {
                c.heights.allowance_xy = Some(a);
            } else {
                c.heights.allowance_z = Some(a);
            }
            check(
                &raster(1.0),
                &c,
                code::INVALID_VALUE,
                &format!("/heights/{field}"),
            );
        }
    }
    for b in [-0.5, f64::NAN, 12.0, 20.0] {
        let mut c = base.clone();
        c.heights.bottom = Some(b);
        check(&raster(1.0), &c, code::INVALID_VALUE, "/heights/bottom");
    }
    let mut c = base.clone();
    c.heights.top = Some(12.0);
    check(&raster(1.0), &c, code::INVALID_VALUE, "/heights/top");
    let mut c = base.clone();
    c.heights.step_down = Some(1.0);
    check(&raster(1.0), &c, code::INVALID_VALUE, "/heights/step_down");
    let mut c = base.clone();
    // Faces without their triangles (M2m.5, `tests/faces.rs`): never the whole part instead.
    c.select = Selection::Faces(vec![0]);
    check(
        &raster(1.0),
        &c,
        code::INVALID_VALUE,
        "/geometry/select/faces",
    );
    let mut c = base.clone();
    c.select = Selection::Curves(vec![0]);
    check(
        &raster(1.0),
        &c,
        code::UNSUPPORTED,
        "/geometry/select/curves",
    );
    let mut c = base.clone();
    c.tool_axis = ToolAxis::Fixed([1.0, 0.0, 0.0]);
    check(
        &raster(1.0),
        &c,
        code::UNSUPPORTED_AXIS_MODE,
        "/tool_axis/fixed",
    );
    // A boundary of no regions, one far beyond the part, one so wide the passes overflow.
    let mut r = raster(1.0);
    r.boundary = Boundary::Regions(vec![]);
    check(&r, &base, code::INVALID_VALUE, "/kind/dropcutter/boundary");
    let mut r = raster(1.0);
    r.boundary = rect(v2(100.0, 100.0), v2(120.0, 120.0));
    check(&r, &base, code::NOTHING_TO_CUT, "/kind/dropcutter/boundary");
    let mut r = raster(1.0);
    r.boundary = rect(v2(-1e12, -1e12), v2(1e12, 1e12));
    check(&r, &base, code::TOO_LARGE, "/kind/dropcutter/stepover");
    // A part beyond the index's coordinate range.
    let far = cuboid(v3(0.0, 0.0, 0.0), v3(2e9, 30.0, 10.0));
    let e = plan(&raster(1.0), &base, &far).unwrap_err();
    assert_eq!(e.code, code::TOO_LARGE, "{e:?}");
    assert_eq!(e.pointer, "/setups/0/operations/0/geometry/part");
}

#[test]
fn planning_is_deterministic() {
    let part = rough_floor();
    let stock = Aabb3 {
        min: v3(-16.0, -16.0, -1.0),
        max: v3(16.0, 16.0, 13.0),
    };
    for cutter in [FLAT, BALL, BULL] {
        let c = ctx(stock, cutter);
        let mut r = raster(2.0);
        r.angle = 17.0;
        let a = plan(&r, &c, &part).unwrap();
        let b = plan(&r, &c, &part).unwrap();
        assert_eq!(a, b);
    }
}

#[test]
fn the_chains_link_with_plunges_and_refuse_leads() {
    // Every chain starts on the surface below the stock top and enters material; it has no
    // waste side, so a lead arc or line is refused by linking (no lead into the part).
    let part = cap(25.0, 12.0, 0.0, 120);
    let stock = Aabb3 {
        min: v3(-8.0, -8.0, 0.0),
        max: v3(8.0, 8.0, 26.0),
    };
    let c = ctx(stock, BALL);
    let plan = plan(&raster(1.0), &c, &part).unwrap();
    for ch in &plan.toolpath.chains {
        assert!(ch.bends_fit());
        assert_eq!(ch.waste, None);
        assert_eq!(ch.lead_room, [0.0, 0.0]);
        assert_eq!(ch.line_room, [0.0, 0.0]);
        assert_eq!(ch.material_top, 26.0);
    }
}

#[test]
fn a_slope_limit_keeps_the_passes_whose_contact_lies_on_shallow_facets() {
    // A dome R25 over 16 × 16 mm: slopes up to about 27°. The ball R3 touches the sphere where
    // the line from its centre to the ball's meets it, so its contact lies on a facet up to 10°
    // while its centre is within 28 · sin 10° ≈ 4.86 mm of the axis (D160), and there the
    // positions are exactly the unlimited raster's. A footprint over those facets kept every
    // position within 25 · sin 10° + 3 ≈ 7.34 mm.
    let part = cap(25.0, 12.0, 0.0, 120);
    let stock = Aabb3 {
        min: v3(-8.0, -8.0, 0.0),
        max: v3(8.0, 8.0, 26.0),
    };
    let c = ctx(stock, BALL);
    let full = plan(&raster(1.0), &c, &part).unwrap();
    let mut limited = raster(1.0);
    limited.slope = Some(Slope {
        min_deg: None,
        max_deg: Some(10.0),
    });
    let p = plan(&limited, &c, &part).unwrap();
    assert!(p.diagnostics.is_empty(), "{:?}", p.diagnostics);
    let reach = 28.0 * m::sin(m::deg_to_rad(10.0));
    let pts: Vec<Vec3> = p
        .toolpath
        .chains
        .iter()
        .flat_map(|ch| ch.points.iter().copied())
        .collect();
    let mut furthest: f64 = 0.0;
    for q in &pts {
        let r = q.xy().length();
        // The facets are a grid's, so their slope steps: allow a facet's width.
        assert!(r <= reach + 0.2, "{q} is {r} from the axis, beyond {reach}");
        furthest = furthest.max(r);
    }
    assert!(furthest > reach - 0.5, "{furthest} vs {reach}");
    // Inside, the limited raster is the full one.
    for ch in &full.toolpath.chains {
        for q in &ch.points[..ch.points.len() - 1] {
            if q.xy().length() < reach - 0.5 {
                let near = pts
                    .iter()
                    .map(|r| (*r - *q).length())
                    .fold(f64::INFINITY, f64::min);
                assert!(near <= 1e-9, "{q}: {near}");
            }
        }
    }
    // Every move still stays on the surface.
    let (dip, _) = worst_dip(&p, &cl(&part, BALL, 0.0), 8);
    assert!(dip <= CHORD_TOL, "{dip}");
    // A range no facet lies in is an error at the field.
    limited.slope = Some(Slope {
        min_deg: Some(60.0),
        max_deg: None,
    });
    let e = plan(&limited, &c, &part).unwrap_err();
    assert_eq!(
        (e.code, e.pointer.as_str()),
        (
            code::NOTHING_TO_CUT,
            "/setups/0/operations/0/kind/dropcutter/slope"
        )
    );
}

/// A bar shaped like a ruler, 10 mm long: a flat top at z = 3 for |x| < 7, two planar slopes
/// of about 16° down to z = 1 at |x| = 14, vertical sides below them to the base at z = 0.
fn ruler_bar() -> Mesh {
    let section = [
        (14.0, 0.0),
        (-14.0, 0.0),
        (-14.0, 1.0),
        (-7.0, 3.0),
        (7.0, 3.0),
        (14.0, 1.0),
        (14.0, 0.0),
    ];
    let mut b = Builder::default();
    b.sweep(&section, 0.0, 10.0);
    for y in [0.0, 10.0] {
        let ids: Vec<u32> = section[..6]
            .iter()
            .map(|&(x, z)| b.v(v3(x, y, z)))
            .collect();
        for k in 1..5 {
            let (a, p, q) = (ids[0], ids[k], ids[k + 1]);
            let n = (b.vertices[p as usize] - b.vertices[a as usize])
                .cross(b.vertices[q as usize] - b.vertices[a as usize]);
            // Outward: -y at the start, +y at the end.
            if (n.y > 0.0) == (y > 0.0) {
                b.triangles.push([a, p, q]);
            } else {
                b.triangles.push([a, q, p]);
            }
        }
    }
    b.mesh()
}

/// The owner's ruler (D160): a raster from 5° to 45° in a stock wider than the bar keeps the
/// locations whose ball touches the slopes, the ball's centre from 7 + 3 · sin θ to
/// 14 + 3 · sin θ off the axis, its tip never below where it touches the foot of a slope. A
/// footprint over the slopes kept the locations beside the bar too, where the ball touches
/// nothing and rode down to the stock bottom: a slot round the bar.
#[test]
fn a_slope_limited_raster_cuts_no_slot_beside_the_part() {
    let part = ruler_bar();
    let stock = Aabb3 {
        min: v3(-16.0, -2.0, 0.0),
        max: v3(16.0, 12.0, 3.0),
    };
    let c = ctx(stock, BALL);
    let mut r = raster(0.5);
    r.slope = Some(Slope {
        min_deg: Some(5.0),
        max_deg: Some(45.0),
    });
    let p = plan(&r, &c, &part).unwrap();
    let theta = m::atan2(2.0, 7.0);
    let side = 3.0 * m::sin(theta);
    let low = 1.0 - 3.0 * (1.0 - m::cos(theta));
    let pts: Vec<Vec3> = p
        .toolpath
        .chains
        .iter()
        .flat_map(|ch| ch.points[..ch.points.len() - 1].iter().copied())
        .collect();
    assert!(pts.len() > 20, "{}", pts.len());
    let (mut inner, mut outer) = (f64::INFINITY, 0.0f64);
    for q in &pts {
        let x = q.x.abs();
        assert!(
            x >= 7.0 + side - 0.01 && x <= 14.0 + side + 0.01,
            "{q} touches no slope"
        );
        assert!(q.y >= -0.01 && q.y <= 10.01, "{q} beyond the bar's ends");
        assert!(q.z >= low - 1e-6, "{q} below the foot of the slope ({low})");
        inner = inner.min(x);
        outer = outer.max(x);
    }
    assert!(inner < 7.0 + side + 0.05, "{inner}");
    assert!(outer > 14.0 + side - 0.05, "{outer}");
    let (dip, _) = worst_dip(&p, &cl(&part, BALL, 0.0), 8);
    assert!(dip <= CHORD_TOL, "{dip}");
}

/// D166: a cutter rolling over the foot of the ruler's slope, beyond the slope range's border,
/// is kept where it overlaps no stock beyond the edge. In a stock no wider than the bar the ball
/// rolls on over the edge (its tip below the foot of the slope, beside the wall, over air); in a
/// wider stock it would cut the slot and is left out
/// (`a_slope_limited_raster_cuts_no_slot_beside_the_part`).
#[test]
fn a_roll_off_over_air_is_kept_and_one_beside_stock_is_not() {
    let part = ruler_bar();
    let theta = m::atan2(2.0, 7.0);
    let low = 1.0 - 3.0 * (1.0 - m::cos(theta));
    let mut r = raster(0.5);
    r.slope = Some(Slope {
        min_deg: Some(5.0),
        max_deg: Some(45.0),
    });
    let below = |stock: Aabb3| -> usize {
        let p = plan(&r, &ctx(stock, BALL), &part).unwrap();
        p.toolpath
            .chains
            .iter()
            .flat_map(|ch| ch.points[..ch.points.len() - 1].iter().copied())
            .filter(|q| q.z < low - 1e-6)
            .count()
    };
    let flush = Aabb3 {
        min: v3(-14.0, 0.0, 0.0),
        max: v3(14.0, 10.0, 3.0),
    };
    let wide = Aabb3 {
        min: v3(-16.0, -2.0, 0.0),
        max: v3(16.0, 12.0, 3.0),
    };
    assert!(below(flush) > 0, "the roll-off over air is kept");
    assert_eq!(below(wide), 0, "the roll-off beside stock is left out");
}

/// With keep-down links, a slope range's runs are cut nearest first (`near_first`): after a run,
/// the run starting nearest its end within the budget, else the first one left. Runs on either
/// side of a band of the other range are cut side by side, and every run is cut once.
#[test]
fn runs_of_a_slope_range_are_cut_nearest_first() {
    let run = |x0: f64, x1: f64, y: f64| vec![v3(x0, y, 0.0), v3(x1, y, 0.0)];
    // Three passes, each a run left and right of a band from x = 4 to 16, zigzag.
    let chains = vec![
        run(0.0, 4.0, 0.0),
        run(16.0, 20.0, 0.0),
        run(20.0, 16.0, 1.0),
        run(4.0, 0.0, 1.0),
        run(0.0, 4.0, 2.0),
        run(16.0, 20.0, 2.0),
    ];
    let order = near_first(chains.clone(), 6.0);
    let firsts: Vec<Vec3> = order.iter().map(|c| c[0]).collect();
    assert_eq!(
        firsts,
        [
            v3(0.0, 0.0, 0.0),
            v3(4.0, 1.0, 0.0),
            v3(0.0, 2.0, 0.0),
            v3(16.0, 0.0, 0.0),
            v3(20.0, 1.0, 0.0),
            v3(16.0, 2.0, 0.0),
        ]
    );
    // Nothing within the budget: the order as given.
    assert_eq!(near_first(chains.clone(), 0.5), chains);
}

// ---- Rest finishing (M4.9) ----

use crate::material::Cut;
use crate::material::InProcess;
use std::sync::Arc;

/// A V-shaped valley along Y, its sides 30° steep (z = tan 30° · |x|), over `[-15, 15]²`.
fn valley() -> Mesh {
    let mut b = Builder::default();
    b.field((-15.0, 15.0), (-15.0, 15.0), 30, &|x, _| {
        x.abs() * m::tan(m::PI / 6.0)
    });
    b.mesh()
}

fn valley_stock() -> Aabb3 {
    Aabb3 {
        min: v3(-15.0, -15.0, 0.0),
        max: v3(15.0, 15.0, 9.0),
    }
}

/// The valley finished with an 8 mm ball at stepover 0.5 mm (passes across the valley), and
/// the context of a rest pass with a 3 mm ball after it.
fn valley_rest() -> (Mesh, Context, Plan, Context) {
    let part = valley();
    let big = ctx(valley_stock(), Cutter::Ball { d: 8.0 });
    let rough = plan(&raster(0.5), &big, &part).unwrap();
    let mut c = ctx(valley_stock(), Cutter::Ball { d: 3.0 });
    c.op_pointer = "/setups/0/operations/1".into();
    c.material = Some(Arc::new(InProcess::new(
        c.op_pointer.clone(),
        c.stock,
        vec![Arc::new(Cut {
            op_pointer: big.op_pointer.clone(),
            tool: big.tool.clone(),
            toolpath: rough.toolpath.clone(),
        })],
    )));
    (part, big, rough, c)
}

fn path_length(p: &Plan) -> f64 {
    p.toolpath
        .chains
        .iter()
        .map(|c| {
            c.points
                .windows(2)
                .map(|w| (w[1] - w[0]).length())
                .sum::<f64>()
        })
        .sum()
}

/// The highest cell top of `hf` within `r` of `c`.
fn highest_within(hf: &crate::material::Heightfield, c: Vec2, r: f64) -> f64 {
    let (nx, ny) = hf.dims();
    let mut worst = f64::NEG_INFINITY;
    for j in 0..ny {
        for i in 0..nx {
            if (hf.centre(i, j).unwrap() - c).length() <= r {
                worst = worst.max(hf.top(i, j).unwrap());
            }
        }
    }
    worst
}

/// The volume (mm³) of `ip`'s material standing more than `over` above the valley.
fn valley_excess(ip: &InProcess, over: f64) -> f64 {
    let hf = ip.heightfield(UnitVec3::Z, 0.25, 0.02).unwrap();
    let (nx, ny) = hf.dims();
    let a = hf.cell_size().x * hf.cell_size().y;
    let mut v = 0.0;
    for j in 0..ny {
        for i in 0..nx {
            let q = hf.centre(i, j).unwrap();
            let part = q.x.abs() * m::tan(m::PI / 6.0);
            v += (hf.top(i, j).unwrap() - part - over).max(0.0) * a;
        }
    }
    v
}

#[test]
fn rest_finishing_cuts_only_where_the_bigger_ball_could_not_reach() {
    let (part, big, rough, c) = valley_rest();
    let rest = Raster {
        rest: true,
        ..raster(0.5)
    };
    let r = plan(&rest, &c, &part).unwrap();
    let full = plan(&raster(0.5), &c, &part).unwrap();
    // The 8 mm ball touches the 30° sides at |x| = 4 · sin 30° = 2 when it sits in the valley,
    // and leaves the groove inside; the 3 mm ball cuts only there (measured: |x| ≤ 1.12), each
    // pass across the valley its own chain, a tenth of the full raster (273 of 2651 mm).
    let widest = r
        .toolpath
        .chains
        .iter()
        .flat_map(|ch| &ch.points[..ch.points.len() - 1])
        .map(|p| p.x.abs())
        .fold(0.0, f64::max);
    assert!(widest < 2.0, "{widest}");
    assert!(r.toolpath.chains.len() >= 60, "{}", r.toolpath.chains.len());
    let (lr, lf) = (path_length(&r), path_length(&full));
    assert!(lr < 0.2 * lf, "{lr} of {lf}");
    // The same surface where it does cut: every location is one of the full raster's moves.
    let surface = cl(&part, Cutter::Ball { d: 3.0 }, 0.0);
    let (dip, _) = worst_dip(&r, &surface, 8);
    assert!(dip <= CHORD_TOL + 1e-9, "{dip}");
    // Entered and left over the material: the rapid descent stops above the highest material
    // under the whole tool at the start, the chain ends above all of it under its end.
    let ip = c.material.as_deref().unwrap();
    let hf = ip.heightfield(UnitVec3::Z, 0.1, 0.02).unwrap();
    for ch in &r.toolpath.chains {
        let (first, last) = (ch.points[0], *ch.points.last().unwrap());
        assert!(
            ch.material_top >= highest_within(&hf, first.xy(), 1.5),
            "{first}"
        );
        assert!(ch.material_top < 3.0, "{} at {first}", ch.material_top);
        assert!(
            last.z >= highest_within(&hf, last.xy(), 1.5) + 1.0 - 1e-9,
            "{last}"
        );
        assert!(ch.enters_material);
    }
    // The groove goes: of the material more than 0.25 mm above the part (the 3 mm ball's own
    // groove is 0.23 mm deep), nothing is left (measured: 10.9 to 0.0 mm³).
    let after = InProcess::new(
        c.op_pointer.clone(),
        c.stock,
        vec![
            Arc::clone(&ip.cuts()[0]),
            Arc::new(Cut {
                op_pointer: c.op_pointer.clone(),
                tool: c.tool.clone(),
                toolpath: r.toolpath.clone(),
            }),
        ],
    );
    let (before, after) = (valley_excess(ip, 0.25), valley_excess(&after, 0.25));
    assert!(before > 5.0 && after < 0.1, "{before} → {after}");
    let _ = (big, rough);
}

#[test]
fn rest_off_finishes_exactly_as_without_the_material() {
    let (part, _, _, c) = valley_rest();
    let mut bare = c.clone();
    bare.material = None;
    assert_eq!(
        plan(&raster(1.0), &c, &part).unwrap(),
        plan(&raster(1.0), &bare, &part).unwrap()
    );
}

#[test]
fn rest_finishing_errors() {
    let (part, big, rough, c) = valley_rest();
    let rest = Raster {
        rest: true,
        ..raster(1.0)
    };
    let at = |f: &str| format!("/setups/0/operations/1{f}");
    let check = |c: &Context, code: &str, pointer: String| {
        let e = plan(&rest, c, &part).unwrap_err();
        assert_eq!((e.code, &e.pointer), (code, &pointer), "{e:?}");
        e
    };
    let mut none = c.clone();
    none.material = Some(Arc::new(InProcess::new(
        c.op_pointer.clone(),
        c.stock,
        vec![],
    )));
    check(&none, code::INVALID_VALUE, at("/kind/dropcutter/rest"));
    none.material = None;
    check(&none, code::INVALID_VALUE, at("/kind/dropcutter/rest"));
    let mut tilted = c.clone();
    tilted.tool_axis = ToolAxis::Fixed([1.0, 0.0, 0.0]);
    check(&tilted, code::UNSUPPORTED_AXIS_MODE, at("/tool_axis/fixed"));
    // A 0.2 mm ball (cells of 0.05 mm) over a 150 mm stock: past the grid's cap.
    let mut tiny = c.clone();
    tiny.tool = tool(Cutter::Ball { d: 0.2 });
    tiny.stock.min = v3(-75.0, -75.0, 0.0);
    tiny.stock.max = v3(75.0, 75.0, 9.0);
    tiny.material = Some(Arc::new(InProcess::new(
        c.op_pointer.clone(),
        tiny.stock,
        c.material.as_deref().unwrap().cuts().to_vec(),
    )));
    let mut thin = rest.clone();
    thin.stepover = 0.2;
    let e = plan(&thin, &tiny, &part).unwrap_err();
    assert_eq!(
        (e.code, e.pointer.as_str()),
        (code::TOO_LARGE, at("/kind/dropcutter/rest").as_str()),
        "{e:?}"
    );
    // The same ball again finds nothing left.
    let mut again = big.clone();
    again.op_pointer = "/setups/0/operations/1".into();
    again.material = c.material.clone();
    let e = plan(&raster(0.5), &again, &part);
    assert!(e.is_ok());
    let e = plan(
        &Raster {
            rest: true,
            ..raster(0.5)
        },
        &again,
        &part,
    )
    .unwrap_err();
    assert_eq!(
        (e.code, e.pointer.as_str()),
        (code::NOTHING_TO_CUT, at("/kind/dropcutter/rest").as_str()),
        "{e:?}"
    );
    let _ = rough;
}

// ---- Several cores (M2e.12) ----

#[test]
fn the_raster_is_the_same_on_any_number_of_threads() {
    // Walls, a needle and a dome; a stock wider than the part (stretches off the part), a
    // bottom above the floor (floored locations), zigzag joins, a slope limit, one-way passes,
    // and rest finishing.
    let part = rough_floor();
    let stock = Aabb3 {
        min: v3(-24.0, -24.0, -1.0),
        max: v3(24.0, 24.0, 13.0),
    };
    for (cutter, angle, pattern) in [
        (BALL, 0.0, FacingPattern::Zigzag),
        (FLAT, 30.0, FacingPattern::Zigzag),
        (BULL, 90.0, FacingPattern::OneWay),
    ] {
        let mut c = ctx(stock, cutter);
        c.heights.bottom = Some(0.5);
        let mut r = raster(1.5);
        r.angle = angle;
        r.pattern = pattern;
        let p = crate::par::testing::same_on_any_threads(|| plan(&r, &c, &part)).unwrap();
        let codes: Vec<&str> = p.diagnostics.iter().map(|d| d.code).collect();
        assert!(
            codes.contains(&OFF_PART) && codes.contains(&HELD_AT_BOTTOM),
            "{codes:?}"
        );
        r.slope = Some(Slope {
            min_deg: Some(20.0),
            max_deg: None,
        });
        crate::par::testing::same_on_any_threads(|| plan(&r, &c, &part)).unwrap();
        // With keep-down links (M2g.1).
        c.keep_down = true;
        let p = crate::par::testing::same_on_any_threads(|| plan(&r, &c, &part)).unwrap();
        assert!(!p.toolpath.links.is_empty());
    }
    let (part, _, _, c) = valley_rest();
    let rest = Raster {
        rest: true,
        ..raster(0.5)
    };
    crate::par::testing::same_on_any_threads(|| plan(&rest, &c, &part)).unwrap();
}

/// The passes traced each by a surface of its own and taken into the shared one in order are
/// the passes traced in order by one surface, whatever the budget: the same runs, queries,
/// floored count and first error.
#[test]
fn passes_traced_alone_and_taken_in_order_are_the_passes_traced_in_order() {
    let part = rough_floor();
    let bvh = Bvh::new(&part).unwrap();
    let passes: Vec<(Vec2, Vec2)> = (0..12)
        .map(|k| {
            let y = -15.0 + 2.5 * k as f64;
            (v2(-16.0, y), v2(16.0, y))
        })
        .collect();
    let spacing = 0.2;
    let in_order = |budget: usize| {
        let mut s = Surface::new(&bvh, BALL, 0.0, 0.0, 0.5, budget).unwrap();
        let mut out = Vec::new();
        for &(p, q) in &passes {
            let r = s.trace(p, q, spacing);
            let stop = r.is_err();
            out.push(r);
            if stop {
                break;
            }
        }
        (out, s.used(), s.floored)
    };
    let alone = |budget: usize| {
        let mut s = Surface::new(&bvh, BALL, 0.0, 0.0, 0.5, budget).unwrap();
        let forks: Vec<_> = passes
            .iter()
            .map(|&(p, q)| s.fork().trace_alone(p, q, spacing))
            .collect();
        let mut out = Vec::new();
        for (&(p, q), f) in passes.iter().zip(forks) {
            let r = match f {
                Some(f) if s.absorb(p, q, spacing, &f) => Ok(f.traced),
                _ => s.trace(p, q, spacing),
            };
            let stop = r.is_err();
            out.push(r);
            if stop {
                break;
            }
        }
        (out, s.used(), s.floored)
    };
    let (whole, total, floored) = in_order(MAX_DROPS);
    assert!(whole.iter().all(Result::is_ok) && total > 1000, "{total}");
    assert!(floored.is_some_and(|(_, n)| n > 100), "{floored:?}");
    for budget in [MAX_DROPS, total + 1, total, total - 1, total / 2, 200, 1] {
        let (a, b) = (in_order(budget), alone(budget));
        assert_eq!(a, b, "budget {budget}");
        if budget < total {
            assert!(
                matches!(a.0.last(), Some(Err(SurfaceError::Budget { .. }))),
                "budget {budget}"
            );
        }
    }
}

#[test]
fn on_one_thread_a_cancel_stops_the_raster_at_its_checkpoint() {
    let part = rough_floor();
    let stock = Aabb3 {
        min: v3(-16.0, -16.0, -1.0),
        max: v3(16.0, 16.0, 13.0),
    };
    let r = raster(2.0);
    let n = crate::par::testing::cancels_where_counted(&ctx(stock, BALL), |c| plan(&r, c, &part));
    assert!(n > 10, "{n}");
}

mod body;
mod faces;

/// The drop-cutter models cones (M5.14), but raster finishing does not take one yet: a V-bit,
/// a chamfer mill or an engraver is `unsupported` at the tool, never rastered untested.
#[test]
fn raster_finishing_refuses_a_cone() {
    let stock = Aabb3 {
        min: v3(0.0, 0.0, 0.0),
        max: v3(20.0, 20.0, 10.0),
    };
    let part = cuboid(v3(0.0, 0.0, 0.0), v3(20.0, 20.0, 8.0));
    for cutter in [
        Cutter::Vbit {
            d: 6.0,
            angle: 60.0,
            tip_d: 0.0,
        },
        Cutter::Chamfer {
            d: 6.0,
            angle: 90.0,
            tip_d: 1.0,
        },
        Cutter::Engraver {
            d: 3.0,
            angle: 30.0,
            tip_flat: 0.2,
        },
    ] {
        let e = plan(&raster(1.0), &ctx(stock, cutter), &part).unwrap_err();
        assert_eq!(e.code, code::UNSUPPORTED, "{cutter:?}");
        assert_eq!(e.pointer, "/setups/0/operations/0/tool");
    }
}

// ---- Keep-down links (M2g.1) ----

/// A dome R25 rising out of the plane z = 20 (up to r = 15, where it is 37° steep), over a
/// stock of ±18 mm: limited to slopes up to 10°, each pass crossing the dome is cut on the
/// plane, on the dome's top and on the plane again, with the steep ring between them left out.
fn ringed_dome() -> (Mesh, Context, Raster) {
    let part = cap(25.0, 22.0, 20.0, 176);
    let stock = Aabb3 {
        min: v3(-18.0, -18.0, 0.0),
        max: v3(18.0, 18.0, 26.0),
    };
    let mut c = ctx(stock, BALL);
    c.keep_down = true;
    let mut r = raster(2.0);
    r.slope = Some(Slope {
        min_deg: None,
        max_deg: Some(10.0),
    });
    (part, c, r)
}

#[test]
fn keep_down_links_cross_the_left_out_ring_on_the_surface_not_on_a_chord() {
    let (part, c, r) = ringed_dome();
    let p = plan(&r, &c, &part).unwrap();
    let chains = &p.toolpath.chains;
    let surface = cl(&part, BALL, 0.0);
    let budget = crate::keep_down_budget(6.0);
    assert_eq!(budget, 18.0);
    // A link after every chain whose end lies within the budget of the next chain's start
    // (the cutter has the part beneath it everywhere here).
    let near: Vec<usize> = chains
        .windows(2)
        .enumerate()
        .filter(|(_, w)| {
            let n = w[0].points.len();
            (w[1].points[0].xy() - w[0].points[n - 2].xy()).length() <= budget
        })
        .map(|(i, _)| i)
        .collect();
    let after: Vec<usize> = p.toolpath.links.iter().map(|l| l.after).collect();
    assert_eq!(after, near);
    let mut over_the_ring = 0;
    for l in &p.toolpath.links {
        let chain = &chains[l.after];
        assert_eq!(l.exit, 1, "the chain's feed up off the surface");
        let from = chain.points[chain.points.len() - 1 - l.exit];
        assert_eq!(l.points.last(), chains[l.after + 1].points.first());
        // Every move of the link stays on the surface within the chord tolerance, at 16
        // points per move: a straight chord across the ring would cut deep into the dome.
        let mut worst: f64 = f64::NEG_INFINITY;
        let mut a = from;
        for &b in &l.points {
            for i in 0..=16 {
                let q = a + (b - a) * (i as f64 / 16.0);
                let z = surface(q.xy()).unwrap();
                worst = worst.max(z - q.z);
            }
            a = b;
        }
        assert!(worst <= CHORD_TOL, "link after {}: {worst}", l.after);
        // Never below the lower of its ends.
        let to = chains[l.after + 1].points[0];
        let lowest = l.points.iter().map(|q| q.z).fold(f64::INFINITY, f64::min);
        assert!(
            lowest >= from.z.min(to.z) - crate::KEEP_DOWN_BELOW,
            "{lowest}"
        );
        // Where the straight chord between the link's ends would cut into the dome (more
        // than the gouge tolerance below the surface), the link follows the surface instead.
        let to = chains[l.after + 1].points[0];
        let chord_gouge = (0..=64)
            .map(|i| {
                let q = from + (to - from) * (i as f64 / 64.0);
                surface(q.xy()).unwrap() - q.z
            })
            .fold(f64::NEG_INFINITY, f64::max);
        if chord_gouge > 0.01 {
            over_the_ring += 1;
        }
    }
    eprintln!(
        "{} links, {over_the_ring} where a chord would gouge",
        p.toolpath.links.len()
    );
    // Most links cross the ring; the runs are cut nearest first (`near_first`), so some join
    // neighbouring passes on one side of it.
    assert!(over_the_ring <= p.toolpath.links.len());
    assert!(over_the_ring >= 8, "{over_the_ring}");
    // Without keep-down, or for rest finishing, no links.
    let mut off = c.clone();
    off.keep_down = false;
    assert!(plan(&r, &off, &part).unwrap().toolpath.links.is_empty());
    // The passes themselves are the same with and without, in pass order without (keep-down
    // cuts them nearest first).
    let key = |c: &Chain| format!("{:?}", c.points);
    let mut with: Vec<String> = chains.iter().map(key).collect();
    let mut without: Vec<String> = plan(&r, &off, &part)
        .unwrap()
        .toolpath
        .chains
        .iter()
        .map(key)
        .collect();
    with.sort();
    without.sort();
    assert_eq!(with, without);
}

#[test]
fn keep_down_links_stay_inside_a_region_boundary_and_out_of_its_holes() {
    // The square boundary with a square hole of `a_region_boundary_with_a_hole_keeps_the_centre_inside`:
    // across the 8 x 8 mm hole the passes split, and their pieces lie within the keep-down budget
    // of each other, but a straight link across the hole would leave the boundary. No link is
    // offered there, and the info says why.
    let part = cuboid(v3(-20.0, -20.0, -5.0), v3(20.0, 20.0, 0.0));
    let stock = Aabb3 {
        min: v3(-20.0, -20.0, -5.0),
        max: v3(20.0, 20.0, 1.0),
    };
    let sq = |h: f64| {
        Polyline::new(
            vec![
                Vertex::line(v2(-h, -h)),
                Vertex::line(v2(h, -h)),
                Vertex::line(v2(h, h)),
                Vertex::line(v2(-h, h)),
            ],
            true,
        )
        .unwrap()
    };
    let mut r = raster(1.0);
    r.boundary = Boundary::Regions(vec![Region::new(sq(10.0), vec![sq(4.0)]).unwrap()]);
    let mut c = ctx(stock, FLAT);
    c.keep_down = true;
    let plan = plan(&r, &c, &part).unwrap();
    assert!(plan.toolpath.chains.len() >= 3);
    let chains = &plan.toolpath.chains;
    for l in &plan.toolpath.links {
        let ch = &chains[l.after];
        let mut a = ch.points[ch.points.len() - 1 - l.exit];
        for &b in &l.points {
            for t in [0.0, 0.25, 0.5, 0.75, 1.0] {
                let p = (a + (b - a) * t).xy();
                assert!(p.x.abs() >= 4.0 - 1e-9 || p.y.abs() >= 4.0 - 1e-9, "{p:?}");
            }
            a = b;
        }
    }
    let withheld: Vec<&Diagnostic> = plan
        .diagnostics
        .iter()
        .filter(|d| d.code == links::KEEP_DOWN_WITHHELD)
        .collect();
    assert_eq!(withheld.len(), 1, "{:?}", plan.diagnostics);
    assert!(
        withheld[0]
            .message
            .contains("where the way between them leaves the boundary"),
        "{}",
        withheld[0].message
    );
}

/// A mushroom: a 12 x 12 mm cap 2 mm thick on a 2 x 2 mm stem, 8 mm above a plate.
fn mushroom() -> Mesh {
    let mut b = Builder::default();
    b.cuboid(v3(-15.0, -15.0, -2.0), v3(15.0, 15.0, 0.0));
    b.cuboid(v3(-1.0, -1.0, 0.0), v3(1.0, 1.0, 8.0));
    b.cuboid(v3(-6.0, -6.0, 8.0), v3(6.0, 6.0, 10.0));
    b.mesh()
}

#[test]
fn keep_down_links_over_an_overhang_ride_on_its_shadow() {
    // Drop-cutter sees the part from above: the cap's overhang shadows the stem and the plate
    // beneath it, so a link that crosses the cap rides on its top and on its edges' shadow and
    // never reaches under it. One-way passes over a band 8 mm wide: each pass is a chain, and
    // a link runs back diagonally from its end to the next pass's start, over the plate, onto
    // the cap's edge and across its top.
    let part = mushroom();
    let stock = Aabb3 {
        min: v3(-12.0, -12.0, -2.0),
        max: v3(12.0, 12.0, 11.0),
    };
    let mut c = ctx(stock, BALL);
    c.keep_down = true;
    let mut r = raster(2.0);
    r.pattern = FacingPattern::OneWay;
    r.boundary = rect(v2(-4.0, -10.0), v2(4.0, 10.0));
    let p = plan(&r, &c, &part).unwrap();
    assert!(p.toolpath.chains.len() >= 8);
    assert_eq!(p.toolpath.links.len(), p.toolpath.chains.len() - 1);
    let surface = cl(&part, BALL, -2.0);
    let chains = &p.toolpath.chains;
    for l in &p.toolpath.links {
        let ch = &chains[l.after];
        let mut a = ch.points[ch.points.len() - 1 - l.exit];
        let to = chains[l.after + 1].points[0];
        let low = a.z.min(to.z);
        for &b in &l.points {
            for i in 0..=16 {
                let q = a + (b - a) * (i as f64 / 16.0);
                let z = surface(q.xy()).unwrap();
                // On or above the surface (the cap's top where the cap is above), never under
                // the cap: within the cap's footprint grown by the radius the tip rides at or
                // above its top.
                assert!(z - q.z <= CHORD_TOL, "{q}: surface at {z}");
                if q.x.abs() < 6.0 && q.y.abs() < 6.0 {
                    assert!(q.z >= 10.0 - CHORD_TOL, "{q} under the cap");
                }
                assert!(q.z >= low - crate::KEEP_DOWN_BELOW, "{q} below both ends");
            }
            a = b;
        }
    }
}

#[test]
fn a_link_cuts_no_deeper_below_the_stock_top_than_the_deeper_cut_it_joins() {
    // The ringed dome from the full stock box (nothing cut before): a link over the left-out
    // ring runs through uncut stock, from the stock top down to the surface. Its axial depth
    // below the stock top is bounded by the deeper of the two pass points it joins, since no
    // point of it lies below the lower end (within KEEP_DOWN_BELOW).
    let (part, c, r) = ringed_dome();
    let p = plan(&r, &c, &part).unwrap();
    let top = c.stock.max.z;
    let chains = &p.toolpath.chains;
    let mut deepest: f64 = 0.0;
    for l in &p.toolpath.links {
        let ch = &chains[l.after];
        let from = ch.points[ch.points.len() - 1 - l.exit];
        let to = chains[l.after + 1].points[0];
        let ends = top - from.z.min(to.z);
        let depth = l
            .points
            .iter()
            .map(|q| top - q.z)
            .fold(f64::NEG_INFINITY, f64::max);
        assert!(depth <= ends + crate::KEEP_DOWN_BELOW, "{depth} vs {ends}");
        deepest = deepest.max(depth);
    }
    // Through more than 3.5 mm of uncut stock over the ring.
    assert!(deepest > 3.5, "{deepest}");
}

/// The guard of the callers that read a drop's `tip.z` (laser `onto`, waterline, its face
/// test): the drop-cutter takes any axis since M7.9, so they refuse every axis but +Z here with
/// `unsupported_axis_mode` instead of reading heights along it.
#[test]
fn drops_read_along_z_refuse_any_other_axis() {
    let mesh = Mesh::new(
        vec![
            Vec3::new(-5.0, -5.0, 1.0),
            Vec3::new(5.0, -5.0, 1.0),
            Vec3::new(0.0, 5.0, 1.0),
        ],
        vec![[0, 1, 2]],
    )
    .unwrap();
    let bvh = Bvh::new(&mesh).unwrap();
    let ball = Cutter::Ball { d: 2.0 };
    for axis in [
        UnitVec3::X,
        -UnitVec3::Z,
        UnitVec3::new(Vec3::new(0.0, 1.0, 1.0)).unwrap(),
        UnitVec3::new(Vec3::new(1e-12, 0.0, 1.0)).unwrap(),
    ] {
        let e = drop_along_z(&bvh, &ball, axis).unwrap_err();
        assert_eq!(e.code(), "unsupported_axis_mode", "{axis:?}");
        assert!(e.to_string().contains("+Z"), "{e}");
    }
    let k = drop_along_z(&bvh, &ball, UnitVec3::Z)
        .unwrap()
        .drop_at(Vec3::new(0.0, 0.0, 0.0))
        .unwrap()
        .unwrap();
    assert_eq!(k.tip.z, 1.0);
}
