use super::*;
use crate::thread::MillData;

/// A closed box with outward-facing triangles.
fn solid_box(min: Vec3, max: Vec3) -> crate::solid::Bvh {
    let c = |i: usize| {
        Vec3::new(
            if i & 1 == 0 { min.x } else { max.x },
            if i & 2 == 0 { min.y } else { max.y },
            if i & 4 == 0 { min.z } else { max.z },
        )
    };
    let verts: Vec<Vec3> = (0..8).map(c).collect();
    let tris = vec![
        [0, 2, 1],
        [1, 2, 3],
        [4, 5, 6],
        [5, 7, 6],
        [0, 1, 4],
        [1, 5, 4],
        [2, 6, 3],
        [3, 6, 7],
        [0, 4, 2],
        [2, 4, 6],
        [1, 3, 5],
        [3, 7, 5],
    ];
    match pathcraft_mesh::Mesh::new(verts, tris) {
        Ok(m) => crate::solid::Bvh::new(&m),
        Err(e) => panic!("{e}"),
    }
}

/// The value of an option a test expects to hold one (the crate denies `unwrap`).
fn some<T>(o: Option<T>) -> T {
    match o {
        Some(v) => v,
        None => panic!("expected a value"),
    }
}

fn mill(
    crest_flat: Option<f64>,
    crest_r: Option<f64>,
    teeth: u32,
    pitch: Option<f64>,
) -> MillShape {
    MillData {
        d: 3.2,
        form_angle: 60.0,
        crest_flat,
        crest_r,
        teeth,
        pitch,
        neck_d: 2.0,
        neck_len: 5.0,
        shank_d: 4.0,
    }
    .shape()
    .unwrap_or_else(|e| panic!("{e}"))
}

/// The section's radius is the largest piece radius at every height.
#[test]
fn the_section_radius_is_the_pieces_largest() {
    for shape in [
        mill(Some(0.125), None, 1, None),
        mill(Some(0.0), None, 1, None),
        mill(None, Some(0.1), 1, None),
        mill(Some(0.125), None, 3, Some(1.0)),
        mill(Some(0.125), None, 3, Some(0.6)),
        mill(None, Some(0.1), 4, Some(0.7)),
    ] {
        let s = Section::new(&shape);
        // Below the neck's top, where the shank begins (not one of the pieces).
        for i in 0..4000 {
            let h = shape.neck_top * f64::from(i) / 4000.0;
            let want = some(shape.section_radius(h));
            let got = some(s.radius_at(h));
            // The pieces' radius is a 60-step bisection; the section's is exact.
            assert!((got - want).abs() < 1e-9, "h {h}: {got} against {want}");
        }
        assert!(s.radius_at(-1e-9).is_none());
        assert_eq!(s.radius_at(shape.neck_top + 1.0), Some(2.0));
    }
}

/// The signed depth is the distance to the section's boundary: checked against a dense
/// sample of the boundary (the radius at fine heights, the bottom and the steps).
#[test]
fn the_depth_is_the_distance_to_the_boundary() {
    for shape in [
        mill(Some(0.125), None, 1, None),
        mill(None, Some(0.1), 2, Some(0.7)),
    ] {
        let s = Section::new(&shape);
        let top = shape.neck_top + 1.0;
        let n = 20_000;
        let mut pts: Vec<(f64, f64)> = (0..=n)
            .map(|i| {
                let h = top * f64::from(i) / f64::from(n);
                (some(s.radius_at(h)), h)
            })
            .collect();
        for i in 0..=200 {
            let r = 2.0 * f64::from(i) / 200.0;
            pts.push((r.min(1.0), 0.0));
            pts.push((1.0 + (2.0 - 1.0) * f64::from(i) / 200.0, shape.neck_top));
        }
        let mut worst: f64 = 0.0;
        for i in 0..60 {
            for j in 0..60 {
                let (rho, h) = (2.4 * f64::from(i) / 59.0, -0.3 + 3.0 * f64::from(j) / 59.0);
                let brute = pts
                    .iter()
                    .map(|q| hypot(q.0 - rho, q.1 - h))
                    .fold(f64::INFINITY, f64::min);
                let d = s.depth(rho, h);
                let inside = s.radius_at(h).is_some_and(|r| rho <= r);
                assert_eq!(d >= 0.0, inside, "({rho}, {h}): {d}");
                // The sample's spacing bounds how far the brute distance can sit above.
                assert!(
                    d.abs() <= brute + 1e-12,
                    "({rho}, {h}): {d} against {brute}"
                );
                worst = worst.max(brute - d.abs());
            }
        }
        assert!(worst < 2e-3, "{worst}");
    }
}

/// Where a tooth's top meets the neck, a point lies deeper in the tool than in any piece
/// (oracle.md §2c item 4): the section measures the whole tool.
#[test]
fn the_section_measures_past_the_pieces_at_an_inside_corner() {
    let shape = mill(Some(0.125), None, 1, None);
    let s = Section::new(&shape);
    // The tooth's upper flank meets the neck at (rₙ, teeth_top).
    let (rn, top) = (1.0, shape.teeth_top);
    let d = 0.02;
    let (rho, h) = (rn - 0.5 * d, top - 0.2 * d);
    let pieces = shape
        .teeth
        .iter()
        .chain(std::iter::once(&shape.neck))
        .map(|p| crate::thread::piece_depth(p, rho, h))
        .fold(0.0, f64::max);
    let whole = s.depth(rho, h);
    assert!(whole > pieces + 1e-4, "{whole} against {pieces}");
}

fn spec() -> ThreadSpec {
    ThreadSpec {
        crest_d: crate::thread::basic_crest_d(6.0, 1.0, crate::thread::ThreadKind::Internal),
        root_d: crate::thread::basic_root_d(6.0, 1.0, crate::thread::ThreadKind::Internal),
        axis_point: [0.0, 0.0, 0.0],
        axis_dir: [0.0, 0.0, 1.0],
        major_d: 6.0,
        pitch: 1.0,
        hand: crate::thread::Hand::Right,
        kind: crate::thread::ThreadKind::Internal,
        z_lo: -3.0,
        z_hi: 0.0,
        phase_z: 0.0,
    }
}

/// On the thread's own screw the search is two-dimensional, and it decides as the plain
/// search of the same move does: the correct helix (its flanks 0.0072 mm into the wall, the
/// lead angle) under the limit, a helix 0.02 mm wider or 0.05 mm higher past it.
#[test]
fn the_screw_search_decides_as_the_plain_one() {
    let shape = mill(Some(0.125), None, 1, None);
    let section = Section::new(&shape);
    let t = spec();
    let c0 = 0.0625 + 0.6 * m::tan(std::f64::consts::PI / 6.0);
    let tol = 0.01;
    for (widen, lift, gouge) in [(0.0, 0.0, false), (0.02, 0.0, true), (0.0, 0.05, true)] {
        let h = Helix {
            cx: 0.0,
            cy: 0.0,
            e: 1.4 + widen,
            alpha0: 0.0,
            sweep: 0.05,
            z0: -1.5 - c0 + lift,
            k: 1.0 / TAU,
        };
        let tip = Tip {
            path: MillPath::Helix(h, 0.0),
        };
        let screw = WallScrew {
            t: &t,
            h,
            section: &section,
            dk: 0.0,
            c: screw_rise(&t),
            off: 0.0,
            shift: 0.0,
        };
        let plain = WallMove {
            t: &t,
            tip,
            section: &section,
            reach: 2.0,
            shift: 0.0,
        };
        let mut a = None;
        let mut b = None;
        let (mut ba, mut bb) = (MOVE_EVALS, MOVE_EVALS);
        assert!(search(&screw, 0.0, tol, &mut a, &mut ba));
        assert!(search(&plain, 0.0, tol, &mut b, &mut bb));
        let (da, db) = (a.map_or(0.0, |x| x.0), b.map_or(0.0, |x| x.0));
        assert_eq!(da > tol, gouge, "{widen} {lift}: screw {da}");
        assert_eq!(db > tol, gouge, "{widen} {lift}: plain {db}");
        eprintln!(
            "{widen} {lift}: screw {da} in {} evaluations, plain {db} in {}",
            MOVE_EVALS - ba,
            MOVE_EVALS - bb
        );
    }
}

