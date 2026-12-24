//! The drop along any tool axis (M7.9): against the +Z drop of the mesh turned so that the axis
//! is +Z, against the dense-sampling reference of the turned mesh, the index against the linear
//! scan, radial drops onto a cylinder against their closed-form bounds, and hostile axes.

use super::*;
use pathcraft_geom::Rot3;

/// Axes off +Z: the coordinate axes, a skew diagonal, a 30° tilt, a radial direction of a part
/// turning about X, and +Z tilted by a rounding.
fn axes() -> Vec<(&'static str, UnitVec3)> {
    let s = 0.5_f64;
    let c = 0.75_f64.sqrt();
    vec![
        ("+X", UnitVec3::X),
        ("-Y", -UnitVec3::Y),
        ("-Z", -UnitVec3::Z),
        ("diagonal", UnitVec3::new(v(1.0, -1.0, 1.0)).unwrap()),
        ("30° tilt", UnitVec3::new(v(0.0, s, c)).unwrap()),
        ("radial", UnitVec3::new(v(0.0, 0.6, -0.8)).unwrap()),
        ("1e-12 off +Z", UnitVec3::new(v(1e-12, 0.0, 1.0)).unwrap()),
    ]
}

/// A rotation taking `u` to +Z, built independently of the drop-cutter's frame: about u × Z by
/// the angle between them (about X by π for −Z).
fn to_z(u: UnitVec3) -> Rot3 {
    let w = u.get().cross(v(0.0, 0.0, 1.0));
    match UnitVec3::new(w) {
        Some(k) => Rot3::about(k, m::acos(u.get().z.clamp(-1.0, 1.0))),
        None if u.get().z > 0.0 => Rot3::about(UnitVec3::Z, 0.0),
        None => Rot3::about(UnitVec3::X, std::f64::consts::PI),
    }
}

fn turned(mesh: &Mesh, r: &Rot3) -> Mesh {
    let vs = mesh.vertices().iter().map(|&p| r.apply(p)).collect();
    Mesh::new(vs, mesh.triangles().to_vec()).unwrap()
}

/// `n` lines across `mesh` for axis `u`: points of its box grown by 2 mm, so that some lines
/// miss it.
fn lines(mesh: &Mesh, n: usize, seed: u64) -> Vec<Vec3> {
    let bb = mesh.bbox();
    let mut rng = Rng(seed);
    (0..n)
        .map(|_| {
            v(
                rng.range(bb.min.x - 2.0, bb.max.x + 2.0),
                rng.range(bb.min.y - 2.0, bb.max.y + 2.0),
                rng.range(bb.min.z - 2.0, bb.max.z + 2.0),
            )
        })
        .collect()
}

/// The contact in the world frame is a point of its triangle within the cutter's reach of the
/// drop line, and the tip lies on the line and holds the cutter on that point: its height along
/// u is the point's less the profile at its distance from the line, up to the edge solve's
/// tolerance.
fn check_world(mesh: &Mesh, c: &Cutter, u: UnitVec3, at: Vec3, k: &Contact, what: &str) {
    let u = u.get();
    let scale = 1e-9 * (1.0 + at.x.abs() + at.y.abs() + at.z.abs() + k.tip.dot(u).abs());
    // On the line through `at`.
    assert!(
        (k.tip - at).cross(u).length() <= scale,
        "{what}: tip off the line"
    );
    let t = mesh.triangle(k.triangle).unwrap();
    let p = k.point;
    match k.kind {
        ContactKind::Vertex(i) => assert_eq!(p, t[usize::from(i)], "{what}"),
        ContactKind::Edge(i) => {
            let (a, b) = (t[usize::from(i)], t[(usize::from(i) + 1) % 3]);
            let e = b - a;
            let s = (p - a).dot(e) / e.dot(e);
            assert!((-1e-12..=1.0 + 1e-12).contains(&s), "{what}: {s}");
            assert!(((a + e * s) - p).length() <= scale, "{what}");
        }
        ContactKind::Facet => {
            let n = (t[1] - t[0]).cross(t[2] - t[0]);
            let n = n * (1.0 / n.length());
            assert!((p - t[0]).dot(n).abs() <= scale, "{what}");
        }
    }
    let off = p - k.tip;
    let rho = (off - u * off.dot(u)).length();
    let big_r = c.diameter() / 2.0;
    assert!(rho <= big_r + 1e-9, "{what}: rho {rho}");
    let gap = k.tip.dot(u) - (p.dot(u) - prof(c, rho));
    assert!(
        (-1e-6..=EDGE_SOLVE_TOL + 1e-6).contains(&gap),
        "{what}: the tip is {gap} off its contact"
    );
}

