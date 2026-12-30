//! The tri-dexel stock for cylinder stock and any fixed tool axis (M6.7; oracle.md §2 step 3,
//! `TriDexel`): volumes against closed forms, a slot cut along +Y against the same slot cut
//! along +Z, the order-dependent observations measured along the tool axis, and the rapid
//! contact over a box in machine coordinates.

use pathcraft_geom::Pose;
use pathcraft_geom::UnitVec3;
use pathcraft_geom::Vec3;
use pathcraft_oracle::Resolution;
use pathcraft_oracle::StockShape;
use pathcraft_oracle::fk::PoseSegment;
use pathcraft_oracle::profile::CutterShape;
use pathcraft_oracle::tridexel::TriDexel;

const CELL: f64 = 0.25;

fn v(x: f64, y: f64, z: f64) -> Vec3 {
    Vec3::new(x, y, z)
}

fn model(shape: StockShape, margin: f64) -> TriDexel {
    TriDexel::from_stock_capped(
        &shape,
        &Resolution { cell: CELL },
        margin,
        50_000_000,
        &[],
        256,
    )
    .expect("a model")
}

fn flat(r: f64, flute: f64) -> CutterShape {
    CutterShape::Flat {
        radius: r,
        flute_length: flute,
        shank_radius: r,
    }
}

fn seg(a: Vec3, b: Vec3, u: UnitVec3) -> PoseSegment {
    PoseSegment {
        from: Pose::new(a, u),
        to: Pose::new(b, u),
    }
}

/// The volume each ray family holds (mm³): Z, X, Y.
fn volumes(t: &TriDexel) -> [f64; 3] {
    let g = t.grid;
    let area = g.cell * g.cell;
    let len = |iv: Vec<[f32; 2]>| iv.iter().map(|i| f64::from(i[1] - i[0])).sum::<f64>();
    let mut out = [0.0; 3];
    for j in 0..g.ny {
        for i in 0..g.nx {
            out[0] += len(t.z_ray(i, j)) * area;
        }
    }
    for k in 0..t.zl.nz {
        for j in 0..g.ny {
            out[1] += len(t.x_ray(j, k)) * area;
        }
        for i in 0..g.nx {
            out[2] += len(t.y_ray(i, k)) * area;
        }
    }
    out
}

/// Cylinder stock: every ray starts with its chord through the cylinder, so each family holds
/// πr²L within the lattice's sampling of the round boundary (a ring one cell wide).
#[test]
fn cylinder_stock_holds_its_volume_in_every_direction() {
    let (r, l) = (10.0, 40.0);
    let t = model(
        StockShape::Cylinder {
            base: v(0.0, 0.0, 0.0),
            axis: UnitVec3::X,
            radius: r,
            length: l,
        },
        3.0,
    );
    let want = std::f64::consts::PI * r * r * l;
    let bound = 2.0 * std::f64::consts::PI * r * l * CELL;
    for (n, got) in volumes(&t).into_iter().enumerate() {
        assert!(
            (got - want).abs() < bound,
            "family {n}: {got} vs {want} ± {bound}"
        );
    }
    // Hostile cylinders are errors, not panics.
    for (radius, length) in [(0.0, 10.0), (-1.0, 10.0), (5.0, 0.0), (f64::NAN, 1.0)] {
        let r = TriDexel::from_stock_capped(
            &StockShape::Cylinder {
                base: Vec3::ZERO,
                axis: UnitVec3::X,
                radius,
                length,
            },
            &Resolution { cell: CELL },
            3.0,
            50_000_000,
            &[],
            256,
        );
        assert!(r.is_err(), "{radius} {length}");
    }
}

