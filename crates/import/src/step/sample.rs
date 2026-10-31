//! STEP files of simple solids, generated in code for tests and examples (golden rule 8 prefers
//! parts generated in code to sample files): a box, a cylinder (with and without a seam), a
//! cone, a sphere, a torus, a block with rounded edges and holes, and a block with a B-spline
//! top.
//!
//! Source: ISO 10303-21:2016 for the exchange structure; ISO 10303-42 for the B-rep entities
//! (`manifold_solid_brep`, `closed_shell`, `advanced_face`, `face_outer_bound`, `face_bound`,
//! `edge_loop`, `vertex_loop`, `oriented_edge`, `edge_curve`, `vertex_point`; `line`,
//! `circle`, `plane`, `cylindrical_surface`, `conical_surface`, `spherical_surface`,
//! `toroidal_surface`, `b_spline_surface_with_knots` and its rational form; loops run with the
//! face on their left seen against the face normal) and ISO 10303-41 for the units, as AP203
//! and AP242 files use them.

/// A STEP file of the box from the origin to `size` (in the file's unit, millimetres or
/// inches): eight vertices, twelve line edges, six planar faces with outward normals, one
/// `MANIFOLD_SOLID_BREP` in an `ADVANCED_BREP_SHAPE_REPRESENTATION`. Entity instances are named
/// `#1`, `#2`, … in file order.
pub fn box_file(size: [f64; 3], inch: bool) -> String {
    let corner = |i: usize| -> [f64; 3] {
        [
            if i & 1 == 1 { size[0] } else { 0.0 },
            if i & 2 == 2 { size[1] } else { 0.0 },
            if i & 4 == 4 { size[2] } else { 0.0 },
        ]
    };
    // Corner loops, counter-clockwise seen from outside, and the outward normals.
    let faces: [([usize; 4], [f64; 3]); 6] = [
        ([0, 2, 3, 1], [0.0, 0.0, -1.0]),
        ([4, 5, 7, 6], [0.0, 0.0, 1.0]),
        ([0, 1, 5, 4], [0.0, -1.0, 0.0]),
        ([2, 6, 7, 3], [0.0, 1.0, 0.0]),
        ([0, 4, 6, 2], [-1.0, 0.0, 0.0]),
        ([1, 3, 7, 5], [1.0, 0.0, 0.0]),
    ];
    let mut out = Vec::<String>::new();
    let add = |s: String, out: &mut Vec<String>| {
        let id = out.len() + 1;
        out.push(format!("#{id}={s};"));
        id
    };
    let pt = |p: [f64; 3]| format!("CARTESIAN_POINT('',({:?},{:?},{:?}))", p[0], p[1], p[2]);
    let dir = |d: [f64; 3]| format!("DIRECTION('',({:?},{:?},{:?}))", d[0], d[1], d[2]);
    let refs = |ids: &[usize]| {
        ids.iter()
            .map(|i| format!("#{i}"))
            .collect::<Vec<_>>()
            .join(",")
    };

    let mut vertices = Vec::new();
    for i in 0..8 {
        let p = add(pt(corner(i)), &mut out);
        vertices.push(add(format!("VERTEX_POINT('',#{p})"), &mut out));
    }
    // One edge per corner pair of a face loop, from the lower to the higher corner.
    let mut edges: Vec<((usize, usize), usize)> = Vec::new();
    let sides = |c: &[usize; 4]| -> Vec<(usize, usize)> {
        c.iter()
            .copied()
            .zip(c.iter().copied().cycle().skip(1))
            .collect()
    };
    for (corners, _) in &faces {
        for (a, b) in sides(corners) {
            let key = (a.min(b), a.max(b));
            if edges.iter().any(|(e, _)| *e == key) {
                continue;
            }
            let (pa, pb) = (corner(key.0), corner(key.1));
            let d = [pb[0] - pa[0], pb[1] - pa[1], pb[2] - pa[2]];
            let len = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
            let start = add(pt(pa), &mut out);
            let unit = add(dir([d[0] / len, d[1] / len, d[2] / len]), &mut out);
            let vector = add(format!("VECTOR('',#{unit},{len:?})"), &mut out);
            let line = add(format!("LINE('',#{start},#{vector})"), &mut out);
            let (va, vb) = (
                vertices.get(key.0).copied().unwrap_or_default(),
                vertices.get(key.1).copied().unwrap_or_default(),
            );
            let e = add(format!("EDGE_CURVE('',#{va},#{vb},#{line},.T.)"), &mut out);
            edges.push((key, e));
        }
    }
    let mut face_ids = Vec::new();
    for (corners, n) in &faces {
        let mut oriented = Vec::new();
        for (a, b) in sides(corners) {
            let key = (a.min(b), a.max(b));
            let e = edges
                .iter()
                .find(|(k2, _)| *k2 == key)
                .map(|(_, e)| *e)
                .unwrap_or_default();
            let sense = if a < b { ".T." } else { ".F." };
            oriented.push(add(format!("ORIENTED_EDGE('',*,*,#{e},{sense})"), &mut out));
        }
        let lp = add(format!("EDGE_LOOP('',({}))", refs(&oriented)), &mut out);
        let bound = add(format!("FACE_OUTER_BOUND('',#{lp},.T.)"), &mut out);
        let [first, ..] = *corners;
        let origin = add(pt(corner(first)), &mut out);
        let axis = add(dir(*n), &mut out);
        let along = if n[0] == 0.0 {
            [1.0, 0.0, 0.0]
        } else {
            [0.0, 1.0, 0.0]
        };
        let rd = add(dir(along), &mut out);
        let place = add(
            format!("AXIS2_PLACEMENT_3D('',#{origin},#{axis},#{rd})"),
            &mut out,
        );
        let plane = add(format!("PLANE('',#{place})"), &mut out);
        face_ids.push(add(
            format!("ADVANCED_FACE('',(#{bound}),#{plane},.T.)"),
            &mut out,
        ));
    }
    let shell = add(format!("CLOSED_SHELL('',({}))", refs(&face_ids)), &mut out);
    let solid = add(format!("MANIFOLD_SOLID_BREP('box',#{shell})"), &mut out);
    let mm = add(
        "(LENGTH_UNIT() NAMED_UNIT(*) SI_UNIT(.MILLI.,.METRE.))".into(),
        &mut out,
    );
    let length = if inch {
        let factor = add(
            format!("LENGTH_MEASURE_WITH_UNIT(LENGTH_MEASURE(25.4),#{mm})"),
            &mut out,
        );
        let dims = add(
            "DIMENSIONAL_EXPONENTS(1.,0.,0.,0.,0.,0.,0.)".into(),
            &mut out,
        );
        add(
            format!("(CONVERSION_BASED_UNIT('INCH',#{factor}) LENGTH_UNIT() NAMED_UNIT(#{dims}))"),
            &mut out,
        )
    } else {
        mm
    };
    let angle = add(
        "(NAMED_UNIT(*) PLANE_ANGLE_UNIT() SI_UNIT($,.RADIAN.))".into(),
        &mut out,
    );
    let ctx = add(
        format!(
            "(GEOMETRIC_REPRESENTATION_CONTEXT(3) GLOBAL_UNIT_ASSIGNED_CONTEXT((#{length},#{angle})) REPRESENTATION_CONTEXT('',''))"
        ),
        &mut out,
    );
    add(
        format!("ADVANCED_BREP_SHAPE_REPRESENTATION('',(#{solid}),#{ctx})"),
        &mut out,
    );
    format!(
        "ISO-10303-21;\nHEADER;\nFILE_DESCRIPTION(('a box generated by PathCraft'),'2;1');\nFILE_NAME('box','',(''),(''),'','','');\nFILE_SCHEMA(('CONFIG_CONTROL_DESIGN'));\nENDSEC;\nDATA;\n{}\nENDSEC;\nEND-ISO-10303-21;\n",
        out.join("\n")
    )
}

