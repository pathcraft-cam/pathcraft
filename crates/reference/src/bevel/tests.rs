use super::*;
use pathcraft_geom::Vec2;

/// The machine the jobs name.
const MACHINE: &str = include_str!("../../../../machines/generic-grbl-300x300.json");

/// A job of one chamfer, `width` wide with a 90° chamfer mill (Ø 12, tip Ø 0), on the STEP part
/// `p` (sha256 all `a`) picking `edges`.
fn chamfer_job(edges: &[u32], width: f64) -> Job {
    let m = pathcraft_job::Machine::from_json(MACHINE).unwrap();
    let machines = BTreeMap::from([(m.id.clone(), m)]);
    let text = format!(
        r#"{{
        "schema": "pathcraft.job/1", "meta": {{ "name": "bevel" }},
        "machine": {{ "ref": {{ "id": "generic-grbl-300x300" }} }},
        "tools": [{{ "id": "vee", "tool": {{
            "number": 1, "name": "chamfer", "cutter": {{ "kind": "chamfer", "d": 12,
                "angle": 90, "tip_d": 0 }},
            "flute_length": 10, "shank_d": 6, "stickout": 30, "gauge_length": 70,
            "flutes": 2, "center_cutting": true }} }}],
        "parts": [{{ "id": "p", "source": {{ "path": "p.step", "sha256": "{a}",
            "format": "step" }} }}],
        "setups": [{{
            "id": "top",
            "stock": {{ "shape": {{ "box": {{ "min": [0, 0, -12], "max": [40, 20, 0] }} }},
                "material": "aluminium" }},
            "wcs": {{ "register": "G54", "origin": {{ "stock_corner":
                {{ "x": "min", "y": "min", "z": "top" }} }} }},
            "operations": [{{
                "id": "bevel", "tool": "vee", "kind": {{ "chamfer": {{ "width": {width} }} }},
                "geometry": {{ "select": {{ "edges": {edges:?} }}, "faces_sha256": "{a}" }},
                "feeds": {{ "rpm": 18000, "cut": 1200, "plunge": 300 }},
                "heights": {{}}
            }}]
        }}]
    }}"#,
        a = "a".repeat(64),
    );
    Job::from_json(&text, &machines).unwrap()
}

/// The 40 × 20 × 12 block of `walls::tests::box_mesh` as a STEP part: six faces of two
/// triangles (bottom, top, -y, +x, +y, -x) and its top edges 0–3 (-y, +x, +y, -x), then its
/// four vertical edges 4–7.
fn block() -> (Mesh, Vec<usize>, Vec<Edge>) {
    let mesh = crate::walls::tests::box_mesh(-12.0, 0.0);
    let e = |v: [u32; 2], f: [usize; 2]| Edge {
        vertices: v.to_vec(),
        faces: f.to_vec(),
    };
    let edges = vec![
        e([4, 5], [1, 2]),
        e([5, 6], [1, 3]),
        e([6, 7], [1, 4]),
        e([7, 4], [1, 5]),
        e([0, 4], [2, 5]),
        e([1, 5], [2, 3]),
        e([2, 6], [3, 4]),
        e([3, 7], [4, 5]),
    ];
    (mesh, vec![2; 6], edges)
}

fn bevel(job: &Job, mesh: &Mesh, runs: &[usize], edges: &[Edge]) -> Result<Option<Mesh>, Error> {
    let view = |_: &str| {
        Some(PartView {
            curves: None,
            top: 0.0,
            solid: Some(crate::SolidView {
                mesh,
                faces: crate::faces::PartFaces::Step {
                    face_runs: runs,
                    triangles: mesh.triangle_count(),
                },
                edges,
            }),
        })
    };
    bevelled_part(job, 0, "p", &view)
}

/// The volume of a closed mesh (divergence theorem).
fn volume(m: &Mesh) -> f64 {
    m.iter_triangles()
        .map(|[a, b, c]| a.dot(b.cross(c)))
        .sum::<f64>()
        / 6.0
}