/// A slot cut with the tool along +Y (an index of 90°) into the face y = 10 of a bar is the
/// slot cut with the tool along +Z into the face z = 10 of the same bar turned: the band
/// |z| ≤ 3 (|y| ≤ 3) to a depth of 3 over the bar's 40 mm, 720 mm³, in every ray family.
#[test]
fn a_slot_along_y_matches_the_slot_along_z() {
    let bar = StockShape::Box {
        min: v(0.0, -10.0, -10.0),
        max: v(40.0, 10.0, 10.0),
    };
    let c = flat(3.0, 20.0);
    let mut ty = model(bar, 3.0);
    let cy = ty
        .cut(
            &c,
            &seg(v(-5.0, 7.0, 0.0), v(45.0, 7.0, 0.0), UnitVec3::Y),
            0.0,
        )
        .expect("a cut");
    let mut tz = model(bar, 3.0);
    let cz = tz
        .cut(
            &c,
            &seg(v(-5.0, 0.0, 7.0), v(45.0, 0.0, 7.0), UnitVec3::Z),
            0.0,
        )
        .expect("a cut");
    let full = 40.0 * 20.0 * 20.0;
    let want = 720.0;
    let bound = 2.0 * 40.0 * CELL * 3.0 + 1e-6;
    for (n, (gy, gz)) in volumes(&ty).into_iter().zip(volumes(&tz)).enumerate() {
        assert!(
            (full - gy - want).abs() < bound,
            "+Y family {n}: removed {}",
            full - gy
        );
        assert!(
            (full - gz - want).abs() < bound,
            "+Z family {n}: removed {}",
            full - gz
        );
    }
    // The observations along the tool axis: 3 mm deep, nothing below the start, the same as
    // the +Z path's.
    assert!(
        (cy.contact.max_depth - 3.0).abs() < 1e-6,
        "{:?}",
        cy.contact
    );
    assert!(
        (cz.contact.max_depth - 3.0).abs() < 1e-6,
        "{:?}",
        cz.contact
    );
    assert_eq!(cy.below_start, None);
    assert_eq!(cz.below_start, None);
    assert!(cy.contact.cells > 0 && cy.changed.is_some());
}

/// Below the start along u, and the shank: a move along +Y that goes 1 mm deeper than it
/// starts removes material below its start; a tool with 2 mm of flute cutting 3 mm deep has
/// 1 mm of material against its shank.
#[test]
fn below_start_and_shank_are_measured_along_the_tool_axis() {
    let bar = StockShape::Box {
        min: v(0.0, -10.0, -10.0),
        max: v(40.0, 10.0, 10.0),
    };
    let mut t = model(bar, 3.0);
    let ramp = t
        .cut(
            &flat(3.0, 20.0),
            &seg(v(-5.0, 8.0, 0.0), v(20.0, 7.0, 0.0), UnitVec3::Y),
            0.0,
        )
        .expect("a cut");
    assert!(ramp.below_start.is_some(), "{ramp:?}");
    let mut t = model(bar, 3.0);
    let short = t
        .cut(
            &flat(3.0, 2.0),
            &seg(v(-5.0, 7.0, 0.0), v(45.0, 7.0, 0.0), UnitVec3::Y),
            0.0,
        )
        .expect("a cut");
    let s = short.shank.expect("shank contact");
    assert!((s[2] - 1.0).abs() < 1e-6, "{s:?}");
}

/// A ray that only touches the shank's chord at the wall a pass before left is not shank
/// contact: a slot along +Y in two passes, the first 5.5 mm deep, the second 9 mm deep with
/// 7.5 mm of flute. Above the second pass's flutes the first pass removed everything within the
/// shank's radius; the rays across the slot end exactly at its walls, where the shank's chord
/// ends too (a zero-length overlap, reported 1.375 mm deep before).
#[test]
fn a_shank_that_touches_the_slot_walls_is_not_contact() {
    let bar = StockShape::Box {
        min: v(0.0, -10.0, -10.0),
        max: v(40.0, 10.0, 10.0),
    };
    let mut t = model(bar, 3.0);
    let tool = flat(3.0, 7.5);
    let first = t
        .cut(
            &tool,
            &seg(v(-5.0, 4.5, 0.0), v(45.0, 4.5, 0.0), UnitVec3::Y),
            0.0,
        )
        .expect("a cut");
    assert_eq!(first.shank, None, "{first:?}");
    let second = t
        .cut(
            &tool,
            &seg(v(-5.0, 1.0, 0.0), v(45.0, 1.0, 0.0), UnitVec3::Y),
            0.0,
        )
        .expect("a cut");
    assert_eq!(second.shank, None, "{second:?}");
    // 1.5 mm of flute short of the first pass's floor: real contact, 1 mm.
    let mut t = model(bar, 3.0);
    let short = flat(3.0, 2.5);
    t.cut(
        &short,
        &seg(v(-5.0, 4.5, 0.0), v(45.0, 4.5, 0.0), UnitVec3::Y),
        0.0,
    )
    .expect("a cut");
    let s = t
        .cut(
            &short,
            &seg(v(-5.0, 1.0, 0.0), v(45.0, 1.0, 0.0), UnitVec3::Y),
            0.0,
        )
        .expect("a cut")
        .shank
        .expect("shank contact");
    assert!((s[2] - 1.0).abs() < 1e-6, "{s:?}");
    // Near the touch rule's limit (review of #601, R1): a flute that puts the shank 0.01 mm
    // below the first pass's floor (y = 4.5; the second pass's tip at 1.0, 3.49 mm of flute)
    // meets 0.01 mm of material, which is contact.
    let mut t = model(bar, 3.0);
    let nearly = flat(3.0, 3.49);
    t.cut(
        &nearly,
        &seg(v(-5.0, 4.5, 0.0), v(45.0, 4.5, 0.0), UnitVec3::Y),
        0.0,
    )
    .expect("a cut");
    let s = t
        .cut(
            &nearly,
            &seg(v(-5.0, 1.0, 0.0), v(45.0, 1.0, 0.0), UnitVec3::Y),
            0.0,
        )
        .expect("a cut")
        .shank
        .expect("shank contact 0.01 mm deep");
    assert!((s[2] - 0.01).abs() < 1e-5, "{s:?}");
}

