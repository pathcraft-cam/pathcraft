//! PathCraft's own STEP tessellation (D52) on solids generated in code, one per kind of surface:
//! planes with holes, cylinders with and without a seam, a cone with its apex, a sphere with its
//! poles, a torus, rounded (filleted) edges and a B-spline patch. Every mesh must be closed and
//! outward (the import's validation passes), its vertices on the analytic surfaces and its
//! triangles within the tolerance of them, the same for the same bytes; hostile variants are
//! errors, never panics.
#![cfg(feature = "step")]

use pathcraft_geom::Vec3;
use pathcraft_import::step::Limits;
use pathcraft_import::step::StepError;
use pathcraft_import::step::TOLERANCE_MM;
use pathcraft_import::step::block_file;
use pathcraft_import::step::box_file;
use pathcraft_import::step::bspline_top_file;
use pathcraft_import::step::cone_file;
use pathcraft_import::step::cylinder_file;
use pathcraft_import::step::read;
use pathcraft_import::step::sphere_file;
use pathcraft_import::step::torus_file;
use pathcraft_mesh::Mesh;
use pathcraft_mesh::stl::Units;

const MM: Units = Units::Millimetres;

fn import(text: &str) -> Mesh {
    match read(text.as_bytes(), MM, Limits::default()) {
        Ok((m, _)) => m,
        Err(e) => panic!("{e}"),
    }
}

fn volume(m: &Mesh) -> f64 {
    let v = m.vertices();
    m.triangles()
        .iter()
        .map(|t| {
            let [a, b, c] = t.map(|i| v[i as usize]);
            a.dot(b.cross(c)) / 6.0
        })
        .sum()
}

fn area(m: &Mesh) -> f64 {
    let v = m.vertices();
    m.triangles()
        .iter()
        .map(|t| {
            let [a, b, c] = t.map(|i| v[i as usize]);
            (b - a).cross(c - a).length() / 2.0
        })
        .sum()
}

/// The vertices lie on the surfaces (`dist` is the distance to the solid's boundary), the
/// triangles' centroids and edge midpoints within the tolerance, and the volume differs from
/// the analytic one by at most the tolerance times the area (chords cut convex surfaces and
/// bridge concave ones).
fn check(m: &Mesh, dist: impl Fn(Vec3) -> f64, exact_volume: f64) {
    let v = m.vertices();
    for p in v {
        assert!(
            dist(*p) < 1e-9,
            "a vertex {p} lies {} off the surface",
            dist(*p)
        );
    }
    let mut worst: f64 = 0.0;
    for t in m.triangles() {
        let [a, b, c] = t.map(|i| v[i as usize]);
        for q in [
            (a + b + c) * (1.0 / 3.0),
            (a + b) * 0.5,
            (b + c) * 0.5,
            (c + a) * 0.5,
        ] {
            worst = worst.max(dist(q));
        }
    }
    assert!(
        worst <= TOLERANCE_MM + 1e-9,
        "a triangle lies {worst} mm off the surface"
    );
    let vol = volume(m);
    let slack = TOLERANCE_MM * area(m) + 1e-9 * exact_volume;
    assert!(
        (vol - exact_volume).abs() <= slack,
        "volume {vol}, exactly {exact_volume}"
    );
}

fn radial(p: Vec3) -> f64 {
    (p.x * p.x + p.y * p.y).sqrt()
}

#[test]
fn a_cylinder_closes_with_and_without_a_seam() {
    let (r, h) = (12.5, 30.0);
    for seam in [false, true] {
        let m = import(&cylinder_file(r, h, seam));
        let dist = |p: Vec3| p.z.abs().min((p.z - h).abs()).min((radial(p) - r).abs());
        let vol = std::f64::consts::PI * r * r * h;
        check(&m, dist, vol);
        // Convex: every chord cuts inside.
        assert!(volume(&m) < vol);
    }
}

/// The solid turned so that its z axis becomes the x axis: every point's and direction's
/// coordinates (x, y, z) become (z, x, y).
fn about_x(good: &str) -> String {
    let lines: Vec<String> = good
        .lines()
        .map(|l| {
            if !(l.contains("=CARTESIAN_POINT(") || l.contains("=DIRECTION(")) {
                return l.to_owned();
            }
            let (head, rest) = l.split_once("',(").unwrap();
            let v: Vec<&str> = rest.strip_suffix("));").unwrap().split(',').collect();
            format!("{head}',({},{},{}));", v[2], v[0], v[1])
        })
        .collect();
    lines.join("\n")
}