/// The distance in the plane from `p` to the closed polygon `l`.
fn to_loop(p: Vec2, l: &[Vec2]) -> f64 {
    let n = l.len();
    (0..n)
        .map(|k| {
            let (a, b) = (l[k], l[(k + 1) % n]);
            let e = b - a;
            let s = ((p - a).dot(e) / e.dot(e)).clamp(0.0, 1.0);
            (p - (a + e * s)).length()
        })
        .fold(f64::INFINITY, f64::min)
}

/// The analytic check of a bevel: the new vertices lie either on the top at distance `w` from
/// the loop (the bevel's inner line) or on the loop lowered by `d` (its foot on the wall), and
/// none of the loop's own corners is left at the top.
fn check_bevel(before: &Mesh, after: &Mesh, l: &[Vec2], h: f64, w: f64, d: f64) {
    let old: BTreeSet<[u64; 3]> = before
        .vertices()
        .iter()
        .map(|p| [p.x.to_bits(), p.y.to_bits(), p.z.to_bits()])
        .collect();
    let used: BTreeSet<u32> = after.triangles().iter().flatten().copied().collect();
    let (mut upper, mut foot) = (0, 0);
    for &v in &used {
        let p = after.vertices()[v as usize];
        let q = Vec2::new(p.x, p.y);
        let s = to_loop(q, l);
        if (p.z - h).abs() < 1e-12 {
            assert!(
                s < 1e-9 || s > w - 1e-9,
                "a top point inside the band: {p:?}, {s}"
            );
        }
        if old.contains(&[p.x.to_bits(), p.y.to_bits(), p.z.to_bits()]) {
            continue;
        }
        if (p.z - h).abs() < 1e-12 {
            assert!(
                (s - w).abs() < 1e-9,
                "the inner line off by {}: {p:?}",
                s - w
            );
            upper += 1;
        } else {
            assert!((p.z - (h - d)).abs() < 1e-9, "{p:?}");
            assert!(s < 1e-9, "the foot off the loop by {s}: {p:?}");
            foot += 1;
        }
    }
    assert!(upper >= l.len() && foot >= l.len(), "{upper} {foot}");
    // Every top-face corner of the loop is gone from the top.
    for &c in l {
        assert!(
            !used.iter().any(|&v| {
                let p = after.vertices()[v as usize];
                (Vec2::new(p.x, p.y) - c).length() < 1e-12 && (p.z - h).abs() < 1e-12
            }),
            "{c:?}"
        );
    }
}

/// A straight-edged loop: the block's top edges bevelled 1 mm wide with a 90° mill. The result
/// is closed; its volume is the block's less the four wedges (½·w·d per mm of edge) plus the
/// four corners they share (each w²·d/3); the inner line lies exactly 1 mm from the outline and
/// the foot 1 mm down the walls.
#[test]
fn a_straight_edged_loop_is_bevelled_as_the_analytic_bevel() {
    let (mesh, runs, edges) = block();
    for (w, d) in [(1.0, 1.0), (2.5, 2.5)] {
        let out = bevel(&chamfer_job(&[0, 1, 2, 3], w), &mesh, &runs, &edges)
            .unwrap()
            .unwrap();
        let removed = 0.5 * w * d * 120.0 - 4.0 * w * w * d / 3.0;
        let v = volume(&out);
        assert!((v - (9600.0 - removed)).abs() < 1e-9, "{v} {removed}");
        let l = [
            Vec2::new(0.0, 0.0),
            Vec2::new(40.0, 0.0),
            Vec2::new(40.0, 20.0),
            Vec2::new(0.0, 20.0),
        ];
        check_bevel(&mesh, &out, &l, 0.0, w, d);
    }
    // The picked order and direction do not matter.
    let a = bevel(&chamfer_job(&[2, 0, 3, 1], 1.0), &mesh, &runs, &edges)
        .unwrap()
        .unwrap();
    assert!((volume(&a) - (9600.0 - 58.0 - 2.0 / 3.0)).abs() < 1e-9);
}

