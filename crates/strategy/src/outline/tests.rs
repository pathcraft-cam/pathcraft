use super::*;
use pathcraft_geom::Vec3;
use pathcraft_mesh::stl;

const AT: &str = "/parts/0";

fn v2(x: f64, y: f64) -> Vec2 {
    Vec2::new(x, y)
}

fn v3(x: f64, y: f64, z: f64) -> Vec3 {
    Vec3::new(x, y, z)
}

fn params(grow: f64) -> Params {
    Params {
        axis: UnitVec3::Z,
        grow,
        limits: Limits::default(),
    }
}

fn of(part: Part<'_>, grow: f64) -> Result<Outline, StrategyError> {
    outline(part, &params(grow), &Cancel::never(), AT)
}

fn close(a: f64, b: f64, tol: f64) -> bool {
    (a - b).abs() <= tol
}

fn area(o: &Outline) -> f64 {
    o.regions.iter().map(Region::area).sum()
}

fn bbox(o: &Outline) -> Aabb2 {
    boxed(&o.regions).unwrap()
}

fn contains(o: &Outline, p: Vec2) -> bool {
    o.regions.iter().any(|r| r.contains(p))
}

/// A closed polygon through `pts`.
fn poly(pts: &[(f64, f64)]) -> Polyline {
    Polyline::new(
        pts.iter().map(|&(x, y)| Vertex::line(v2(x, y))).collect(),
        true,
    )
    .unwrap()
}

fn square(x0: f64, y0: f64, x1: f64, y1: f64) -> Polyline {
    poly(&[(x0, y0), (x1, y0), (x1, y1), (x0, y1)])
}

/// A circle of radius `r` about `c`: two half-circle arcs.
fn circle(c: Vec2, r: f64) -> Polyline {
    Polyline::new(
        vec![
            Vertex::arc(c + v2(r, 0.0), 1.0),
            Vertex::arc(c - v2(r, 0.0), 1.0),
        ],
        true,
    )
    .unwrap()
}