/// Writes a STEP file one entity instance at a time: points, placements, vertices, edges on
/// lines, circles and B-spline curves, faces on any surface, and the solid with its units.
struct Writer {
    out: Vec<String>,
}

type P3 = [f64; 3];

fn sub(a: P3, b: P3) -> P3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn norm(d: P3) -> P3 {
    let l = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
    [d[0] / l, d[1] / l, d[2] / l]
}

/// A face's bound: oriented edges (edge, used forward), or a single vertex.
enum Bound {
    Edges(Vec<(usize, bool)>),
    Vertex(usize),
}

impl Writer {
    fn new() -> Self {
        Writer { out: Vec::new() }
    }

    fn add(&mut self, s: String) -> usize {
        let id = self.out.len() + 1;
        self.out.push(format!("#{id}={s};"));
        id
    }

    fn pt(&mut self, p: P3) -> usize {
        self.add(format!(
            "CARTESIAN_POINT('',({:?},{:?},{:?}))",
            p[0], p[1], p[2]
        ))
    }

    fn dir(&mut self, d: P3) -> usize {
        self.add(format!("DIRECTION('',({:?},{:?},{:?}))", d[0], d[1], d[2]))
    }

    /// An `AXIS2_PLACEMENT_3D` at `o` with axis `z` and reference direction `x`.
    fn axis(&mut self, o: P3, z: P3, x: P3) -> usize {
        let (o, z, x) = (self.pt(o), self.dir(z), self.dir(x));
        self.add(format!("AXIS2_PLACEMENT_3D('',#{o},#{z},#{x})"))
    }