/// The same two passes with the slot slanted, its floor rising from z = −3.7 to 3.7 along the
/// bar (review of #601, N1): the walls' f32 ends no longer equal the shank chord's f64 ends
/// exactly, so an overlap of rounding length met the shank and read as 1.375 mm of contact.
/// Overlaps shorter than the f32 rounding of their ends plus the search accuracy are a touch.
#[test]
fn a_shank_that_touches_slanted_slot_walls_is_not_contact() {
    let bar = StockShape::Box {
        min: v(0.0, -10.0, -10.0),
        max: v(40.0, 10.0, 10.0),
    };
    let tool = flat(3.0, 7.5);
    let mut t = model(bar, 3.0);
    let first = t
        .cut(
            &tool,
            &seg(v(-5.0, 4.5, -3.7), v(45.0, 4.5, 3.7), UnitVec3::Y),
            0.0,
        )
        .expect("a cut");
    assert_eq!(first.shank, None, "{first:?}");
    let second = t
        .cut(
            &tool,
            &seg(v(-5.0, 1.0, -3.7), v(45.0, 1.0, 3.7), UnitVec3::Y),
            0.0,
        )
        .expect("a cut");
    assert_eq!(second.shank, None, "{second:?}");
}

/// A +Z plunge through a tunnel a cut along +Y left (review of #601, N3): the Z rays in the
/// slot's band |z| ≤ 3 are two intervals, [−10, −3] and [3, 10]. A plunge of a 3 mm flat
/// cutter to z = −6 removes 10 mm from each (7 above the tunnel, 3 below it), not the 16 mm from
/// the top that a single interval from the bottom would lose: about π·9·10 ≈ 283 mm³, 10 mm
/// deep.
#[test]
fn a_plunge_through_a_tunnel_removes_what_is_there() {
    let bar = StockShape::Box {
        min: v(0.0, -10.0, -10.0),
        max: v(40.0, 10.0, 10.0),
    };
    let c = flat(3.0, 30.0);
    let mut t = model(bar, 3.0);
    t.cut(
        &c,
        &seg(v(-5.0, 0.0, 0.0), v(45.0, 0.0, 0.0), UnitVec3::Y),
        0.0,
    )
    .expect("a cut");
    let plunge = t
        .cut(
            &c,
            &seg(v(20.0, 5.0, 12.0), v(20.0, 5.0, -6.0), UnitVec3::Z),
            0.0,
        )
        .expect("a cut");
    let want = std::f64::consts::PI * 9.0 * 10.0;
    // The lattice samples the disc's boundary: a ring one cell wide, 10 mm high.
    let ring = 2.0 * std::f64::consts::PI * 3.0 * CELL * 10.0;
    let got = plunge.contact.removed_volume;
    assert!((got - want).abs() < ring, "{got} against {want}");
    assert!(
        (plunge.contact.max_depth - 10.0).abs() < 1e-4,
        "{:?}",
        plunge.contact
    );
}

