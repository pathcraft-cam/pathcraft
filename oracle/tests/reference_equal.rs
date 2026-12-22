//! The faster paths against their plain references (oracle.md §3: "a faster path … must agree
//! with the simple one"): `Heightmap::cut` against `cut_reference`, the loop over every cell of
//! the move's box, `TriDexel::cut` against its `cut_reference`, the plain loops over its rays
//! on one thread, on one and on four threads (M6.20), and `ExactPart::gouge` against `gouge_reference`, which computes the depth
//! of every triangle in the swept cutter's box. Equal means equal: every field of every result
//! and every bit of the stock, over hundreds to thousands of generated moves with flat, ball and bull-nose
//! cutters, among them the cases the shortcuts hinge on (stock exactly at the tip's or the
//! shank's lowest height, moves along the grid and across it, plunges, near misses of the part
//! around `tol.gouge`).

mod common;
use common::*;
use pathcraft_geom::Pose;
use pathcraft_geom::UnitVec3;
use pathcraft_geom::Vec3;
use pathcraft_mesh::Mesh;
use pathcraft_oracle::Resolution;
use pathcraft_oracle::StockShape;
use pathcraft_oracle::exact::ExactPart;
use pathcraft_oracle::exact::out_of_reach;
use pathcraft_oracle::fk::PoseSegment;
use pathcraft_oracle::heightmap::Heightmap;
use pathcraft_oracle::heightmap::StockModel;
use pathcraft_oracle::par;
use pathcraft_oracle::profile::CutterShape;
use pathcraft_oracle::tridexel::TriDexel;

/// A small deterministic generator (xorshift64*): the same moves on every run.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> f64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        let v = self.0.wrapping_mul(0x2545_F491_4F6C_DD1D);
        (v >> 11) as f64 / (1u64 << 53) as f64
    }

    fn range(&mut self, lo: f64, hi: f64) -> f64 {
        lo + (hi - lo) * self.next()
    }

    fn pick<T: Copy>(&mut self, of: &[T]) -> T {
        of[((self.next() * of.len() as f64) as usize).min(of.len() - 1)]
    }
}

fn seg(a: Vec3, b: Vec3) -> PoseSegment {
    PoseSegment {
        from: Pose::new(a, UnitVec3::Z),
        to: Pose::new(b, UnitVec3::Z),
    }
}

fn cutters() -> Vec<CutterShape> {
    vec![
        CutterShape::Flat {
            radius: 3.0,
            flute_length: 4.0,
            shank_radius: 3.0,
        },
        // A shank wider than the cutter: the shank test reaches farther than the sweep.
        CutterShape::Flat {
            radius: 1.0,
            flute_length: 2.0,
            shank_radius: 3.0,
        },
        CutterShape::Ball {
            radius: 3.0,
            flute_length: 6.0,
            shank_radius: 3.0,
        },
        CutterShape::Bull {
            radius: 3.0,
            corner: 1.0,
            flute_length: 5.0,
            shank_radius: 2.0,
        },
        // A necked flat end mill (#41): short flutes on a neck a third as wide, so its flutes
        // cut under stock they do not reach the top of.
        CutterShape::Flat {
            radius: 3.0,
            flute_length: 1.0,
            shank_radius: 1.0,
        },
        // Cone cutters (M5.2): a sharp 60° V-bit and a 90° chamfer mill with a tip flat.
        CutterShape::Cone {
            radius: 3.0,
            tip: 0.0,
            tan: pathcraft_geom::m::tan(pathcraft_geom::m::deg_to_rad(30.0)),
            flute_length: 8.0,
            shank_radius: 3.0,
        },
        CutterShape::Cone {
            radius: 3.0,
            tip: 0.5,
            tan: 1.0,
            flute_length: 4.0,
            shank_radius: 2.0,
        },
    ]
}

fn stock() -> Heightmap {
    Heightmap::from_stock(
        &StockShape::Box {
            min: v(0.0, 0.0, -10.0),
            max: v(20.0, 16.0, 0.0),
        },
        &Resolution { cell: 0.1 },
        3.0,
        64_000_000,
        &[],
    )
    .unwrap()
}

fn bits(h: &Heightmap) -> Vec<(u32, u32)> {
    let g = h.grid;
    let mut out = Vec::with_capacity(g.cells());
    for j in 0..g.ny {
        for i in 0..g.nx {
            let (z, tag) = h.cell(i, j).unwrap();
            out.push((z.to_bits(), tag));
        }
    }
    out
}