/// A sharp tooth pushed straight into a flat face: the deepest face point in the tool is the
/// distance from the apex's point of entry to the flanks, `d·sin 30°` for a push `d`.
#[test]
fn a_sharp_tooth_pushed_into_a_face_measures_its_flanks() {
    let shape = mill(Some(0.0), None, 1, None);
    let section = Section::new(&shape);
    let c0 = 0.6 * m::tan(std::f64::consts::PI / 6.0);
    // A wall x = 5 facing −X (a triangle below the shank's reach), the tooth's crest pushed
    // 0.04 past it.
    // Facing −X, toward the tool, on a block of material behind it.
    let tri = [
        Vec3::new(5.0, -4.0, -2.0),
        Vec3::new(5.0, 0.0, 2.0),
        Vec3::new(5.0, 4.0, -2.0),
    ];
    let bvh = solid_box(Vec3::new(5.0, -4.0, -2.0), Vec3::new(10.0, 4.0, 2.0));
    let tip = Tip {
        path: MillPath::Line([2.0, 0.0, -c0], [5.0 - 1.6 + 0.04, 0.0, -c0]),
    };
    let pr = TriMove {
        tri,
        tip,
        section: &section,
        threads: &[],
        bvh: &bvh,
        reach: 2.0,
        skin: None,
        end: None,
    };
    // Past a limit of 0.019 it is a gouge at the push's apex; under 0.021 it is none.
    let mut best = None;
    let mut budget = MOVE_EVALS;
    assert!(search(&pr, 0.0, 0.019, &mut best, &mut budget));
    let (d, p, _) = some(best);
    assert!(d > 0.019 && d <= 0.02 + 1e-9, "{d}");
    // On the face, near the apex's line (the crest circle passes 0.019 within 0.1 mm of it).
    assert!(
        (p[0] - 5.0).abs() < 1e-12 && p[1].abs() < 0.1 && p[2].abs() < 0.01,
        "{p:?}"
    );
    let mut best = None;
    let mut budget = MOVE_EVALS;
    assert!(search(&pr, 0.0, 0.021, &mut best, &mut budget));
    assert!(best.is_none_or(|b| b.0 <= 0.021), "{best:?}");
}

/// Mesh points a thread decides are not the part's surface: an internal thread's bore at the
/// minor diameter is left to the wall.
#[test]
fn the_mesh_inside_a_threads_ring_is_not_kept() {
    let shape = mill(Some(0.125), None, 1, None);
    let section = Section::new(&shape);
    let t = [spec()];
    let r1 = 0.5 * t[0].minor_d();
    // A strip of the bore at +X, from z = −3 to 0.
    // Facing −X, toward the axis, on material behind it.
    let tri = [
        Vec3::new(r1, -0.2, -3.0),
        Vec3::new(r1, 0.0, 0.0),
        Vec3::new(r1, 0.2, -3.0),
    ];
    let bvh = solid_box(Vec3::new(r1, -0.2, -3.0), Vec3::new(r1 + 5.0, 0.2, 0.0));
    // The crest deep in the groove at +X, past the bore.
    let c0 = 0.0625 + 0.6 * m::tan(std::f64::consts::PI / 6.0);
    let tip = Tip {
        path: MillPath::Line([1.4, 0.0, -1.5 - c0], [1.4, 0.0, -1.4 - c0]),
    };
    let pr = TriMove {
        tri,
        tip,
        section: &section,
        threads: &t,
        bvh: &bvh,
        reach: 2.0,
        skin: None,
        end: None,
    };
    let mut best = None;
    let mut budget = MOVE_EVALS;
    assert!(search(&pr, 0.0, 0.0, &mut best, &mut budget));
    assert!(best.is_none(), "{best:?}");
    assert!(MOVE_EVALS - budget < 10, "{}", MOVE_EVALS - budget);
    // Without the thread the same strip is the part's surface, deep in the tooth.
    let pr = TriMove { threads: &[], ..pr };
    let mut best = None;
    let mut budget = MOVE_EVALS;
    assert!(search(&pr, 0.0, 0.1, &mut best, &mut budget));
    assert!(some(best).0 > 0.1, "{best:?}");
}

#[test]
fn the_hull_distance_ignores_triangles_without_area() {
    let p = (2.0, 0.0);
    assert_eq!(hull_distance(&[p, p, p, p]), 2.0);
    let q = [(1.0, -1.0), (1.0, 1.0), (-1.0, -1.0), (-1.0, 1.0)];
    assert_eq!(hull_distance(&q), 0.0);
    let line = [(3.0, -1.0), (3.0, 1.0), (3.0, 0.0), (3.0, 0.5)];
    assert_eq!(hull_distance(&line), 3.0);
}

/// A helix whose centre the post rounded off the thread's axis (3 decimals: up to about
/// 0.003 mm) is fitted to the screw, the depth grown by how far the tool strays from the fit,
/// which bounds the real depth everywhere; one further off than `tol/4` is not fitted (the
/// plain search takes it).
#[test]
fn a_helix_rounded_off_the_axis_is_fitted_to_the_screw() {
    let t = spec();
    let tol = 0.01;
    let h = |cx: f64, cy: f64| Helix {
        cx,
        cy,
        e: 1.4,
        alpha0: -0.1,
        sweep: 1.54,
        z0: -2.0,
        k: 1.0 / TAU,
    };
    assert!(screw_fit(&h(0.011, 0.0), &t, tol).is_none());
    // 0.005 off: the radius strays by about 0.0035, past tol/4.
    assert!(screw_fit(&h(0.0035, -0.0035), &t, tol).is_none());
    let shape = mill(Some(0.125), None, 1, None);
    let section = Section::new(&shape);
    for (cx, cy) in [
        (0.0, 0.0),
        (0.001, 0.0),
        (0.002, -0.002),
        (-0.0015, 0.002),
        (-0.002, -0.002),
    ] {
        let real = h(cx, cy);
        let (fit, stray) = some(screw_fit(&real, &t, tol));
        let off = hypot(cx, cy);
        assert!(stray <= 0.25 * tol, "{cx} {cy}: {stray}");
        // The stray is well under the centre's offset (the radius varies by a fraction of it).
        assert!(
            stray <= 0.8 * off + 1e-6,
            "{cx} {cy}: {stray} against {off}"
        );
        let tip = Tip {
            path: MillPath::Helix(real, 0.0),
        };
        let screw = WallScrew {
            t: &t,
            h: fit,
            section: &section,
            dk: fit.k * fit.sweep.abs() / fit.sweep - screw_rise(&t),
            c: screw_rise(&t),
            off: stray,
            shift: 0.0,
        };
        // Every real tool position lies within the stray of the fitted helix's position at the
        // same polar angle.
        let fit_tip = Tip {
            path: MillPath::Helix(fit, 0.0),
        };
        for i in 0..=200 {
            let u = f64::from(i) / 200.0;
            let q = tip.at(u);
            let ang = m::atan2(q[1], q[0]);
            let mut v = (ang - fit.alpha0) / fit.sweep;
            // The real polar angle unwrapped onto the fit's sweep.
            while v < -0.5 {
                v += TAU / fit.sweep.abs();
            }
            while v > 1.5 {
                v -= TAU / fit.sweep.abs();
            }
            let v = v.clamp(0.0, 1.0);
            let f = fit_tip.at(v);
            let d = hypot(hypot(q[0] - f[0], q[1] - f[1]), q[2] - f[2]);
            assert!(d <= stray + 1e-9, "{cx} {cy} u {u}: {d} > {stray}");
        }
        let _ = screw;
    }
}