/// Every axis on every mesh with every cutter: the drop along u equals the +Z drop of the mesh
/// turned to put u on +Z, up to rounding and the edge solve's tolerance (both lie within it
/// above the exact contact), and its contact holds in the world frame.
#[test]
fn any_axis_matches_the_turned_mesh_dropped_along_z() {
    let mut worst = 0.0_f64;
    for (mi, (name, mesh)) in meshes().iter().enumerate() {
        let bvh = index(mesh);
        for (ai, (axis_name, u)) in axes().into_iter().enumerate() {
            let r = to_z(u);
            let flat = turned(mesh, &r);
            let flat_bvh = index(&flat);
            let pts = lines(mesh, 100, 0x5eed_0000 ^ ((mi as u64) << 8) ^ ai as u64);
            for c in ALL {
                let along = DropCutter::new(&bvh, &c, u).unwrap();
                let down = DropCutter::new(&flat_bvh, &c, UnitVec3::Z).unwrap();
                for &p in &pts {
                    let what = format!("{name}, {axis_name}, {c:?} through {p}");
                    let got = along.drop_at(p).unwrap();
                    let want = down.drop_at(r.apply(p)).unwrap();
                    match (got, want) {
                        (None, None) => {}
                        (Some(g), Some(w)) => {
                            let d = (g.tip.dot(u.get()) - w.tip.z).abs();
                            let scale = 1e-9 * (1.0 + w.tip.z.abs());
                            assert!(d <= EDGE_SOLVE_TOL + scale, "{what}: {d}");
                            worst = worst.max(d);
                            check_world(mesh, &c, u, p, &g, &what);
                        }
                        (g, w) => panic!("{what}: {g:?} vs {w:?}"),
                    }
                }
            }
        }
    }
    eprintln!("largest difference to the turned +Z drop: {worst:e} mm");
}

/// The flat, ball and bull-nose cutters along each axis against the dense-sampling reference
/// of the turned mesh (the M3 bound: never below a sample, within 0.005 mm of the reference).
#[test]
fn any_axis_matches_the_dense_sampling_reference() {
    let mut worst = 0.0_f64;
    for (mi, (name, mesh)) in meshes().iter().enumerate() {
        let bvh = index(mesh);
        for (ai, (axis_name, u)) in axes().into_iter().enumerate() {
            let r = to_z(u);
            let flat = turned(mesh, &r);
            let pts = lines(mesh, 40, 0xface_0000 ^ ((mi as u64) << 8) ^ ai as u64);
            for c in CUTTERS {
                let dc = DropCutter::new(&bvh, &c, u).unwrap();
                for &p in &pts {
                    let what = format!("{name}, {axis_name}, {c:?} through {p}");
                    let got = dc.drop_at(p).unwrap();
                    let q = r.apply(p);
                    let want = reference(&flat, &c, q.x, q.y, got.map(|k| k.tip.dot(u.get())));
                    match (got, want) {
                        (None, None) => {}
                        (Some(k), Some(w)) => {
                            let h = k.tip.dot(u.get());
                            assert!(h >= w - 1e-9, "{what}: {h} below {w}");
                            assert!(h - w <= 0.005, "{what}: {h} vs {w}");
                            worst = worst.max(h - w);
                        }
                        (k, w) => panic!("{what}: {k:?} vs {w:?}"),
                    }
                }
            }
        }
    }
    eprintln!("largest CL - reference along any axis: {worst:e} mm");
}

