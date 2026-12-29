use super::slice::SliceError;
use super::*;
use crate::dense;
use pathcraft_geom::Aabb2;
use pathcraft_geom::Aabb3;
use pathcraft_geom::Cancel;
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
        min_core: pathcraft_job::MIN_CORE_DEFAULT,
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
    let want = 80.0 * 80.0 * 10.0 + 2.0 / 3.0 * m::PI * (25.0 * 25.0 * 25.0);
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
    let ring: Vec<Vec2> = d.vertices()[3 * 64..4 * 64]
        .iter()
        .map(|p| p.xy())
        .collect();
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
    let stock = material::grown_rect(Vec2::new(-20.0, -20.0), Vec2::new(20.0, 20.0), 1.0).unwrap();
    let slab = material::slab(&mu, 5.0, f64::INFINITY);
    let left = material::subtract(&[stock], &slab, &s, 1_000_000, &Cancel::never()).unwrap();
    assert_eq!(left.len(), 1);
    let r = &left[0];
    // The grown outline (corners linearised within 1e-4 mm) minus the cap.
    let want = 1600.0 + 4.0 * 40.0 + m::PI - 256.0;
    assert!((r.area() - want).abs() < 1e-3, "{} {want}", r.area());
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
/// `z − lift`, over all positions: the XY clearance the floor rule keeps (only parts of the
/// part within `near` of a position are measured).
fn xy_clearance(mesh: &Mesh, pos: &[Vec3], lift: f64) -> f64 {
    let near = 5.0;
    let mut cache: BTreeMap<u64, Vec<(Aabb2, Vec<Vec2>)>> = BTreeMap::new();
    let mut best = f64::INFINITY;
    for p in pos {
        // Rounding: a floor's own level lies at the floor plus the lift, to the last bit.
        let h = p.z - lift + 1e-9;
        let polys = cache.entry(h.to_bits()).or_insert_with(|| {
            shadow(mesh, h)
                .into_iter()
                .map(|q| (Aabb2::from_points(q.iter().copied()).unwrap(), q))
                .collect()
        });
        let q = p.xy();
        for (bb, poly) in polys.iter() {
            if q.x < bb.min.x - near
                || q.x > bb.max.x + near
                || q.y < bb.min.y - near
                || q.y > bb.max.y + near
            {
                continue;
            }
            best = best.min(dist_to_poly(q, poly));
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
    assert!(clearance >= 3.0 + 0.3 + WALL_MARGIN - 1e-6, "{clearance}");
    assert!(clearance <= 3.0 + 0.35, "{clearance}");
    // Levels top-down, the box top's own level at 7.3 + margin, the last on the part bottom.
    let mut zs: Vec<f64> = p.toolpath.chains.iter().map(|c| c.points[0].z).collect();
    assert!(zs.windows(2).all(|w| w[0] >= w[1]), "{zs:?}");
    zs.dedup();
    assert!(
        zs.iter().any(|&z| (z - (7.3 + WALL_MARGIN)).abs() < 1e-12),
        "{zs:?}"
    );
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

/// The smallest 3D distance between the flat cutter (the cylinder of `radius` from the tip up)
/// at the positions and the sphere of radius `r` about `s`.
fn dome_clearance(pos: &[Vec3], radius: f64, s: Vec3, r: f64) -> f64 {
    pos.iter()
        .map(|p| {
            let rho = (p.xy() - s.xy()).length();
            let out = (rho - radius).max(0.0);
            let below = (p.z - s.z).max(0.0);
            // The distance from the sphere's centre to the cutter.
            (out * out + below * below).sqrt() - r
        })
        .fold(f64::INFINITY, f64::min)
}

fn dome_case() -> (Mesh, Context) {
    let part = dome(25.0, 10.0, 40.0, 64, 16);
    let stock = Aabb3 {
        min: v3(-40.0, -40.0, 0.0),
        max: v3(40.0, 40.0, 37.0),
    };
    (part, ctx(stock, heights(0.3)))
}

#[test]
fn a_hemisphere_on_a_block_keeps_the_allowance() {
    let (part, c) = dome_case();
    let p = plan(&ZLevel::default(), &c, &part).unwrap();
    let pos = positions(&p, 0.2);
    // The rule, measured on the mesh: in the plane, the radius plus the allowance from all of
    // the part above the tip less the allowance.
    let xy = xy_clearance(&part, &pos, 0.3 + WALL_MARGIN);
    assert!(xy >= 3.0 + 0.3 + WALL_MARGIN - 1e-6, "{xy}");
    assert!(xy <= 3.0 + 0.35, "{xy}");
    // In 3D, against the true sphere (the mesh is inscribed, at most `sag` inside it).
    // Half a step around and half a step up: the middle of a facet.
    let sag = 25.0 * (1.0 - m::cos(m::PI / 64.0) * m::cos(m::PI / 64.0));
    let d3 = dome_clearance(&pos, 3.0, v3(0.0, 0.0, 10.0), 25.0);
    assert!(d3 >= 0.3 - sag, "{d3}");
    assert!(d3 <= 0.3 + 0.05, "{d3}");
    // The block top keeps exactly the allowance (and the margin): its own level.
    let lowest = pos.iter().map(|q| q.z).fold(f64::INFINITY, f64::min);
    assert!((lowest - (10.3 + WALL_MARGIN)).abs() < 1e-12, "{lowest}");
    // Determinism: the same plan twice.
    assert_eq!(plan(&ZLevel::default(), &c, &part).unwrap(), p);
}

/// #556: the hemisphere rough (c17's shape) with a shank as wide as the cut and flutes shorter
/// than its 26.7 mm into the stock plans, as on main, and now says that the shank runs below the
/// flutes (a warning; the verifier judges contact).
#[test]
fn a_hemisphere_roughed_deeper_than_the_flutes_plans_with_a_warning() {
    let (part, mut c) = dome_case();
    c.tool.flute_length = 20.0;
    c.tool.shank_d = 6.0;
    let p = plan(&ZLevel::default(), &c, &part).unwrap();
    let warn: Vec<_> = p
        .diagnostics
        .iter()
        .filter(|x| x.code == code::DEEPER_THAN_FLUTES)
        .collect();
    assert_eq!(warn.len(), 1, "{:?}", p.diagnostics);
    assert_eq!(warn[0].severity, Severity::Warning);
    assert!(
        warn[0].message.contains("more than the flute length 20 mm"),
        "{}",
        warn[0].message
    );
    // The path is the one planned without the warning: only the report changes.
    let mut long = c.clone();
    long.tool.flute_length = 40.0;
    assert_eq!(
        plan(&ZLevel::default(), &long, &part).unwrap().toolpath,
        p.toolpath
    );
}

#[test]
fn levels_clear_the_stock_up_to_its_edges_and_measure_the_material_above_each_entry() {
    let part = cuboid(v3(0.0, 0.0, 0.0), v3(20.0, 10.0, 7.0));
    let stock = Aabb3 {
        min: v3(-10.0, -10.0, 0.0),
        max: v3(30.0, 20.0, 10.0),
    };
    let c = ctx(stock, heights(0.3));
    let p = plan(&ZLevel::default(), &c, &part).unwrap();
    let pos = positions(&p, 0.2);
    // At the first level (z = 8) every point of the stock is within the radius of the path.
    let first: Vec<Vec2> = pos
        .iter()
        .filter(|q| (q.z - 8.0).abs() < 1e-12)
        .map(|q| q.xy())
        .collect();
    assert!(!first.is_empty());
    for i in 0..=40 {
        for j in 0..=30 {
            let s = Vec2::new(-10.0 + i as f64, -10.0 + j as f64);
            let d = first
                .iter()
                .map(|q| (*q - s).length())
                .fold(f64::INFINITY, f64::min);
            assert!(d <= 3.0, "({}, {}) is {d} from the path", s.x, s.y);
        }
    }
    // The first level enters under the stock top; every later one under the level before it
    // (everything was cleared there), never lower.
    let mut levels: Vec<f64> = p.toolpath.chains.iter().map(|c| c.points[0].z).collect();
    levels.dedup();
    for ch in &p.toolpath.chains {
        let z = ch.points[0].z;
        let k = levels.iter().position(|&l| l == z).unwrap();
        assert!(ch.enters_material);
        let want = if k == 0 { 10.0 } else { levels[k - 1] };
        assert_eq!(ch.material_top, want, "z = {z}");
    }
}

/// Review B6: the pass along the stock edge cut nothing the ring inside it had not, except a
/// sliver at each stock corner. It is left out; the corners are still cut, on every level (no
/// column of stock stands at a corner): every point of the band within the radius inside the
/// stock outline, sampled every 0.05 mm along it and at its corners, lies within the radius of a
/// move of that level. Hardly any path runs along the outline, and an info says so.
#[test]
fn the_stock_edge_pass_is_left_out_but_the_corners_are_cut() {
    let part = cuboid(v3(0.0, 0.0, 0.0), v3(20.0, 10.0, 7.0));
    let stock = Aabb3 {
        min: v3(-10.0, -10.0, 0.0),
        max: v3(30.0, 20.0, 10.0),
    };
    let c = ctx(stock, heights(0.3));
    let p = plan(&ZLevel::default(), &c, &part).unwrap();
    let mut levels: Vec<f64> = p.toolpath.chains.iter().map(|c| c.points[0].z).collect();
    levels.dedup();
    assert!(levels.len() >= 4, "{levels:?}");
    let seg_dist = |q: Vec2, a: Vec2, b: Vec2| {
        let d = b - a;
        let t = if d.dot(d) > 0.0 {
            ((q - a).dot(d) / d.dot(d)).clamp(0.0, 1.0)
        } else {
            0.0
        };
        (q - (a + d * t)).length()
    };
    let on_edge = |q: Vec2| {
        (q.x - -10.0).abs() < 1e-3
            || (q.x - 30.0).abs() < 1e-3
            || (q.y - -10.0).abs() < 1e-3
            || (q.y - 20.0).abs() < 1e-3
    };
    for &z in &levels {
        let mut segs = Vec::new();
        for ch in p.toolpath.chains.iter().filter(|ch| ch.points[0].z == z) {
            for w in ch.points.windows(2) {
                segs.push((w[0].xy(), w[1].xy()));
            }
        }
        let reached = |q: Vec2| {
            segs.iter()
                .map(|&(a, b)| seg_dist(q, a, b))
                .fold(f64::INFINITY, f64::min)
        };
        // The corners, and the band along every edge, at its outer and inner rim.
        let mut samples = vec![
            Vec2::new(-10.0, -10.0),
            Vec2::new(30.0, -10.0),
            Vec2::new(30.0, 20.0),
            Vec2::new(-10.0, 20.0),
        ];
        for k in 0..=800 {
            let x = -10.0 + 40.0 * k as f64 / 800.0;
            samples.extend([Vec2::new(x, -10.0), Vec2::new(x, 20.0)]);
            let y = -10.0 + 30.0 * k as f64 / 800.0;
            samples.extend([Vec2::new(-10.0, y), Vec2::new(30.0, y)]);
        }
        for q in samples {
            let d = reached(q);
            assert!(
                d <= 3.0 + 1e-9,
                "z = {z}: ({}, {}) is {d} from the moves",
                q.x,
                q.y
            );
        }
        // No pass runs along the outline any more: what lies on it is the corner detours.
        let along: f64 = segs
            .iter()
            .filter(|(a, b)| on_edge(*a) && on_edge(*b))
            .map(|(a, b)| (*b - *a).length())
            .sum();
        assert!(along < 1.0, "z = {z}: {along} mm along the outline");
    }
    let notes: Vec<&Diagnostic> = p
        .diagnostics
        .iter()
        .filter(|d| d.code == code::EDGE_PASS_REDUCED)
        .collect();
    assert_eq!(notes.len(), 1, "{:?}", p.diagnostics);
    assert_eq!(notes[0].severity, Severity::Info);
    assert!(notes[0].message.contains("from ("), "{}", notes[0].message);
}

#[test]
fn material_left_above_an_entry_raises_it() {
    // A level whose path covers only the left half: an entry on the right sees the stock top.
    let left = Track::lines(vec![Vec2::new(0.0, 0.0), Vec2::new(0.0, 10.0)]);
    let mut segs = Vec::new();
    segments(&left, &mut segs);
    let swept = vec![Swept::new(8.0, 3.0, segs, 3.0)];
    let flat = |rho: f64| (rho <= 3.0).then_some(0.0);
    assert_eq!(
        material_top(&swept, 10.0, Vec2::new(0.0, 5.0), 3.0, &flat, None),
        8.0
    );
    assert_eq!(
        material_top(&swept, 10.0, Vec2::new(1.0, 5.0), 3.0, &flat, None),
        10.0
    );
    // A ball leaves its profile: at the edge of its reach the material stands up to its radius.
    let ball = |rho: f64| (rho <= 3.0).then(|| 3.0 - (9.0 - rho * rho).sqrt());
    let t = material_top(&swept, 20.0, Vec2::new(0.0, 5.0), 3.0, &ball, None);
    assert!((t - 11.0).abs() < 1e-9, "{t}");
}

/// Review A4: a footprint reaching past the stock's outline counts only its points inside it.
/// The entry at x = 1 sees the stock top while the stock runs on past the path's reach; with the
/// stock ending at x = 3, every point of it under the tool was cut to 8. A footprint wholly
/// beside the stock has no material at all: the stock's bottom.
#[test]
fn material_beside_the_stock_does_not_count() {
    let left = Track::lines(vec![Vec2::new(0.0, 0.0), Vec2::new(0.0, 10.0)]);
    let mut segs = Vec::new();
    segments(&left, &mut segs);
    let swept = vec![Swept::new(8.0, 3.0, segs, 3.0)];
    let flat = |rho: f64| (rho <= 3.0).then_some(0.0);
    let wide = Aabb3 {
        min: v3(-20.0, -20.0, -5.0),
        max: v3(20.0, 20.0, 10.0),
    };
    let narrow = Aabb3 {
        max: v3(3.0, 20.0, 10.0),
        ..wide
    };
    let e = Vec2::new(1.0, 5.0);
    assert_eq!(material_top(&swept, 10.0, e, 3.0, &flat, Some(&wide)), 10.0);
    assert_eq!(
        material_top(&swept, 10.0, e, 3.0, &flat, Some(&narrow)),
        8.0
    );
    let beside = Vec2::new(10.0, 5.0);
    assert_eq!(
        material_top(&swept, 10.0, beside, 3.0, &flat, Some(&narrow)),
        -5.0
    );
    // Before any level, inside the stock: the top; beside it: the bottom.
    assert_eq!(material_top(&[], 10.0, e, 3.0, &flat, Some(&narrow)), 10.0);
    assert_eq!(
        material_top(&[], 10.0, beside, 3.0, &flat, Some(&narrow)),
        -5.0
    );
}

#[test]
fn an_overhang_keeps_the_tool_out_of_its_shadow() {
    let part = mushroom();
    let stock = Aabb3 {
        min: v3(-20.0, -20.0, 0.0),
        max: v3(20.0, 20.0, 15.0),
    };
    let c = ctx(stock, heights(0.5));
    let p = plan(&ZLevel::default(), &c, &part).unwrap();
    let pos = positions(&p, 0.2);
    let xy = xy_clearance(&part, &pos, 0.5 + WALL_MARGIN);
    assert!(xy >= 3.0 + 0.5 + WALL_MARGIN - 1e-6, "{xy}");
    // Below the cap the tool stays outside the cap's shadow grown by radius and allowance.
    let under: Vec<&Vec3> = pos.iter().filter(|q| q.z < 9.0).collect();
    assert!(!under.is_empty());
    for q in under {
        let (dx, dy) = ((q.x.abs() - 8.0).max(0.0), (q.y.abs() - 8.0).max(0.0));
        assert!((dx * dx + dy * dy).sqrt() >= 3.5 - 1e-6, "{q:?}");
    }
}

#[test]
fn material_narrower_than_the_tool_is_reported_where_it_is() {
    // Two blocks 4 mm apart: the 6 mm tool cannot enter the gap.
    let mut b = Builder::default();
    b.cuboid(v3(0.0, 0.0, 0.0), v3(10.0, 20.0, 8.0));
    b.cuboid(v3(14.0, 0.0, 0.0), v3(24.0, 20.0, 8.0));
    let part = b.mesh();
    let stock = Aabb3 {
        min: v3(-10.0, -10.0, 0.0),
        max: v3(34.0, 30.0, 10.0),
    };
    let c = ctx(stock, heights(0.0));
    let p = plan(&ZLevel::default(), &c, &part).unwrap();
    let w: Vec<&Diagnostic> = p
        .diagnostics
        .iter()
        .filter(|d| d.code == code::UNREACHABLE)
        .collect();
    assert!(!w.is_empty(), "{:?}", p.diagnostics);
    assert!(w.iter().all(|d| d.severity == Severity::Warning));
    assert_eq!(w[0].pointer, "/setups/0/operations/0/geometry");
    // One place, in the gap, over the levels below the blocks' tops.
    let x_of = |m: &str| -> f64 {
        let rest = m.split("near (").nth(1).unwrap();
        rest.split(',').next().unwrap().parse().unwrap()
    };
    let gap = w
        .iter()
        .find(|d| (10.0..14.0).contains(&x_of(&d.message)))
        .unwrap_or_else(|| panic!("{w:?}"));
    // From the first level below the tops (z = 8, which keeps the part 0.001 mm below) down.
    assert!(
        gap.message.contains("on the levels from z = 8 to 0"),
        "{}",
        gap.message
    );
    // The tool never enters the gap.
    let pos = positions(&p, 0.2);
    let xy = xy_clearance(&part, &pos, WALL_MARGIN);
    assert!(xy >= 3.0 + WALL_MARGIN - 1e-6, "{xy}");
}

#[test]
fn ball_and_bull_nose_end_mills_rough_with_the_flat_clearance() {
    let (part, c) = dome_case();
    let flat = plan(&ZLevel::default(), &c, &part).unwrap();
    for cutter in [Cutter::Ball { d: 6.0 }, Cutter::Bull { d: 6.0, r: 1.0 }] {
        let mut c = c.clone();
        c.tool = tool(cutter);
        let p = plan(&ZLevel::default(), &c, &part).unwrap();
        // The same paths: the clearance is the flat cylinder's.
        let pts = |p: &Plan| -> Vec<Vec<Vec3>> {
            p.toolpath.chains.iter().map(|c| c.points.clone()).collect()
        };
        assert_eq!(pts(&p), pts(&flat));
        let info = p
            .diagnostics
            .iter()
            .find(|d| d.code == code::ROUNDED_CUTTER)
            .unwrap();
        assert_eq!(info.severity, Severity::Info);
        assert!(
            info.message.contains(cutter.kind_name()),
            "{}",
            info.message
        );
        // The material under the entries counts the corner radius the cutter leaves.
        for (a, b) in p.toolpath.chains.iter().zip(&flat.toolpath.chains) {
            assert!(
                a.material_top >= b.material_top,
                "{} {}",
                a.material_top,
                b.material_top
            );
        }
    }
}

#[test]
fn patterns_directions_and_helix_entries_plan() {
    let part = cuboid(v3(0.0, 0.0, 0.0), v3(20.0, 10.0, 7.0));
    let stock = Aabb3 {
        min: v3(-10.0, -10.0, 0.0),
        max: v3(30.0, 20.0, 10.0),
    };
    let mut c = ctx(stock, heights(0.3));
    c.helix_r = Some(1.5);
    for (pattern, direction) in [
        (PocketPattern::Zigzag, CutDirection::Climb),
        (PocketPattern::Offset, CutDirection::Conventional),
    ] {
        let z = ZLevel {
            pattern,
            direction,
            angle: 30.0,
            ..ZLevel::default()
        };
        let p = plan(&z, &c, &part).unwrap();
        let pos = positions(&p, 0.2);
        assert!(xy_clearance(&part, &pos, 0.3 + WALL_MARGIN) >= 3.3 + WALL_MARGIN - 1e-6);
        // Every path starts where a helix fits.
        assert!(
            p.toolpath.chains.iter().all(|ch| ch.entry_room >= 3.0),
            "{pattern:?}"
        );
    }
}

#[test]
fn bad_parameters_and_unsupported_set_ups_are_errors() {
    let part = cuboid(v3(0.0, 0.0, 0.0), v3(20.0, 10.0, 7.0));
    let stock = Aabb3 {
        min: v3(-10.0, -10.0, 0.0),
        max: v3(30.0, 20.0, 10.0),
    };
    let base = ctx(stock, heights(0.3));
    let at = |f: &str| format!("/setups/0/operations/0{f}");
    let check = |c: &Context, z: &ZLevel, code: &str, pointer: String| {
        let e = plan(z, c, &part).unwrap_err();
        assert_eq!((e.code, &e.pointer), (code, &pointer), "{e:?}");
    };
    for s in [0.0, -0.1, 0.51, f64::NAN, f64::INFINITY] {
        let z = ZLevel {
            stepover: s,
            ..ZLevel::default()
        };
        check(&base, &z, code::INVALID_VALUE, at("/kind/zlevel/stepover"));
    }
    let z = ZLevel {
        angle: f64::NAN,
        ..ZLevel::default()
    };
    check(&base, &z, code::INVALID_VALUE, at("/kind/zlevel/angle"));
    let with = |f: &dyn Fn(&mut Heights)| {
        let mut c = base.clone();
        f(&mut c.heights);
        c
    };
    let d = ZLevel::default();
    let cases: Vec<(Context, &str, &str)> = vec![
        (
            with(&|h| h.allowance_xy = Some(-0.1)),
            code::INVALID_VALUE,
            "/heights/allowance_xy",
        ),
        (
            with(&|h| h.allowance_z = Some(f64::NAN)),
            code::INVALID_VALUE,
            "/heights/allowance_z",
        ),
        (
            with(&|h| h.top = Some(9.0)),
            code::INVALID_VALUE,
            "/heights/top",
        ),
        (
            with(&|h| h.top = Some(f64::INFINITY)),
            code::INVALID_VALUE,
            "/heights/top",
        ),
        (
            with(&|h| h.bottom = Some(-1.0)),
            code::INVALID_VALUE,
            "/heights/bottom",
        ),
        (
            with(&|h| h.bottom = Some(f64::NAN)),
            code::INVALID_VALUE,
            "/heights/bottom",
        ),
        (
            with(&|h| h.bottom = Some(12.0)),
            code::INVALID_VALUE,
            "/heights/bottom",
        ),
        (
            with(&|h| h.step_down = Some(0.0)),
            code::INVALID_VALUE,
            "/heights/step_down",
        ),
        (
            with(&|h| h.step_down = Some(f64::NAN)),
            code::INVALID_VALUE,
            "/heights/step_down",
        ),
        (
            with(&|h| h.step_down = Some(41.0)),
            code::INVALID_VALUE,
            "/heights/step_down",
        ),
        (
            with(&|h| h.step_down = Some(1e-6)),
            code::TOO_LARGE,
            "/heights/step_down",
        ),
    ];
    for (c, code, field) in cases {
        let e = plan(&d, &c, &part).unwrap_err();
        assert_eq!(e.code, code, "{field}: {e:?}");
        assert!(e.pointer.ends_with(field), "{field}: {e:?}");
    }
    // Rule 7: only the fixed +Z axis.
    let mut c = base.clone();
    c.tool_axis = ToolAxis::Fixed([1.0, 0.0, 0.0]);
    check(&c, &d, code::UNSUPPORTED_AXIS_MODE, at("/tool_axis/fixed"));
    // Deeper than the stickout: the holder would hit the stock.
    let mut c = base.clone();
    c.tool.stickout = 8.0;
    check(&c, &d, code::INVALID_VALUE, at("/heights/bottom"));
    // Deeper than the flutes (10 mm into the stock), #556: a shank wider than the cut is
    // refused, naming the numbers, just under the depth, and plans just over it.
    let mut c = base.clone();
    c.tool.shank_d = 8.0;
    c.tool.flute_length = 9.999;
    check(&c, &d, code::INVALID_VALUE, at("/heights/bottom"));
    let e = plan(&d, &c, &part).unwrap_err();
    assert!(
        e.message
            .contains("10 mm deep, more than the flute length 9.999 mm"),
        "{e}"
    );
    c.tool.flute_length = 10.001;
    let p = plan(&d, &c, &part).unwrap();
    assert!(
        !p.diagnostics
            .iter()
            .any(|x| x.code == code::DEEPER_THAN_FLUTES)
    );
    // A shank as wide as the cut plans with a warning: the levels above cleared its way past
    // sloped walls, but this block's walls are vertical above the levels, so it may rub; the
    // verifier judges.
    c.tool.shank_d = 6.0;
    c.tool.flute_length = 9.999;
    let p = plan(&d, &c, &part).unwrap();
    let warn: Vec<_> = p
        .diagnostics
        .iter()
        .filter(|x| x.code == code::DEEPER_THAN_FLUTES)
        .collect();
    assert_eq!(warn.len(), 1);
    assert_eq!(warn[0].severity, Severity::Warning);
    assert!(warn[0].pointer.ends_with("/heights/bottom"));
    assert!(
        warn[0]
            .message
            .contains("shank (6 mm) runs below the flutes"),
        "{}",
        warn[0].message
    );
    // A reduced neck: planned, with an info.
    c.tool.shank_d = 4.0;
    c.tool.flute_length = 5.0;
    let p = plan(&d, &c, &part).unwrap();
    assert!(
        p.diagnostics
            .iter()
            .any(|x| x.code == code::DEEPER_THAN_FLUTES && x.severity == Severity::Info),
        "{:?}",
        p.diagnostics
    );
    // Selections of parts of the part are not implemented.
    let mut c = base.clone();
    c.select = Selection::Faces(vec![0]);
    check(&c, &d, code::UNSUPPORTED, at("/geometry/select/faces"));
    // A stock entirely inside the part leaves nothing to cut.
    let inside = Aabb3 {
        min: v3(2.0, 2.0, 0.0),
        max: v3(18.0, 8.0, 6.0),
    };
    let c = ctx(inside, heights(0.0));
    check(&c, &d, code::NOTHING_TO_CUT, at("/geometry"));
}

// ---- Rest roughing (M4.9) ----

use crate::material::Cut;
use crate::material::InProcess;
use pathcraft_geom::UnitVec3;
use std::sync::Arc;

const REST_OP: &str = "/setups/0/operations/1";

/// A hemisphere R10 on the block `[-15, 15]² × [0, 2]` in stock to z = 14, roughed with a 6 mm
/// flat end mill at step-down 2 mm, leaving 0.3 mm: the part, the rough's context and plan.
fn rest_case() -> (Mesh, Context, Plan) {
    let part = dome(10.0, 2.0, 15.0, 64, 16);
    let stock = Aabb3 {
        min: v3(-15.0, -15.0, 0.0),
        max: v3(15.0, 15.0, 14.0),
    };
    let c = ctx(stock, heights(0.3));
    let rough = plan(&ZLevel::default(), &c, &part).unwrap();
    (part, c, rough)
}

/// The rest context: operation 1 with a `d` mm flat end mill at step-down `step`, after `cuts`.
fn rest_ctx(rough: &Context, d: f64, step: f64, cuts: Vec<Arc<Cut>>) -> Context {
    let mut c = rough.clone();
    c.op_pointer = REST_OP.into();
    c.tool = tool(Cutter::Flat { d });
    c.heights.step_down = Some(step);
    c.material = Some(Arc::new(InProcess::new(REST_OP, c.stock, cuts)));
    c
}

fn cut_of(c: &Context, p: &Plan) -> Arc<Cut> {
    Arc::new(Cut {
        op_pointer: c.op_pointer.clone(),
        tool: c.tool.clone(),
        toolpath: p.toolpath.clone(),
    })
}

fn length(p: &Plan) -> f64 {
    p.toolpath
        .chains
        .iter()
        .map(|c| {
            dense(c)
                .windows(2)
                .map(|w| (w[1] - w[0]).length())
                .sum::<f64>()
        })
        .sum()
}

/// The dome of [`rest_case`]: its height at `p` (the block top outside it).
fn rest_dome_height(p: Vec2) -> f64 {
    2.0 + (100.0 - p.dot(p)).max(0.0).sqrt()
}

/// The volume (mm³) of `ip`'s material standing more than `over` above the dome of
/// [`rest_case`] where it is no steeper than 53° (within 8 mm of its axis; on steeper flanks a
/// height above the surface says little), on cells of `cell`.
fn excess(ip: &InProcess, cell: f64, over: f64) -> f64 {
    let hf = ip.heightfield(UnitVec3::Z, cell, 0.01).unwrap();
    let (nx, ny) = hf.dims();
    let a = hf.cell_size().x * hf.cell_size().y;
    let mut v = 0.0;
    for j in 0..ny {
        for i in 0..nx {
            let q = hf.centre(i, j).unwrap();
            if q.length() <= 8.0 {
                v += (hf.top(i, j).unwrap() - rest_dome_height(q) - over).max(0.0) * a;
            }
        }
    }
    v
}

/// How far (mm, in the plane) a tool position lies outside the dome of [`rest_case`] at its
/// height.
fn outside_dome(p: Vec3) -> f64 {
    p.xy().length() - (100.0 - (p.z - 2.0) * (p.z - 2.0)).max(0.0).sqrt()
}

#[test]
fn rest_roughing_cuts_only_the_steps_the_bigger_tool_left() {
    let (part, c, rough) = rest_case();
    let first = cut_of(&c, &rough);
    let rc = rest_ctx(&c, 3.0, 0.5, vec![Arc::clone(&first)]);
    let rest = ZLevel {
        rest: true,
        ..ZLevel::default()
    };
    let r = plan(&rest, &rc, &part).unwrap();
    let full = plan(&ZLevel::default(), &rc, &part).unwrap();
    // A tenth of a full rough with the small tool (measured: 1515 of 14 776 mm).
    let (lr, lf) = (length(&r), length(&full));
    assert!(lr < 0.2 * lf, "{lr} of {lf}");
    // Only near the steps: every position within the big tool's diameter of the dome (it cut
    // everything farther out), where the full rough reaches the stock's corners.
    let pos = positions(&r, 0.2);
    let far = pos.iter().map(|&p| outside_dome(p)).fold(0.0, f64::max);
    assert!(far < 6.0, "{far}");
    let far_full = positions(&full, 0.5)
        .iter()
        .map(|&p| outside_dome(p))
        .fold(0.0, f64::max);
    assert!(far_full > 10.0, "{far_full}");
    // With the same allowance as the full pass.
    let xy = xy_clearance(&part, &pos, 0.3 + WALL_MARGIN);
    assert!(xy >= 1.5 + 0.3 + WALL_MARGIN - 1e-6, "{xy}");
    // The steps go: of the material standing more than the small tool's step (0.5 mm) above
    // the allowance on the dome, a fraction is left (measured: 138 to 9 mm³), and nothing more
    // than 1 mm above it (69 to 0 mm³).
    let after_ip = InProcess::new(REST_OP, rc.stock, vec![first, cut_of(&rc, &r)]);
    let material = rc.material.as_deref().unwrap();
    let (before, after) = (excess(material, 0.1, 0.8), excess(&after_ip, 0.1, 0.8));
    assert!(after < 0.1 * before, "{before} → {after}");
    let (before, after) = (excess(material, 0.1, 1.3), excess(&after_ip, 0.1, 1.3));
    assert!(before > 50.0 && after < 1.0, "{before} → {after}");
}

#[test]
fn rest_roughing_entries_stop_above_the_material_left() {
    let (part, c, rough) = rest_case();
    let first = cut_of(&c, &rough);
    let rc = rest_ctx(&c, 3.0, 0.5, vec![Arc::clone(&first)]);
    let rest = ZLevel {
        rest: true,
        ..ZLevel::default()
    };
    let r = plan(&rest, &rc, &part).unwrap();
    let mut lowered = 0;
    for k in 0..r.toolpath.chains.len() {
        // The material when chain k starts: the rough and the rest's own chains before it.
        let done = Toolpath {
            chains: r.toolpath.chains[..k].to_vec(),
            ..r.toolpath.clone()
        };
        let ip = InProcess::new(
            REST_OP,
            rc.stock,
            vec![
                Arc::clone(&first),
                Arc::new(Cut {
                    op_pointer: REST_OP.into(),
                    tool: rc.tool.clone(),
                    toolpath: done,
                }),
            ],
        );
        let hf = ip.heightfield(UnitVec3::Z, 0.1, 0.01).unwrap();
        let ch = &r.toolpath.chains[k];
        let start = ch.points[0];
        let (nx, ny) = hf.dims();
        let mut worst = f64::NEG_INFINITY;
        for j in 0..ny {
            for i in 0..nx {
                if (hf.centre(i, j).unwrap() - start.xy()).length() <= 1.5 {
                    worst = worst.max(hf.top(i, j).unwrap());
                }
            }
        }
        assert!(
            ch.material_top >= worst - 1e-9,
            "chain {k}: {} < {worst}",
            ch.material_top
        );
        assert!(ch.material_top <= rc.stock.max.z);
        if ch.material_top < 13.0 {
            lowered += 1;
        }
    }
    // Most entries stop well below the stock top.
    assert!(2 * lowered > r.toolpath.chains.len(), "{lowered}");
}

#[test]
fn rest_off_plans_exactly_as_without_the_material() {
    let (part, c, rough) = rest_case();
    let rc = rest_ctx(&c, 3.0, 1.0, vec![cut_of(&c, &rough)]);
    let mut bare = rc.clone();
    bare.material = None;
    assert_eq!(
        plan(&ZLevel::default(), &rc, &part).unwrap(),
        plan(&ZLevel::default(), &bare, &part).unwrap()
    );
}

#[test]
fn rest_roughing_errors() {
    let (part, c, rough) = rest_case();
    let rest = ZLevel {
        rest: true,
        ..ZLevel::default()
    };
    let at = |f: &str| format!("{REST_OP}{f}");
    let check = |c: &Context, code: &str, pointer: String| {
        let e = plan(&rest, c, &part).unwrap_err();
        assert_eq!((e.code, &e.pointer), (code, &pointer), "{e:?}");
        e
    };
    // No earlier operation: no material at all, or none cut before.
    let mut none = rest_ctx(&c, 3.0, 1.0, vec![]);
    let e = check(&none, code::INVALID_VALUE, at("/kind/zlevel/rest"));
    assert!(
        e.message.contains("no enabled operation comes before"),
        "{}",
        e.message
    );
    none.material = None;
    check(&none, code::INVALID_VALUE, at("/kind/zlevel/rest"));
    // Another tool axis.
    let mut tilted = rest_ctx(&c, 3.0, 1.0, vec![cut_of(&c, &rough)]);
    tilted.tool_axis = ToolAxis::Fixed([0.0, 1.0, 0.0]);
    check(&tilted, code::UNSUPPORTED_AXIS_MODE, at("/tool_axis/fixed"));
    // A grid past the cap: a 0.1 mm tool (cells of 0.05 mm) over a 200 mm stock.
    let mut big = rest_ctx(&c, 0.1, 1.0, vec![cut_of(&c, &rough)]);
    big.stock.min = v3(-100.0, -100.0, 0.0);
    big.stock.max = v3(100.0, 100.0, 14.0);
    big.material = Some(Arc::new(InProcess::new(
        REST_OP,
        big.stock,
        vec![cut_of(&c, &rough)],
    )));
    let e = check(&big, code::TOO_LARGE, at("/kind/zlevel/rest"));
    assert!(e.message.contains("0.05 mm"), "{}", e.message);
    // An earlier operation that left nothing this tool reaches: the same tool and steps again.
    let mut again = c.clone();
    again.op_pointer = REST_OP.into();
    again.material = Some(Arc::new(InProcess::new(
        REST_OP,
        c.stock,
        vec![cut_of(&c, &rough)],
    )));
    let e = check(&again, code::NOTHING_TO_CUT, at("/kind/zlevel/rest"));
    assert!(e.message.contains("left no material"), "{}", e.message);
}

// ---- Several cores (M2e.12) ----

#[test]
fn the_levels_are_the_same_on_any_number_of_threads() {
    // A dome with an allowance (unreachable pieces reported), zigzag and offset clearing, a
    // mushroom (an overhang), and rest roughing after a rough.
    let (part, c) = dome_case();
    for pattern in [PocketPattern::Offset, PocketPattern::Zigzag] {
        let z = ZLevel {
            pattern,
            stepover: 0.5,
            ..ZLevel::default()
        };
        let p = crate::par::testing::same_on_any_threads(|| plan(&z, &c, &part)).unwrap();
        assert!(p.toolpath.chains.len() > 10);
    }
    let mushroom = mushroom();
    let b = mushroom.bbox();
    let stock = Aabb3 {
        min: v3(b.min.x - 2.0, b.min.y - 2.0, b.min.z),
        max: v3(b.max.x + 2.0, b.max.y + 2.0, b.max.z + 1.0),
    };
    crate::par::testing::same_on_any_threads(|| {
        plan(&ZLevel::default(), &ctx(stock, heights(0.2)), &mushroom)
    })
    .unwrap();
    let (part, c, rough) = rest_case();
    let rc = rest_ctx(&c, 3.0, 0.5, vec![cut_of(&c, &rough)]);
    let rest = ZLevel {
        rest: true,
        ..ZLevel::default()
    };
    crate::par::testing::same_on_any_threads(|| plan(&rest, &rc, &part)).unwrap();
}

#[test]
fn on_one_thread_a_cancel_stops_the_levels_at_their_checkpoint() {
    let (part, c, _) = rest_case();
    let n = crate::par::testing::cancels_where_counted(&c, |c| plan(&ZLevel::default(), c, &part));
    assert!(n > 20, "{n}");
}

/// A level's material subtraction checks the token inside its arrangement and while it labels
/// the faces: a cancel at any of those checkpoints stops it there, and the subtraction with a
/// token left unset is the one without (M2e.9).
#[test]
fn a_cancel_stops_the_material_subtraction_at_its_checkpoint() {
    let part = dome(10.0, 2.0, 15.0, 64, 16);
    let prev =
        vec![material::grown_rect(Vec2::new(-15.0, -15.0), Vec2::new(15.0, 15.0), 3.5).unwrap()];
    let slab = material::slab(&part, 6.0, f64::INFINITY);
    let section = slice::section(&part, 6.0).unwrap();
    let plain = material::subtract(&prev, &slab, &section, 1_000_000, &Cancel::never()).unwrap();
    assert_eq!(plain.len(), 1);
    let seen: Arc<std::sync::Mutex<Vec<String>>> = Arc::default();
    let s = Arc::clone(&seen);
    let probe = Cancel::with_probe(Arc::new(move |at| {
        s.lock().unwrap().push(at.file().replace('\\', "/"));
    }));
    let got = material::subtract(&prev, &slab, &section, 1_000_000, &probe).unwrap();
    assert_eq!(got, plain);
    let seen = seen.lock().unwrap().clone();
    let n = seen.len() as u64;
    let arrange = seen
        .iter()
        .filter(|f| f.ends_with("geom/src/arrange.rs"))
        .count();
    let faces = seen
        .iter()
        .filter(|f| f.ends_with("zlevel/material.rs"))
        .count();
    assert!(arrange >= 4 && faces >= 2, "{arrange} {faces}");
    assert_eq!(arrange + faces, seen.len());
    for k in 0..n {
        let c = Cancel::after(k);
        let e = material::subtract(&prev, &slab, &section, 1_000_000, &c);
        assert_eq!(
            e,
            Err(material::SubtractError::Cancelled),
            "at checkpoint {k}"
        );
        assert_eq!(c.checks(), k + 1, "at checkpoint {k}");
    }
    let c = Cancel::after(n);
    let whole = material::subtract(&prev, &slab, &section, 1_000_000, &c).unwrap();
    assert_eq!(whole, plain);
}

/// In a plan, the checkpoints inside the subtraction are reached at every level, and a cancel at
/// a spread of them stops the plan there; the retry plans what an uncancelled run plans.
#[test]
fn a_cancel_inside_the_material_subtraction_stops_the_plan() {
    let (part, c, _) = rest_case();
    let inside = crate::par::testing::cancels_inside(
        &c,
        &["zlevel/material.rs", "geom/src/arrange.rs"],
        |c| plan(&ZLevel::default(), c, &part),
    );
    assert!(inside.len() > 20, "{}", inside.len());
}

mod adaptive;

#[test]
fn rings_that_run_along_each_other_leave_a_material_that_can_be_offset() {
    // What the rings of a level's material are next to a vertical edge where a tapered skirt
    // leaves a vertical cylinder wall tangentially (the sections of successive levels differ
    // there by slivers that start with no width): a sliver whose corner lies 2e-9 mm beside
    // the edge of the polygon next to it, and whose far end is 5e-8 mm from that edge's end.
    // The arrangement left the edge unsplit at the corner (`pathcraft_geom::arrange`, its
    // module note) and its faces came out wrong: here it found none between the rings, so the
    // material was the whole stock, the polygons included; on a part with such an edge the
    // material's boundary ran back and forth along itself, and the level failed: "the material
    // at z = …: offsetting failed to close a curve".
    let stock = material::grown_rect(Vec2::new(-20.0, -20.0), Vec2::new(30.0, 20.0), 1.0).unwrap();
    let sliver = vec![
        Vec2::new(0.0, -0.005),
        Vec2::new(4.0, -2e-9),
        Vec2::new(10.0, -5e-8),
    ];
    let triangle = vec![
        Vec2::new(0.0, 0.0),
        Vec2::new(10.0, 0.0),
        Vec2::new(5.0, 5.0),
    ];
    let whole = 50.0 * 40.0 + 2.0 * 90.0 + m::PI;
    for slab in [
        vec![sliver.clone(), triangle.clone()],
        vec![triangle.clone(), sliver.clone()],
    ] {
        let left = material::subtract(
            std::slice::from_ref(&stock),
            &slab,
            &[],
            1_000_000,
            &Cancel::never(),
        )
        .unwrap();
        assert_eq!(left.len(), 1);
        let r = &left[0];
        assert!((r.area() - (whole - 25.015)).abs() < 1e-3, "{}", r.area());
        assert!(!r.contains(Vec2::new(5.0, 1.0)));
        assert!(r.contains(Vec2::new(5.0, -1.0)));
        // The allowance and the cutter radius go off it as on any level.
        for d in [0.3, 3.0] {
            let inner = r.offset(-d, OffsetLimits::default()).unwrap();
            assert_eq!(inner.len(), 1, "{d}");
            assert!(inner[0].area() < r.area());
        }
    }
}