/// Cylinder stock too thin for the lattice (review of #601, N7): a bar 0.1 mm in diameter at a
/// cell of 0.25 mm, its axis midway between the rays (0.125 mm from each), misses a whole
/// family of rays, and the model refuses it as `unsupported`
/// instead of holding no material.
#[test]
fn cylinder_stock_too_thin_for_the_lattice_is_unsupported() {
    let thin = StockShape::Cylinder {
        base: v(0.0, 0.25, 0.25),
        axis: UnitVec3::X,
        radius: 0.05,
        length: 40.0,
    };
    let e =
        TriDexel::from_stock_capped(&thin, &Resolution { cell: CELL }, 0.0, 50_000_000, &[], 256)
            .expect_err("too thin");
    assert_eq!(e.code, pathcraft_oracle::code::UNSUPPORTED, "{e:?}");
}

/// The +Z path on cylinder stock (review of #601, N6): a bar of radius 10 along X faced at
/// z = 7 by +Z passes loses the circular segment above the cut along its 40 mm,
/// (100 acos 0.7 − 7√51)·40 ≈ 1182 mm³, in every ray family within the lattice's sampling.
#[test]
fn the_plus_z_path_cuts_cylinder_stock() {
    let bar = StockShape::Cylinder {
        base: v(0.0, 0.0, 0.0),
        axis: UnitVec3::X,
        radius: 10.0,
        length: 40.0,
    };
    let mut t = model(bar, 3.0);
    let before = volumes(&t);
    let c = flat(3.0, 20.0);
    for y in [-10.0, -5.0, 0.0, 5.0, 10.0] {
        t.cut(&c, &seg(v(-5.0, y, 7.0), v(45.0, y, 7.0), UnitVec3::Z), 0.0)
            .expect("a pass");
    }
    let after = volumes(&t);
    let want = (100.0 * pathcraft_geom::m::acos(0.7) - 7.0 * 51f64.sqrt()) * 40.0;
    for n in 0..3 {
        let removed = before[n] - after[n];
        assert!(
            (removed - want).abs() < 0.05 * want,
            "family {n}: {removed} against {want}"
        );
    }
}

/// An oblique axis end to end (review of #601, N6): a flat cutter of radius 3 standing with its
/// tip at the bar's centre and its axis along (0, 1, 1)/√2 removes the half-cylinder up to the
/// faces y = 10 and z = 10. Along the line through a point w of the disc it reaches
/// √2·(10 − max(w_y, w_z)), so the volume is √2·(10·9π − 4·27/(3√2)) = √2·90π − 36 ≈ 363.9 mm³,
/// in every ray family within the lattice's sampling.
#[test]
fn an_oblique_axis_removes_the_closed_form() {
    let bar = StockShape::Box {
        min: v(0.0, -10.0, -10.0),
        max: v(40.0, 10.0, 10.0),
    };
    let mut t = model(bar, 3.0);
    let before = volumes(&t);
    let u = UnitVec3::new(v(0.0, 1.0, 1.0)).expect("a direction");
    t.cut(
        &flat(3.0, 30.0),
        &seg(v(20.0, 0.0, 0.0), v(20.0, 0.0, 0.0), u),
        0.0,
    )
    .expect("a cut");
    let after = volumes(&t);
    let want = 2f64.sqrt() * 90.0 * std::f64::consts::PI - 36.0;
    for n in 0..3 {
        let removed = before[n] - after[n];
        assert!(
            (removed - want).abs() < 0.05 * want,
            "family {n}: {removed} against {want}"
        );
    }
}

/// A nearly +Z axis end to end (review of #601, N6): a slot cut with the axis tilted 1e-9 rad,
/// past `ALIGNED`, takes the general sweep, and removes what the +Z path removes for the same
/// slot at exactly +Z, in every ray family within a thousandth.
#[test]
fn a_nearly_plus_z_axis_matches_the_plus_z_path() {
    let bar = StockShape::Box {
        min: v(0.0, -10.0, -10.0),
        max: v(40.0, 10.0, 10.0),
    };
    let c = flat(3.0, 20.0);
    let a = v(-5.0, 0.0, 7.0);
    let b = v(45.0, 0.0, 7.0);
    let mut exact = model(bar, 3.0);
    let full = volumes(&exact);
    exact.cut(&c, &seg(a, b, UnitVec3::Z), 0.0).expect("a cut");
    let mut tilted = model(bar, 3.0);
    let t = 1e-9;
    let u = UnitVec3::new(v(pathcraft_geom::m::sin(t), 0.0, pathcraft_geom::m::cos(t)))
        .expect("a direction");
    tilted.cut(&c, &seg(a, b, u), 0.0).expect("a cut");
    let (ve, vt) = (volumes(&exact), volumes(&tilted));
    for n in 0..3 {
        let (re, rt) = (full[n] - ve[n], full[n] - vt[n]);
        assert!(re > 0.0, "family {n}: the slot removes material");
        assert!(
            (re - rt).abs() <= 1e-3 * re,
            "family {n}: +Z {re}, tilted {rt}"
        );
    }
}