/// The file with every `DIRECTION` scaled by 1/25.4 and every placement's reference direction
/// omitted, as the exporter of the corpus file `nist_ftc_08_asme1_rc.stp` writes them.
fn scaled_axes_without_reference(good: &str) -> String {
    let lines: Vec<String> = good
        .lines()
        .map(|l| {
            if l.contains("=DIRECTION(") {
                l.replace("1.0", "0.0393700787402")
            } else if l.contains("=AXIS2_PLACEMENT_3D(") {
                let cut = l.rfind(",#").unwrap();
                format!("{},$);", &l[..cut])
            } else {
                l.to_owned()
            }
        })
        .collect();
    let text = lines.join("\n");
    assert!(text.contains("0.0393700787402"), "{text}");
    assert!(text.contains(",$);"), "{text}");
    text
}

/// Circles about the x axis whose placement gives no reference direction (34 circles of
/// `nist_ftc_08_asme1_rc.stp`, their axes not unit vectors either): ISO 10303-42 normalises the
/// axis and derives the reference direction from another coordinate axis when the default one,
/// x, is the axis itself (`build_axes`, `first_proj_axis`). The solid is the same cylinder.
#[test]
fn a_placement_about_x_needs_no_reference_direction() {
    let (r, h) = (12.5, 30.0);
    let radial_x = |p: Vec3| (p.y * p.y + p.z * p.z).sqrt();
    let dist = |p: Vec3| p.x.abs().min((p.x - h).abs()).min((radial_x(p) - r).abs());
    let vol = std::f64::consts::PI * r * r * h;
    for seam in [false, true] {
        let good = cylinder_file(r, h, seam);
        let turned = about_x(&good);
        assert!(turned.contains("=DIRECTION('',(1.0,0.0,0.0));"), "{turned}");
        check(&import(&turned), dist, vol);
        let m = import(&scaled_axes_without_reference(&turned));
        check(&m, dist, vol);
        // About z, the derived reference direction is the one the file states: the same mesh.
        assert_eq!(import(&scaled_axes_without_reference(&good)), import(&good));
    }
}

#[test]
fn a_cone_closes_at_its_apex() {
    let (r, h) = (10.0, 15.0);
    for degrees in [false, true] {
        let m = import(&cone_file(r, h, degrees));
        let len = (r * r + h * h).sqrt();
        let dist = |p: Vec3| {
            let side = (radial(p) * h + (p.z - h) * r).abs() / len;
            p.z.abs().min(side)
        };
        check(&m, dist, std::f64::consts::PI * r * r * h / 3.0);
        // The apex is a vertex of the mesh.
        assert!(m.vertices().contains(&Vec3::new(0.0, 0.0, h)));
    }
}

#[test]
fn a_sphere_closes_at_its_poles() {
    let r = 8.0;
    let m = import(&sphere_file(r));
    check(
        &m,
        |p: Vec3| (p.length() - r).abs(),
        4.0 / 3.0 * std::f64::consts::PI * r * r * r,
    );
    for z in [r, -r] {
        assert!(
            m.vertices()
                .iter()
                .any(|p| (*p - Vec3::new(0.0, 0.0, z)).length() < 1e-9),
            "the pole at z = {z} is not a vertex"
        );
    }
}

#[test]
fn a_torus_takes_the_halves_its_loops_bound() {
    let (big, small) = (20.0, 4.0);
    let m = import(&torus_file(big, small));
    let dist = |p: Vec3| {
        let d = radial(p) - big;
        ((d * d + p.z * p.z).sqrt() - small).abs()
    };
    let pi = std::f64::consts::PI;
    check(&m, dist, 2.0 * pi * pi * big * small * small);
}

#[test]
fn a_block_with_fillets_and_holes_closes() {
    let (l, w, h, rf) = (60.0, 40.0, 12.0, 6.0);
    let holes = [[20.0, 20.0, 5.0], [42.0, 15.0, 3.0]];
    let m = import(&block_file([l, w, h], rf, &holes));
    let centres = [[rf, rf], [l - rf, rf], [l - rf, w - rf], [rf, w - rf]];
    let dist = |p: Vec3| {
        let mut d = p.z.abs().min((p.z - h).abs());
        d = d
            .min(p.x.abs())
            .min((p.x - l).abs())
            .min(p.y.abs())
            .min((p.y - w).abs());
        for c in centres {
            let q = Vec3::new(p.x - c[0], p.y - c[1], 0.0);
            d = d.min((q.length() - rf).abs());
        }
        for [hx, hy, hr] in holes {
            let q = Vec3::new(p.x - hx, p.y - hy, 0.0);
            d = d.min((q.length() - hr).abs());
        }
        d
    };
    let pi = std::f64::consts::PI;
    let base = l * w - (4.0 - pi) * rf * rf - holes.iter().map(|h| pi * h[2] * h[2]).sum::<f64>();
    check(&m, dist, base * h);
}