/// Skin triangles (review of #512, S3/S4): a bore facet inside an internal thread's minor
/// radius facing the axis is one, within the thread's Z range; a floor, a facet facing away
/// from the axis, one outside the Z range and one far inside the bore are not. Outside an
/// external thread's major radius a facet facing away from the axis is one. Left- and
/// right-hand threads alike.
#[test]
fn skin_triangles_face_the_thread_across_its_skin() {
    let r = 0.5 * spec().minor_d() - 0.0087;
    // A vertical facet at x = r, its outward normal −X (toward the axis).
    let facing = |x: f64, z0: f64, z1: f64| {
        [
            Vec3::new(x, -0.1, z0),
            Vec3::new(x, 0.0, z1),
            Vec3::new(x, 0.1, z0),
        ]
    };
    for hand in [crate::thread::Hand::Right, crate::thread::Hand::Left] {
        let t = [ThreadSpec { hand, ..spec() }];
        let sk = Skin::of(&facing(r, -2.0, -1.0), &t, 0.01);
        let sk = some(sk);
        assert!(sk.holds([r, 0.0, -1.5]));
        assert!(!sk.holds([r, 0.0, 0.5]), "above the Z range");
        assert!(!sk.holds([r - 0.02, 0.0, -1.5]), "inside the skin");
        // The same facet facing away from the axis (its vertices reversed).
        let f = facing(r, -2.0, -1.0);
        assert!(Skin::of(&[f[0], f[2], f[1]], &t, 0.01).is_none());
        // Above the thread, deep inside the bore, a floor.
        assert!(Skin::of(&facing(r, 1.0, 2.0), &t, 0.01).is_none());
        assert!(Skin::of(&facing(r - 0.5, -2.0, -1.0), &t, 0.01).is_none());
        let floor = [
            Vec3::new(r, -0.1, -2.0),
            Vec3::new(r, 0.1, -2.0),
            Vec3::new(r - 0.1, 0.0, -2.0),
        ];
        assert!(Skin::of(&floor, &t, 0.01).is_none());
    }
    // An external thread: a facet 0.005 outside its major radius, facing away from the axis.
    let ext = [ThreadSpec {
        crest_d: crate::thread::basic_crest_d(
            spec().major_d,
            spec().pitch,
            crate::thread::ThreadKind::External,
        ),
        root_d: crate::thread::basic_root_d(
            spec().major_d,
            spec().pitch,
            crate::thread::ThreadKind::External,
        ),
        kind: crate::thread::ThreadKind::External,
        ..spec()
    }];
    let x = 0.5 * ext[0].major_d + 0.005;
    let f = facing(x, -2.0, -1.0);
    let sk = some(Skin::of(&[f[0], f[2], f[1]], &ext, 0.01));
    assert!(sk.holds([x, 0.0, -1.5]));
    assert!(Skin::of(&f, &ext, 0.01).is_none());
}

/// A box's convex edge is judged by its depth, not a witness (review of #512, B2): a flat-
/// crested tooth sweeping along a 90° edge 0.016 deep along the bisector (0.0113 deep in the
/// part by the rays' measure) puts the edge's points 0.016 deep in the tool, past the limit,
/// with or without a thread nearby.
#[test]
fn a_box_edge_cut_past_the_limit_is_a_gouge() {
    let shape = mill(Some(0.125), None, 1, None);
    let section = Section::new(&shape);
    let bvh = solid_box(Vec3::new(5.0, 5.0, -4.0), Vec3::new(8.0, 8.0, 0.0));
    let c0 = 0.0625 + 0.6 * m::tan(std::f64::consts::PI / 6.0);
    // The tooth's crest circle (radius 1.6) reaches 0.016 past the edge x = y = 5 along the
    // bisector, its centre plane at z = −2; it sweeps 0.4 mm along the edge.
    let k = (1.6 - 0.016) / std::f64::consts::SQRT_2;
    let (cx, cy) = (5.0 - k, 5.0 - k);
    let tip = Tip {
        path: MillPath::Line([cx, cy, -2.2 - c0], [cx, cy, -1.8 - c0]),
    };
    // The two faces at the edge: x = 5 (normal −X) and y = 5 (normal −Y).
    let faces = [
        [
            Vec3::new(5.0, 5.0, -4.0),
            Vec3::new(5.0, 5.0, 0.0),
            Vec3::new(5.0, 6.0, -4.0),
        ],
        [
            Vec3::new(5.0, 5.0, -4.0),
            Vec3::new(6.0, 5.0, -4.0),
            Vec3::new(5.0, 5.0, 0.0),
        ],
    ];
    let far = [ThreadSpec {
        axis_point: [20.0, 20.0, 0.0],
        ..spec()
    }];
    for threads in [&[][..], &far[..]] {
        let mut best = None;
        let mut budget = MOVE_EVALS;
        for tri in faces {
            let pr = TriMove {
                tri,
                tip,
                section: &section,
                threads,
                bvh: &bvh,
                reach: 2.0,
                skin: Skin::of(&tri, threads, 0.01),
                end: None,
            };
            assert!(search(&pr, 0.0, 0.01, &mut best, &mut budget));
        }
        let d = some(best).0;
        assert!(d > 0.01, "{d}");
    }
}

/// The witness's certificate (module docs, "The witness"): on a right- and a left-hand M6
/// thread, the correct helix (its flanks the lead angle's 0.007 mm into the wall) holds it,
/// and so does one 0.003 mm wider (0.0085 mm into the flank); one 0.008 mm wider (0.011 mm,
/// past `tol.gouge`) and one 0.03 mm wider (its crest past the offset at the root) do not.
#[test]
fn the_certificate_holds_off_the_offset_wall() {
    let shape = mill(Some(0.125), None, 1, None);
    let section = Section::new(&shape);
    let c0 = 0.0625 + 0.6 * m::tan(std::f64::consts::PI / 6.0);
    for hand in [crate::thread::Hand::Right, crate::thread::Hand::Left] {
        let t = ThreadSpec { hand, ..spec() };
        let rise = screw_rise(&t);
        for (widen, holds) in [(0.0, true), (0.003, true), (0.008, false), (0.03, false)] {
            let h = Helix {
                cx: 0.0,
                cy: 0.0,
                e: 1.4 + widen,
                alpha0: 0.0,
                sweep: if rise > 0.0 { 1.0 } else { -1.0 },
                z0: -1.5 - c0,
                k: rise.abs(),
            };
            let mv = MillMove {
                tool: 2,
                path: MillPath::Helix(h, 0.0),
                tag: 1,
            };
            let mut budget = MOVE_EVALS;
            let ok = certified(&mv, &t, &section, 2.0, 0.0, 0.01, false, &mut budget);
            assert!(budget > 0, "{hand:?} {widen}: passed the budget");
            assert_eq!(ok, holds, "{hand:?} {widen}");
        }
    }
}