/// Rapid contact over the box a move spans in machine coordinates: at +Y with the machine's
/// axes as the workpiece's, a rapid 2 mm off the face y = 10 is clear and one 0.5 mm into it
/// touches, 0.5 mm deep; a turned frame turns the box.
#[test]
fn rapid_contact_over_the_machine_box() {
    let bar = StockShape::Box {
        min: v(0.0, -10.0, -10.0),
        max: v(40.0, 10.0, 10.0),
    };
    let t = model(bar, 3.0);
    let c = flat(3.0, 20.0);
    let frame = [v(1.0, 0.0, 0.0), v(0.0, 1.0, 0.0), v(0.0, 0.0, 1.0)];
    let clear = t
        .rapid_contact_frame(
            &c,
            &seg(v(-5.0, 12.0, 0.0), v(45.0, 12.0, 0.0), UnitVec3::Y),
            frame,
            0.0005,
        )
        .expect("a check");
    assert_eq!(clear.cells, 0);
    let into = t
        .rapid_contact_frame(
            &c,
            &seg(v(-5.0, 9.5, 0.0), v(45.0, 9.5, 0.0), UnitVec3::Y),
            frame,
            0.0005,
        )
        .expect("a check");
    assert!(into.cells > 0);
    let w = into.worst.expect("a worst point");
    assert!((w[2] - 0.5).abs() < 1e-6, "{w:?}");
    // The dog-leg: a rapid from beside the bar to over it, lowering on the way, is judged at
    // its lowest corner, inside the stock.
    let dog = t
        .rapid_contact_frame(
            &c,
            &seg(v(-8.0, 9.0, 0.0), v(20.0, 12.0, 0.0), UnitVec3::Y),
            frame,
            0.0005,
        )
        .expect("a check");
    assert!(dog.cells > 0);
    // A turned frame turns the box (review of #601, N6): a rapid along the workpiece's X at
    // y = 12 is clear with the machine's axes as the workpiece's, but with them turned 45°
    // about Z the machine moves its X and Y apart, and the box reaches y = 7: 3 mm deep.
    let along = seg(v(15.0, 12.0, 0.0), v(25.0, 12.0, 0.0), UnitVec3::Y);
    let straight = t
        .rapid_contact_frame(&c, &along, frame, 0.0005)
        .expect("a check");
    assert_eq!(straight.cells, 0);
    let h = std::f64::consts::FRAC_1_SQRT_2;
    let turned = [v(h, h, 0.0), v(-h, h, 0.0), v(0.0, 0.0, 1.0)];
    let skew = t
        .rapid_contact_frame(&c, &along, turned, 0.0005)
        .expect("a check");
    assert!(skew.cells > 0);
    let w = skew.worst.expect("a worst point");
    assert!((w[2] - 3.0).abs() < 1e-6, "{w:?}");
    // A frame that is not finite and orthonormal is an error, never a silent pass (review of
    // #601, N4).
    let nan = [v(f64::NAN, 0.0, 0.0), v(0.0, 1.0, 0.0), v(0.0, 0.0, 1.0)];
    let zero = [v(0.0, 0.0, 0.0); 3];
    let sheared = [v(1.0, 0.0, 0.0), v(0.1, 1.0, 0.0), v(0.0, 0.0, 1.0)];
    for bad in [nan, zero, sheared] {
        let e = t
            .rapid_contact_frame(&c, &along, bad, 0.0005)
            .expect_err("a bad frame");
        assert_eq!(e.code, pathcraft_oracle::code::INVALID_INPUT, "{bad:?}");
    }
}