/// A boss (material inside a circle: mitres) and a hole (material outside: arcs about every
/// corner) on a 64-gon of radius 10, bevelled 1 mm wide with a 90° mill: the inner line lies
/// exactly 1 mm from the polygon, the foot on it 1 mm down; the result is closed.
#[test]
fn a_circular_loop_is_bevelled_as_the_analytic_bevel() {
    for hole in [false, true] {
        let (mesh, runs, edges, l) = circle_part(hole);
        let top_edge = (edges.len() - 1) as u32;
        let out = bevel(&chamfer_job(&[top_edge], 1.0), &mesh, &runs, &edges)
            .unwrap()
            .unwrap();
        check_bevel(&mesh, &out, &l, 0.0, 1.0, 1.0);
        assert!(volume(&out) < volume(&mesh), "{hole}");
    }
}

/// A plate 40 × 40 × 12 (z −12 to 0) about the origin with a round hole (`hole`) or a round
/// boss of radius 10 standing on nothing (a cylinder, `!hole`): as a STEP part, its faces
/// (top, bottom, side walls, the round wall) as runs, its top circle as the last edge (closed),
/// and the circle's points.
fn circle_part(hole: bool) -> (Mesh, Vec<usize>, Vec<Edge>, Vec<Vec2>) {
    let n = 64usize;
    let r = 10.0;
    let circle: Vec<Vec2> = (0..n)
        .map(|k| {
            let a = std::f64::consts::TAU * k as f64 / n as f64;
            Vec2::new(r * m::cos(a), r * m::sin(a))
        })
        .collect();
    let mut verts: Vec<Vec3> = Vec::new();
    let add = |p: Vec2, z: f64, verts: &mut Vec<Vec3>| {
        verts.push(Vec3::new(p.x, p.y, z));
        (verts.len() - 1) as u32
    };
    let ct: Vec<u32> = circle.iter().map(|&p| add(p, 0.0, &mut verts)).collect();
    let cb: Vec<u32> = circle.iter().map(|&p| add(p, -12.0, &mut verts)).collect();
    let faces: Vec<Vec<[u32; 3]>> = if hole {
        let sq = [(-20.0, -20.0), (20.0, -20.0), (20.0, 20.0), (-20.0, 20.0)];
        let st: Vec<u32> = sq
            .iter()
            .map(|&(x, y)| add(Vec2::new(x, y), 0.0, &mut verts))
            .collect();
        let sb: Vec<u32> = sq
            .iter()
            .map(|&(x, y)| add(Vec2::new(x, y), -12.0, &mut verts))
            .collect();
        let pts: Vec<Vec2> = verts.iter().map(|p| Vec2::new(p.x, p.y)).collect();
        // Top: CCW outer, CW hole; bottom the same, reversed.
        let hole_cw: Vec<u32> = ct.iter().rev().copied().collect();
        let top = pathcraft_geom::triangulate(&pts, &st, &[hole_cw]).unwrap();
        let hole_cw_b: Vec<u32> = cb.iter().rev().copied().collect();
        let bottom: Vec<[u32; 3]> = pathcraft_geom::triangulate(&pts, &sb, &[hole_cw_b])
            .unwrap()
            .into_iter()
            .map(|[a, b, c]| [a, c, b])
            .collect();
        let mut sides = Vec::new();
        for k in 0..4 {
            let (a, b) = (k, (k + 1) % 4);
            sides.push([sb[a], sb[b], st[b]]);
            sides.push([sb[a], st[b], st[a]]);
        }
        let mut round = Vec::new();
        for k in 0..n {
            let (a, b) = (k, (k + 1) % n);
            round.push([cb[a], ct[b], cb[b]]);
            round.push([cb[a], ct[a], ct[b]]);
        }
        vec![top, bottom, sides, round]
    } else {
        let ctr_t = add(Vec2::new(0.0, 0.0), 0.0, &mut verts);
        let ctr_b = add(Vec2::new(0.0, 0.0), -12.0, &mut verts);
        let top: Vec<[u32; 3]> = (0..n).map(|k| [ctr_t, ct[k], ct[(k + 1) % n]]).collect();
        let bottom: Vec<[u32; 3]> = (0..n).map(|k| [ctr_b, cb[(k + 1) % n], cb[k]]).collect();
        let mut round = Vec::new();
        for k in 0..n {
            let (a, b) = (k, (k + 1) % n);
            round.push([cb[a], cb[b], ct[b]]);
            round.push([cb[a], ct[b], ct[a]]);
        }
        vec![top, bottom, Vec::new(), round]
    };
    let runs: Vec<usize> = faces.iter().map(Vec::len).collect();
    let tris: Vec<[u32; 3]> = faces.into_iter().flatten().collect();
    let mesh = Mesh::new(verts, tris).unwrap();
    let mut loop_v = ct.clone();
    loop_v.push(ct[0]);
    let edges = vec![
        Edge {
            vertices: cb.clone().into_iter().chain([cb[0]]).collect(),
            faces: vec![1, 3],
        },
        Edge {
            vertices: loop_v,
            faces: vec![0, 3],
        },
    ];
    (mesh, runs, edges, circle)
}