/// #285: the exact check gives the same result on one thread and on several, field for field
/// (gouges, continued moves, the first move past its budget, the evaluations): each move's
/// search is its own, and what depends on the moves before is decided in program order. The
/// program cuts a thread as chords, then runs a helix 0.1 mm too far out in two joined
/// halves (a gouge and its continuation), then more chords; one move is skipped (the rays
/// blamed it) and one is no thread mill's.
#[test]
fn the_exact_check_is_the_same_on_one_thread_and_on_several() {
    let shape = mill(Some(0.125), None, 1, None);
    let mills = BTreeMap::from([(2, shape)]);
    let c0 = 0.0625 + 0.6 * m::tan(std::f64::consts::PI / 6.0);
    let t = spec();
    let rise = screw_rise(&t);
    let at = |e: f64, ang: f64| [e * m::cos(ang), e * m::sin(ang), -1.5 - c0 + rise * ang];
    let mut moves = Vec::new();
    let mut tag = 0;
    let mut push = |path: MillPath| {
        tag += 1;
        moves.push(MillMove { tool: 2, path, tag });
    };
    for i in 0..3 {
        let a = 0.3 + 0.1 * f64::from(i);
        push(MillPath::Line(at(1.4, a), at(1.4, a + 0.1)));
    }
    for i in 0..2 {
        push(MillPath::Helix(
            Helix {
                cx: 0.0,
                cy: 0.0,
                e: 1.5,
                alpha0: 0.6 + 0.4 * f64::from(i),
                sweep: 0.4,
                z0: -1.5 - c0 + rise * (0.6 + 0.4 * f64::from(i)),
                k: rise,
            },
            0.0,
        ));
    }
    for i in 0..2 {
        let a = 1.4 + 0.1 * f64::from(i);
        push(MillPath::Line(at(1.4, a), at(1.4, a + 0.1)));
    }
    // A move of a tool that is no thread mill is passed over.
    moves.push(MillMove {
        tool: 9,
        path: MillPath::Line(at(1.4, 0.0), at(1.4, 0.1)),
        tag: 99,
    });
    // The part's mesh lies out of the tool's reach: the thread's wall is the surface here.
    let bvh = solid_box(Vec3::new(50.0, 50.0, -10.0), Vec3::new(60.0, 60.0, 0.0));
    let never = pathcraft_geom::Cancel::never();
    let run = |threads: usize| {
        let r = crate::par::with_threads(threads, || {
            exact_gouges(
                &mills,
                &moves,
                &BTreeSet::from([2]),
                &[t],
                &bvh,
                0.01,
                &never,
            )
        });
        match r {
            Ok(Ok(r)) => r,
            other => panic!("{other:?}"),
        }
    };
    let one = run(1);
    for threads in [3, 8] {
        assert_eq!(
            format!("{:?}", run(threads)),
            format!("{one:?}"),
            "{threads}"
        );
    }
    assert!(
        one.gouges.contains_key(&4) && one.gouges.contains_key(&5),
        "{:?}",
        one.gouges
    );
    assert!(one.evals > 0 && one.unsupported.is_none());
    // One checkpoint per move, on any number of threads; a token set at one of them ends the
    // check there.
    for threads in [1, 3] {
        let token = pathcraft_geom::Cancel::new();
        let late = pathcraft_geom::Cancel::after(moves.len() as u64 - 1);
        let r = crate::par::with_threads(threads, || {
            let skip = BTreeSet::new();
            (
                exact_gouges(&mills, &moves, &skip, &[t], &bvh, 0.01, &token).is_ok(),
                exact_gouges(&mills, &moves, &skip, &[t], &bvh, 0.01, &late).is_err(),
            )
        });
        assert_eq!(r, Ok((true, true)), "{threads}");
        assert_eq!(token.checks(), moves.len() as u64, "{threads}");
    }
}

/// #285: a line fitted to the thread's screw ([`chord_fit`]). Every tool position on the line
/// lies within the stray of the fitted helix's position at the same polar angle: chords of
/// a helix about the axis and about a point off it, long and short, rising and falling, both
/// ways round. A line that does not turn about the axis (vertical, radial, through the axis)
/// or strays past `tol/4` has no fit.
#[test]
fn a_line_is_fitted_to_the_screw_within_its_stray() {
    let t = ThreadSpec {
        axis_point: [3.0, -2.0, 0.0],
        ..spec()
    };
    let (ax, ay) = (t.axis_point[0], t.axis_point[1]);
    let tol = 0.01;
    let mut g = Lcg(285);
    let mut fitted = 0;
    for n in 0..4000 {
        let e = g.range(0.3, 4.0);
        let a0 = g.range(-4.0, 4.0);
        // Up to a sagitta of about tol/4 and past it.
        let span = g.range(-1.0, 1.0) * 2.4 * (2.0 * 0.0025 / e).sqrt();
        let (ox, oy) = (g.range(-0.002, 0.002), g.range(-0.002, 0.002));
        let at = |ang: f64, z: f64| [ax + ox + e * m::cos(ang), ay + oy + e * m::sin(ang), z];
        let (a, b) = (at(a0, -2.0), at(a0 + span, -2.0 + g.range(-0.3, 0.3)));
        let Some((fit, stray)) = chord_fit(a, b, &t, tol) else {
            continue;
        };
        fitted += 1;
        assert!(stray <= 0.25 * tol, "{n}: {stray}");
        assert_eq!((fit.cx, fit.cy), (ax, ay));
        let line = Tip {
            path: MillPath::Line(a, b),
        };
        let helix = Tip {
            path: MillPath::Helix(fit, 0.0),
        };
        // The ends: the helix starts and ends at the line's polar angles and heights.
        for (u, end) in [(0.0, a), (1.0, b)] {
            let f = helix.at(u);
            let ang = m::atan2(end[1] - ay, end[0] - ax);
            let fa = m::atan2(f[1] - ay, f[0] - ax);
            assert!((m::sin(ang - fa)).abs() < 1e-9 && (f[2] - end[2]).abs() < 1e-9);
        }
        let mut worst: f64 = 0.0;
        for i in 0..=200 {
            let q = line.at(f64::from(i) / 200.0);
            let ang = m::atan2(q[1] - ay, q[0] - ax);
            // The polar angle from the start, the way the helix turns.
            let mut d = ang - fit.alpha0;
            while d > std::f64::consts::PI {
                d -= TAU;
            }
            while d < -std::f64::consts::PI {
                d += TAU;
            }
            let v = d / fit.sweep;
            assert!((-1e-9..=1.0 + 1e-9).contains(&v), "{n}: {v}");
            let f = helix.at(v.clamp(0.0, 1.0));
            worst = worst.max(hypot(hypot(q[0] - f[0], q[1] - f[1]), q[2] - f[2]));
        }
        assert!(worst <= stray, "{n}: {worst} > {stray}");
        // The bound has little to spare: its radial part is reached (at the line's foot or an
        // end), and its axial part is a small share of the line's rise.
        assert!(stray <= worst + 0.05 * (b[2] - a[2]).abs() + 1e-6, "{n}");
    }
    assert!(fitted > 1000, "{fitted}");
    let none = |a: [f64; 3], b: [f64; 3]| chord_fit(a, b, &t, tol).is_none();
    // Vertical, radial, through the axis, a point, and a chord with a sagitta past tol/4.
    assert!(none([ax + 1.4, ay, -2.0], [ax + 1.4, ay, -1.0]));
    assert!(none([ax + 1.4, ay, -2.0], [ax + 1.5, ay, -2.0]));
    assert!(none([ax + 1.4, ay, -2.0], [ax - 1.4, ay, -2.0]));
    assert!(none([ax + 1.4, ay, -2.0], [ax + 1.4, ay, -2.0]));
    assert!(none([ax + 1.4, ay - 0.2, -2.0], [ax + 1.4, ay + 0.2, -2.0]));
    assert!(none(
        [ax + 1.4, f64::NAN, -2.0],
        [ax + 1.4, ay + 0.01, -2.0]
    ));
}