/// A move for the sweep test: mostly short and sloped in any direction, with a share of moves
/// along X, along Y, straight down, of no length, and at the heights the shortcuts compare
/// with (whole and half millimetres, which the stock reaches exactly).
fn sweep_move(r: &mut Rng) -> (Vec3, Vec3) {
    let levels = [0.0, -0.5, -1.0, -2.0, -4.0, -6.0, -9.5, -10.0, -12.0, 1.0];
    let z = |r: &mut Rng| {
        if r.next() < 0.6 {
            r.pick(&levels)
        } else {
            r.range(-11.0, 2.0)
        }
    };
    let a = v(r.range(-4.0, 24.0), r.range(-4.0, 20.0), z(r));
    let kind = r.next();
    let b = if kind < 0.15 {
        v(r.range(-4.0, 24.0), a.y, a.z)
    } else if kind < 0.3 {
        v(a.x, r.range(-4.0, 20.0), z(r))
    } else if kind < 0.4 {
        v(a.x, a.y, z(r))
    } else if kind < 0.45 {
        a
    } else {
        let len = if r.next() < 0.8 { 3.0 } else { 25.0 };
        v(
            a.x + r.range(-len, len),
            a.y + r.range(-len, len),
            if r.next() < 0.5 { a.z } else { z(r) },
        )
    };
    (a, b)
}

#[test]
fn the_sweep_is_its_reference_bit_for_bit() {
    for (n, cutter) in cutters().iter().enumerate() {
        let mut rng = Rng(0x9E37_79B9_7F4A_7C15 ^ n as u64);
        let (mut fast, mut plain) = (stock(), stock());
        for k in 0..1500u32 {
            let (a, b) = sweep_move(&mut rng);
            let grow = if k % 7 == 0 { 0.005 } else { 0.0 };
            let s = seg(a, b);
            let got = fast.cut(cutter, &s, k + 1, grow).unwrap();
            let want = plain.cut_reference(cutter, &s, k + 1, grow).unwrap();
            assert_eq!(got, want, "cutter {n}, move {k}: {a} to {b}");
        }
        assert_eq!(bits(&fast), bits(&plain), "cutter {n}");
        // The moves did cut: the comparison is not of two untouched stocks.
        let cut = bits(&fast).iter().filter(|c| c.1 != 0).count();
        assert!(cut > 10_000, "cutter {n}: {cut} cells cut");
    }
}

/// The tri-dexel stock of the sweep test's box at 0.1 mm, or a cylinder along X in it, whose Z
/// rays end at their chord.
fn tri_stock(round: bool) -> TriDexel {
    let shape = if round {
        StockShape::Cylinder {
            base: v(0.0, 8.0, -5.0),
            axis: pathcraft_geom::UnitVec3::X,
            radius: 5.0,
            length: 20.0,
        }
    } else {
        StockShape::Box {
            min: v(0.0, 0.0, -10.0),
            max: v(20.0, 16.0, 0.0),
        }
    };
    TriDexel::from_stock_capped(&shape, &Resolution { cell: 0.1 }, 3.0, 64_000_000, &[], 64)
        .unwrap()
}

#[test]
fn the_tri_dexel_sweep_is_its_reference_bit_for_bit_on_one_and_four_threads() {
    for round in [false, true] {
        for (n, cutter) in cutters().iter().enumerate() {
            let mut rng = Rng(0xD1B5_4A32_D192_ED03 ^ n as u64);
            let moves: Vec<(PoseSegment, f64)> = (0..600u32)
                .map(|k| {
                    let (a, b) = sweep_move(&mut rng);
                    (seg(a, b), if k % 7 == 0 { 0.005 } else { 0.0 })
                })
                .collect();
            let mut plain = tri_stock(round);
            let want: Vec<_> = moves
                .iter()
                .map(|(s, grow)| plain.cut_reference(cutter, s, *grow).unwrap())
                .collect();
            for threads in [1, 4] {
                let (fast, got) = par::with_threads(threads, || {
                    let mut fast = tri_stock(round);
                    let got: Vec<_> = moves
                        .iter()
                        .map(|(s, grow)| fast.cut(cutter, s, *grow).unwrap())
                        .collect();
                    (fast, got)
                })
                .unwrap();
                for (k, (g, w)) in got.iter().zip(&want).enumerate() {
                    assert_eq!(
                        g, w,
                        "round {round}, cutter {n}, {threads} threads, move {k}"
                    );
                }
                assert!(
                    fast == plain,
                    "round {round}, cutter {n}, {threads} threads: stock"
                );
            }
            // The moves did cut, along all three directions.
            let cut = want.iter().filter(|c| c.contact.cells > 0).count();
            assert!(cut > 30, "round {round}, cutter {n}: {cut} moves cut");
            // A necked cutter's flutes cut under stock they do not reach the top of (#41), so
            // the two-piece chords and the Z rays' hollows are held to the reference too.
            if cutter.shank_radius() < cutter.radius() {
                let under = want.iter().filter(|c| c.undercut.is_some()).count();
                assert!(under > 10, "round {round}, cutter {n}: {under} undercuts");
            }
            assert!(
                plain.side.x_mm3 > 100.0 && plain.side.y_mm3 > 100.0,
                "{:?}",
                plain.side
            );
        }
    }
}

