use super::slice::SliceError;
use super::*;
use crate::dense;
use pathcraft_geom::Aabb3;
use pathcraft_geom::Vec3;
use pathcraft_job::Heights;
use pathcraft_job::Selection;
use pathcraft_job::ToolAxis;
use pathcraft_tool::Tool;

fn v3(x: f64, y: f64, z: f64) -> Vec3 {
    Vec3::new(x, y, z)
}

fn tool(cutter: Cutter) -> Tool {
    let d = cutter.diameter();
    Tool {
        number: 1,
        name: "rougher".into(),
        cutter,
        measured_d: None,
        flute_length: 40.0,
        shank_d: d,
        stickout: 50.0,
        gauge_length: 90.0,
        flutes: 3,
        center_cutting: true,
        max_ramp_angle: None,
        holder: vec![],
    }
}

fn ctx(stock: Aabb3, heights: Heights) -> Context {
    Context {
        op_pointer: "/setups/0/operations/0".into(),
        setup_pointer: "/setups/0".into(),
        tool: tool(Cutter::Flat { d: 6.0 }),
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
        self.quad(c[0], c[2], c[3], c[1]); // bottom (−z)
        self.quad(c[4], c[5], c[7], c[6]); // top (+z)
        self.quad(c[0], c[1], c[5], c[4]); // −y
        self.quad(c[2], c[6], c[7], c[3]); // +y
        self.quad(c[0], c[4], c[6], c[2]); // −x
        self.quad(c[1], c[3], c[7], c[5]); // +x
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

/// A hemisphere of radius `r` on the top (z = `zb`) of the block `[-half, half]² × [0, zb]`,
/// `n` (a multiple of 8) segments around and `rings` rings from the equator to the apex.
fn dome(r: f64, zb: f64, half: f64, n: usize, rings: usize) -> Mesh {
    assert_eq!(n % 8, 0);
    let mut b = Builder::default();
    let ang = |i: usize| 2.0 * m::PI * (i % n) as f64 / n as f64;
    let ring: Vec<Vec<u32>> = (0..rings)
        .map(|k| {
            let phi = m::PI / 2.0 * k as f64 / rings as f64;
            let (rr, z) = (r * m::cos(phi), zb + r * m::sin(phi));
            (0..n)
                .map(|i| b.v(v3(rr * m::cos(ang(i)), rr * m::sin(ang(i)), z)))
                .collect()
        })
        .collect();
    let apex = b.v(v3(0.0, 0.0, zb + r));
    let square = |i: usize, z: f64| {
        let (c, s) = (m::cos(ang(i)), m::sin(ang(i)));
        let k = half / c.abs().max(s.abs());
        // Snap the corners and edges exactly onto the square.
        let snap = |x: f64| {
            if (x.abs() - half).abs() < 1e-9 {
                half * x.signum()
            } else {
                x
            }
        };
        v3(snap(c * k), snap(s * k), z)
    };
    let top: Vec<u32> = (0..n).map(|i| b.v(square(i, zb))).collect();
    let low: Vec<u32> = (0..n).map(|i| b.v(square(i, 0.0))).collect();
    let centre = b.v(v3(0.0, 0.0, 0.0));
    for i in 0..n {
        let j = (i + 1) % n;
        for k in 0..rings - 1 {
            b.quad(ring[k][i], ring[k][j], ring[k + 1][j], ring[k + 1][i]);
        }
        b.tri(ring[rings - 1][i], ring[rings - 1][j], apex);
        b.quad(ring[0][i], top[i], top[j], ring[0][j]);
        b.quad(low[i], low[j], top[j], top[i]);
        b.tri(centre, low[j], low[i]);
    }
    b.mesh()
}

/// The signed volume of a closed mesh (positive for outward faces).
fn volume(mesh: &Mesh) -> f64 {
    mesh.iter_triangles()
        .map(|[a, b, c]| a.dot(b.cross(c)) / 6.0)
        .sum()
}

fn area(rings: &[Vec<Vec2>]) -> f64 {
    rings.iter().map(|r| slice::ring_area(r)).sum()
}

#[test]
fn test_parts_are_closed_and_face_outwards() {
    let b = cuboid(v3(0.0, 0.0, 0.0), v3(10.0, 20.0, 5.0));
    slice::check_closed(&b).unwrap();
    assert!((volume(&b) - 1000.0).abs() < 1e-9);
    let d = dome(25.0, 10.0, 40.0, 64, 16);
    slice::check_closed(&d).unwrap();
    let want = 80.0 * 80.0 * 10.0 + 2.0 / 3.0 * m::PI * 25.0f64.powi(3);
    assert!((volume(&d) - want).abs() / want < 0.01, "{}", volume(&d));
}

#[test]
fn a_box_slices_into_its_outline() {
    let b = cuboid(v3(0.0, 0.0, 0.0), v3(10.0, 20.0, 5.0));
    // Inside, every wall's two triangles cross: the corners and a point on each diagonal; on
    // the bottom face's height the section runs through the corners, each once.
    for (h, points) in [(0.0, 4), (2.5, 8), (4.999, 8)] {
        let s = slice::section(&b, h).unwrap();
        assert_eq!(s.len(), 1, "z = {h}: {s:?}");
        // Counter-clockwise: the solid on the left.
        assert!((area(&s) - 200.0).abs() < 1e-9, "z = {h}: {}", area(&s));
        assert_eq!(s[0].len(), points, "{s:?}");
        for corner in [(0.0, 0.0), (10.0, 0.0), (10.0, 20.0), (0.0, 20.0)] {
            assert!(s[0].contains(&Vec2::new(corner.0, corner.1)), "{s:?}");
        }
    }
    // The top face's height, and outside the box: nothing.
    for h in [5.0, 6.0, -1.0] {
        assert!(slice::section(&b, h).unwrap().is_empty(), "z = {h}");
    }
}

#[test]
fn a_hemisphere_slices_into_inscribed_circles() {
    let (r, zb) = (25.0, 10.0);
    let d = dome(r, zb, 40.0, 64, 16);
    for h in [10.5, 17.3, 30.0, 34.9] {
        let s = slice::section(&d, h).unwrap();
        assert_eq!(s.len(), 1, "z = {h}");
        let want = (r * r - (h - zb) * (h - zb)).sqrt();
        for p in &s[0] {
            let rho = p.length();
            assert!(rho <= want + 1e-9, "z = {h}: {rho} > {want}");
        }
        assert!(area(&s) > 0.0);
    }
    // Below the block top the section is the block's square.
    let s = slice::section(&d, 5.0).unwrap();
    assert_eq!(s.len(), 1);
    assert!((area(&s) - 6400.0).abs() < 1e-6, "{}", area(&s));
}

#[test]
fn a_vertex_on_the_plane_is_above_only_when_strictly_above() {
    let d = dome(25.0, 10.0, 40.0, 64, 16);
    // The height of the third ring's vertices, exactly.
    let h = d.vertices()[3 * 64].z;
    let s = slice::section(&d, h).unwrap();
    assert_eq!(s.len(), 1);
    // The section passes through the ring's vertices, each once.
    assert_eq!(s[0].len(), 64, "{:?}", s[0].len());
    let ring: Vec<Vec2> = d.vertices()[3 * 64..4 * 64].iter().map(|p| p.xy()).collect();
    for p in &s[0] {
        assert!(ring.contains(p), "{p:?} is not a ring vertex");
    }
    // At the block top the section is the dome's equator plus... nothing: the top face is on
    // the plane and counts as below; the walls rising from it give the equator.
    let s = slice::section(&d, 10.0).unwrap();
    assert_eq!(s.len(), 1);
    assert_eq!(s[0].len(), 64);
    assert!(s[0].iter().all(|p| (p.length() - 25.0).abs() < 1e-9));
    // The apex height: nothing.
    assert!(slice::section(&d, 35.0).unwrap().is_empty());
}

/// A mushroom: a post `[-2, 2]² × [0, 10]` under a cap `[-8, 8]² × [10, 14]`, as one closed
/// mesh (the cap's underside has a hole where the post meets it).
fn mushroom() -> Mesh {
    let mut b = Builder::default();
    let sq = |b: &mut Builder, h: f64, z: f64| -> Vec<u32> {
        [(-h, -h), (h, -h), (h, h), (-h, h)]
            .iter()
            .map(|&(x, y)| b.v(v3(x, y, z)))
            .collect()
    };
    let p0 = sq(&mut b, 2.0, 0.0);
    let p1 = sq(&mut b, 2.0, 10.0);
    let c0 = sq(&mut b, 8.0, 10.0);
    let c1 = sq(&mut b, 8.0, 14.0);
    b.quad(p0[0], p0[3], p0[2], p0[1]); // post bottom
    for i in 0..4 {
        let j = (i + 1) % 4;
        b.quad(p0[i], p0[j], p1[j], p1[i]); // post walls
        b.quad(c0[i], c0[j], c1[j], c1[i]); // cap walls
        b.quad(c0[j], c0[i], p1[i], p1[j]); // cap underside ring (faces down)
    }
    b.quad(c1[0], c1[1], c1[2], c1[3]); // cap top
    b.mesh()
}

#[test]
fn an_overhang_slices_into_the_post_and_shadows_it() {
    let mu = mushroom();
    slice::check_closed(&mu).unwrap();
    assert!((volume(&mu) - (16.0 * 10.0 + 16.0 * 16.0 * 4.0)).abs() < 1e-9);
    let s = slice::section(&mu, 5.0).unwrap();
    assert_eq!(s.len(), 1);
    assert!((area(&s) - 16.0).abs() < 1e-9);
    // The material below the cap leaves out the cap's whole shadow.
    let stock = material::grown_rect(Vec2::new(-20.0, -20.0), Vec2::new(20.0, 20.0), 0.0).unwrap();
    let slab = material::slab(&mu, 5.0, f64::INFINITY);
    let left = material::subtract(&[stock], &slab, &s, 1_000_000).unwrap();
    assert_eq!(left.len(), 1);
    let r = &left[0];
    assert!((r.area() - (1600.0 - 256.0)).abs() < 1e-6, "{}", r.area());
    assert!(!r.contains(Vec2::new(7.0, 7.0)));
    assert!(r.contains(Vec2::new(9.0, 0.0)));
}

#[test]
fn open_and_non_manifold_meshes_are_errors_with_a_location() {
    let b = cuboid(v3(0.0, 0.0, 0.0), v3(10.0, 20.0, 5.0));
    let mut tris = b.triangles().to_vec();
    tris.remove(5); // one of the −y wall's triangles
    let open = Mesh::new(b.vertices().to_vec(), tris.clone()).unwrap();
    match slice::check_closed(&open) {
        Err(SliceError::Open { at }) => assert_eq!(at.y, 0.0, "{at:?}"),
        other => panic!("{other:?}"),
    }
    match slice::section(&open, 2.5) {
        Err(SliceError::Open { at }) => {
            assert_eq!((at.y, at.z), (0.0, 2.5), "{at:?}")
        }
        other => panic!("{other:?}"),
    }
    let mut twice = b.triangles().to_vec();
    twice.push(twice[4]);
    twice.push(twice[5]);
    let nm = Mesh::new(b.vertices().to_vec(), twice).unwrap();
    assert!(matches!(
        slice::check_closed(&nm),
        Err(SliceError::NonManifold { triangles: 3, .. })
    ));
    // The plan reports it at the part.
    let c = ctx(
        Aabb3 {
            min: v3(-5.0, -5.0, 0.0),
            max: v3(15.0, 25.0, 6.0),
        },
        Heights::default(),
    );
    let e = plan(&ZLevel::default(), &c, &open).unwrap_err();
    assert_eq!(e.code, code::INVALID_VALUE);
    assert_eq!(e.pointer, "/setups/0/operations/0/geometry/part");
    assert!(e.message.contains("open at"), "{}", e.message);
}

/// Every tool-tip position of the plan, sampled along the moves (arcs within 1e-5 mm, then
/// at most `step` apart).
fn positions(p: &Plan, step: f64) -> Vec<Vec3> {
    let mut out = Vec::new();
    for c in &p.toolpath.chains {
        let pts = dense(c);
        for w in pts.windows(2) {
            let n = ((w[1] - w[0]).length() / step).ceil().max(1.0) as usize;
            for i in 0..n {
                out.push(w[0] + (w[1] - w[0]) * (i as f64 / n as f64));
            }
        }
        out.extend(pts.last());
    }
    out
}

/// The part's triangles clipped to z ≥ h, projected (exact, for measuring).
fn shadow(mesh: &Mesh, h: f64) -> Vec<Vec<Vec2>> {
    material::slab(mesh, h, f64::INFINITY)
}

fn dist_to_poly(p: Vec2, poly: &[Vec2]) -> f64 {
    let n = poly.len();
    let mut inside = true;
    let mut best = f64::INFINITY;
    let sign = slice::ring_area(poly).signum();
    for i in 0..n {
        let (a, b) = (poly[i], poly[(i + 1) % n]);
        if (b - a).cross(p - a) * sign < 0.0 {
            inside = false;
        }
        best = best.min(seg_dist(p, a, b));
    }
    if inside { 0.0 } else { best }
}

/// The smallest distance in the plane between a tool position and the part's points above
/// `z − allowance_z − margin`, over all positions: the XY clearance the floor rule keeps.
fn xy_clearance(mesh: &Mesh, pos: &[Vec3], lift: f64) -> f64 {
    let mut cache: BTreeMap<u64, Vec<Vec<Vec2>>> = BTreeMap::new();
    let mut best = f64::INFINITY;
    for p in pos {
        let h = p.z - lift;
        let polys = cache.entry(h.to_bits()).or_insert_with(|| shadow(mesh, h));
        for poly in polys.iter() {
            best = best.min(dist_to_poly(p.xy(), poly));
        }
    }
    best
}

fn heights(a: f64) -> Heights {
    Heights {
        allowance_xy: Some(a),
        allowance_z: Some(a),
        step_down: Some(2.0),
        ..Heights::default()
    }
}

#[test]
fn a_box_is_roughed_with_its_allowance_on_walls_and_top() {
    let part = cuboid(v3(0.0, 0.0, 0.0), v3(20.0, 10.0, 7.0));
    let stock = Aabb3 {
        min: v3(-10.0, -10.0, 0.0),
        max: v3(30.0, 20.0, 10.0),
    };
    let c = ctx(stock, heights(0.3));
    let p = plan(&ZLevel::default(), &c, &part).unwrap();
    assert!(!p.toolpath.reorder);
    let pos = positions(&p, 0.05);
    let clearance = xy_clearance(&part, &pos, 0.3 + WALL_MARGIN);
    assert!(clearance >= 3.0 + 0.3 + WALL_MARGIN - 1e-9, "{clearance}");
    assert!(clearance <= 3.0 + 0.35, "{clearance}");
    // Levels top-down, the box top's own level at 7.3 + margin, the last on the part bottom.
    let mut zs: Vec<f64> = p.toolpath.chains.iter().map(|c| c.points[0].z).collect();
    assert!(zs.windows(2).all(|w| w[0] >= w[1]), "{zs:?}");
    zs.dedup();
    assert!(zs.iter().any(|&z| (z - (7.3 + WALL_MARGIN)).abs() < 1e-12), "{zs:?}");
    assert_eq!(*zs.last().unwrap(), 0.0);
    // Above the box the whole stock is cleared at the box top's level: over the box too.
    let over_box = pos
        .iter()
        .filter(|q| (q.z - (7.3 + WALL_MARGIN)).abs() < 1e-12)
        .any(|q| q.x > 5.0 && q.x < 15.0 && q.y > 3.0 && q.y < 7.0);
    assert!(over_box);
    // No warning: everything is reachable.
    assert!(
        p.diagnostics.iter().all(|d| d.code != code::UNREACHABLE),
        "{:?}",
        p.diagnostics
    );
}