    fn vertex(&mut self, p: P3) -> usize {
        let p = self.pt(p);
        self.add(format!("VERTEX_POINT('',#{p})"))
    }

    fn edge(&mut self, a: usize, b: usize, curve: usize, same_sense: bool) -> usize {
        let s = if same_sense { ".T." } else { ".F." };
        self.add(format!("EDGE_CURVE('',#{a},#{b},#{curve},{s})"))
    }

    /// A line edge from the vertex `a` at `pa` to `b` at `pb`.
    fn line_edge(&mut self, a: usize, pa: P3, b: usize, pb: P3) -> usize {
        let d = sub(pb, pa);
        let len = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
        let start = self.pt(pa);
        let unit = self.dir(norm(d));
        let vector = self.add(format!("VECTOR('',#{unit},{len:?})"));
        let line = self.add(format!("LINE('',#{start},#{vector})"));
        self.edge(a, b, line, true)
    }

    /// A circle about `z` through `c` of radius `r` (counter-clockwise about `z` from `x`) and
    /// an edge on it from `a` to `b`.
    #[allow(clippy::too_many_arguments)]
    fn circle_edge(
        &mut self,
        a: usize,
        b: usize,
        c: P3,
        z: P3,
        x: P3,
        r: f64,
        same_sense: bool,
    ) -> usize {
        let place = self.axis(c, z, x);
        let circle = self.add(format!("CIRCLE('',#{place},{r:?})"));
        self.edge(a, b, circle, same_sense)
    }

    fn face(&mut self, bounds: &[Bound], surface: usize, same_sense: bool) -> usize {
        let mut ids = Vec::new();
        for (k, b) in bounds.iter().enumerate() {
            let lp = match b {
                Bound::Edges(list) => {
                    let oes: Vec<String> = list
                        .iter()
                        .map(|&(e, fwd)| {
                            let s = if fwd { ".T." } else { ".F." };
                            format!("#{}", self.add(format!("ORIENTED_EDGE('',*,*,#{e},{s})")))
                        })
                        .collect();
                    self.add(format!("EDGE_LOOP('',({}))", oes.join(",")))
                }
                Bound::Vertex(v) => self.add(format!("VERTEX_LOOP('',#{v})")),
            };
            let kind = if k == 0 {
                "FACE_OUTER_BOUND"
            } else {
                "FACE_BOUND"
            };
            ids.push(format!("#{}", self.add(format!("{kind}('',#{lp},.T.)"))));
        }
        let s = if same_sense { ".T." } else { ".F." };
        self.add(format!(
            "ADVANCED_FACE('',({}),#{surface},{s})",
            ids.join(",")
        ))
    }