/// Builds a mesh from triangles and quads given counter-clockwise seen from outside.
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
    /// The prism between z0 and z1 over the band between the counter-clockwise polygons `outer`
    /// and `inner` (as many points each, `inner` inside `outer`): a closed, manifold mesh with
    /// a through-hole.
    fn ring(&mut self, outer: &[Vec2], inner: &[Vec2], z0: f64, z1: f64) {
        let n = outer.len();
        assert_eq!(n, inner.len());
        let mut at = |pts: &[Vec2], z: f64| -> Vec<u32> {
            pts.iter().map(|p| self.v(v3(p.x, p.y, z))).collect()
        };
        let (o0, o1, i0, i1) = (at(outer, z0), at(outer, z1), at(inner, z0), at(inner, z1));
        for a in 0..n {
            let b = (a + 1) % n;
            self.quad(o1[a], o1[b], i1[b], i1[a]); // top
            self.quad(o0[b], o0[a], i0[a], i0[b]); // bottom
            self.quad(o0[a], o0[b], o1[b], o1[a]); // outer wall
            self.quad(i0[b], i0[a], i1[a], i1[b]); // wall of the hole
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

fn frame() -> Mesh {
    let sq = |a: f64, b: f64| vec![v2(a, a), v2(b, a), v2(b, b), v2(a, b)];
    let mut b = Builder::default();
    b.ring(&sq(0.0, 40.0), &sq(10.0, 30.0), 0.0, 5.0);
    b.mesh()
}

/// A deterministic generator for the randomized tests (Knuth's MMIX LCG).
struct Lcg(u64);

impl Lcg {
    fn next(&mut self) -> f64 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }
    fn range(&mut self, a: f64, b: f64) -> f64 {
        a + (b - a) * self.next()
    }
}

#[test]
fn a_drawing_with_a_hole_is_a_region_with_a_hole() {
    let curves = [square(0.0, 0.0, 40.0, 40.0), square(10.0, 10.0, 30.0, 30.0)];
    let o = of(Part::Drawing(&curves), 0.0).unwrap();
    assert_eq!(o.axis, UnitVec3::Z);
    assert_eq!(o.regions.len(), 1);
    assert_eq!(o.regions[0].holes().len(), 1);
    assert!(close(area(&o), 1200.0, 1e-9));
    assert!(contains(&o, v2(5.0, 5.0)));
    assert!(!contains(&o, v2(20.0, 20.0)));
}

#[test]
fn a_drawing_with_a_piece_in_its_hole_is_one_outline_of_two_regions() {
    let curves = [
        square(10.0, 10.0, 30.0, 30.0),
        square(0.0, 0.0, 40.0, 40.0),
        square(15.0, 15.0, 25.0, 25.0),
    ];
    let o = of(Part::Drawing(&curves), 0.0).unwrap();
    assert_eq!(o.regions.len(), 2);
    // Largest first.
    assert!(close(o.regions[0].area(), 1200.0, 1e-9));
    assert!(close(o.regions[1].area(), 100.0, 1e-9));
    // One rigid part: its own piece in its own hole is not a part in another's hole.
    let placed = [Placed {
        outline: &o,
        placement: Placement {
            angle_deg: 30.0,
            offset: v2(100.0, 0.0),
        },
        pointer: "/instances/0",
    }];
    check_holes(&placed, &Limits::default(), &Cancel::never(), "/nest").unwrap();
}

#[test]
fn a_mesh_box_is_a_rectangle() {
    let o = of(
        Part::Mesh(&cuboid(v3(-5.0, 2.0, 0.0), v3(35.0, 22.0, 7.0))),
        0.0,
    )
    .unwrap();
    assert_eq!(o.regions.len(), 1);
    assert!(o.regions[0].holes().is_empty());
    assert!(close(area(&o), 800.0, 1e-6));
    let bb = bbox(&o);
    assert!((bb.min - v2(-5.0, 2.0)).length() < 1e-6, "{bb:?}");
    assert!((bb.max - v2(35.0, 22.0)).length() < 1e-6, "{bb:?}");
}

#[test]
fn a_mesh_turned_inside_out_has_the_same_outline() {
    let m = cuboid(v3(0.0, 0.0, 0.0), v3(30.0, 10.0, 4.0));
    let flipped = Mesh::new(
        m.vertices().to_vec(),
        m.triangles().iter().map(|t| [t[0], t[2], t[1]]).collect(),
    )
    .unwrap();
    assert!(faces_one_way(&flipped));
    let o = of(Part::Mesh(&flipped), 0.0).unwrap();
    assert_eq!(o.regions.len(), 1);
    assert!(close(area(&o), 300.0, 1e-6));
}

#[test]
fn a_mesh_with_a_through_hole_is_a_region_with_a_hole() {
    let m = frame();
    assert!(faces_one_way(&m));
    let o = of(Part::Mesh(&m), 0.0).unwrap();
    assert_eq!(o.regions.len(), 1);
    assert_eq!(o.regions[0].holes().len(), 1);
    assert!(close(area(&o), 1200.0, 1e-6), "{}", area(&o));
    assert!(contains(&o, v2(5.0, 20.0)));
    assert!(!contains(&o, v2(20.0, 20.0)));
}

#[test]
fn an_l_shape_of_two_overlapping_boxes_is_one_region() {
    let mut b = Builder::default();
    b.cuboid(v3(0.0, 0.0, 0.0), v3(40.0, 10.0, 5.0));
    b.cuboid(v3(0.0, 0.0, 0.0), v3(10.0, 30.0, 8.0));
    let o = of(Part::Mesh(&b.mesh()), 0.0).unwrap();
    assert_eq!(o.regions.len(), 1);
    assert!(o.regions[0].holes().is_empty());
    // 40·10 + 10·30 − the 10·10 they share.
    assert!(close(area(&o), 600.0, 1e-6), "{}", area(&o));
    assert!(contains(&o, v2(35.0, 5.0)));
    assert!(contains(&o, v2(5.0, 25.0)));
    assert!(!contains(&o, v2(25.0, 20.0)));
}

#[test]
fn separate_bodies_are_one_outline_of_several_regions_largest_first() {
    let mut b = Builder::default();
    b.cuboid(v3(0.0, 0.0, 0.0), v3(5.0, 5.0, 5.0));
    b.cuboid(v3(20.0, 0.0, 0.0), v3(40.0, 10.0, 5.0));
    let o = of(Part::Mesh(&b.mesh()), 0.0).unwrap();
    assert_eq!(o.regions.len(), 2);
    assert!(close(o.regions[0].area(), 200.0, 1e-6));
    assert!(close(o.regions[1].area(), 25.0, 1e-6));
}

#[test]
fn degenerate_and_vertical_triangles_add_nothing() {
    // A box with degenerate triangles (a repeated corner, three collinear corners) and a
    // vertical sliver standing out of it: still the box's rectangle.
    let mut b = Builder::default();
    b.cuboid(v3(0.0, 0.0, 0.0), v3(20.0, 10.0, 5.0));
    let p = b.v(v3(1.0, 1.0, 5.0));
    let q = b.v(v3(2.0, 2.0, 5.0));
    let r = b.v(v3(3.0, 3.0, 5.0));
    b.tri(p, p, q);
    b.tri(p, q, r);
    let s = b.v(v3(30.0, 5.0, 0.0));
    let t = b.v(v3(50.0, 5.0, 0.0));
    let u = b.v(v3(50.0, 5.0, 9.0));
    b.tri(s, t, u);
    let m = b.mesh();
    assert!(!faces_one_way(&m));
    let o = of(Part::Mesh(&m), 0.0).unwrap();
    assert_eq!(o.regions.len(), 1);
    assert!(close(area(&o), 200.0, 1e-6));
}

#[test]
fn a_mesh_of_degenerate_or_vertical_triangles_only_is_an_error() {
    let vertical = Mesh::new(
        vec![
            v3(0.0, 0.0, 0.0),
            v3(10.0, 0.0, 0.0),
            v3(10.0, 0.0, 5.0),
            v3(0.0, 0.0, 5.0),
        ],
        vec![[0, 1, 2], [0, 2, 3]],
    )
    .unwrap();
    let collapsed = Mesh::new(
        vec![v3(0.0, 0.0, 0.0), v3(1.0, 1.0, 1.0), v3(2.0, 2.0, 2.0)],
        vec![[0, 1, 2], [0, 0, 1], [2, 2, 2]],
    )
    .unwrap();
    for m in [vertical, collapsed] {
        let e = of(Part::Mesh(&m), 1.0).unwrap_err();
        assert_eq!(e.code, code::INVALID_VALUE, "{e}");
        assert_eq!(e.pointer, AT);
        assert!(e.message.contains("no area"), "{e}");
    }
}

#[test]
fn growing_a_rectangle_adds_its_perimeter_band_and_round_corners() {
    let g = 3.0;
    let exact = 800.0 + 2.0 * g * (40.0 + 20.0) + m::PI * g * g;
    let drawing = [square(0.0, 0.0, 40.0, 20.0)];
    let mesh = cuboid(v3(0.0, 0.0, 0.0), v3(40.0, 20.0, 5.0));
    for part in [Part::Drawing(&drawing), Part::Mesh(&mesh)] {
        let o = of(part, g).unwrap();
        assert_eq!(o.regions.len(), 1);
        assert!(close(area(&o), exact, 1e-6), "{} vs {exact}", area(&o));
        let bb = bbox(&o);
        assert!((bb.min - v2(-g, -g)).length() < 1e-6, "{bb:?}");
        assert!((bb.max - v2(40.0 + g, 20.0 + g)).length() < 1e-6, "{bb:?}");
        // The corners are arcs of radius g about the rectangle's corners: the point at 45°
        // lies on the boundary, a little further is outside.
        let d = v2(1.0, 1.0) * (1.0 / 2f64.sqrt());
        let corner = v2(40.0, 20.0);
        assert!(contains(&o, corner + d * (g - 1e-6)));
        assert!(!contains(&o, corner + d * (g + 1e-6)));
        // The edges are offset by g.
        assert!(contains(&o, v2(20.0, -g + 1e-6)));
        assert!(!contains(&o, v2(20.0, -g - 1e-6)));
    }
}

#[test]
fn growing_shrinks_holes_and_keeps_arcs() {
    // A square with a square hole: the outside grows with round corners, the hole shrinks with
    // sharp ones.
    let g = 2.0;
    let curves = [square(0.0, 0.0, 40.0, 40.0), square(10.0, 10.0, 30.0, 30.0)];
    let o = of(Part::Drawing(&curves), g).unwrap();
    assert_eq!(o.regions.len(), 1);
    assert_eq!(o.regions[0].holes().len(), 1);
    let outer = 1600.0 + g * 160.0 + m::PI * g * g;
    let hole = (20.0 - 2.0 * g) * (20.0 - 2.0 * g);
    assert!(close(area(&o), outer - hole, 1e-6), "{}", area(&o));
    // A circle of radius 5 grown by 1.5: a circle of radius 6.5, exactly (arcs stay arcs).
    let o = of(Part::Drawing(&[circle(v2(3.0, 4.0), 5.0)]), 1.5).unwrap();
    assert!(close(area(&o), m::PI * 6.5 * 6.5, 1e-9), "{}", area(&o));
    assert!(o.regions[0].outer().segments().any(|s| s.is_arc()));
}

#[test]
fn growing_closes_narrow_holes_and_merges_close_pieces() {
    // A hole 3 mm wide closes when grown by 2; two pieces 3 mm apart become one.
    let curves = [square(0.0, 0.0, 40.0, 40.0), square(10.0, 10.0, 13.0, 30.0)];
    let o = of(Part::Drawing(&curves), 2.0).unwrap();
    assert_eq!(o.regions.len(), 1);
    assert!(o.regions[0].holes().is_empty());
    let mut b = Builder::default();
    b.cuboid(v3(0.0, 0.0, 0.0), v3(10.0, 10.0, 5.0));
    b.cuboid(v3(13.0, 0.0, 0.0), v3(23.0, 10.0, 5.0));
    let m = b.mesh();
    assert_eq!(of(Part::Mesh(&m), 1.0).unwrap().regions.len(), 2);
    let o = of(Part::Mesh(&m), 2.0).unwrap();
    assert_eq!(o.regions.len(), 1);
    assert!(contains(&o, v2(11.5, 5.0)));
}

#[test]
fn a_bad_growth_is_an_error() {
    let curves = [square(0.0, 0.0, 10.0, 10.0)];
    for g in [
        f64::NAN,
        f64::INFINITY,
        f64::NEG_INFINITY,
        -0.5,
        MAX_GROW * 2.0,
    ] {
        let e = of(Part::Drawing(&curves), g).unwrap_err();
        assert_eq!(e.code, code::INVALID_VALUE, "{g}: {e}");
        assert_eq!(e.pointer, AT);
        assert!(e.message.contains("growth"), "{e}");
    }
    assert!(of(Part::Drawing(&curves), MAX_GROW).is_ok());
}

#[test]
fn a_drawing_without_closed_curves_is_an_error() {
    let open = Polyline::new(
        vec![Vertex::line(v2(0.0, 0.0)), Vertex::line(v2(10.0, 0.0))],
        false,
    )
    .unwrap();
    for curves in [vec![], vec![open]] {
        let e = of(Part::Drawing(&curves), 1.0).unwrap_err();
        assert_eq!(e.code, code::INVALID_VALUE, "{e}");
        assert!(e.message.contains("no closed curves"), "{e}");
    }
}

#[test]
fn crossing_curves_are_named() {
    let curves = [square(0.0, 0.0, 10.0, 10.0), square(5.0, 5.0, 15.0, 15.0)];
    let e = of(Part::Drawing(&curves), 1.0).unwrap_err();
    assert_eq!(e.code, code::CROSSING_CURVES);
    assert!(e.message.starts_with("contours 1 and 2 cross"), "{e}");
    assert_eq!(e.details.len(), 2, "{e:?}");
}

#[test]
fn open_curves_must_lie_in_the_outline() {
    let line =
        |a: Vec2, b: Vec2| Polyline::new(vec![Vertex::line(a), Vertex::line(b)], false).unwrap();
    let plate = square(0.0, 0.0, 40.0, 40.0);
    let hole = square(10.0, 10.0, 30.0, 30.0);
    // Inside, and along the boundary: fine.
    let inside = [
        plate.clone(),
        hole.clone(),
        line(v2(2.0, 2.0), v2(38.0, 2.0)),
        line(v2(0.0, 0.0), v2(0.0, 40.0)),
    ];
    assert!(of(Part::Drawing(&inside), 0.0).is_ok());
    // Grown, the outline takes a curve a little outside.
    let near = [plate.clone(), line(v2(-1.0, 5.0), v2(-1.0, 30.0))];
    assert!(of(Part::Drawing(&near), 0.0).is_err());
    assert!(of(Part::Drawing(&near), 1.5).is_ok());
    // Across the hole: its ends are on the part, its middle is not.
    let across = [plate, hole, line(v2(5.0, 20.0), v2(35.0, 20.0))];
    let e = of(Part::Drawing(&across), 0.0).unwrap_err();
    assert_eq!(e.code, code::UNSUPPORTED, "{e}");
    assert_eq!(e.pointer, AT);
    assert!(e.message.starts_with("contour 3 is open and leaves"), "{e}");
}

#[test]
fn too_many_triangles_segments_or_samples_are_too_large() {
    let m = frame();
    let mut p = params(1.0);
    p.limits.max_triangles = m.triangle_count() - 1;
    let e = outline(Part::Mesh(&m), &p, &Cancel::never(), AT).unwrap_err();
    assert_eq!(e.code, code::TOO_LARGE, "{e}");
    assert!(e.message.contains("triangles"), "{e}");
    p.limits.max_triangles = m.triangle_count();
    assert!(outline(Part::Mesh(&m), &p, &Cancel::never(), AT).is_ok());
    // The frame arranges its contour (8 edges) and the rectangle around it (4).
    p.limits.max_segments = 11;
    let e = outline(Part::Mesh(&m), &p, &Cancel::never(), AT).unwrap_err();
    assert_eq!(e.code, code::TOO_LARGE, "{e}");
    p.limits.max_segments = 12;
    assert!(outline(Part::Mesh(&m), &p, &Cancel::never(), AT).is_ok());
    // A mesh that is not closed arranges every projected triangle.
    let mut soup = Builder::default();
    for k in 0..4 {
        let x = 3.0 * k as f64;
        let (a, b, c) = (
            soup.v(v3(x, 0.0, 0.0)),
            soup.v(v3(x + 5.0, 0.0, 1.0)),
            soup.v(v3(x, 5.0, 2.0)),
        );
        soup.tri(a, b, c);
    }
    let soup = soup.mesh();
    p.limits.max_segments = 12;
    let e = outline(Part::Mesh(&soup), &p, &Cancel::never(), AT).unwrap_err();
    assert_eq!(e.code, code::TOO_LARGE, "{e}");
    p.limits.max_segments = 16;
    assert!(outline(Part::Mesh(&soup), &p, &Cancel::never(), AT).is_ok());

    let long = Polyline::new(
        vec![Vertex::line(v2(1.0, 1.0)), Vertex::line(v2(9.0, 1.0))],
        false,
    )
    .unwrap();
    let curves = [square(0.0, 0.0, 10.0, 10.0), long];
    let mut p = params(0.0);
    p.limits.max_samples = 50;
    let e = outline(Part::Drawing(&curves), &p, &Cancel::never(), AT).unwrap_err();
    assert_eq!(e.code, code::TOO_LARGE, "{e}");
    p.limits.max_samples = 100;
    assert!(outline(Part::Drawing(&curves), &p, &Cancel::never(), AT).is_ok());
}

#[test]
fn another_tool_axis_is_unsupported() {
    let m = frame();
    for axis in [UnitVec3::X, UnitVec3::new(v3(0.0, 0.0, -1.0)).unwrap()] {
        let p = Params {
            axis,
            grow: 1.0,
            limits: Limits::default(),
        };
        let e = outline(Part::Mesh(&m), &p, &Cancel::never(), AT).unwrap_err();
        assert_eq!(e.code, code::UNSUPPORTED_AXIS_MODE, "{e}");
        assert_eq!(e.pointer, AT);
    }
    let mut o = of(Part::Mesh(&m), 1.0).unwrap();
    o.axis = UnitVec3::Y;
    let placed = [Placed {
        outline: &o,
        placement: Placement {
            angle_deg: 0.0,
            offset: Vec2::ZERO,
        },
        pointer: "/instances/0",
    }];
    let e = check_holes(&placed, &Limits::default(), &Cancel::never(), "/nest").unwrap_err();
    assert_eq!(e.code, code::UNSUPPORTED_AXIS_MODE, "{e}");
    assert_eq!(e.pointer, "/instances/0");
}

#[test]
fn a_cancelled_outline_stops() {
    let cancel = Cancel::new();
    cancel.set();
    let m = frame();
    let e = outline(Part::Mesh(&m), &params(1.0), &cancel, AT).unwrap_err();
    assert_eq!(e.code, code::CANCELLED);
    // Set during the arrangement: still `cancelled`, at any of the checks.
    for n in [1, 2, 3, 5, 8] {
        let cancel = Cancel::after(n);
        match outline(Part::Mesh(&m), &params(1.0), &cancel, AT) {
            Err(e) => assert_eq!(e.code, code::CANCELLED, "{n}: {e}"),
            Ok(_) => assert!(!cancel.is_set() || cancel.checks() <= n),
        }
    }
    // Unset, the checks change nothing.
    let probe = Cancel::new();
    assert_eq!(
        outline(Part::Mesh(&m), &params(1.0), &probe, AT).unwrap(),
        of(Part::Mesh(&m), 1.0).unwrap()
    );
    assert!(probe.checks() > 3);
}

#[test]
fn the_silhouette_holds_every_projected_point() {
    // Randomized: triangle soups (not closed, every triangle projected) and unions of boxes
    // (closed, only the faces towards +Z projected). Every vertex and every centroid lies in
    // the outline grown by 0.01 mm, and the outline's area is at most the projections' total
    // area grown by the band.
    let mut rng = Lcg(0x5eed);
    for case in 0..12 {
        let mut b = Builder::default();
        let mut sum = 0.0;
        if case % 2 == 0 {
            for _ in 0..20 {
                let mut c = || {
                    v3(
                        rng.range(0.0, 50.0),
                        rng.range(0.0, 50.0),
                        rng.range(0.0, 9.0),
                    )
                };
                let (p, q, r) = (c(), c(), c());
                sum += 0.5 * (q - p).xy().cross((r - p).xy()).abs();
                let (i, j, k) = (b.v(p), b.v(q), b.v(r));
                b.tri(i, j, k);
            }
        } else {
            for _ in 0..8 {
                let (x, y) = (rng.range(0.0, 40.0), rng.range(0.0, 40.0));
                let (w, h) = (rng.range(0.5, 15.0), rng.range(0.5, 15.0));
                sum += w * h;
                b.cuboid(v3(x, y, 0.0), v3(x + w, y + h, rng.range(1.0, 9.0)));
            }
        }
        let m = b.mesh();
        assert_eq!(faces_one_way(&m), case % 2 == 1);
        let g = 0.01;
        let o = of(Part::Mesh(&m), g).unwrap();
        for p in m.vertices() {
            assert!(contains(&o, p.xy()), "case {case}: {p:?}");
        }
        for [p, q, r] in m.iter_triangles() {
            let c = (p + q + r) * (1.0 / 3.0);
            assert!(contains(&o, c.xy()), "case {case}: centroid {c:?}");
        }
        let o0 = of(Part::Mesh(&m), 0.0).unwrap();
        assert!(
            area(&o0) <= sum + 1e-6,
            "case {case}: {} > {sum}",
            area(&o0)
        );
        assert!(area(&o0) < area(&o), "case {case}");
        // Points far from every triangle are outside.
        assert!(!contains(&o, v2(-1.0, -1.0)) && !contains(&o, v2(70.0, 70.0)));
    }
}

#[test]
fn a_part_in_another_parts_hole_is_unsupported() {
    let ring = of(Part::Mesh(&frame()), 1.0).unwrap();
    let small = of(
        Part::Mesh(&cuboid(v3(0.0, 0.0, 0.0), v3(4.0, 4.0, 2.0))),
        1.0,
    )
    .unwrap();
    let at = |o: &'static str, x: f64, y: f64, a: f64| (o, x, y, a);
    let run = |cases: &[(&str, f64, f64, f64)]| {
        let placed: Vec<Placed<'_>> = cases
            .iter()
            .map(|&(p, x, y, a)| Placed {
                outline: if p == "/instances/0" { &ring } else { &small },
                placement: Placement {
                    angle_deg: a,
                    offset: v2(x, y),
                },
                pointer: p,
            })
            .collect();
        check_holes(&placed, &Limits::default(), &Cancel::never(), "/nest")
    };
    // Beside the ring: fine.
    run(&[
        at("/instances/0", 0.0, 0.0, 0.0),
        at("/instances/1", 50.0, 0.0, 0.0),
    ])
    .unwrap();
    // In its hole (the hole is 10..30 shrunk by 1 to 11..29).
    let e = run(&[
        at("/instances/0", 0.0, 0.0, 0.0),
        at("/instances/1", 18.0, 18.0, 0.0),
    ])
    .unwrap_err();
    assert_eq!(e.code, code::UNSUPPORTED, "{e}");
    assert_eq!(e.pointer, "/instances/1");
    assert!(
        e.message.contains("hole of the part at /instances/0"),
        "{e}"
    );
    assert!(e.message.contains("(20, 20)"), "{e}");
    // The ring turned by 90° about its origin lies on [-40, 0] × [0, 40]; its hole is about
    // (-20, 20).
    let e = run(&[
        at("/instances/1", -22.0, 18.0, 45.0),
        at("/instances/0", 0.0, 0.0, 90.0),
    ])
    .unwrap_err();
    assert_eq!(e.pointer, "/instances/1");
    run(&[
        at("/instances/1", 18.0, 18.0, 0.0),
        at("/instances/0", 0.0, 0.0, 90.0),
    ])
    .unwrap();
    // Not finite.
    let e = run(&[at("/instances/0", f64::NAN, 0.0, 0.0)]).unwrap_err();
    assert_eq!(e.code, code::INVALID_VALUE);
    assert_eq!(e.pointer, "/instances/0");
    let e = run(&[at("/instances/0", 0.0, 0.0, f64::INFINITY)]).unwrap_err();
    assert_eq!(e.code, code::INVALID_VALUE);
    // Too many parts.
    let placed = [Placed {
        outline: &small,
        placement: Placement {
            angle_deg: 0.0,
            offset: Vec2::ZERO,
        },
        pointer: "/instances/0",
    }; 3];
    let lim = Limits {
        max_parts: 2,
        ..Limits::default()
    };
    let e = check_holes(&placed, &lim, &Cancel::never(), "/nest").unwrap_err();
    assert_eq!(e.code, code::TOO_LARGE);
    assert_eq!(e.pointer, "/nest");
}

#[test]
fn the_hemisphere_corpus_part_is_its_blocks_square() {
    let bytes = include_bytes!("../../../../corpus/17-hemisphere-r25/part.stl");
    let (m, _) = stl::read(bytes, stl::Units::Millimetres, stl::Limits::default()).unwrap();
    let o = of(Part::Mesh(&m), 0.0).unwrap();
    let grown = of(Part::Mesh(&m), 3.5).unwrap();
    assert_eq!(o.regions.len(), 1);
    assert!(o.regions[0].holes().is_empty());
    let bb = m.bbox();
    let (w, h) = (bb.max.x - bb.min.x, bb.max.y - bb.min.y);
    assert!(close(area(&o), w * h, 1e-6), "{} vs {}", area(&o), w * h);
    let g = 3.5;
    let exact = w * h + 2.0 * g * (w + h) + m::PI * g * g;
    assert!(
        close(area(&grown), exact, 1e-6),
        "{} vs {exact}",
        area(&grown)
    );
}

#[test]
fn arranging_the_contour_finds_what_arranging_every_triangle_finds() {
    let mut rng = Lcg(7);
    let mut meshes = vec![frame()];
    for _ in 0..6 {
        let mut b = Builder::default();
        for _ in 0..6 {
            let (x, y) = (rng.range(0.0, 30.0), rng.range(0.0, 30.0));
            let (w, h) = (rng.range(1.0, 12.0), rng.range(1.0, 12.0));
            b.cuboid(
                v3(x, y, rng.range(0.0, 3.0)),
                v3(x + w, y + h, rng.range(4.0, 9.0)),
            );
        }
        meshes.push(b.mesh());
    }
    for (k, m) in meshes.iter().enumerate() {
        assert!(faces_one_way(m));
        let (tris, kept) = project(m, true);
        let bb = m.bbox();
        let frame = rect(
            Aabb2 {
                min: bb.min.xy(),
                max: bb.max.xy(),
            },
            2.0,
        )
        .unwrap();
        let never = Cancel::never();
        let all =
            material::subtract(std::slice::from_ref(&frame), &tris, &[], 1 << 20, &never).unwrap();
        let cover =
            material::subtract_cover(&[frame], contour(m, &kept), &tris, 1 << 20, &never).unwrap();
        let sum = |r: &[Region]| r.iter().map(Region::area).sum::<f64>();
        assert_eq!(all.len(), cover.len(), "mesh {k}");
        assert!(close(sum(&all), sum(&cover), 1e-6), "mesh {k}");
    }
}