/// A bumpy sheet over [0, 20] × [0, 16]: heights between −3 and −1, triangles of about 1 mm.
fn bumpy() -> (Mesh, impl Fn(f64, f64) -> f64) {
    let f =
        |x: f64, y: f64| -2.0 + pathcraft_geom::m::sin(0.7 * x) * pathcraft_geom::m::cos(0.9 * y);
    let (nx, ny) = (21usize, 17usize);
    let mut verts = Vec::new();
    for j in 0..ny {
        for i in 0..nx {
            verts.push(v(i as f64, j as f64, f(i as f64, j as f64)));
        }
    }
    let mut tris = Vec::new();
    for j in 0..ny - 1 {
        for i in 0..nx - 1 {
            let k = (j * nx + i) as u32;
            let w = nx as u32;
            tris.push([k, k + 1, k + w + 1]);
            tris.push([k, k + w + 1, k + w]);
        }
    }
    (Mesh::new(verts, tris).unwrap(), f)
}

#[test]
fn the_exact_check_is_its_reference_on_every_move() {
    let (mesh, f) = bumpy();
    let part = ExactPart::new(&mesh);
    let tol = tolerances().gouge_mm;
    for (n, cutter) in cutters().iter().enumerate() {
        let mut rng = Rng(0xD1B5_4A32_D192_ED03 ^ n as u64);
        let (mut found, mut clear) = (0, 0);
        // A cone's reference costs about 0.8 s a move in the dev profile (every triangle in
        // the box, each by bisection with GJK), so the cones take fewer moves.
        let moves = if cutter.cone().is_some() { 40 } else { 300 };
        for k in 0..moves {
            // Near the surface: from 2.5 mm above it (clear of the bumps around) to 0.3 mm inside, a share of them within a
            // few hundredths of touching, where the answer turns on `tol`.
            let gap = |r: &mut Rng| {
                if r.next() < 0.5 {
                    r.range(-0.03, 0.05)
                } else {
                    r.range(-0.3, 2.5)
                }
            };
            let (x, y) = (rng.range(-2.0, 22.0), rng.range(-2.0, 18.0));
            let a = v(x, y, f(x, y) + gap(&mut rng));
            let b = match k % 4 {
                0 => a,
                1 => v(a.x + rng.range(-4.0, 4.0), a.y, a.z),
                _ => {
                    let (bx, by) = (a.x + rng.range(-4.0, 4.0), a.y + rng.range(-4.0, 4.0));
                    v(bx, by, f(bx, by) + gap(&mut rng))
                }
            };
            let s = seg(a, b);
            let got = part.gouge(cutter, &s, tol).unwrap();
            let want = part.gouge_reference(cutter, &s, tol).unwrap();
            assert_eq!(got, want, "cutter {n}, move {k}: {a} to {b}");
            match got {
                Some(_) => found += 1,
                None => clear += 1,
            }
        }
        // Both answers occur often: neither path is tested on one side only.
        assert!(
            found > moves / 10 && clear > moves / 10,
            "cutter {n}: {found} gouges, {clear} clear"
        );
    }
}

/// What the shortcut leaves out, the reference computes as no gouge: for single triangles
/// placed around a cutter, `out_of_reach` implies a depth of at most `tol`, and it does leave
/// out most of the triangles that are clear of the cutter.
#[test]
fn a_triangle_out_of_reach_has_no_depth_above_the_tolerance() {
    let tol = tolerances().gouge_mm;
    for (n, cutter) in cutters().iter().enumerate() {
        let mut rng = Rng(0xA076_1D64_78BD_642F ^ n as u64);
        let (mut pruned, mut kept_clear) = (0, 0);
        for k in 0..4000 {
            let c = v(
                rng.range(-5.0, 5.0),
                rng.range(-5.0, 5.0),
                rng.range(-3.0, 3.0),
            );
            let p = |r: &mut Rng| {
                v(
                    c.x + r.range(-1.0, 1.0),
                    c.y + r.range(-1.0, 1.0),
                    c.z + r.range(-0.6, 0.6),
                )
            };
            let tri = [p(&mut rng), p(&mut rng), p(&mut rng)];
            let mesh = Mesh::new(tri.to_vec(), vec![[0, 1, 2]]).unwrap();
            let part = ExactPart::new(&mesh);
            let a = v(
                rng.range(-3.0, 3.0),
                rng.range(-3.0, 3.0),
                rng.range(-1.0, 1.0),
            );
            let b = if k % 3 == 0 {
                a
            } else {
                v(
                    a.x + rng.range(-3.0, 3.0),
                    a.y + rng.range(-3.0, 3.0),
                    a.z + rng.range(-0.5, 0.5),
                )
            };
            let reference = part.gouge_reference(cutter, &seg(a, b), tol).unwrap();
            // The tip-inside case does not arise: one triangle encloses nothing.
            if out_of_reach(&tri, a, b, cutter, tol) {
                pruned += 1;
                assert_eq!(reference, None, "cutter {n}, case {k}");
            } else if reference.is_none() {
                kept_clear += 1;
            }
        }
        assert!(pruned > 500, "cutter {n}: only {pruned} left out");
        assert!(
            pruned > kept_clear,
            "cutter {n}: {pruned} left out, {kept_clear} computed for nothing"
        );
    }
}