/// A segment whose tool axis turns is `unsupported_axis_mode`, never a guess: the verifier
/// sweeps a turning move in pieces at fixed axes (M7.6, `rotary_feed.rs`).
#[test]
fn a_turning_axis_is_unsupported_axis_mode() {
    let bar = StockShape::Box {
        min: v(0.0, -10.0, -10.0),
        max: v(40.0, 10.0, 10.0),
    };
    let mut t = model(bar, 3.0);
    let turning = PoseSegment {
        from: Pose::new(v(0.0, 12.0, 0.0), UnitVec3::Y),
        to: Pose::new(v(0.0, 0.0, 12.0), UnitVec3::Z),
    };
    let e = t.cut(&flat(3.0, 20.0), &turning, 0.0).expect_err("refused");
    assert_eq!(e.code, pathcraft_oracle::code::UNSUPPORTED_AXIS_MODE);
}

/// Cost of the general path (for M6.20's baseline, not a gate): a slot and a facing pass along
/// +Y on a 100 × 100 × 50 mm block at the corpus cell (0.05 mm). Run with `--ignored`.
#[test]
#[ignore]
#[allow(clippy::disallowed_methods)] // a measurement printed for people, never an output path
fn tilted_sweep_cost() {
    let block = StockShape::Box {
        min: v(0.0, 0.0, 0.0),
        max: v(100.0, 50.0, 100.0),
    };
    let res = Resolution { cell: 0.05 };
    let mut t = TriDexel::from_stock_capped(&block, &res, 3.0, 16_000_000, &[0.1, 0.2], 256)
        .expect("a model");
    let c = flat(3.0, 20.0);
    let start = std::time::Instant::now();
    t.cut(
        &c,
        &seg(v(-5.0, 47.0, 50.0), v(105.0, 47.0, 50.0), UnitVec3::Y),
        0.0,
    )
    .expect("a slot");
    let slot = start.elapsed();
    let start = std::time::Instant::now();
    let mut z = 2.0;
    while z <= 98.0 {
        t.cut(
            &c,
            &seg(v(-5.0, 48.0, z), v(105.0, 48.0, z), UnitVec3::Y),
            0.0,
        )
        .expect("a pass");
        z += 4.0;
    }
    let facing = start.elapsed();
    println!(
        "tilted sweep at cell {}: {} rays; slot (110 mm) {:?}; facing (25 passes of 110 mm) {:?}",
        t.grid.cell,
        t.rays(),
        slot,
        facing
    );
    // An oblique axis (review of #601, N5): no lattice ray runs along or across it, so every
    // ray takes the nested searches. A 50 mm slot at 45° in the same block at 0.25 mm.
    let mut t = TriDexel::from_stock_capped(
        &block,
        &Resolution { cell: 0.25 },
        3.0,
        16_000_000,
        &[],
        256,
    )
    .expect("a model");
    let u = UnitVec3::new(v(0.0, 1.0, 1.0)).expect("a direction");
    let start = std::time::Instant::now();
    t.cut(&c, &seg(v(25.0, 45.0, 45.0), v(75.0, 45.0, 45.0), u), 0.0)
        .expect("an oblique slot");
    println!(
        "oblique sweep at cell {}: {} rays; slot (50 mm at 45°) {:?}",
        t.grid.cell,
        t.rays(),
        start.elapsed()
    );
}