/// #285: the certificate of a line move is found on the helix fitted through it, or else by
/// the plain search, never differently from the plain search where that one decides clearly.
/// Chords of the thread's own helix, 0.1 rad long (a sagitta of 0.0018 mm):
/// - on the thread's radius and a little outside it the offset wall is clear of the tool,
///   and both ways say so; the fitted one in a small fraction of the plain one's
///   evaluations;
/// - 0.005 mm out the offset wall is still clear of the tool, by less than the search can
///   show: on the fit, whose depths carry the chord's stray, no certificate is found, while
///   the same search with the stray left out of the depth would find one;
/// - 0.008 mm and 0.03 mm too far out the tooth holds points of the offset wall: the fit
///   proves nothing, the plain search finds such a point, and the move has spent exactly the
///   plain search's evaluations (the failed attempt costs it none of its budget).
///
/// `plain` (the search for a fresh gouge) never uses the fit.
#[test]
fn a_chords_certificate_is_found_on_its_fitted_screw_or_by_the_plain_search() {
    let shape = mill(Some(0.125), None, 1, None);
    let section = Section::new(&shape);
    let c0 = 0.0625 + 0.6 * m::tan(std::f64::consts::PI / 6.0);
    let t = spec();
    let rise = screw_rise(&t);
    // (how far out, whether the certificate holds, whether the fit finds it)
    // Just short of the limit, on the fit alone (the plain search runs out of its budget there).
    {
        let e = 1.405;
        let at = |ang: f64| [e * m::cos(ang), e * m::sin(ang), -1.5 - c0 + rise * ang];
        let (fit, stray) = some(chord_fit(at(0.3), at(0.4), &t, 0.01));
        let limit = -2.0 * DIST_EPS;
        let found = |off: f64| {
            let pr = on_screw(&t, fit, off, &section, 0.01);
            let (mut budget, mut best) = (MOVE_EVALS, None);
            let done = search(&pr, 0.0, limit, &mut best, &mut budget);
            done && best.is_none_or(|b| b.0 <= limit)
        };
        assert!(stray > 5e-4, "{stray}");
        assert!(!found(stray));
        assert!(found(0.0));
    }
    for (widen, holds, on_fit) in [
        (0.0, true, true),
        (0.001, true, true),
        (0.008, false, false),
        (0.03, false, false),
    ] {
        let e = 1.4 + widen;
        let at = |ang: f64| [e * m::cos(ang), e * m::sin(ang), -1.5 - c0 + rise * ang];
        let mv = MillMove {
            tool: 2,
            path: MillPath::Line(at(0.3), at(0.4)),
            tag: 1,
        };
        let run = |plain: bool| {
            let mut budget = MOVE_EVALS;
            let ok = certified(&mv, &t, &section, 2.0, 0.0, 0.01, plain, &mut budget);
            assert!(budget > 0, "{widen}: passed the budget");
            (ok, MOVE_EVALS - budget)
        };
        let (plain, plain_evals) = run(true);
        let (fitted, evals) = run(false);
        assert_eq!((plain, fitted), (holds, holds), "{widen}");
        if on_fit {
            assert!(
                evals * 10 < plain_evals,
                "{widen}: {evals} of {plain_evals}"
            );
        } else {
            assert_eq!(evals, plain_evals, "{widen}");
        }
    }
}

/// The witness counts only the chord of its line inside the tool at that instant (review of
/// #512, point 1): a flat crest at θ = 0, z = −1 reaching `reach` past the minor radius, in
/// front of a bore 0.0087 mm inside it. The tool's section at one height is a disc, so the
/// horizontal line meets it in one chord from the bore point; past the chord the crest's
/// material runs on, but it is not counted: the witness is the cut crest's depth (`reach`,
/// within a sample step), or the skin's where that is deeper (by the rays' measure a skin
/// point lies at most half the skin from the bore or the wall, 0.00435 mm).
#[test]
fn the_witness_counts_the_chord_inside_the_tool_only() {
    let shape = mill(Some(0.125), None, 1, None);
    let section = Section::new(&shape);
    let t = [spec()];
    let r1 = 0.5 * t[0].minor_d();
    let r = r1 - 0.0087;
    let tri = [
        Vec3::new(r, -0.1, -1.1),
        Vec3::new(r, 0.0, -0.9),
        Vec3::new(r, 0.1, -1.1),
    ];
    // Material everywhere outside the bore (the mesh decides only the skin here).
    let bvh = solid_box(Vec3::new(r, -4.0, -3.0), Vec3::new(r + 5.0, 4.0, 0.0));
    let c0 = 0.0625 + 0.6 * m::tan(std::f64::consts::PI / 6.0);
    for reach in [0.004, 0.02] {
        let q = [r1 + reach - 1.6, 0.0, -1.0 - c0];
        let tip = Tip {
            path: MillPath::Line(q, q),
        };
        let pr = TriMove {
            tri,
            tip,
            section: &section,
            threads: &t,
            bvh: &bvh,
            reach: 2.0,
            skin: Skin::of(&tri, &t, 0.01),
            end: None,
        };
        let sk = some(pr.skin);
        let y = [r, 0.0, -1.0];
        assert!(sk.holds(y));
        let mut budget = MOVE_EVALS;
        let w = witness(&sk, &pr, y, 1.0, q, &mut budget);
        let want = reach.max(0.5 * 0.0087);
        assert!(
            (w - want).abs() <= 1e-3,
            "{reach}: witness {w} against {want}"
        );
    }
}

/// The thread's end face over the skin band is left to the rays, and only it (review of #512):
/// a horizontal triangle at the thread's top, `z_hi`, within the band is not kept; the same
/// triangle as a step inside the Z range is, and a flat crest pushed 0.0105 mm down into it is
/// a gouge by its depth.
#[test]
fn only_the_thread_end_face_over_the_skin_band_is_left_to_the_rays() {
    let shape = mill(Some(0.125), None, 1, None);
    let section = Section::new(&shape);
    let t = [spec()];
    let r1 = 0.5 * t[0].minor_d();
    let c0 = 0.0625 + 0.6 * m::tan(std::f64::consts::PI / 6.0);
    // A horizontal triangle facing up at height z over x in [r1 − 0.01, r1 − 0.002] by y in ±0.1.
    let step = |z: f64| {
        [
            Vec3::new(r1 - 0.01, -0.1, z),
            Vec3::new(r1 - 0.002, -0.1, z),
            Vec3::new(r1 - 0.006, 0.1, z),
        ]
    };
    for (z, kept) in [(0.0, false), (-1.5, true)] {
        let tri = step(z);
        let end = end_face(&tri, &t, 0.01);
        assert_eq!(end.is_some(), !kept, "{z}");
        // The crest flat's top 0.0105 below the face, the tool's axis 1.6 mm short of the band.
        let x = r1 - 0.006 - 1.0;
        let tip = z - 0.0105 - c0 - 0.0625;
        let pr = TriMove {
            tri,
            tip: Tip {
                path: MillPath::Line([x, 0.0, z + 1.0], [x, 0.0, tip]),
            },
            section: &section,
            threads: &t,
            bvh: &solid_box(Vec3::new(r1 - 0.01, -0.1, z - 1.0), Vec3::new(r1, 0.1, z)),
            reach: 2.0,
            skin: Skin::of(&tri, &t, 0.01),
            end,
        };
        let mut best = None;
        let mut budget = MOVE_EVALS;
        assert!(search(&pr, 0.0, 0.01, &mut best, &mut budget));
        assert_eq!(best.is_some_and(|b| b.0 > 0.01), kept, "{z}: {best:?}");
    }
}