#[test]
fn a_bspline_patch_is_within_the_tolerance() {
    let (l, w, h, bump) = (30.0, 20.0, 10.0, 6.0);
    for rational in [false, true] {
        let m = import(&bspline_top_file([l, w, h], bump, rational));
        // The patch is z = h + bump (B1 + B2)(s) (B1 + B2)(t); the vertical distance bounds the
        // distance to it.
        let b12 = |s: f64| 3.0 * s * (1.0 - s);
        let dist = |p: Vec3| {
            let top = h + bump * b12(p.x / l) * b12(p.y / w);
            let mut d = (p.z - top).abs();
            d = d.min(p.z.abs()).min(p.x.abs()).min((p.x - l).abs());
            d.min(p.y.abs()).min((p.y - w).abs())
        };
        check(&m, dist, l * w * (h + bump / 4.0));
    }
}

#[test]
fn the_same_file_gives_the_same_mesh() {
    for text in [
        cylinder_file(5.0, 7.0, true),
        cone_file(4.0, 9.0, true),
        sphere_file(3.0),
        torus_file(9.0, 2.0),
        block_file([20.0, 10.0, 5.0], 2.0, &[[10.0, 5.0, 2.0]]),
        bspline_top_file([10.0, 10.0, 4.0], 3.0, true),
    ] {
        assert_eq!(import(&text), import(&text));
    }
}

fn err(text: &str, limits: Limits) -> StepError {
    match read(text.as_bytes(), MM, limits) {
        Ok((m, r)) => panic!(
            "expected an error, got {r} ({} triangles)",
            m.triangle_count()
        ),
        Err(e) => {
            assert!(e.to_string().contains("STL or 3MF"), "{e}");
            e
        }
    }
}

#[test]
fn the_work_limit_stops_an_import() {
    let e = err(
        &sphere_file(50.0),
        Limits {
            max_work: 100_000,
            ..Limits::default()
        },
    );
    assert!(
        matches!(
            e,
            StepError::TooLarge {
                what: "steps of tessellation work",
                ..
            }
        ),
        "{e:?}"
    );
    let (_, report) = read(sphere_file(50.0).as_bytes(), MM, Limits::default()).unwrap();
    assert!(report.work > 100_000 && report.work < Limits::default().max_work);
}

#[test]
fn geometry_that_does_not_fit_is_an_error() {
    let good = cylinder_file(12.5, 30.0, false);
    let edit = |keyword: &str, from: &str, to: &str| -> String {
        let line = good
            .lines()
            .find(|l| l.contains(keyword))
            .unwrap_or_else(|| panic!("no {keyword}"));
        assert!(line.contains(from), "{line}");
        good.replace(line, &line.replace(from, to))
    };
    let cases = [
        // The side's radius differs from its circles': the edges lie off the surface.
        edit("CYLINDRICAL_SURFACE", ",12.5)", ",12.6)"),
        // A circle's radius differs from its vertex: the vertex lies off its curve.
        edit("CIRCLE", ",12.5)", ",12.0)"),
        // A torus whose tube is wider than its ring.
        torus_file(4.0, 5.0),
        // A cone in a file without a plane angle unit.
        cone_file(4.0, 5.0, false).replace(
            "(NAMED_UNIT(*) PLANE_ANGLE_UNIT() SI_UNIT($,.RADIAN.))",
            "(NAMED_UNIT(*) SOLID_ANGLE_UNIT() SI_UNIT($,.STERADIAN.))",
        ),
        // B-splines: a knot vector that does not fit, a zero weight, degree 0.
        bspline_top_file([10.0, 10.0, 4.0], 3.0, false).replace("(4,4),(4,4)", "(4,4),(3,4)"),
        bspline_top_file([10.0, 10.0, 4.0], 3.0, true).replacen(
            "(1.,1.,1.,1.)",
            "(1.,0.,1.,1.)",
            1,
        ),
        bspline_top_file([10.0, 10.0, 4.0], 3.0, false).replace("KNOTS('',3,3,", "KNOTS('',0,3,"),
    ];
    for (i, c) in cases.iter().enumerate() {
        let r = read(c.as_bytes(), MM, Limits::default());
        match &r {
            Err(e) => assert!(e.to_string().contains("STL or 3MF"), "case {i}: {e}"),
            Ok((_, rep)) => panic!("case {i} imported: {rep}"),
        }
    }
}