/// The +Z path's `line_chord` on ramping moves is never shorter than the swept chords (review
/// of #601, after the general sweep's bracket fix): it bisects the stretch to its outer end,
/// where the cutter's half chord is NaN, before golden searches of `lower` and `upper`. Those
/// are strictly monotone or convex on a ramp, with no flat stretch for the search's tie rule to
/// follow, and a NaN comparison moves the search away from that end. Pinned against a brute
/// force over 200 000 tip positions, for flat and ball cutters, descending, ascending and
/// skew ramps, rays from below the start to above it.
#[test]
fn line_chord_is_never_short_on_a_ramp() {
    use pathcraft_oracle::tridexel::line_chord;
    // Brute force: the union of the X chords of a flat or ball cutter over dense tip samples.
    let section = |c: &CutterShape, h: f64| -> Option<f64> {
        if h < 0.0 {
            return None;
        }
        match *c {
            CutterShape::Ball { radius: r, .. } => Some(if h >= r {
                r
            } else {
                (r * r - (r - h) * (r - h)).sqrt()
            }),
            _ => Some(c.radius()),
        }
    };
    let cutters = [
        flat(3.0, 30.0),
        CutterShape::Ball {
            radius: 3.0,
            flute_length: 30.0,
            shank_radius: 3.0,
        },
    ];
    let mut worst = 0.0f64;
    let mut n = 0;
    for c in &cutters {
        for (a, b) in [
            (v(-5.0, 0.0, 10.0), v(45.0, 0.0, 0.0)),
            (v(45.0, 0.0, 10.0), v(-5.0, 0.0, 0.0)),
            (v(-5.0, 0.0, 0.0), v(45.0, 0.0, 10.0)),
            (v(-5.0, -2.0, 10.0), v(45.0, 3.0, 0.0)),
            (v(0.0, -10.0, 10.0), v(10.0, 10.0, 2.0)),
            (v(20.0, 0.0, 10.0), v(21.0, 0.0, -2.0)),
        ] {
            for y0 in [-2.9, -1.0, 0.0, 0.5, 2.0, 2.99] {
                for z0 in [-1.0, 1.0, 3.0, 5.0, 7.0, 9.5] {
                    let got = line_chord(c, a, b, y0, z0);
                    let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
                    for k in 0..=200_000 {
                        let t = k as f64 / 200_000.0;
                        let p = a + (b - a) * t;
                        let Some(rad) = section(c, z0 - p.z) else {
                            continue;
                        };
                        let dy = (y0 - p.y).abs();
                        if dy > rad {
                            continue;
                        }
                        let w = (rad * rad - dy * dy).sqrt();
                        lo = lo.min(p.x - w);
                        hi = hi.max(p.x + w);
                    }
                    if lo > hi {
                        continue;
                    }
                    n += 1;
                    let (gl, gh) = got.unwrap_or((f64::INFINITY, f64::NEG_INFINITY));
                    let short = (gl - lo).max(hi - gh).max(0.0);
                    assert!(
                        short <= 1e-6,
                        "{c:?} a {a:?} b {b:?} y0 {y0} z0 {z0}: {got:?} against ({lo}, {hi})"
                    );
                    worst = worst.max(short);
                }
            }
        }
    }
    assert!(n > 300, "{n} cases with a chord");
    assert!(worst <= 1e-6);
}

/// Whether `q` lies in the solid a necked cutter with the axis `u` sweeps from `a` to `b`, by
/// sampling the move (#41): within its flutes (above the lower envelope, at most the flute length
/// along `u` above the tip) or its shank (within the shank's radius, above the flutes).
fn in_necked(c: &CutterShape, u: Vec3, a: Vec3, b: Vec3, q: Vec3) -> bool {
    let (fl, rs) = (c.flute_length(), c.shank_radius());
    let n = 4000;
    (0..=n).any(|i| {
        let p = a + (b - a) * (f64::from(i) / f64::from(n));
        let w = q - p;
        let h = w.dot(u);
        let radial = (w - u * h).length();
        let flutes =
            pathcraft_oracle::profile::height(c, radial).is_some_and(|e| e <= h && h <= fl);
        flutes || (radial <= rs && h >= fl)
    })
}

