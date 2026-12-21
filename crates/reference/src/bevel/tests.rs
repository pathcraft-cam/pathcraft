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
    bevelled(job, mesh, runs, edges).map(|b| b.map(|b| b.mesh))
}

fn bevelled(
    job: &Job,
    mesh: &Mesh,
    runs: &[usize],
    edges: &[Edge],
) -> Result<Option<Bevelled>, Error> {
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
/// past the part's edges, an open chain (naming its ends), an open chain through vertical edges,
/// and a bevel deeper than the wall. The other refusals have tests of their own below.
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
    judge_in(
        g,
        part,
        Vec3::new(0.0, 0.0, -12.0),
        Vec3::new(40.0, 20.0, 0.0),
    )
}

/// [`judge`] in the stock box `min` to `max`.
fn judge_in(g: &str, part: Mesh, min: Vec3, max: Vec3) -> pathcraft_oracle::Report {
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
        stock: o::StockShape::Box { min, max },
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

/// Review of #107, B2: face runs past the mesh are no faces, never an allocation by them:
/// `face_of(&[12, usize::MAX], 12)` aborted with a capacity overflow before the fix.
#[test]
fn face_runs_past_the_mesh_are_refused_without_allocating_by_them() {
    assert_eq!(face_of(&[12, usize::MAX], 12), None);
    assert_eq!(face_of(&[usize::MAX, usize::MAX], 12), None);
    assert!(face_ranges(&[12, usize::MAX], 12).is_none());
    assert_eq!(face_of(&[2, 1], 4), None);
    assert_eq!(face_of(&[2, 2], 4), Some(vec![0, 0, 1, 1]));
    assert_eq!(face_ranges(&[2, 2], 4), Some(vec![0..2, 2..4]));
}

/// Review of #107, B3: `crosses` counts touching as crossing, as its doc says: a proper
/// crossing, an end on the other segment, a T, a collinear overlap; apart, parallel or collinear
/// but apart is no crossing.
#[test]
fn crossing_segments_include_touching_ones() {
    let v = Vec2::new;
    let x = |a: Vec2, b: Vec2, c: Vec2, d: Vec2| crosses(a, b, c, d) && crosses(c, d, a, b);
    assert!(x(v(0.0, 0.0), v(2.0, 2.0), v(0.0, 2.0), v(2.0, 0.0)));
    // An end on the other (a T).
    assert!(x(v(0.0, 0.0), v(2.0, 0.0), v(1.0, 0.0), v(1.0, 3.0)));
    // Collinear and overlapping, or meeting end to end.
    assert!(x(v(0.0, 0.0), v(2.0, 0.0), v(1.0, 0.0), v(3.0, 0.0)));
    assert!(x(v(0.0, 0.0), v(2.0, 0.0), v(2.0, 0.0), v(3.0, 0.0)));
    // Apart.
    assert!(!x(v(0.0, 0.0), v(2.0, 0.0), v(0.0, 1.0), v(2.0, 1.0)));
    assert!(!x(v(0.0, 0.0), v(2.0, 0.0), v(3.0, 0.0), v(4.0, 0.0)));
    assert!(!x(v(0.0, 0.0), v(2.0, 0.0), v(1.0, 0.5), v(1.0, 3.0)));
}

/// The surgery's work is held to its cap: past it, `too_large`.
#[test]
fn the_work_past_its_cap_is_too_large() {
    let mut w = Work::default();
    assert!(w.spend(crate::tabs::MAX_OWNER_WORK, "x", "/a").is_ok());
    let e = w.spend(1, "x", "/a").unwrap_err();
    assert_eq!((e.code, e.pointer.as_str()), (code::TOO_LARGE, "/a"));
}

/// The block's mesh with `edit` applied to its vertices, as a STEP part of the block's faces
/// and edges.
fn block_with(edit: impl Fn(&mut Vec<Vec3>)) -> (Mesh, Vec<usize>, Vec<Edge>) {
    let (mesh, runs, edges) = block();
    let mut verts = mesh.vertices().to_vec();
    edit(&mut verts);
    (
        Mesh::new(verts, mesh.triangles().to_vec()).unwrap(),
        runs,
        edges,
    )
}

fn refused(job: &Job, part: &(Mesh, Vec<usize>, Vec<Edge>), says: &str) {
    let e = bevel(job, &part.0, &part.1, &part.2).unwrap_err();
    assert_eq!(e.code, code::UNSUPPORTED, "{e:?}");
    assert!(e.message.contains(says), "{}", e.message);
}

/// Review of #107, B3: bevels that meet are refused: the block's long sides bevelled 10.5 mm
/// wide cross over the ridge at y = 10; 9.5 mm wide they stay apart. Near-touching ones too
/// (the owner's `MEET_TOL`, 1e-3 mm): at `w = 10` the inner lines touch (4e-15 mm apart after
/// rounding) and at 9.9996 they lie 8e-4 mm apart, both refused; at 9.999 (2e-3 mm apart) the
/// band is accepted. A bevel touching another boundary of the top face:
/// `a_hole_whose_bevel_touches_the_outline_is_refused`.
#[test]
fn bevels_that_meet_are_refused() {
    let part = block();
    // Crossed, the inner line turns inside out: no region is left of the top.
    refused(&chamfer_job(&[0, 1, 2, 3], 10.5), &part, "not one region");
    refused(&chamfer_job(&[0, 1, 2, 3], 10.0), &part, "meet");
    refused(&chamfer_job(&[0, 1, 2, 3], 9.9996), &part, "meet");
    assert!(
        bevel(
            &chamfer_job(&[0, 1, 2, 3], 9.999),
            &part.0,
            &part.1,
            &part.2
        )
        .unwrap()
        .is_some()
    );
    assert!(
        bevel(&chamfer_job(&[0, 1, 2, 3], 9.5), &part.0, &part.1, &part.2)
            .unwrap()
            .is_some()
    );
}

/// Review of #107, B3: a cavity under the band (a closed box 10 to 30 along x, 0.2 to 0.8 mm in
/// from the −y wall, 0.3 to 0.9 mm under the top) meets the wedge a 1 mm bevel removes: refused,
/// never a self-intersecting reference. Under a 0.1 mm bevel, it lies clear.
#[test]
fn a_cavity_under_the_band_is_refused() {
    let (mesh, mut runs, edges) = block();
    let mut verts = mesh.vertices().to_vec();
    let mut tris = mesh.triangles().to_vec();
    let base = verts.len() as u32;
    let (x0, x1, y0, y1, z0, z1) = (10.0, 30.0, 0.2, 0.8, -0.9, -0.3);
    for &(x, y, z) in &[
        (x0, y0, z0),
        (x1, y0, z0),
        (x1, y1, z0),
        (x0, y1, z0),
        (x0, y0, z1),
        (x1, y0, z1),
        (x1, y1, z1),
        (x0, y1, z1),
    ] {
        verts.push(Vec3::new(x, y, z));
    }
    // The block's triangles, wound inward: a hollow.
    for t in mesh.triangles() {
        tris.push([t[0] + base, t[2] + base, t[1] + base]);
    }
    runs.push(12);
    let hollow = (Mesh::new(verts, tris).unwrap(), runs, edges);
    refused(
        &chamfer_job(&[0, 1, 2, 3], 1.0),
        &hollow,
        "meets what the bevel removes",
    );
    assert!(
        bevel(
            &chamfer_job(&[0, 1, 2, 3], 0.1),
            &hollow.0,
            &hollow.1,
            &hollow.2
        )
        .unwrap()
        .is_some()
    );
}

/// The block's top as a low pyramid (an apex 2 mm over its middle): its edges have no
/// horizontal face above them.
#[test]
fn a_sloped_top_is_refused() {
    let (mesh, mut runs, edges) = block();
    let mut verts = mesh.vertices().to_vec();
    verts.push(Vec3::new(20.0, 10.0, 2.0));
    let apex = (verts.len() - 1) as u32;
    let mut tris: Vec<[u32; 3]> = mesh.triangles().to_vec();
    // Replace the top's two triangles (2 and 3) by four to the apex.
    tris.splice(
        2..4,
        [[4, 5, apex], [5, 6, apex], [6, 7, apex], [7, 4, apex]],
    );
    runs[1] = 4;
    let part = (Mesh::new(verts, tris).unwrap(), runs, edges);
    refused(
        &chamfer_job(&[0, 1, 2, 3], 1.0),
        &part,
        "neither a horizontal face above nor a vertical wall below",
    );
}

/// The +x wall leaning out 1 mm over its 12 (its top corners at x = 41): no vertical wall.
#[test]
fn a_leaning_wall_is_refused() {
    let part = block_with(|v| {
        v[5].x = 41.0;
        v[6].x = 41.0;
    });
    refused(
        &chamfer_job(&[0, 1, 2, 3], 1.0),
        &part,
        "neither a horizontal face above nor a vertical wall below",
    );
}

/// A mesh part has no edges to pick.
#[test]
fn a_mesh_part_is_refused() {
    let (mesh, _, edges) = block();
    let view = |_: &str| {
        Some(PartView {
            curves: None,
            top: 0.0,
            solid: Some(crate::SolidView {
                mesh: &mesh,
                faces: crate::faces::PartFaces::Mesh(&mesh),
                edges: &edges,
            }),
        })
    };
    let e = bevelled_part(&chamfer_job(&[0, 1, 2, 3], 1.0), 0, "p", &view).unwrap_err();
    assert_eq!(e.code, code::UNSUPPORTED, "{e:?}");
    assert!(e.message.contains("is a mesh"), "{}", e.message);
}

/// The block's top as two faces of one triangle each: a loop along two top faces.
#[test]
fn a_loop_along_two_top_faces_is_refused() {
    let (mesh, _, _) = block();
    let e = |v: [u32; 2], f: [usize; 2]| Edge {
        vertices: v.to_vec(),
        faces: f.to_vec(),
    };
    // Faces: bottom, top [4 5 6], top [4 6 7], -y, +x, +y, -x.
    let edges = vec![
        e([4, 5], [1, 3]),
        e([5, 6], [1, 4]),
        e([6, 7], [2, 5]),
        e([7, 4], [2, 6]),
    ];
    let part = (mesh, vec![2, 1, 1, 2, 2, 2, 2], edges);
    refused(&chamfer_job(&[0, 1, 2, 3], 1.0), &part, "two top faces");
}

/// A vertical edge picked with the top loop: three picked edges meet at its top corner.
#[test]
fn three_edges_at_a_vertex_are_refused() {
    refused(
        &chamfer_job(&[0, 1, 2, 3, 4], 1.0),
        &block(),
        "three or more picked edges meet at (0, 0, 0)",
    );
}

/// Edges chosen in another file (`faces_sha256` not the part's) and an edge picked twice are
/// errors at their entries.
#[test]
fn edges_of_another_file_or_picked_twice_are_errors() {
    let (mesh, runs, edges) = block();
    let mut j = chamfer_job(&[0, 1, 2, 3], 1.0);
    j.setups[0].operations[0].geometry.faces_sha256 = Some("b".repeat(64));
    let e = bevel(&j, &mesh, &runs, &edges).unwrap_err();
    assert_eq!(
        (e.code, e.pointer.as_str()),
        (
            code::INVALID_JOB,
            "/setups/0/operations/0/geometry/faces_sha256"
        )
    );
    // The job's validation refuses it too; the reference does not rely on that.
    let mut j = chamfer_job(&[0, 1, 2, 3], 1.0);
    j.setups[0].operations[0].geometry.select = Selection::Edges(vec![0, 1, 2, 3, 0]);
    let e = bevel(&j, &mesh, &runs, &edges).unwrap_err();
    assert_eq!(
        (e.code, e.pointer.as_str()),
        (
            code::INVALID_JOB,
            "/setups/0/operations/0/geometry/select/edges/4"
        )
    );
    assert!(e.message.contains("picked twice"), "{}", e.message);
}

/// Review of #107, should-fix 5: a loop with a segment of no length across the tool axis (a
/// second point on the block's corner) is refused where it is, never a NaN vertex.
#[test]
fn a_segment_of_no_length_is_refused() {
    let (mesh, runs, mut edges) = block();
    let mut verts = mesh.vertices().to_vec();
    verts.push(verts[4]);
    let twin = (verts.len() - 1) as u32;
    edges[0].vertices = vec![4, twin, 5];
    let part = (
        Mesh::new(verts, mesh.triangles().to_vec()).unwrap(),
        runs,
        edges,
    );
    refused(
        &chamfer_job(&[0, 1, 2, 3], 1.0),
        &part,
        "a segment of no length across the tool axis at (0, 0, 0)",
    );
}

/// The bevelled part's faces: the block's six, then the chamfer's bevels as a seventh, its
/// triangles ordered by face. Each kept face keeps its triangles' direction.
#[test]
fn the_bevelled_part_keeps_its_faces_and_adds_the_bevels() {
    let (mesh, runs, edges) = block();
    let b = bevelled(&chamfer_job(&[0, 1, 2, 3], 1.0), &mesh, &runs, &edges)
        .unwrap()
        .unwrap();
    assert_eq!(b.face_runs.len(), 7);
    assert_eq!(b.bevels, vec![(0, 6)]);
    assert_eq!(b.face_runs.iter().sum::<usize>(), b.mesh.triangle_count());
    let normal = |[a, b, c]: [Vec3; 3]| {
        let n = (b - a).cross(c - a);
        n * (1.0 / n.length())
    };
    let want = [
        Vec3::new(0.0, 0.0, -1.0),
        Vec3::new(0.0, 0.0, 1.0),
        Vec3::new(0.0, -1.0, 0.0),
        Vec3::new(1.0, 0.0, 0.0),
        Vec3::new(0.0, 1.0, 0.0),
        Vec3::new(-1.0, 0.0, 0.0),
    ];
    let mut t = b.mesh.iter_triangles();
    for (f, &n) in b.face_runs.iter().enumerate() {
        assert!(n > 0, "face {f}");
        for tri in t.by_ref().take(n) {
            let got = normal(tri);
            match want.get(f) {
                Some(w) => assert!((got - *w).length() < 1e-9, "face {f}: {got:?}"),
                // A 45° bevel facing out and up.
                None => assert!((got.z - 0.5f64.sqrt()).abs() < 1e-9, "{got:?}"),
            }
        }
    }
}

/// A 40 × 20 × 12 plate (z −12 to 0) with the square hole `hole` (counter-clockwise) through
/// it, as a STEP part: faces top, bottom, outer walls, hole walls; its hole's top loop as one
/// closed edge (the last).
fn plate_with_hole(hole: &[Vec2]) -> (Mesh, Vec<usize>, Vec<Edge>) {
    let n = hole.len();
    let mut verts: Vec<Vec3> = Vec::new();
    let add = |p: Vec2, z: f64, verts: &mut Vec<Vec3>| {
        verts.push(Vec3::new(p.x, p.y, z));
        (verts.len() - 1) as u32
    };
    let ht: Vec<u32> = hole.iter().map(|&p| add(p, 0.0, &mut verts)).collect();
    let hb: Vec<u32> = hole.iter().map(|&p| add(p, -12.0, &mut verts)).collect();
    let sq = [(0.0, 0.0), (40.0, 0.0), (40.0, 20.0), (0.0, 20.0)];
    let st: Vec<u32> = sq
        .iter()
        .map(|&(x, y)| add(Vec2::new(x, y), 0.0, &mut verts))
        .collect();
    let sb: Vec<u32> = sq
        .iter()
        .map(|&(x, y)| add(Vec2::new(x, y), -12.0, &mut verts))
        .collect();
    let pts: Vec<Vec2> = verts.iter().map(|p| Vec2::new(p.x, p.y)).collect();
    let hole_cw: Vec<u32> = ht.iter().rev().copied().collect();
    let top = pathcraft_geom::triangulate(&pts, &st, &[hole_cw]).unwrap();
    let hole_cw_b: Vec<u32> = hb.iter().rev().copied().collect();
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
    let mut walls = Vec::new();
    for k in 0..n {
        let (a, b) = (k, (k + 1) % n);
        walls.push([hb[a], ht[b], hb[b]]);
        walls.push([hb[a], ht[a], ht[b]]);
    }
    let faces = [top, bottom, sides, walls];
    let runs: Vec<usize> = faces.iter().map(Vec::len).collect();
    let tris: Vec<[u32; 3]> = faces.into_iter().flatten().collect();
    let mut loop_v = ht.clone();
    loop_v.push(ht[0]);
    let edges = vec![Edge {
        vertices: loop_v,
        faces: vec![0, 3],
    }];
    (Mesh::new(verts, tris).unwrap(), runs, edges)
}

/// Review of #107, B3: a square hole 5 mm from the plate's long edges, its top bevelled 5 mm
/// wide: the bevel's inner line touches the plate's outline (y = 0 and 20) and is refused; 4.9 mm
/// wide it stays inside.
#[test]
fn a_hole_whose_bevel_touches_the_outline_is_refused() {
    let hole = [
        Vec2::new(10.0, 5.0),
        Vec2::new(30.0, 5.0),
        Vec2::new(30.0, 15.0),
        Vec2::new(10.0, 15.0),
    ];
    let part = plate_with_hole(&hole);
    refused(&chamfer_job(&[0], 5.0), &part, "meet");
    assert!(
        bevel(&chamfer_job(&[0], 4.9), &part.0, &part.1, &part.2)
            .unwrap()
            .is_some()
    );
}

/// Review of #107, should-fix 6: an arc corner judged by the oracle. The 64-gon hole of
/// `circle_part` bevelled 1 mm wide has an arc about each of its corners (the material turns
/// away). The 90° mill along the hole's offset 0.5 mm inward (each edge moved in, the mitre
/// points 0.5/cos(π/64) mm in from the corners) at z = −1.5 cuts the bevel: no gouge. The same
/// path `tol.gouge` + 0.002 mm deeper (normal to the bevel) is a gouge.
#[test]
fn an_arc_corner_is_judged_by_the_oracle() {
    use pathcraft_oracle::code as oc;
    let tol = pathcraft_oracle::Tolerances::owner().unwrap();
    let (mesh, runs, edges, circle) = circle_part(true);
    let top_edge = (edges.len() - 1) as u32;
    let part = bevel(&chamfer_job(&[top_edge], 1.0), &mesh, &runs, &edges)
        .unwrap()
        .unwrap();
    let n = circle.len() as f64;
    let inset = 0.5 / m::cos(std::f64::consts::PI / n);
    let ring = |z: f64| {
        let f = |x: f64| format!("{x:.4}");
        let pts: Vec<Vec2> = circle
            .iter()
            .map(|&p| p * ((p.length() - inset) / p.length()))
            .collect();
        let mut g = String::from("G21\nG17 G90 G91.1 G94\nG54\nG0 Z5\nM3 S18000\n");
        g += &format!("G0 X{} Y{}\nG1 Z{} F300\n", f(pts[0].x), f(pts[0].y), f(z));
        for p in pts.iter().skip(1).chain(pts.first()) {
            g += &format!("G1 X{} Y{} F1000\n", f(p.x), f(p.y));
        }
        g + "G1 Z5 F300\nM5\nM30\n"
    };
    let (min, max) = (Vec3::new(-20.0, -20.0, -12.0), Vec3::new(20.0, 20.0, 0.0));
    let r = judge_in(&ring(-1.5), part.clone(), min, max);
    assert_eq!(r.count(oc::GOUGE), 0, "{:?}", r.findings);
    let past = tol.gouge_mm + 0.002;
    let r = judge_in(&ring(-1.5 - past * 2f64.sqrt()), part, min, max);
    assert!(r.count(oc::GOUGE) > 0, "{:?}", r.findings);
}

/// Review of #107, should-fix 6: a cut that stops 0.05 mm short of the bevel (normal to it),
/// past the leftover's slack (the job's scallop, 0.01 mm in [`judge`], plus `tol.leftover`, and
/// the heightmap's reading of a 45° slope), leaves that much: leftover, never a pass on the
/// bevel's stock. 0.005 mm short it passes.
#[test]
fn a_cut_short_of_the_bevel_is_leftover() {
    use pathcraft_oracle::code as oc;
    let (mesh, runs, edges) = block();
    let part = bevel(&chamfer_job(&[0, 1, 2, 3], 1.0), &mesh, &runs, &edges)
        .unwrap()
        .unwrap();
    let r = judge(&round_the_block(-1.5 + 0.05 * 2f64.sqrt()), part.clone());
    assert!(r.count(oc::UNEXPECTED_LEFTOVER) >= 1, "{:?}", r.findings);
    assert!(r.metrics.max_leftover_mm >= 0.05, "{:?}", r.metrics);
    assert_eq!(r.count(oc::GOUGE), 0, "{:?}", r.findings);
    let r = judge(&round_the_block(-1.5 + 0.005 * 2f64.sqrt()), part);
    assert_eq!(r.count(oc::UNEXPECTED_LEFTOVER), 0, "{:?}", r.findings);
    assert_eq!(r.count(oc::GOUGE), 0, "{:?}", r.findings);
}
