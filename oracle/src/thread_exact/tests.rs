use super::*;
use crate::thread::MillData;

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
        };
        let plain = WallMove {
            t: &t,
            tip,
            section: &section,
            reach: 2.0,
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
    let tri = [
        Vec3::new(5.0, -4.0, -2.0),
        Vec3::new(5.0, 4.0, -2.0),
        Vec3::new(5.0, 0.0, 2.0),
    ];
    let tip = Tip {
        path: MillPath::Line([2.0, 0.0, -c0], [5.0 - 1.6 + 0.04, 0.0, -c0]),
    };
    let pr = TriMove {
        tri,
        tip,
        section: &section,
        threads: &[],
        reach: 2.0,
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
    let tri = [
        Vec3::new(r1, -0.2, -3.0),
        Vec3::new(r1, 0.2, -3.0),
        Vec3::new(r1, 0.0, 0.0),
    ];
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
        reach: 2.0,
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
