//! A STEP file of a box, generated in code for tests and examples (golden rule 8 prefers parts
//! generated in code to sample files).
//!
//! Source: ISO 10303-21:2016 for the exchange structure; ISO 10303-42 for the B-rep entities
//! (`manifold_solid_brep`, `closed_shell`, `advanced_face` on `plane`s, `edge_curve` on `line`s,
//! `vertex_point`) and ISO 10303-41 for the units, as AP203 and AP242 files use them.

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