/// The index answers as the linear scan, exactly. The walk depends on the cutter only through
/// its radius, so the smallest and the largest do; −Z, a diagonal and a radial axis take every
/// sign branch of the box's extreme corners.
#[test]
fn the_index_and_the_linear_scan_agree_exactly_along_any_axis() {
    let picked = ["-Z", "diagonal", "radial"];
    for (mi, (name, mesh)) in meshes().iter().enumerate() {
        let bvh = index(mesh);
        for (ai, (axis_name, u)) in axes().into_iter().enumerate() {
            if !picked.contains(&axis_name) {
                continue;
            }
            let mut pts = lines(mesh, 60, 0xabcd_0000 ^ ((mi as u64) << 8) ^ ai as u64);
            // Vertices, where many triangles tie.
            pts.extend(mesh.vertices().iter().step_by(17));
            for c in [ENGRAVER, BULL] {
                let dc = DropCutter::new(&bvh, &c, u).unwrap();
                for &p in &pts {
                    assert_eq!(
                        dc.drop_at(p).unwrap(),
                        dc.drop_at_linear(p).unwrap(),
                        "{name} {axis_name} {c:?} {p}"
                    );
                }
            }
        }
    }
}

/// The index prunes along any axis: over the hemisphere, a drop visits a small share of the
/// triangles (the scan visits them all), and a line that misses the mesh visits none.
#[test]
fn the_index_prunes_along_any_axis() {
    let mesh = hemisphere();
    let bvh = index(&mesh);
    let all = mesh.triangle_count();
    for (axis_name, u) in axes() {
        let dc = DropCutter::new(&bvh, &BALL, u).unwrap();
        let mut most = 0usize;
        for p in lines(&mesh, 50, 0x0b0b) {
            let (k, visited) = dc.drop_at_counted(p).unwrap();
            assert_eq!(k, dc.drop_at(p).unwrap());
            most = most.max(visited);
        }
        assert!(
            most * 4 < all,
            "{axis_name}: {most} of {all} triangles visited"
        );
        let far = v(1e6, 1e6, 1e6) + v(1.0, -2.0, 0.5).cross(u.get()) * 1e6;
        let (k, visited) = dc.drop_at_counted(far).unwrap();
        assert!(k.is_none() && visited == 0, "{axis_name}: {visited}");
    }
}

/// A faceted cylinder of radius 10 about X (64 sides, its vertices on the circle), dropped onto
/// along radial lines, as rotary finishing does. The prism lies between the cylinders of its
/// apothem and of its radius, so the tip does: a ball's centre stays its radius off the surface,
/// and a flat or bull-nose bottom rests on the top line of the surface under the drop line.
#[test]
fn radial_drops_onto_a_cylinder_land_on_its_surface() {
    let (n, radius, len) = (64u32, 10.0, 40.0);
    let mut vs = Vec::new();
    let mut ts = Vec::new();
    for i in 0..n {
        let a = 2.0 * std::f64::consts::PI * f64::from(i) / f64::from(n);
        let (s, c) = (m::sin(a), m::cos(a));
        vs.push(v(-len / 2.0, radius * c, radius * s));
        vs.push(v(len / 2.0, radius * c, radius * s));
        let (j, k) = (2 * i, 2 * ((i + 1) % n));
        ts.push([j, k, k + 1]);
        ts.push([j, k + 1, j + 1]);
    }
    let mesh = Mesh::new(vs, ts).unwrap();
    let bvh = index(&mesh);
    let apothem = radius * m::cos(std::f64::consts::PI / f64::from(n));
    let mut rng = Rng(0x00c1_1de4);
    for c in [BALL, FLAT, BULL] {
        for _ in 0..500 {
            let a = rng.range(0.0, 2.0 * std::f64::consts::PI);
            let x = rng.range(-len / 2.0 + 4.0, len / 2.0 - 4.0);
            let u = UnitVec3::new(v(0.0, m::cos(a), m::sin(a))).unwrap();
            let dc = DropCutter::new(&bvh, &c, u).unwrap();
            // Any point of the radial line: its component along u is not used.
            let at = v(x, 0.0, 0.0) + u.get() * rng.range(-50.0, 50.0);
            let k = dc.drop_at(at).unwrap().unwrap();
            let h = k.tip.dot(u.get());
            let (lo, hi) = (apothem, radius);
            assert!(
                h >= lo - 1e-9 && h <= hi + EDGE_SOLVE_TOL + 1e-9,
                "{c:?} at {a} rad: {h} outside [{lo}, {hi}]"
            );
            check_world(&mesh, &c, u, at, &k, &format!("{c:?} at {a} rad"));
        }
    }
}