/// What the scope leaves out is `unsupported` or an error at the entry, never a guess: an index
/// past the part's edges (an edge picked twice the job's validation refuses), an open chain (naming its ends), a chain
/// through vertical edges, a bevel deeper than the wall, and a mesh part.
#[test]
fn what_the_scope_leaves_out_is_refused() {
    let (mesh, runs, edges) = block();
    let sel = "/setups/0/operations/0/geometry/select/edges";
    let e = bevel(&chamfer_job(&[0, 1, 2, 3, 99], 1.0), &mesh, &runs, &edges).unwrap_err();
    assert_eq!(
        (e.code, e.pointer.as_str()),
        (code::INVALID_JOB, &*format!("{sel}/4"))
    );
    let e = bevel(&chamfer_job(&[0, 1, 2], 1.0), &mesh, &runs, &edges).unwrap_err();
    assert_eq!(e.code, code::UNSUPPORTED, "{e:?}");
    assert!(
        e.message.contains("(0, 0, 0)") && e.message.contains("(0, 20, 0)"),
        "{}",
        e.message
    );
    let e = bevel(&chamfer_job(&[0, 5, 2, 7], 1.0), &mesh, &runs, &edges).unwrap_err();
    assert_eq!(e.code, code::UNSUPPORTED, "{e:?}");
    let e = bevel(&chamfer_job(&[0, 1, 2, 3], 13.0), &mesh, &runs, &edges).unwrap_err();
    assert_eq!(e.code, code::UNSUPPORTED, "{e:?}");
    // No chamfer on edges: the part as it is.
    let mut j = chamfer_job(&[0, 1, 2, 3], 1.0);
    j.setups[0].operations[0].enabled = false;
    assert!(bevel(&j, &mesh, &runs, &edges).unwrap().is_none());
}

/// `g` judged against `part` in the block's stock (the block itself), with the job's chamfer
/// mill as T1.
fn judge(g: &str, part: Mesh) -> pathcraft_oracle::Report {
    use pathcraft_oracle as o;
    let job = chamfer_job(&[0, 1, 2, 3], 1.0);
    let mut tools = BTreeMap::new();
    tools.insert(1, job.tools[0].tool.clone());
    let lim = |name, min, max| o::AxisLimit {
        name,
        min: Some(min),
        max: Some(max),
        max_feed: 5000.0,
    };
    let input = o::VerifyInput {
        part,
        stock: o::StockShape::Box {
            min: Vec3::new(0.0, 0.0, -12.0),
            max: Vec3::new(40.0, 20.0, 0.0),
        },
        dialect: pathcraft_gcode::Profile::grbl_1_1(),
        tools,
        kinematics: pathcraft_kin::Chain::new(
            ["X", "Y", "Z"]
                .iter()
                .zip([
                    Vec3::new(1.0, 0.0, 0.0),
                    Vec3::new(0.0, 1.0, 0.0),
                    Vec3::new(0.0, 0.0, 1.0),
                ])
                .map(|(n, d)| pathcraft_kin::Joint {
                    name: (*n).into(),
                    dir: pathcraft_geom::UnitVec3::new(d).unwrap(),
                    kind: pathcraft_kin::JointKind::Linear { limits: None },
                    max_feed: 5000.0,
                    max_accel: 500.0,
                })
                .collect(),
            &[],
            &["X", "Y", "Z"],
        )
        .unwrap(),
        limits: o::Limits {
            axes: vec![
                lim('X', -500.0, 500.0),
                lim('Y', -500.0, 500.0),
                lim('Z', -100.0, 100.0),
            ],
            max_cut_feed: 4000.0,
            rpm_min: 1000.0,
            rpm_max: 24000.0,
            wcs_origin: Some(Vec3::ZERO),
        },
        expect: o::Expectations {
            allowance_xy: 0.0,
            allowance_z: 0.0,
            scallop_max: 0.01,
            clearance: o::Clearance::Plane { z: 5.0 },
            rapid_policy: o::RapidPolicy::Retract,
            ignore_regions: vec![],
            faces: None,
            target_triangles: None,
        },
        resolution: o::Resolution::owner(&o::Tolerances::owner().unwrap()),
        start: Vec3::new(0.0, 0.0, 5.0),
        tessellation_tol: None,
        fixtures: vec![],
    };
    o::verify(g.as_bytes(), &input)
}