    fn plane(&mut self, o: P3, normal: P3, x: P3) -> usize {
        let place = self.axis(o, normal, x);
        self.add(format!("PLANE('',#{place})"))
    }

    /// The closed shell of `faces`, the solid, millimetres and the plane angle unit (radians,
    /// or degrees), and the file.
    fn finish(mut self, faces: &[usize], name: &str, degrees: bool) -> String {
        let list: Vec<String> = faces.iter().map(|f| format!("#{f}")).collect();
        let shell = self.add(format!("CLOSED_SHELL('',({}))", list.join(",")));
        let solid = self.add(format!("MANIFOLD_SOLID_BREP('{name}',#{shell})"));
        let mm = self.add("(LENGTH_UNIT() NAMED_UNIT(*) SI_UNIT(.MILLI.,.METRE.))".into());
        let rad = self.add("(NAMED_UNIT(*) PLANE_ANGLE_UNIT() SI_UNIT($,.RADIAN.))".into());
        let angle = if degrees {
            let factor = self.add(format!(
                "PLANE_ANGLE_MEASURE_WITH_UNIT(PLANE_ANGLE_MEASURE(0.0174532925),#{rad})"
            ));
            let dims = self.add("DIMENSIONAL_EXPONENTS(0.,0.,0.,0.,0.,0.,0.)".into());
            self.add(format!(
                "(CONVERSION_BASED_UNIT('DEGREE',#{factor}) NAMED_UNIT(#{dims}) PLANE_ANGLE_UNIT())"
            ))
        } else {
            rad
        };
        let ctx = self.add(format!(
            "(GEOMETRIC_REPRESENTATION_CONTEXT(3) GLOBAL_UNIT_ASSIGNED_CONTEXT((#{mm},#{angle})) REPRESENTATION_CONTEXT('',''))"
        ));
        self.add(format!(
            "ADVANCED_BREP_SHAPE_REPRESENTATION('',(#{solid}),#{ctx})"
        ));
        format!(
            "ISO-10303-21;\nHEADER;\nFILE_DESCRIPTION(('a {name} generated by PathCraft'),'2;1');\nFILE_NAME('{name}','',(''),(''),'','','');\nFILE_SCHEMA(('AUTOMOTIVE_DESIGN'));\nENDSEC;\nDATA;\n{}\nENDSEC;\nEND-ISO-10303-21;\n",
            self.out.join("\n")
        )
    }
}

const X: P3 = [1.0, 0.0, 0.0];
const Y: P3 = [0.0, 1.0, 0.0];
const Z: P3 = [0.0, 0.0, 1.0];
const NZ: P3 = [0.0, 0.0, -1.0];

/// A STEP file of the cylinder of radius `r` from z = 0 to z = `h` about the z axis (mm): two
/// planar caps and the side, a cylindrical face bounded by its two circles, or, with `seam`,
/// by one loop that runs up and down a seam line as well.
pub fn cylinder_file(r: f64, h: f64, seam: bool) -> String {
    let mut w = Writer::new();
    let (p0, p1) = ([r, 0.0, 0.0], [r, 0.0, h]);
    let (v0, v1) = (w.vertex(p0), w.vertex(p1));
    let bottom = w.circle_edge(v0, v0, [0.0; 3], Z, X, r, true);
    let top = w.circle_edge(v1, v1, [0.0, 0.0, h], Z, X, r, true);
    let side_surface = {
        let place = w.axis([0.0; 3], Z, X);
        w.add(format!("CYLINDRICAL_SURFACE('',#{place},{r:?})"))
    };
    let side = if seam {
        let s = w.line_edge(v0, p0, v1, p1);
        w.face(
            &[Bound::Edges(vec![
                (bottom, true),
                (s, true),
                (top, false),
                (s, false),
            ])],
            side_surface,
            true,
        )
    } else {
        w.face(
            &[
                Bound::Edges(vec![(bottom, true)]),
                Bound::Edges(vec![(top, false)]),
            ],
            side_surface,
            true,
        )
    };
    let bp = w.plane([0.0; 3], NZ, X);
    let bf = w.face(&[Bound::Edges(vec![(bottom, false)])], bp, true);
    let tp = w.plane([0.0, 0.0, h], Z, X);
    let tf = w.face(&[Bound::Edges(vec![(top, true)])], tp, true);
    w.finish(&[bf, side, tf], "cylinder", false)
}

