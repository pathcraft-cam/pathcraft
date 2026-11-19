//! The achievable surface (roadmap M1.15; oracle.md §2 step 4): the fast closing agrees with
//! the brute-force loops bit for bit, and leftover the tool cannot reach is no longer
//! "unexpected", while leftover it could reach still is.

mod common;
use common::*;
use pathcraft_oracle::achievable::Window;
use pathcraft_oracle::achievable::closing_brute;
use pathcraft_oracle::achievable::closing_flat;
use pathcraft_oracle::code;
use pathcraft_oracle::verify;

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }
}

#[test]
fn the_fast_closing_matches_the_brute_force_loops_bit_for_bit() {
    let mut rng = Rng(0x0dd_ba11_cafe_f00d);
    for case in 0..24 {
        let (nx, ny) = (17 + case % 7 * 5, 13 + case % 5 * 6);
        let field: Vec<f64> = (0..nx * ny)
            .map(|_| {
                let x = rng.next();
                if x < 0.1 {
                    f64::NEG_INFINITY
                } else {
                    (x * 20.0).floor() * 0.25 - 3.0
                }
            })
            .collect();
        let at = |i: usize, j: usize| field[j * nx + i];
        let cell = 0.05;
        let radius = [0.04, 0.05, 0.12, 0.2, 0.37][case % 5];
        let i0 = (rng.next() * nx as f64) as usize % nx;
        let j0 = (rng.next() * ny as f64) as usize % ny;
        let win = Window {
            i0,
            i1: (i0 + 1 + (rng.next() * 9.0) as usize).min(nx),
            j0,
            j1: (j0 + 1 + (rng.next() * 9.0) as usize).min(ny),
        };
        let fast = closing_flat(&at, nx, ny, cell, radius, win);
        for j in win.j0..win.j1 {
            for i in win.i0..win.i1 {
                let slow = closing_brute(&at, nx, ny, cell, radius, i, j);
                let got = fast[(j - win.j0) * win.width() + (i - win.i0)];
                assert_eq!(got.to_bits(), slow.to_bits(), "case {case} at ({i}, {j})");
                assert!(got >= at(i, j), "a closing never lies below its input");
            }
        }
    }
}

/// Two blocks with a through slot of `gap` mm between them (y from 10 − gap/2), in 20 × 20
/// stock: the slot is stock the part does not hold. The blocks run on past the stock in X, so
/// the slot's ends are no way in for a tool wider than it (an open end is: a 6 mm cutter
/// reaches 0.17 mm into a 2 mm slot from outside).
fn slot_input(gap: f64) -> pathcraft_oracle::VerifyInput {
    let lo = 10.0 - gap / 2.0;
    let hi = 10.0 + gap / 2.0;
    let a = box_mesh(v(-10.0, 0.0, -10.0), v(30.0, lo, 0.0));
    let b = box_mesh(v(-10.0, hi, -10.0), v(30.0, 20.0, 0.0));
    let n = a.vertices().len() as u32;
    let mut verts = a.vertices().to_vec();
    verts.extend_from_slice(b.vertices());
    let mut tris = a.triangles().to_vec();
    tris.extend(b.triangles().iter().map(|t| [t[0] + n, t[1] + n, t[2] + n]));
    input(
        pathcraft_mesh::Mesh::new(verts, tris).unwrap(),
        v(0.0, 0.0, -10.0),
        v(20.0, 20.0, 0.0),
    )
}

fn idle() -> Vec<String> {
    program(&["G0 X-5 Y10".to_owned()])
}

#[test]
fn a_slot_narrower_than_the_tool_is_not_unexpected_leftover() {
    // 6 mm cutter, 2 mm slot: nothing the tool could do reaches into it.
    let r = verify(&text(&idle()), &slot_input(2.0));
    assert!(r.pass, "{:?}", blocks(&r));
    assert!(r.metrics.achievable_surface);
    assert_eq!(r.count(code::UNEXPECTED_LEFTOVER), 0, "{:?}", r.findings);
    assert_eq!(r.metrics.coverage_pct, 100.0);
}