/// A necked cutter at axes other than +Z (#41, oracle.md §2 step 3, "A necked cutter"): 2 mm
/// flutes of a 6 mm cutter on a 2 mm neck, along X through a bar, at the axis +Y (the rays
/// along and across it) and at an oblique axis (the general searches). Away from the solid's
/// boundary every sampled lattice point is material on its X, Y and Z rays alike, and exactly
/// where it lies outside the swept solid by the sampling test; some points beside the flutes,
/// under stock that stays, are cut.
#[test]
fn a_necked_cutter_at_a_turned_axis_leaves_the_stock_above_its_flutes() {
    let bar = StockShape::Box {
        min: v(0.0, -10.0, -10.0),
        max: v(40.0, 10.0, 10.0),
    };
    let c = CutterShape::Flat {
        radius: 3.0,
        flute_length: 2.0,
        shank_radius: 1.0,
    };
    let oblique = UnitVec3::new(v(0.0, 1.0, 1.0)).expect("a direction");
    for (u, a, b) in [
        (UnitVec3::Y, v(5.0, 6.0, 0.0), v(35.0, 6.0, 0.0)),
        (oblique, v(5.0, 4.0, 4.0), v(35.0, 4.0, 4.0)),
    ] {
        let mut t = model(bar, 3.0);
        t.cut(&c, &seg(a, b, u), 0.0).expect("a cut");
        let g = t.grid;
        let uv = u.get();
        let near = |iv: &[[f32; 2]], q: f64| {
            iv.iter()
                .any(|&[l, h]| (f64::from(l) - q).abs() < 2e-3 || (f64::from(h) - q).abs() < 2e-3)
        };
        let holds = |iv: &[[f32; 2]], q: f64| {
            iv.iter()
                .any(|&[l, h]| f64::from(l) <= q && q <= f64::from(h))
        };
        let (mut checked, mut hollow) = (0u64, 0u64);
        for k in (0..t.zl.nz).step_by(2) {
            let z = t.cz(k);
            for j in (0..g.ny).step_by(2) {
                let xr = t.x_ray(j, k);
                for i in (0..g.nx).step_by(2) {
                    let (x, y) = (g.cx(i), g.cy(j));
                    if !((0.5..=39.5).contains(&x)
                        && (-9.5..=9.5).contains(&y)
                        && (-9.5..=9.5).contains(&z))
                    {
                        continue;
                    }
                    let (zr, yr) = (t.z_ray(i, j), t.y_ray(i, k));
                    if near(&xr, x) || near(&yr, y) || near(&zr, z) {
                        continue;
                    }
                    let (inx, iny, inz) = (holds(&xr, x), holds(&yr, y), holds(&zr, z));
                    assert!(
                        inx == inz && iny == inz,
                        "{u:?}: point {x} {y} {z}: x {inx} y {iny} z {inz}"
                    );
                    let q = v(x, y, z);
                    let cut = in_necked(&c, uv, a, b, q);
                    assert_eq!(inz, !cut, "{u:?}: point {x} {y} {z}");
                    checked += 1;
                    // Beside the flutes, past the neck, under the stock above them.
                    let w = q - a;
                    let h = w.dot(uv);
                    let radial = (w - uv * h - v(1.0, 0.0, 0.0) * (w - uv * h).x).length();
                    if cut && radial > 1.5 && h < 2.0 {
                        hollow += 1;
                    }
                }
            }
        }
        assert!(checked > 1000, "{u:?}: {checked}");
        assert!(hollow > 0, "{u:?}: no point beside the flutes was cut");
    }
}

/// Every ray of the stock, family by family, as f32 bits.
fn all_rays(t: &TriDexel) -> Vec<u32> {
    let g = t.grid;
    let mut out = Vec::new();
    let mut push = |iv: Vec<[f32; 2]>| {
        out.push(iv.len() as u32);
        out.extend(iv.iter().flat_map(|i| [i[0].to_bits(), i[1].to_bits()]));
    };
    for j in 0..g.ny {
        for i in 0..g.nx {
            push(t.z_ray(i, j));
        }
    }
    for k in 0..t.zl.nz {
        for j in 0..g.ny {
            push(t.x_ray(j, k));
        }
        for i in 0..g.nx {
            push(t.y_ray(i, k));
        }
    }
    out
}

/// The tilted sweep finds its chords on every core and cuts the rays in order on one (M7.21):
/// the stock and the contact it reports are the same bit for bit on one thread and on four.
#[test]
fn the_tilted_sweep_is_the_same_on_one_thread_and_on_four() {
    let run = || {
        let bar = StockShape::Box {
            min: v(0.0, -10.0, -10.0),
            max: v(40.0, 10.0, 10.0),
        };
        let mut t = model(bar, 3.0);
        let before = all_rays(&t);
        let u = UnitVec3::new(v(0.0, 0.5, 1.0)).expect("a direction");
        let mut found = Vec::new();
        for (a, b) in [
            (v(5.0, -3.0, 7.0), v(35.0, 2.0, 7.5)),
            (v(35.0, 2.0, 7.5), v(20.0, 6.0, 6.0)),
        ] {
            let c = t.cut(&flat(3.0, 30.0), &seg(a, b, u), 0.0).expect("a cut");
            found.push(format!("{c:?}"));
        }
        let after = all_rays(&t);
        assert_ne!(before, after, "the moves cut the stock");
        (after, found)
    };
    let one = pathcraft_oracle::par::with_threads(1, run).expect("one thread");
    let four = pathcraft_oracle::par::with_threads(4, run).expect("four threads");
    assert!(
        one.1.iter().any(|c| c.contains("removed_volume")),
        "{:?}",
        one.1
    );
    assert_eq!(one, four);
}