/// A STEP file of the cone with its apex at (0, 0, `h`) over the disc of radius `r` at z = 0
/// (mm): the conical face is bounded by its base circle and a vertex loop at the apex. With
/// `degrees`, the file's plane angle unit (the cone's semi-angle) is the degree.
pub fn cone_file(r: f64, h: f64, degrees: bool) -> String {
    let mut w = Writer::new();
    let p0 = [r, 0.0, 0.0];
    let v0 = w.vertex(p0);
    let apex = w.vertex([0.0, 0.0, h]);
    let base = w.circle_edge(v0, v0, [0.0; 3], Z, X, r, true);
    let angle = pathcraft_geom::m::atan(r / h);
    let angle = if degrees {
        angle * 180.0 / pathcraft_geom::m::PI
    } else {
        angle
    };
    let place = w.axis([0.0, 0.0, h], NZ, X);
    let cone = w.add(format!("CONICAL_SURFACE('',#{place},0.0,{angle:?})"));
    let side = w.face(
        &[Bound::Edges(vec![(base, true)]), Bound::Vertex(apex)],
        cone,
        true,
    );
    let bp = w.plane([0.0; 3], NZ, X);
    let bf = w.face(&[Bound::Edges(vec![(base, false)])], bp, true);
    w.finish(&[side, bf], "cone", degrees)
}

/// A STEP file of the sphere of radius `r` about the origin (mm): two hemispheres bounded by
/// the equator, each holding a pole of the spherical surface.
pub fn sphere_file(r: f64) -> String {
    let mut w = Writer::new();
    let v0 = w.vertex([r, 0.0, 0.0]);
    let equator = w.circle_edge(v0, v0, [0.0; 3], Z, X, r, true);
    let place = w.axis([0.0; 3], Z, X);
    let sphere = w.add(format!("SPHERICAL_SURFACE('',#{place},{r:?})"));
    let north = w.face(&[Bound::Edges(vec![(equator, true)])], sphere, true);
    let south = w.face(&[Bound::Edges(vec![(equator, false)])], sphere, true);
    w.finish(&[north, south], "sphere", false)
}

/// A STEP file of the ring torus of major radius `big` and minor radius `small` about the z
/// axis (mm): its outer and inner halves, bounded by the circles at z = ±`small`.
pub fn torus_file(big: f64, small: f64) -> String {
    let mut w = Writer::new();
    let vt = w.vertex([big, 0.0, small]);
    let vb = w.vertex([big, 0.0, -small]);
    let top = w.circle_edge(vt, vt, [0.0, 0.0, small], Z, X, big, true);
    let bottom = w.circle_edge(vb, vb, [0.0, 0.0, -small], Z, X, big, true);
    let place = w.axis([0.0; 3], Z, X);
    let torus = w.add(format!("TOROIDAL_SURFACE('',#{place},{big:?},{small:?})"));
    let outer = w.face(
        &[
            Bound::Edges(vec![(bottom, true)]),
            Bound::Edges(vec![(top, false)]),
        ],
        torus,
        true,
    );
    let inner = w.face(
        &[
            Bound::Edges(vec![(top, true)]),
            Bound::Edges(vec![(bottom, false)]),
        ],
        torus,
        true,
    );
    w.finish(&[outer, inner], "torus", false)
}