/// The 90° mill's tip 0.5 mm outside the block's outline and `z` deep, once round: its flank
/// on the side of the block is the plane `z + 0.5 + s` at distance `s` into it, the 1 mm bevel
/// exactly at `z = −1.5`.
fn round_the_block(z: f64) -> String {
    let f = |x: f64| format!("{x:.4}");
    let mut g = String::from("G21\nG17 G90 G91.1 G94\nG54\nG0 Z5\nM3 S18000\n");
    let path = [
        (-0.5, -0.5),
        (40.5, -0.5),
        (40.5, 20.5),
        (-0.5, 20.5),
        (-0.5, -0.5),
    ];
    g += &format!(
        "G0 X{} Y{}\nG1 Z{} F300\n",
        f(path[0].0),
        f(path[0].1),
        f(z)
    );
    for (x, y) in path.iter().skip(1) {
        g += &format!("G1 X{} Y{} F1000\n", f(*x), f(*y));
    }
    // Out at feed: a rapid's sweep is judged conservatively over its box.
    g + "G1 Z5 F300\nM5\nM30\n"
}

/// The bevel the chamfer asks for is no gouge and leaves nothing; a cut `tol.gouge` + 0.002 mm
/// past it (normal to the bevel: the tip that much times √2 lower) is a gouge of about that
/// depth; a bevel left uncut is leftover, up to its depth.
#[test]
fn the_bevel_is_no_gouge_a_cut_past_it_is_and_an_uncut_one_is_leftover() {
    use pathcraft_oracle::code as oc;
    let tol = pathcraft_oracle::Tolerances::owner().unwrap();
    let (mesh, runs, edges) = block();
    let part = bevel(&chamfer_job(&[0, 1, 2, 3], 1.0), &mesh, &runs, &edges)
        .unwrap()
        .unwrap();
    let r = judge(&round_the_block(-1.5), part.clone());
    assert!(r.pass, "{:?}", r.findings);
    assert_eq!(r.count(oc::GOUGE), 0, "{:?}", r.findings);
    assert_eq!(r.count(oc::UNEXPECTED_LEFTOVER), 0, "{:?}", r.findings);

    let past = tol.gouge_mm + 0.002;
    let r = judge(&round_the_block(-1.5 - past * 2f64.sqrt()), part.clone());
    assert!(!r.pass);
    let deepest = r
        .with_code(oc::GOUGE)
        .filter_map(|f| f.value)
        .fold(0.0, f64::max);
    assert!(
        deepest > tol.gouge_mm && deepest < 2.0 * tol.gouge_mm,
        "{deepest}: {:?}",
        r.findings
    );

    let g = "G21\nG17 G90 G91.1 G94\nG54\nG0 Z5\nM3 S18000\nG0 X50 Y30\nG0 Z5\nM5\nM30\n";
    let r = judge(g, part);
    assert!(r.count(oc::UNEXPECTED_LEFTOVER) >= 1, "{:?}", r.findings);
    assert!(
        (r.metrics.max_leftover_mm - 1.0).abs() < 0.05,
        "{}",
        r.metrics.max_leftover_mm
    );
}