/// The cap prunes only points that have a witness (review of #512, S5). A facet in the band at
/// z = −1.5, its normal 59° from the horizontal and turned off the radial so that the face's
/// radial component crosses `SKIN_COS` inside it: some of its points have a witness and some
/// count their depth. Wherever the cap prunes a cell, every point sampled in it has a witness;
/// and a flat crest 0.015 mm into the facet, with the certificate holding, is a gouge by the
/// depth of the points that have none.
#[test]
fn the_cap_prunes_only_points_with_a_witness() {
    let t = [spec()];
    let r1 = 0.5 * t[0].minor_d();
    let rp = r1 - 0.005;
    let p = Vec3::new(rp, 0.0, -1.5);
    let tilt = m::deg_to_rad(59.0);
    // The radial component at the centroid a hair over 1/2.
    let phi = m::acos(0.50005 / m::cos(tilt));
    let inward = Vec3::new(
        m::cos(tilt) * m::cos(phi),
        m::cos(tilt) * m::sin(phi),
        m::sin(tilt),
    );
    // Two directions in the facet's plane, and a triangle about p 0.008 mm across.
    let u = inward.cross(Vec3::new(0.0, 0.0, 1.0));
    let u = u * (1.0 / u.length());
    let w = inward.cross(u);
    let a = 0.004;
    let mut tri = [p + u * a, p + w * a, p - u * a - w * a];
    // Outward normal −inward: (b − a) × (c − a) must point along −inward.
    if (tri[1] - tri[0]).cross(tri[2] - tri[0]).dot(inward) > 0.0 {
        tri.swap(1, 2);
    }
    let shape = mill(Some(0.125), None, 1, None);
    let section = Section::new(&shape);
    let c0 = 0.0625 + 0.6 * m::tan(std::f64::consts::PI / 6.0);
    let q = [rp + 0.015 - 1.6, 0.0, -1.5 - c0];
    let bvh = solid_box(Vec3::new(rp, -1.0, -3.0), Vec3::new(rp + 1.0, 1.0, 0.0));
    let mut sk = some(Skin::of(&tri, &t, 0.01));
    sk.certified = true;
    let pr = TriMove {
        tri,
        tip: Tip {
            path: MillPath::Line(q, q),
        },
        section: &section,
        threads: &t,
        bvh: &bvh,
        reach: 2.0,
        skin: Some(sk),
        end: None,
    };
    // The facet straddles the threshold.
    let held: Vec<bool> = tri.iter().map(|v| sk.holds([v.x, v.y, v.z])).collect();
    assert!(held.contains(&true) && held.contains(&false), "{held:?}");
    for n in [1, 2, 4, 8, 16, 32] {
        let h = 0.5 / f64::from(n);
        for i in 0..n {
            for j in 0..n {
                let c = [(2 * i + 1) as f64 * h, (2 * j + 1) as f64 * h];
                if skin_cap(&sk, &pr, c, [h, h]).is_none() {
                    continue;
                }
                for k in 0..=4 {
                    for l in 0..=4 {
                        let x = [
                            c[0] - h + f64::from(k) * 0.5 * h,
                            c[1] - h + f64::from(l) * 0.5 * h,
                        ];
                        assert!(sk.holds(pr.point(x)), "{n} {c:?} {x:?}");
                    }
                }
            }
        }
    }
    let mut best = None;
    let mut budget = MOVE_EVALS;
    assert!(search(&pr, 0.0, 0.01, &mut best, &mut budget));
    assert!(best.is_some_and(|b| b.0 > 0.01), "{best:?}");
}

/// An upward ledge at the thread's bottom, `z_lo` (material below, outside the Z range), is an
/// end face too (review of #512, nit): a horizontal triangle facing up at z = −3 over the skin
/// band is left to the rays; the same triangle a hair above `z_lo` is not.
#[test]
fn an_upward_ledge_at_the_threads_bottom_is_an_end_face() {
    let t = [spec()];
    let r1 = 0.5 * t[0].minor_d();
    let ledge = |z: f64| {
        [
            Vec3::new(r1 - 0.01, -0.1, z),
            Vec3::new(r1 - 0.002, -0.1, z),
            Vec3::new(r1 - 0.006, 0.1, z),
        ]
    };
    let at = ledge(-3.0);
    // Facing up: its outward normal is +Z.
    assert!((at[1] - at[0]).cross(at[2] - at[0]).z > 0.0);
    assert!(end_face(&at, &t, 0.01).is_some());
    assert!(end_face(&ledge(-3.0 + 1e-6), &t, 0.01).is_none());
    let shape = mill(Some(0.125), None, 1, None);
    let section = Section::new(&shape);
    let bvh = solid_box(Vec3::new(r1 - 0.01, -0.1, -4.0), Vec3::new(r1, 0.1, -3.0));
    let pr = TriMove {
        tri: at,
        tip: Tip {
            path: MillPath::Line([0.0; 3], [0.0; 3]),
        },
        section: &section,
        threads: &t,
        bvh: &bvh,
        reach: 2.0,
        skin: None,
        end: end_face(&at, &t, 0.01),
    };
    assert!(pr.kept_u([0.5, 0.5]).is_none());
}

/// Two threads ending at one height (#538): a horizontal triangle at their common top, over
/// the second thread's skin band, is that thread's end face and left to the rays, though the
/// first thread listed also ends there. The same triangle over neither thread's band is kept.
#[test]
fn an_end_face_belongs_to_whichever_thread_ends_there() {
    let near = spec();
    let other = ThreadSpec {
        axis_point: [-20.0, 0.0, 0.0],
        ..spec()
    };
    let threads = [other, near];
    let r1 = 0.5 * near.minor_d();
    let top = |x0: f64| {
        [
            Vec3::new(x0 - 0.004, -0.1, 0.0),
            Vec3::new(x0 + 0.004, -0.1, 0.0),
            Vec3::new(x0, 0.1, 0.0),
        ]
    };
    let shape = mill(Some(0.125), None, 1, None);
    let section = Section::new(&shape);
    let bvh = solid_box(Vec3::new(r1 - 0.02, -0.1, -1.0), Vec3::new(r1, 0.1, 0.0));
    // The point the test asks about, `(0.5, 0.5)`, lies at `(x0 − 0.001, −0.05)`: `x0` puts
    // it `r` from the near thread's axis. The band runs from `lo` (air side) to `hi`.
    let at = |r: f64| 0.001 + (r * r - 0.05 * 0.05).sqrt();
    let band = 0.01;
    let (lo, hi) = end_radii(&near, band);
    let cases = [
        (r1 - 0.005, false),
        (r1 - 0.5, true),
        (at(lo + 1e-3), false),
        (at(lo - 1e-3), true),
        (at(hi + 1e-3), true),
    ];
    for (i, (x0, kept)) in cases.into_iter().enumerate() {
        let tri = top(x0);
        let pr = TriMove {
            tri,
            tip: Tip {
                path: MillPath::Line([0.0; 3], [0.0; 3]),
            },
            section: &section,
            threads: &threads,
            bvh: &bvh,
            reach: 100.0,
            skin: None,
            end: end_face(&tri, &threads, band),
        };
        assert!(pr.end.is_some());
        assert_eq!(pr.kept_u([0.5, 0.5]).is_some(), kept, "{x0}");
        // The whole triangle lies in the band only in the first case, and past it in none.
        if i < 2 || kept {
            assert_eq!(pr.cell_u([0.5, 0.5], [0.5, 0.5]).is_some(), kept, "{x0}");
        }
    }
}