/// A STEP file of the block [0, `size[0]`] × [0, `size[1]`] × [0, `size[2]`] (mm) with its four
/// vertical edges rounded to `fillet` (> 0) and vertical cylindrical holes through it at
/// `(x, y, radius)`: planar faces with arcs, quarter-cylinder faces, holes bounded by two
/// circles each.
// The indices run over the four corners and two levels of fixed-size local arrays.
#[allow(clippy::indexing_slicing, clippy::needless_range_loop)]
pub fn block_file(size: [f64; 3], fillet: f64, holes: &[[f64; 3]]) -> String {
    let [l, wd, h] = size;
    let rf = fillet;
    let mut w = Writer::new();
    // Corners counter-clockwise from (0, 0), their arc centres, and the directions from a
    // centre to the tangent point where the boundary (counter-clockwise seen from above)
    // arrives at the corner and where it leaves it: corner 0 arrives down the side x = 0 at
    // (0, rf) and leaves along y = 0 at (rf, 0). A leaving direction is also the outward
    // normal of the side that follows.
    let centres = [[rf, rf], [l - rf, rf], [l - rf, wd - rf], [rf, wd - rf]];
    let arrive = [[-1.0, 0.0], [0.0, -1.0], [1.0, 0.0], [0.0, 1.0]];
    let leave = [[0.0, -1.0], [1.0, 0.0], [0.0, 1.0], [-1.0, 0.0]];
    let mut verts = Vec::new(); // per level: per corner (arrive vertex, point, leave vertex, point)
    for z in [0.0, h] {
        let mut level = Vec::new();
        for k in 0..4 {
            let c = centres[k];
            let pa = [c[0] + rf * arrive[k][0], c[1] + rf * arrive[k][1], z];
            let pl = [c[0] + rf * leave[k][0], c[1] + rf * leave[k][1], z];
            let (va, vl) = (w.vertex(pa), w.vertex(pl));
            level.push((va, pa, vl, pl));
        }
        verts.push(level);
    }
    // Arcs (counter-clockwise about +z from arrive to leave) and straight sides (leave of k to
    // arrive of k + 1), per level.
    let mut arcs = Vec::new();
    let mut sides = Vec::new();
    for (lv, z) in [(0usize, 0.0), (1, h)] {
        let mut la = Vec::new();
        let mut ls = Vec::new();
        for k in 0..4 {
            let (va, _, vl, _) = verts[lv][k];
            let c = centres[k];
            let x = [arrive[k][0], arrive[k][1], 0.0];
            la.push(w.circle_edge(va, vl, [c[0], c[1], z], Z, x, rf, true));
        }
        for k in 0..4 {
            let (_, _, vl, pl) = verts[lv][k];
            let (va, pa, _, _) = verts[lv][(k + 1) % 4];
            ls.push(w.line_edge(vl, pl, va, pa));
        }
        arcs.push(la);
        sides.push(ls);
    }
    // Vertical edges at every tangent point.
    let mut up_a = Vec::new();
    let mut up_l = Vec::new();
    for k in 0..4 {
        let (va0, pa0, vl0, pl0) = verts[0][k];
        let (va1, pa1, vl1, pl1) = verts[1][k];
        up_a.push(w.line_edge(va0, pa0, va1, pa1));
        up_l.push(w.line_edge(vl0, pl0, vl1, pl1));
    }
    let mut faces = Vec::new();
    // Holes: circles at the bottom and top, a cylindrical wall facing the axis.
    let mut hole_bottom = Vec::new();
    let mut hole_top = Vec::new();
    for &[hx, hy, hr] in holes {
        let pb = [hx + hr, hy, 0.0];
        let pt = [hx + hr, hy, h];
        let (vb, vt) = (w.vertex(pb), w.vertex(pt));
        let cb = w.circle_edge(vb, vb, [hx, hy, 0.0], Z, X, hr, true);
        let ct = w.circle_edge(vt, vt, [hx, hy, h], Z, X, hr, true);
        let place = w.axis([hx, hy, 0.0], Z, X);
        let cyl = w.add(format!("CYLINDRICAL_SURFACE('',#{place},{hr:?})"));
        // The wall's normal points into the hole, against the surface normal; it lies to the
        // left of its loops seen from inside the hole.
        faces.push(w.face(
            &[
                Bound::Edges(vec![(cb, false)]),
                Bound::Edges(vec![(ct, true)]),
            ],
            cyl,
            false,
        ));
        hole_bottom.push(cb);
        hole_top.push(ct);
    }
    // Top: counter-clockwise seen from above; holes clockwise.
    let mut top_loop = Vec::new();
    for k in 0..4 {
        top_loop.push((arcs[1][k], true));
        top_loop.push((sides[1][k], true));
    }
    let mut top_bounds = vec![Bound::Edges(top_loop)];
    for &c in &hole_top {
        top_bounds.push(Bound::Edges(vec![(c, false)]));
    }
    let tp = w.plane([0.0, 0.0, h], Z, X);
    faces.push(w.face(&top_bounds, tp, true));
    // Bottom: clockwise seen from above.
    let mut bottom_loop = Vec::new();
    for k in (0..4).rev() {
        bottom_loop.push((sides[0][k], false));
        bottom_loop.push((arcs[0][k], false));
    }
    let mut bottom_bounds = vec![Bound::Edges(bottom_loop)];
    for &c in &hole_bottom {
        bottom_bounds.push(Bound::Edges(vec![(c, true)]));
    }
    let bp = w.plane([0.0; 3], NZ, X);
    faces.push(w.face(&bottom_bounds, bp, true));
    // Sides and fillets, each counter-clockwise seen from outside: bottom edge forward, up,
    // top edge back, down.
    for k in 0..4 {
        let c = centres[k];
        let place = w.axis([c[0], c[1], 0.0], Z, X);
        let cyl = w.add(format!("CYLINDRICAL_SURFACE('',#{place},{rf:?})"));
        faces.push(w.face(
            &[Bound::Edges(vec![
                (arcs[0][k], true),
                (up_l[k], true),
                (arcs[1][k], false),
                (up_a[k], false),
            ])],
            cyl,
            true,
        ));
        let pl = verts[0][k].3;
        let n = leave[k];
        let pp = w.plane(pl, [n[0], n[1], 0.0], [-n[1], n[0], 0.0]);
        let next = (k + 1) % 4;
        faces.push(w.face(
            &[Bound::Edges(vec![
                (sides[0][k], true),
                (up_a[next], true),
                (sides[1][k], false),
                (up_l[k], false),
            ])],
            pp,
            true,
        ));
    }
    w.finish(&faces, "block", false)
}