#[test]
fn a_slot_the_tool_fits_that_is_left_uncut_is_still_reported() {
    // 6.2 mm slot: the 6 mm cutter fits; leaving it is the strategy's miss.
    let r = verify(&text(&idle()), &slot_input(6.2));
    let l: Vec<_> = r.with_code(code::UNEXPECTED_LEFTOVER).collect();
    assert_eq!(l.len(), 1, "{:?}", r.findings);
    // The whole slot, 20 × 6.2 mm, to within a cell row along each wall.
    let area: f64 = l[0].detail.as_deref().unwrap()["area_mm2=".len()..]
        .parse()
        .unwrap();
    assert!(
        (area - 20.0 * 6.2).abs() <= 2.0 * 20.0 * 0.05 + 1e-9,
        "{area}"
    );
    assert!(r.metrics.coverage_pct < 100.0);
}

#[test]
fn a_slot_cut_down_the_middle_leaves_no_unexpected_leftover() {
    // One pass along the centre of the 6.2 mm slot leaves 0.1 mm on each wall, which the 6 mm
    // cutter could have reached: two strips are reported.
    let lines = program(&[
        "G0 X-5 Y10".to_owned(),
        "G0 Z1".to_owned(),
        "G1 Z-10 F300".to_owned(),
        "G1 X25 F800".to_owned(),
        "G0 Z5".to_owned(),
    ]);
    let r = verify(&text(&lines), &slot_input(6.2));
    assert!(r.pass, "{:?}", blocks(&r));
    let l: Vec<_> = r.with_code(code::UNEXPECTED_LEFTOVER).collect();
    assert_eq!(l.len(), 2, "{:?}", r.findings);
    // Two passes 0.1 mm either side of the centre clear it.
    let lines = program(&[
        "G0 X-5 Y9.9".to_owned(),
        "G0 Z1".to_owned(),
        "G1 Z-10 F300".to_owned(),
        "G1 X25 F800".to_owned(),
        "G1 Y10.1".to_owned(),
        "G1 X-5".to_owned(),
        "G0 Z5".to_owned(),
    ]);
    let r = verify(&text(&lines), &slot_input(6.2));
    assert!(r.pass, "{:?}", blocks(&r));
    assert_eq!(r.count(code::UNEXPECTED_LEFTOVER), 0, "{:?}", r.findings);
}

/// The dilation of the part's envelope by `allowance_xy` (oracle.md §2 step 4) is read from the
/// disc filter's table: it is the per-cell loop's maximum bit for bit, with cells that have no
/// part (−∞) among them, on one thread and on several (the filter's column bands).
#[test]
fn the_disc_filter_is_the_allowance_dilation_loop_bit_for_bit() {
    use pathcraft_geom::Cancel;
    use pathcraft_oracle::achievable::Op;
    use pathcraft_oracle::achievable::disc;
    use pathcraft_oracle::achievable::disc_filter;
    let mut rng = Rng(0x5eed_0fa1_103a_9c01);
    for (nx, ny, radius) in [(300usize, 40usize, 1.8), (700, 25, 0.3), (37, 90, 0.75)] {
        let cell = 0.05;
        let field: Vec<f64> = (0..nx * ny)
            .map(|_| {
                let x = rng.next();
                if x < 0.3 {
                    f64::NEG_INFINITY
                } else {
                    (rng.next() * 40.0).floor() * 0.25 - 5.0
                }
            })
            .collect();
        let d = disc(radius, cell);
        let whole = Window {
            i0: 0,
            i1: nx,
            j0: 0,
            j1: ny,
        };
        let brute = |i: usize, j: usize| -> f64 {
            let mut best = f64::NEG_INFINITY;
            for &(dj, w) in &d {
                for di in -w..=w {
                    let (ii, jj) = (i as i64 + di, j as i64 + dj);
                    if ii < 0 || jj < 0 || ii >= nx as i64 || jj >= ny as i64 {
                        continue;
                    }
                    best = best.max(field[jj as usize * nx + ii as usize]);
                }
            }
            best
        };
        for threads in [1, 4] {
            let got = pathcraft_oracle::par::with_threads(threads, || {
                disc_filter(&field, whole, whole, &d, Op::Max, &Cancel::never()).unwrap()
            })
            .unwrap();
            assert_eq!(got.len(), nx * ny);
            for j in 0..ny {
                for i in 0..nx {
                    assert_eq!(
                        got[j * nx + i].to_bits(),
                        brute(i, j).to_bits(),
                        "{nx}x{ny} r {radius} at ({i},{j}) on {threads} threads"
                    );
                }
            }
        }
    }
}