/// A small deterministic generator for the sampled tests (no dependency).
struct Lcg(u64);

impl Lcg {
    fn next(&mut self) -> f64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }
    fn range(&mut self, a: f64, b: f64) -> f64 {
        a + (b - a) * self.next()
    }
    /// A size spread over decades from `lo` up to about `10^n·lo`.
    fn decades(&mut self, lo: f64, n: u32) -> f64 {
        let k = ((self.next() * f64::from(n)) as u32).min(n.saturating_sub(1));
        let mut x = lo;
        for _ in 0..k {
            x *= 10.0;
        }
        x * self.range(1.0, 10.0)
    }
}

/// The wall's radius and slope enclosures hold every sampled radius and every difference
/// quotient over the interval, for internal and external threads, deeper roots and flattened
/// crests, on intervals across the profile's breaks.
#[test]
fn the_wall_ranges_enclose_the_profile() {
    let mut rng = Lcg(31);
    let int = spec();
    let mut deep = spec();
    deep.root_d = 6.0 + 0.2 * deep.h_fund();
    deep.crest_d = 5.2;
    let mut ext = spec();
    ext.kind = crate::thread::ThreadKind::External;
    ext.crest_d = 6.0;
    ext.root_d = ext.minor_d() - 0.3 * ext.h_fund();
    for t in [int, deep, ext] {
        for _ in 0..4000 {
            let s0 = rng.range(-3.0, 3.0);
            let s1 = s0 + rng.range(0.0, 0.4) * rng.next();
            let (w, d) = wall_ranges(&t, s0, s1);
            let n = 400;
            let mut prev: Option<(f64, f64)> = None;
            for i in 0..=n {
                let s = s0 + (s1 - s0) * f64::from(i) / f64::from(n);
                let r = t.wall_radius(s);
                assert!(
                    r >= w.0 - 1e-12 && r <= w.1 + 1e-12,
                    "{s0} {s1}: {r} in {w:?}"
                );
                if let Some((sp, rp)) = prev
                    && s > sp
                {
                    let q = (r - rp) / (s - sp);
                    assert!(
                        q >= d.0 - 1e-6 && q <= d.1 + 1e-6,
                        "{s0} {s1}: {q} in {d:?}"
                    );
                }
                prev = Some((s, r));
            }
        }
    }
}

/// The cases of the centred bound's tests: a thread, a mill and moves near its wall. The
/// M6×1 internal right-hand thread with the one-tooth flat-crest mill and with a two-tooth sharp
/// one (the lead-in arc of #31, a full helix off the axis, a line), and a left-hand external
/// one with the flat-crest mill outside it.
fn centred_cases() -> Vec<(ThreadSpec, MillShape, Vec<MillPath>)> {
    let c0 = 0.0625 + 0.6 * m::tan(std::f64::consts::PI / 6.0);
    let z_start = -1.5 - c0;
    let e = 1.4 + 0.0068;
    let inside = vec![
        MillPath::Helix(
            Helix {
                cx: 0.0,
                cy: 0.5 * e,
                e: 0.5 * e,
                alpha0: 0.0,
                sweep: 0.5 * std::f64::consts::PI,
                z0: z_start + 0.125,
                k: 0.25 / std::f64::consts::PI,
            },
            0.0,
        ),
        MillPath::Helix(
            Helix {
                cx: 0.01,
                cy: -0.02,
                e: 1.41,
                alpha0: 0.3,
                sweep: TAU,
                z0: z_start,
                k: 1.0 / TAU,
            },
            0.0,
        ),
        MillPath::Line([1.39, 0.0, z_start], [0.2, 1.4, z_start + 0.3]),
    ];
    let mut ext = spec();
    ext.kind = crate::thread::ThreadKind::External;
    ext.hand = crate::thread::Hand::Left;
    ext.crest_d = 6.0;
    ext.root_d = ext.minor_d();
    let outside = vec![
        MillPath::Helix(
            Helix {
                cx: 0.01,
                cy: -0.02,
                e: 4.08,
                alpha0: 0.3,
                sweep: -TAU,
                z0: z_start,
                k: 1.0 / TAU,
            },
            0.0,
        ),
        MillPath::Helix(
            Helix {
                cx: 0.0,
                cy: 0.0,
                e: 4.12,
                alpha0: 1.0,
                sweep: -0.5 * std::f64::consts::PI,
                z0: z_start + 0.2,
                k: 0.3 / std::f64::consts::PI,
            },
            0.0,
        ),
        MillPath::Line([4.2, 0.0, z_start], [0.5, 4.05, z_start + 0.3]),
    ];
    vec![
        (spec(), mill(Some(0.125), None, 1, None), inside.clone()),
        (spec(), mill(Some(0.0), None, 2, Some(1.0)), inside),
        (ext, mill(Some(0.125), None, 1, None), outside),
    ]
}

/// The centred bound of the plain wall search is an upper bound of the depth over its whole
/// box: on random boxes of `θ`, `z` and `u` near the tool, against a 9 × 9 × 9 grid of the box,
/// for every case of [`centred_cases`].
#[test]
fn the_centred_bound_holds_over_its_box() {
    let mut rng = Lcg(5);
    let (mut checked, mut tight) = (0u32, 0u32);
    for (t, shape, paths) in centred_cases() {
        let section = Section::new(&shape);
        for path in paths {
            let tip = Tip { path };
            let wm = WallMove {
                t: &t,
                tip,
                section: &section,
                reach: 1.6,
                shift: 0.0,
            };
            let mut tries = 0u32;
            let mut found = 0u32;
            while found < 300 && tries < 200_000 {
                tries += 1;
                // A box about a wall point near the tool at some u.
                let u = rng.next();
                let q = tip.at(u);
                let th = m::atan2(q[1], q[0]) + rng.range(-0.6, 0.6);
                let z = q[2] + rng.range(0.0, 2.0);
                let c = [th, z];
                let p = wm.point(c);
                if wm.depth(p, u) < -0.02 {
                    continue;
                }
                let size = rng.decades(1e-4, 3);
                let h = [size * rng.range(0.2, 1.0), size * rng.range(0.2, 1.0)];
                let w = rng.decades(1e-4, 3);
                let uu = [(u - w).max(0.0), (u + w).min(1.0)];
                let Some(cb) = wm.centred(c, h, uu) else {
                    continue;
                };
                found += 1;
                let n = 8;
                let mut most = f64::NEG_INFINITY;
                for i in 0..=n {
                    for j in 0..=n {
                        for k in 0..=n {
                            let f =
                                |a: usize, lo: f64, hi: f64| lo + (hi - lo) * a as f64 / n as f64;
                            let x = [
                                f(i, c[0] - h[0], c[0] + h[0]),
                                f(j, c[1] - h[1], c[1] + h[1]),
                            ];
                            let uk = f(k, uu[0], uu[1]);
                            most = most.max(wm.depth(wm.point(x), uk));
                        }
                    }
                }
                assert!(
                    cb.bound >= most - 1e-12,
                    "{c:?} {h:?} {uu:?}: {} < {most}",
                    cb.bound
                );
                checked += 1;
                if most > 0.0 && cb.bound - most < 1e-3 {
                    tight += 1;
                }
            }
            assert!(found >= 300, "only {found} boxes with a centred bound");
        }
    }
    // The bound is useful too: within a micrometre of the sampled maximum on many boxes.
    assert!(tight > checked / 10, "{tight} of {checked}");
}