/// Seeded byte mutations of the generated solids never panic (AGENTS.md rule 3).
#[test]
fn mutated_solids_never_panic() {
    let files = [
        cylinder_file(5.0, 7.0, true),
        cone_file(4.0, 9.0, false),
        torus_file(9.0, 2.0),
        bspline_top_file([10.0, 10.0, 4.0], 3.0, true),
    ];
    let mut state: u64 = 0x2545_F491_4F6C_DD1D;
    let mut rand = move || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    };
    let alphabet = b"#=(),;'.$*0123456789E-+ ";
    for good in files {
        let good = good.into_bytes();
        for _ in 0..60 {
            let mut bytes = good.clone();
            for _ in 0..1 + rand() % 3 {
                let at = (rand() as usize) % bytes.len();
                bytes[at] = alphabet[(rand() as usize) % alphabet.len()];
            }
            let _ = read(&bytes, MM, Limits::default());
        }
    }
}

/// The triangles of face `k` of an import: the run `face_triangles[k]` after the runs before it.
fn face_run(m: &Mesh, runs: &[usize], k: usize) -> Vec<[Vec3; 3]> {
    let first: usize = runs[..k].iter().sum();
    (first..first + runs[k])
        .map(|i| m.triangle(i).unwrap())
        .collect()
}

/// M2h.11: the import says which of the mesh's triangles each B-rep face gave, in the shell's
/// order. A box's six faces are two triangles each, every one on its face's plane and facing
/// its way, in the order the file lists the faces: -Z, +Z, -Y, +Y, -X, +X.
#[test]
fn a_boxs_faces_are_runs_of_its_triangles_in_shell_order() {
    let (m, report) = read(
        box_file([30.0, 20.0, 10.0], false).as_bytes(),
        MM,
        Limits::default(),
    )
    .unwrap();
    assert_eq!(report.faces, 6);
    assert_eq!(report.face_triangles, vec![2; 6]);
    assert_eq!(
        report.face_triangles.iter().sum::<usize>(),
        m.triangle_count()
    );
    let normals = [
        Vec3::new(0.0, 0.0, -1.0),
        Vec3::new(0.0, 0.0, 1.0),
        Vec3::new(0.0, -1.0, 0.0),
        Vec3::new(0.0, 1.0, 0.0),
        Vec3::new(-1.0, 0.0, 0.0),
        Vec3::new(1.0, 0.0, 0.0),
    ];
    let size = Vec3::new(30.0, 20.0, 10.0);
    for (k, n) in normals.iter().enumerate() {
        // The plane's offset: 0 for a face through the origin, else the box's size along it.
        let d = n.dot(size).max(0.0);
        for [a, b, c] in face_run(&m, &report.face_triangles, k) {
            let normal = (b - a).cross(c - a);
            assert!(normal.dot(*n) > 0.0, "face {k}");
            for p in [a, b, c] {
                assert!((p.dot(*n) - d).abs() < 1e-9, "face {k}: {p}");
            }
        }
    }
}

/// The runs cover the mesh on curved solids too, one entry per face and none empty, and the
/// same bytes give the same runs: a cylinder's three faces (seamless) and a torus.
#[test]
fn every_faces_run_is_stated_and_the_same_for_the_same_bytes() {
    for text in [
        cylinder_file(5.0, 7.0, false),
        cylinder_file(5.0, 7.0, true),
        torus_file(10.0, 3.0),
        block_file([40.0, 30.0, 12.0], 3.0, &[[12.0, 15.0, 2.5]]),
    ] {
        let (m, r) = read(text.as_bytes(), MM, Limits::default()).unwrap();
        assert_eq!(r.face_triangles.len(), r.faces);
        assert!(r.face_triangles.iter().all(|&n| n > 0));
        assert_eq!(r.face_triangles.iter().sum::<usize>(), m.triangle_count());
        let (_, again) = read(text.as_bytes(), MM, Limits::default()).unwrap();
        assert_eq!(again.face_triangles, r.face_triangles);
    }
}

/// The face of every triangle of an import (`face_triangles`' runs).
fn face_of_triangles(runs: &[usize]) -> Vec<usize> {
    runs.iter()
        .enumerate()
        .flat_map(|(k, &n)| std::iter::repeat_n(k, n))
        .collect()
}

