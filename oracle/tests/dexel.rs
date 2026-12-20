//! The Z-dexel column and a thread's exact material along a column (oracle.md §2c items 2, 4
//! and 5).

use pathcraft_geom::m;
use pathcraft_oracle::dexel::Column;
use pathcraft_oracle::dexel::thread_material;
use pathcraft_oracle::thread::Hand;
use pathcraft_oracle::thread::ThreadKind;
use pathcraft_oracle::thread::ThreadSpec;

#[test]
fn a_column_cuts_caps_and_measures_overlap() {
    let mut c = Column::full(-10.0, 0.0);
    c.cut(-6.0, -4.0);
    assert_eq!(c.iv, vec![(-10.0, -6.0), (-4.0, 0.0)]);
    c.cut(-7.0, -6.5);
    assert_eq!(c.iv, vec![(-10.0, -7.0), (-6.5, -6.0), (-4.0, 0.0)]);
    c.cap(-2.0);
    assert_eq!(c.iv, vec![(-10.0, -7.0), (-6.5, -6.0), (-4.0, -2.0)]);
    assert_eq!(c.overlap(-6.2, -3.0), 1.0);
    assert!(c.meets(-6.2, -3.0, 0.5));
    assert!(!c.meets(-5.9, -4.1, 0.0));
    c.cut(5.0, 4.0); // empty: nothing changes
    assert_eq!(c.len(), 3);
    c.cut(-100.0, 100.0);
    assert!(c.is_empty());
}

/// The exact intervals agree with the point test `is_material` sampled every 1e-4 mm along the
/// column, for both kinds and hands, at radii across the ring and on its edges.
#[test]
fn a_threads_material_along_a_column_is_exact() {
    for kind in [ThreadKind::Internal, ThreadKind::External] {
        for hand in [Hand::Right, Hand::Left] {
            let t = ThreadSpec {
                crest_d: pathcraft_oracle::thread::basic_crest_d(6.0, 1.0, kind),
                root_d: pathcraft_oracle::thread::basic_root_d(6.0, 1.0, kind),
                axis_point: [1.0, -2.0, 0.0],
                axis_dir: [0.0, 0.0, 1.0],
                major_d: 6.0,
                pitch: 1.0,
                hand,
                kind,
                z_lo: -8.0,
                z_hi: 0.0,
                phase_z: 0.37,
            };
            let (r1, r2) = (0.5 * t.minor_d(), 3.0);
            for (i, r) in [r1, r1 + 0.01, 0.5 * (r1 + r2), r2 - 0.003, r2]
                .into_iter()
                .enumerate()
            {
                let th = 0.7 + i as f64;
                let (x, y) = (1.0 + r * m::cos(th), -2.0 + r * m::sin(th));
                let iv = thread_material(&t, x, y, -8.0, 0.0, 256).unwrap();
                let n = 80_000;
                for j in 0..n {
                    let z = -8.0 + 8.0 * (j as f64 + 0.5) / n as f64;
                    // Skip points within 1e-9 of an interval end (rounding at the boundary).
                    if iv
                        .iter()
                        .any(|&(a, b)| (z - a).abs() < 1e-9 || (z - b).abs() < 1e-9)
                    {
                        continue;
                    }
                    // Outside the ring (r = r₂ can round to just above it) the mesh decides.
                    if !t.decides([x, y, z]) {
                        assert!(iv.is_empty());
                        continue;
                    }
                    let inside = iv.iter().any(|&(a, b)| a <= z && z <= b);
                    assert_eq!(
                        inside,
                        t.is_material([x, y, z]),
                        "{kind:?} {hand:?} r {r} z {z}: {iv:?}"
                    );
                }
            }
            // Outside the ring the wall decides nothing.
            assert!(
                thread_material(&t, 1.0 + r1 - 0.01, -2.0, -8.0, 0.0, 256)
                    .unwrap()
                    .is_empty()
            );
        }
    }
}

/// A column crossing more turns than its cap is an error, never a shortened list (review of
/// #459): 8 turns of an M6×1 against a cap of 4 is refused; against 8 it is answered whole,
/// nine stretches with the two cut by the ends.
#[test]
fn a_column_past_its_turn_cap_is_an_error() {
    let t = ThreadSpec {
        crest_d: pathcraft_oracle::thread::basic_crest_d(6.0, 1.0, ThreadKind::Internal),
        root_d: pathcraft_oracle::thread::basic_root_d(6.0, 1.0, ThreadKind::Internal),
        axis_point: [0.0, 0.0, 0.0],
        axis_dir: [0.0, 0.0, 1.0],
        major_d: 6.0,
        pitch: 1.0,
        hand: Hand::Right,
        kind: ThreadKind::Internal,
        z_lo: -8.0,
        z_hi: 0.0,
        phase_z: 0.0,
    };
    let x = 0.5 * (0.5 * t.minor_d() + 3.0);
    let err = thread_material(&t, x, 0.0, -8.0, 0.0, 4).unwrap_err();
    assert!(err.contains("more than 4 turns"), "{err}");
    assert_eq!(thread_material(&t, x, 0.0, -8.0, 0.0, 8).unwrap().len(), 9);
}