/// A query point that is NaN, infinite or beyond the cap in any coordinate is `BadPoint` with
/// its index (off +Z the component along the axis is checked too); the thread mill is refused
/// on every axis.
#[test]
fn hostile_queries_along_any_axis_are_errors() {
    let mesh = hemisphere();
    let bvh = index(&mesh);
    for (_, u) in axes() {
        let dc = DropCutter::new(&bvh, &BALL, u).unwrap();
        for bad in [
            v(f64::NAN, 0.0, 0.0),
            v(0.0, f64::INFINITY, 0.0),
            v(0.0, 0.0, f64::NEG_INFINITY),
            v(0.0, 0.0, 2.0 * MAX_COORD),
        ] {
            let e = dc.drop_at(bad).unwrap_err();
            assert_eq!(e, DropError::BadPoint { index: 0 });
            assert_eq!(e.code(), "invalid_value");
            let e = dc.drop_many(&[v(0.0, 0.0, 0.0), bad]).unwrap_err();
            assert_eq!(e, DropError::BadPoint { index: 1 });
        }
        // At the cap the coordinates in the frame stay finite.
        let edge = v(MAX_COORD, -MAX_COORD, MAX_COORD);
        assert!(dc.drop_at(edge).is_ok());
        assert!(dc.drop_at(v(MAX_COORD, MAX_COORD, MAX_COORD)).is_ok());
        let mill = Cutter::ThreadMill {
            d: 4.8,
            form_angle: 60.0,
            crest_flat: Some(0.125),
            crest_r: None,
            teeth: 1,
            pitch: None,
            neck_d: 3.4,
            neck_len: 12.0,
        };
        let e = DropCutter::new(&bvh, &mill, u).unwrap_err();
        assert_eq!(e.code(), "unsupported");
    }
}

/// A NaN, infinite, zero or subnormal axis cannot become a `UnitVec3` (the drop-cutter's axis
/// type), and a vector of another length is normalised by it before the drop-cutter sees it.
/// The frame the drop-cutter builds is orthonormal and right-handed for every axis.
#[test]
fn bad_axes_never_reach_the_drop_cutter() {
    for bad in [
        v(f64::NAN, 0.0, 1.0),
        v(0.0, f64::INFINITY, 0.0),
        v(0.0, 0.0, 0.0),
        v(1e-320, 0.0, 0.0),
    ] {
        assert!(UnitVec3::new(bad).is_none(), "{bad}");
    }
    for (name, u) in axes() {
        let f = crate::dropcutter::axis::Frame::new(u);
        let (x, y, z) = (
            f.local(v(1.0, 0.0, 0.0)),
            f.local(v(0.0, 1.0, 0.0)),
            f.local(v(0.0, 0.0, 1.0)),
        );
        // The frame's axes in world coordinates are the columns of the local map's matrix.
        let e1 = v(x.x, y.x, z.x);
        let e2 = v(x.y, y.y, z.y);
        let e3 = v(x.z, y.z, z.z);
        for (a, b, want) in [
            (e1, e1, 1.0),
            (e2, e2, 1.0),
            (e3, e3, 1.0),
            (e1, e2, 0.0),
            (e1, e3, 0.0),
            (e2, e3, 0.0),
        ] {
            assert!((a.dot(b) - want).abs() <= 1e-15, "{name}");
        }
        assert!(
            (e1.cross(e2) - e3).length() <= 1e-15,
            "{name}: not right-handed"
        );
        assert!((e3 - u.get()).length() <= 1e-15, "{name}");
        assert!((f.world(f.local(v(3.0, -4.0, 5.0))) - v(3.0, -4.0, 5.0)).length() <= 1e-14);
    }
}