/// Checks every edge of an import against its mesh (M2j.13): its chain of vertices runs along
/// edges of the mesh, each of them an edge of a triangle of each of the edge's faces, and every
/// mesh edge between triangles of two different faces lies on some B-rep edge. Returns the
/// edges' face pairs.
fn check_edges(m: &Mesh, report: &pathcraft_import::step::StepReport) -> Vec<Vec<usize>> {
    use std::collections::BTreeMap;
    use std::collections::BTreeSet;
    let face_of = face_of_triangles(&report.face_triangles);
    // Undirected mesh edge -> the faces of the triangles using it.
    let mut by_edge: BTreeMap<(u32, u32), BTreeSet<usize>> = BTreeMap::new();
    for (t, tri) in m.triangles().iter().enumerate() {
        for (a, b) in [(tri[0], tri[1]), (tri[1], tri[2]), (tri[2], tri[0])] {
            by_edge
                .entry((a.min(b), a.max(b)))
                .or_default()
                .insert(face_of[t]);
        }
    }
    let mut covered: BTreeSet<(u32, u32)> = BTreeSet::new();
    for (i, e) in report.edges.iter().enumerate() {
        assert!(e.vertices.len() >= 2, "edge {i}: {e:?}");
        assert!(!e.faces.is_empty() && e.faces.len() <= 2, "edge {i}: {e:?}");
        for w in e.vertices.windows(2) {
            let key = (w[0].min(w[1]), w[0].max(w[1]));
            let faces = by_edge
                .get(&key)
                .unwrap_or_else(|| panic!("edge {i}: {key:?} is no edge of the mesh"));
            for f in &e.faces {
                assert!(faces.contains(f), "edge {i}: face {f} does not use {key:?}");
            }
            covered.insert(key);
        }
    }
    for (key, faces) in &by_edge {
        if faces.len() > 1 {
            assert!(
                covered.contains(key),
                "{key:?} between faces {faces:?} is on no edge"
            );
        }
    }
    report.edges.iter().map(|e| e.faces.clone()).collect()
}

/// M2j.13: a box's 12 edges, each between two of its faces, from corner to corner, in the
/// order the faces first use them; the same for the same bytes.
#[test]
fn a_boxs_edges_join_its_faces_corner_to_corner() {
    let text = box_file([30.0, 20.0, 10.0], false);
    let (m, report) = read(text.as_bytes(), MM, Limits::default()).unwrap();
    assert_eq!(report.edges.len(), 12);
    let pairs = check_edges(&m, &report);
    assert!(pairs.iter().all(|f| f.len() == 2), "{pairs:?}");
    // Every pair of adjacent faces once: the box has 12 such pairs.
    let mut sorted = pairs.clone();
    sorted.sort();
    sorted.dedup();
    assert_eq!(sorted.len(), 12);
    // The first face (-Z, face 0) uses the first four edges.
    assert!(pairs[..4].iter().all(|f| f[0] == 0), "{pairs:?}");
    for e in &report.edges {
        for v in [e.vertices[0], *e.vertices.last().unwrap()] {
            let p = m.vertices()[v as usize];
            for (c, s) in [(p.x, 30.0), (p.y, 20.0), (p.z, 10.0)] {
                assert!(c == 0.0 || c == s, "{p}");
            }
        }
    }
    let (_, again) = read(text.as_bytes(), MM, Limits::default()).unwrap();
    assert_eq!(again.edges, report.edges);
}

/// A cylinder's circles are closed edges between its side and its caps; with a seam, the seam
/// line is an edge that the side meets itself along (one face).
#[test]
fn a_cylinders_edges_are_its_circles_and_its_seam() {
    for seam in [false, true] {
        let (m, report) = read(
            cylinder_file(12.5, 30.0, seam).as_bytes(),
            MM,
            Limits::default(),
        )
        .unwrap();
        check_edges(&m, &report);
        let closed: Vec<_> = report
            .edges
            .iter()
            .filter(|e| e.vertices.first() == e.vertices.last())
            .collect();
        assert_eq!(closed.len(), 2, "seam {seam}: {:?}", report.edges);
        for c in &closed {
            assert_eq!(c.faces.len(), 2, "seam {seam}");
            assert!(
                c.vertices.len() > 8,
                "a circle in chords: {}",
                c.vertices.len()
            );
        }
        let open = report.edges.len() - closed.len();
        if seam {
            assert!(open >= 1, "{:?}", report.edges);
        }
    }
}

/// A block with rounded corners and holes: every edge lies on the mesh between its faces, and
/// every meeting of two faces in the mesh lies on an edge.
#[test]
fn a_blocks_edges_cover_every_meeting_of_its_faces() {
    let text = block_file(
        [60.0, 40.0, 12.0],
        6.0,
        &[[20.0, 20.0, 5.0], [42.0, 15.0, 3.0]],
    );
    let (m, report) = read(text.as_bytes(), MM, Limits::default()).unwrap();
    let pairs = check_edges(&m, &report);
    assert!(!pairs.is_empty());
}