/// The derivative enclosures of the centred bound hold every difference quotient of `ρ` and
/// `h` along `θ`, `z` and `u` between two points of the box (the mean value theorem's premise),
/// on random boxes for every case of [`centred_cases`]. The slack covers rounding only: the
/// points lie at least 1e-6 apart, and `ρ` and `h` (under 10 mm) are computed to about 1e-15
/// mm, so a quotient is off by under 1e-8 in units of the enclosure (plus 1 for a narrow one).
#[test]
fn the_centred_enclosures_hold_the_difference_quotients() {
    let mut rng = Lcg(17);
    for (t, shape, paths) in centred_cases() {
        let section = Section::new(&shape);
        for path in paths {
            let tip = Tip { path };
            let wm = WallMove {
                t: &t,
                tip,
                section: &section,
                reach: 1.6,
                shift: 0.0,
            };
            let mut found = 0;
            while found < 2000 {
                let u = rng.next();
                let c = [rng.range(0.0, TAU), rng.range(-3.0, 0.0)];
                let size = rng.decades(1e-3, 2);
                let h = [size * rng.range(0.2, 1.0), size * rng.range(0.2, 1.0)];
                let w = rng.decades(1e-3, 2);
                let uu = [(u - w).max(0.0), (u + w).min(1.0)];
                let Some((_, _, drho, dh)) = wm.enclosures(c, h, uu) else {
                    continue;
                };
                found += 1;
                let meridian = |x: [f64; 3]| {
                    let p = wm.point([x[0], x[1]]);
                    let q = tip.at(x[2]);
                    (hypot(p[0] - q[0], p[1] - q[1]), p[2] - q[2])
                };
                let lo = [c[0] - h[0], c[1] - h[1], uu[0]];
                let hi = [c[0] + h[0], c[1] + h[1], uu[1]];
                for _ in 0..20 {
                    let a: Vec<f64> = (0..3).map(|i| rng.range(lo[i], hi[i])).collect();
                    let i = (rng.next() * 3.0) as usize % 3;
                    let mut b = a.clone();
                    b[i] = rng.range(lo[i], hi[i]);
                    if (b[i] - a[i]).abs() < 1e-6 {
                        continue;
                    }
                    let (ra, ha) = meridian([a[0], a[1], a[2]]);
                    let (rb, hb) = meridian([b[0], b[1], b[2]]);
                    let (qr, qh) = ((rb - ra) / (b[i] - a[i]), (hb - ha) / (b[i] - a[i]));
                    let slack = 1e-8 * (1.0 + drho[i].mag().max(dh[i].mag()));
                    assert!(
                        qr >= drho[i].0 - slack && qr <= drho[i].1 + slack,
                        "ρ along {i}: {qr} not in {:?} ({c:?} {h:?} {uu:?})",
                        drho[i]
                    );
                    assert!(
                        qh >= dh[i].0 - slack && qh <= dh[i].1 + slack,
                        "h along {i}: {qh} not in {:?}",
                        dh[i]
                    );
                }
            }
        }
    }
}

/// A wall cell too small to split (#122's review) is dropped once made, so a gouge in it must
/// be found when it is made, whatever the centred search over `u` would cap at. A box of 1e-11
/// about a wall point a two-tooth round-crest mill passes fifty times, on a helix of fifty
/// turns off the screw, against a limit `2·DIST_EPS` under its densely sampled maximum: the
/// search finds the gouge.
#[test]
fn a_cell_too_small_to_split_is_searched_over_the_whole_move() {
    let shape = mill(None, Some(0.1), 2, Some(1.0));
    let section = Section::new(&shape);
    let t = spec();
    let turns = 50.0;
    let h = Helix {
        cx: 0.003,
        cy: 0.0,
        e: 1.45,
        alpha0: 0.0,
        sweep: turns * TAU,
        z0: -1.9,
        k: 0.013 / TAU,
    };
    let tip = Tip {
        path: MillPath::Helix(h, 0.0),
    };
    let wm = WallMove {
        t: &t,
        tip,
        section: &section,
        reach: 1.6,
        shift: 0.0,
    };
    // The wall point at θ = 0 whose depth over the move is deepest but still under 0.05 mm.
    let n = 2_000_000;
    let scan = |p: [f64; 3], n: u32| {
        (0..=n)
            .map(|i| wm.depth(p, f64::from(i) / f64::from(n)))
            .fold(f64::NEG_INFINITY, f64::max)
    };
    let mut pick = None;
    for j in 0..200 {
        let z = -1.9 + 0.6 * f64::from(j) / 200.0;
        let d = scan(wm.point([0.0, z]), 20_000);
        if d > 0.0 && d < 0.05 && pick.is_none_or(|(b, _)| d > b) {
            pick = Some((d, z));
        }
    }
    let c = [0.0, some(pick).1];
    let dense = scan(wm.point(c), n);
    let small = WallTiny { inner: &wm, c };
    let mut best = None;
    let mut budget = MOVE_EVALS;
    let tol = dense - 2.0 * DIST_EPS;
    assert!(search(&small, 0.0, tol, &mut best, &mut budget));
    let got = best.map_or(f64::NEG_INFINITY, |b| b.0);
    assert!(got > tol, "{got} against {dense}");
}

/// [`WallMove`] on a box of 1e-11 about `c`.
struct WallTiny<'a> {
    inner: &'a WallMove<'a>,
    c: [f64; 2],
}

impl Problem for WallTiny<'_> {
    fn domain(&self) -> [[f64; 2]; 2] {
        self.c.map(|x| [x - 1e-11, x + 1e-11])
    }
    fn lip(&self, c: [f64; 2], h: [f64; 2]) -> [f64; 2] {
        self.inner.lip(c, h)
    }
    fn lip_u(&self) -> f64 {
        self.inner.lip_u()
    }
    fn point(&self, c: [f64; 2]) -> [f64; 3] {
        self.inner.point(c)
    }
    fn depth(&self, p: [f64; 3], u: f64) -> f64 {
        self.inner.depth(p, u)
    }
    fn kept_u(&self, c: [f64; 2]) -> Option<[f64; 2]> {
        self.inner.kept_u(c)
    }
    fn cell_u(&self, c: [f64; 2], h: [f64; 2]) -> Option<[f64; 2]> {
        self.inner.cell_u(c, h)
    }
    fn world(&self, c: [f64; 2], u: f64) -> [f64; 3] {
        self.inner.world(c, u)
    }
    fn has_centred(&self) -> bool {
        self.inner.has_centred()
    }
    fn centred(&self, c: [f64; 2], h: [f64; 2], u: [f64; 2]) -> Option<Centred> {
        self.inner.centred(c, h, u)
    }
}