/// A STEP file of the block [0, `size[0]`] × [0, `size[1]`] × [0, `size[2]`] (mm) whose top is
/// a bicubic Bézier patch (a `B_SPLINE_SURFACE_WITH_KNOTS`, rational with all weights 1 when
/// `rational`) with straight edges at z = `size[2]` and its four inner control points raised
/// by `bump`: the patch is `z = size[2] + bump · (B1(s) + B2(s)) (B1(t) + B2(t))` with the
/// cubic Bernstein polynomials and s, t the coordinates scaled to [0, 1].
// The indices run over the eight corners of a fixed-size local array.
#[allow(clippy::indexing_slicing)]
pub fn bspline_top_file(size: [f64; 3], bump: f64, rational: bool) -> String {
    let [l, wd, h] = size;
    let mut w = Writer::new();
    let corner = |i: usize| -> P3 {
        [
            if i & 1 == 1 { l } else { 0.0 },
            if i & 2 == 2 { wd } else { 0.0 },
            if i & 4 == 4 { h } else { 0.0 },
        ]
    };
    let v: Vec<usize> = (0..8).map(|i| w.vertex(corner(i))).collect();
    let e = |w: &mut Writer, a: usize, b: usize| w.line_edge(v[a], corner(a), v[b], corner(b));
    // Bottom ring 0-1-3-2, top ring 4-5-7-6, verticals.
    let (b01, b13, b32, b20) = (
        e(&mut w, 0, 1),
        e(&mut w, 1, 3),
        e(&mut w, 3, 2),
        e(&mut w, 2, 0),
    );
    let (t45, t57, t76, t64) = (
        e(&mut w, 4, 5),
        e(&mut w, 5, 7),
        e(&mut w, 7, 6),
        e(&mut w, 6, 4),
    );
    let (u04, u15, u37, u26) = (
        e(&mut w, 0, 4),
        e(&mut w, 1, 5),
        e(&mut w, 3, 7),
        e(&mut w, 2, 6),
    );
    // The patch: rows along x (u), columns along y (v).
    let mut rows = Vec::new();
    for i in 0..4 {
        let mut row = Vec::new();
        for j in 0..4 {
            let inner = (1..3).contains(&i) && (1..3).contains(&j);
            let z = if inner { h + bump } else { h };
            let p = w.pt([l * i as f64 / 3.0, wd * j as f64 / 3.0, z]);
            row.push(format!("#{p}"));
        }
        rows.push(format!("({})", row.join(",")));
    }
    let net = rows.join(",");
    let patch = if rational {
        let weights = "((1.,1.,1.,1.),(1.,1.,1.,1.),(1.,1.,1.,1.),(1.,1.,1.,1.))";
        w.add(format!(
            "(BOUNDED_SURFACE() B_SPLINE_SURFACE(3,3,({net}),.UNSPECIFIED.,.F.,.F.,.F.) B_SPLINE_SURFACE_WITH_KNOTS((4,4),(4,4),(0.,1.),(0.,1.),.UNSPECIFIED.) GEOMETRIC_REPRESENTATION_ITEM() RATIONAL_B_SPLINE_SURFACE({weights}) REPRESENTATION_ITEM('') SURFACE())"
        ))
    } else {
        w.add(format!(
            "B_SPLINE_SURFACE_WITH_KNOTS('',3,3,({net}),.UNSPECIFIED.,.F.,.F.,.F.,(4,4),(4,4),(0.,1.),(0.,1.),.UNSPECIFIED.)"
        ))
    };
    let mut faces = Vec::new();
    faces.push(w.face(
        &[Bound::Edges(vec![
            (t45, true),
            (t57, true),
            (t76, true),
            (t64, true),
        ])],
        patch,
        true,
    ));
    let bp = w.plane([0.0; 3], NZ, X);
    faces.push(w.face(
        &[Bound::Edges(vec![
            (b20, false),
            (b32, false),
            (b13, false),
            (b01, false),
        ])],
        bp,
        true,
    ));
    // Sides, counter-clockwise seen from outside.
    let sides = [
        (
            [0.0, -1.0, 0.0],
            vec![(b01, true), (u15, true), (t45, false), (u04, false)],
        ),
        (
            [1.0, 0.0, 0.0],
            vec![(b13, true), (u37, true), (t57, false), (u15, false)],
        ),
        (
            [0.0, 1.0, 0.0],
            vec![(b32, true), (u26, true), (t76, false), (u37, false)],
        ),
        (
            [-1.0, 0.0, 0.0],
            vec![(b20, true), (u04, true), (t64, false), (u26, false)],
        ),
    ];
    for (k, (n, lp)) in sides.into_iter().enumerate() {
        let o = corner([0, 1, 3, 2][k]);
        let x = if n[0] == 0.0 { X } else { Y };
        let p = w.plane(o, n, x);
        faces.push(w.face(&[Bound::Edges(lp)], p, true));
    }
    w.finish(&faces, "patch", false)
}
