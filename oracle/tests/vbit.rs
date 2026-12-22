//! Cone cutters (V-bit, chamfer mill, engraver; roadmap M5.2, oracle.md §2 and §4): the
//! oracle's own profile and tool reading, analytic V-groove width and depth on the 0.01 mm
//! cells, the exact depth against closed forms, and injected faults (a groove too deep, too
//! wide, off its path) that the oracle must report.

mod common;
use common::*;
use pathcraft_geom::Pose;
use pathcraft_geom::UnitVec3;
use pathcraft_geom::Vec3;
use pathcraft_geom::m;
use pathcraft_mesh::Mesh;
use pathcraft_oracle::StockShape;
use pathcraft_oracle::code;
use pathcraft_oracle::exact::ExactPart;
use pathcraft_oracle::fk::PoseSegment;
use pathcraft_oracle::heightmap::Grid;
use pathcraft_oracle::heightmap::Heightmap;
use pathcraft_oracle::heightmap::RapidSweep;
use pathcraft_oracle::profile::CutterShape;
use pathcraft_oracle::profile::ToolModel;
use pathcraft_oracle::profile::height;
use pathcraft_oracle::verify;
use pathcraft_tool::Cutter;
use pathcraft_tool::Tool;

fn cone_tool(number: u32, cutter: Cutter) -> Tool {
    Tool {
        number,
        name: format!("{} T{number}", cutter.kind_name()),
        cutter,
        measured_d: None,
        flute_length: 10.0,
        shank_d: 6.0,
        stickout: 20.0,
        gauge_length: 40.0,
        flutes: 1,
        center_cutting: true,
        max_ramp_angle: None,
        holder: vec![],
    }
}

fn vbit(angle: f64, tip_d: f64) -> Cutter {
    Cutter::Vbit {
        d: 6.0,
        angle,
        tip_d,
    }
}

fn shape(c: Cutter) -> CutterShape {
    ToolModel::from_tool(&cone_tool(1, c)).unwrap().shape
}

fn seg(a: Vec3, b: Vec3) -> PoseSegment {
    PoseSegment {
        from: Pose::new(a, UnitVec3::Z),
        to: Pose::new(b, UnitVec3::Z),
    }
}

fn tan_half(angle: f64) -> f64 {
    m::tan(m::deg_to_rad(angle / 2.0))
}

#[test]
fn the_cone_profile_is_the_closed_form_convex_and_nondecreasing() {
    for (c, a, t) in [
        (vbit(60.0, 0.0), 0.0, tan_half(60.0)),
        (vbit(90.0, 0.2), 0.1, 1.0),
        (
            Cutter::Chamfer {
                d: 6.0,
                angle: 90.0,
                tip_d: 1.0,
            },
            0.5,
            1.0,
        ),
        (
            Cutter::Engraver {
                d: 3.0,
                angle: 30.0,
                tip_flat: 0.1,
            },
            0.05,
            tan_half(30.0),
        ),
    ] {
        let s = shape(c);
        let r = s.radius();
        let mut prev = (0.0, 0.0);
        for k in 0..=1000 {
            let rho = r * k as f64 / 1000.0;
            let h = height(&s, rho).unwrap();
            let want = ((rho - a).max(0.0) / t).min((r - a) / t);
            assert!((h - want).abs() < 1e-9, "{c:?} at {rho}: {h} vs {want}");
            assert!(h >= prev.1, "nondecreasing");
            if k >= 2 {
                // Convex: the slope never falls.
                assert!(h - prev.1 >= prev.1 - prev.0 - 1e-12, "convex at {rho}");
            }
            prev = (prev.1, h);
        }
        assert_eq!(height(&s, r + 1e-9), None);
    }
    // A 90° cone's depth is exactly half its width.
    assert_eq!(height(&shape(vbit(90.0, 0.0)), 1.5), Some(1.5));
}

#[test]
fn cone_tool_data_is_read_by_the_oracle_with_its_own_checks() {
    for bad in [
        vbit(0.0, 0.0),
        vbit(180.0, 0.0),
        vbit(f64::NAN, 0.0),
        vbit(60.0, -0.1),
        vbit(60.0, 6.0),
        Cutter::Engraver {
            d: f64::INFINITY,
            angle: 30.0,
            tip_flat: 0.1,
        },
    ] {
        assert!(ToolModel::from_tool(&cone_tool(1, bad)).is_err(), "{bad:?}");
    }
    let mut measured = cone_tool(2, vbit(60.0, 0.0));
    measured.measured_d = Some(5.9);
    let e = ToolModel::from_tool(&measured).unwrap_err();
    assert!(e.contains("measured diameter"), "{e}");
    // Through verify the bad tool is a blocking `invalid_input`.
    let mut inp = input(
        box_mesh(v(0.0, 0.0, -5.0), v(20.0, 20.0, 0.0)),
        v(0.0, 0.0, -5.0),
        v(20.0, 20.0, 0.0),
    );
    inp.tools.insert(2, measured);
    let r = verify(&text(&program(&[])), &inp);
    assert!(!r.pass);
    assert!(r.count(code::INVALID_INPUT) > 0, "{:?}", blocks(&r));
}

/// A fine-cell tile around the origin: 0.01 mm cells.
fn tile(stock: StockShape) -> Heightmap {
    let g = Grid {
        cell: 0.01,
        i0: -200,
        j0: -200,
        nx: 400,
        ny: 400,
    };
    Heightmap::tile(&stock, g).unwrap()
}

fn plate() -> StockShape {
    StockShape::Box {
        min: v(-2.0, -2.0, -5.0),
        max: v(2.0, 2.0, 0.0),
    }
}

/// A groove cut along X at `y = 0.005` (a row of fine cell centres) and depth `d`: every cell
/// of the cross-section at `x = 0.005` is `−d + profile(|y − 0.005|)` to f32 rounding, the
/// deepest is `−d`, and the width at the surface is `tip + 2 d tan θ` to one cell.
#[test]
fn a_v_groove_has_the_analytic_depth_and_width_on_the_fine_cells() {
    for (c, angle, tip) in [
        (vbit(60.0, 0.0), 60.0, 0.0),
        (vbit(90.0, 0.0), 90.0, 0.0),
        (
            Cutter::Engraver {
                d: 3.0,
                angle: 30.0,
                tip_flat: 0.1,
            },
            30.0,
            0.1,
        ),
        (
            Cutter::Chamfer {
                d: 6.0,
                angle: 90.0,
                tip_d: 0.4,
            },
            90.0,
            0.4,
        ),
    ] {
        for d in [0.1, 0.3, 0.5] {
            let s = shape(c);
            let mut hm = tile(plate());
            let yc = 0.005;
            hm.cut(&s, &seg(v(-1.5, yc, -d), v(1.5, yc, -d)), 1, 0.0)
                .unwrap();
            let i = 200; // x = 0.005
            let (mut lowered, mut deepest) = (0usize, 0.0f64);
            for j in 0..400 {
                let y = hm.grid.cy(j);
                let h = hm.cell(i, j).unwrap().0 as f64;
                let want = (-d + height(&s, (y - yc).abs()).unwrap_or(f64::INFINITY)).min(0.0);
                assert!((h - want).abs() < 1e-6, "{c:?} d {d} y {y}: {h} vs {want}");
                if h < -1e-6 {
                    lowered += 1;
                }
                deepest = deepest.min(h);
            }
            assert!((deepest + d).abs() < 1e-6, "depth {deepest} vs {d}");
            let width = tip + 2.0 * d * tan_half(angle);
            let measured = lowered as f64 * 0.01;
            assert!(
                (measured - width).abs() <= 0.01 + 1e-9,
                "{c:?} d {d}: width {measured} vs {width}"
            );
        }
    }
}

/// The exact depth of a cone against closed forms.
#[test]
fn the_exact_depth_of_a_cone_matches_closed_forms() {
    let part = box_mesh(v(0.0, 0.0, -5.0), v(10.0, 10.0, 0.0));
    let ex = ExactPart::new(&part);
    let s = shape(vbit(60.0, 0.0));
    // The tip 0.2 mm below the top face: the tip inside the solid, 0.2 deep.
    let c = v(5.0, 5.0, -0.2);
    let g = ex.gouge(&s, &seg(c, c), 0.0).unwrap().unwrap();
    assert!((g.depth - 0.2).abs() < 1e-6, "{g:?}");
    // The top face alone: its points 0.2 above the tip, deepest on the axis, 0.2 sin 30° = 0.1
    // from the flank.
    let tri = [v(0.0, 0.0, 0.0), v(10.0, 0.0, 0.0), v(0.0, 10.0, 0.0)];
    let d = pathcraft_oracle::exact::depth_cone(&tri, v(2.0, 2.0, -0.2), &s);
    assert!((d - 0.1).abs() < 1e-6, "{d}");
    // A vertical wall at x = 0, the axis 0.5 mm from it: its deepest point lies on the line
    // toward the axis, at r = 0.5, where the depth is max_z min(z, −0.5 cos 30° + z sin 30°,
    // R − 0.5, L − z).
    let wall = [v(0.0, -10.0, -10.0), v(0.0, 10.0, -10.0), v(0.0, 0.0, 10.0)];
    let d = pathcraft_oracle::exact::depth_cone(&wall, v(0.5, 0.0, 0.0), &s);
    let (cos, sin) = (m::cos(m::deg_to_rad(30.0)), m::sin(m::deg_to_rad(30.0)));
    let mut want = f64::NEG_INFINITY;
    for k in 0..=100_000 {
        let z = 10.0 * k as f64 / 100_000.0;
        want = want.max(z.min(-0.5 * cos + z * sin).min(3.0 - 0.5).min(10.0 - z));
    }
    assert!((d - want).abs() < 1e-4, "{d} vs {want}");
}

/// A block 20 × 20 × 5 with a sharp V-groove along X: `angle`, `depth` deep, at `y`.
fn grooved_block(y: f64, depth: f64, angle: f64) -> Mesh {
    let half = depth * tan_half(angle);
    // Section in (y, z), counter-clockwise seen from +X.
    let sec = [
        (0.0, -5.0),
        (y, -5.0),
        (20.0, -5.0),
        (20.0, 0.0),
        (y + half, 0.0),
        (y, -depth),
        (y - half, 0.0),
        (0.0, 0.0),
    ];
    let n = sec.len() as u32;
    let mut verts = Vec::new();
    for &x in &[0.0, 20.0] {
        for &(sy, sz) in &sec {
            verts.push(v(x, sy, sz));
        }
    }
    let mut tris: Vec<[u32; 3]> = Vec::new();
    // End caps: fans from the bottom vertex at `y` (index 1), which sees every vertex.
    for k in 0..n {
        let (a, b) = (k, (k + 1) % n);
        if a == 1 || b == 1 {
            continue;
        }
        tris.push([1, b, a]);
        tris.push([n + 1, n + a, n + b]);
    }
    for k in 0..n {
        let (a, b) = (k, (k + 1) % n);
        tris.push([a, b, n + b]);
        tris.push([a, n + b, n + a]);
    }
    Mesh::new(verts, tris).unwrap()
}

fn groove_input(part: Mesh, tool: Cutter) -> pathcraft_oracle::VerifyInput {
    let mut inp = input(part, v(0.0, 0.0, -5.0), v(20.0, 20.0, 0.0));
    inp.tools.clear();
    inp.tools.insert(1, cone_tool(1, tool));
    inp
}

/// One pass along X at `y` and depth `z`, entering and leaving outside the stock.
fn groove_pass(y: f64, z: f64) -> Vec<String> {
    program(&[
        format!("G0 X-4 Y{}", f(y)),
        "G0 Z1".to_owned(),
        format!("G1 Z{} F300", f(z)),
        "G1 X24 F1000".to_owned(),
        "G0 Z5".to_owned(),
    ])
}

fn finders(r: &pathcraft_oracle::Report) -> Vec<String> {
    r.with_code(code::GOUGE)
        .filter_map(|g| g.detail.clone())
        .collect()
}

#[test]
fn a_groove_cut_on_its_path_at_its_depth_passes_and_is_judged_on_fine_cells() {
    let r = verify(
        &text(&groove_pass(10.0, -0.5)),
        &groove_input(grooved_block(10.0, 0.5, 60.0), vbit(60.0, 0.0)),
    );
    assert!(r.pass, "{:?}", blocks(&r));
    assert_eq!(r.count(code::GOUGE), 0);
    assert_eq!(r.metrics.fine_cell_mm, Some(0.01));
    assert!(r.metrics.fine_cells > 0);
}

#[test]
fn a_groove_too_deep_is_a_gouge_of_both_finders() {
    // 0.05 mm too deep: 0.05 · sin 30° = 0.025 mm into the walls, past tol.gouge.
    let lines = groove_pass(10.0, -0.55);
    let r = verify(
        &text(&lines),
        &groove_input(grooved_block(10.0, 0.5, 60.0), vbit(60.0, 0.0)),
    );
    assert!(!r.pass);
    let found = finders(&r);
    assert!(found.iter().any(|d| d == "exact"), "{found:?}");
    assert!(
        found.iter().any(|d| d.starts_with("heightmap")),
        "{found:?}"
    );
    let ex = r
        .with_code(code::GOUGE)
        .find(|g| g.detail.as_deref() == Some("exact"))
        .unwrap();
    assert!((ex.value.unwrap() - 0.025).abs() < 1e-4, "{ex:?}");
    assert_eq!(ex.line, line_of(&lines, "G1 X24 F1000"));
}

#[test]
fn a_groove_off_its_path_is_a_gouge() {
    // 0.05 mm sideways: 0.05 · cos 30° = 0.043 mm into one wall.
    let r = verify(
        &text(&groove_pass(10.05, -0.5)),
        &groove_input(grooved_block(10.0, 0.5, 60.0), vbit(60.0, 0.0)),
    );
    assert!(!r.pass);
    let ex = r
        .with_code(code::GOUGE)
        .find(|g| g.detail.as_deref() == Some("exact"))
        .unwrap();
    assert!(
        (ex.value.unwrap() - 0.05 * m::cos(m::deg_to_rad(30.0))).abs() < 1e-4,
        "{ex:?}"
    );
}

#[test]
fn a_groove_too_wide_is_a_gouge() {
    // A 90° V-bit in the 60° groove at its depth cuts the walls away up to the top.
    let r = verify(
        &text(&groove_pass(10.0, -0.5)),
        &groove_input(grooved_block(10.0, 0.5, 60.0), vbit(90.0, 0.0)),
    );
    assert!(!r.pass);
    assert!(finders(&r).iter().any(|d| d == "exact"));
    assert!(finders(&r).iter().any(|d| d.starts_with("heightmap")));
}

/// The blind spot the fine cells close: a 0.04 mm deep line of a sharp 60° engraver, cut into
/// a plain block halfway between two rows of 0.05 mm cell centres, is 0.046 mm wide and holds
/// no centre of the main grid; on the 0.01 mm cells it is a heightmap gouge.
#[test]
fn a_line_between_the_main_grid_centres_is_found_on_the_fine_cells() {
    let part = box_mesh(v(0.0, 0.0, -5.0), v(20.0, 20.0, 0.0));
    let engraver = Cutter::Engraver {
        d: 3.0,
        angle: 60.0,
        tip_flat: 0.0,
    };
    let r = verify(
        &text(&groove_pass(10.0, -0.04)),
        &groove_input(part, engraver),
    );
    assert!(!r.pass);
    let found = finders(&r);
    assert!(found.iter().any(|d| d == "heightmap 0.01 mm"), "{found:?}");
    assert!(!found.iter().any(|d| d == "heightmap"), "{found:?}");
    let fine = r
        .with_code(code::GOUGE)
        .find(|g| g.detail.as_deref() == Some("heightmap 0.01 mm"))
        .unwrap();
    // The nearest fine centre lies 0.005 mm off the line: 0.04 − 0.005 / tan 30°.
    let want = 0.04 - 0.005 / tan_half(60.0);
    assert!((fine.value.unwrap() - want).abs() < 1e-5, "{fine:?}");
}

/// Past the cell cap the engraving region is judged on the main grid alone, with a warning.
#[test]
fn an_engraving_region_past_the_cap_is_reported_coarsened() {
    let part = box_mesh(v(0.0, 0.0, -5.0), v(100.0, 100.0, -1.0));
    let mut inp = input(part, v(0.0, 0.0, -5.0), v(100.0, 100.0, -1.0));
    inp.tools.clear();
    inp.tools.insert(1, cone_tool(1, vbit(60.0, 0.0)));
    // Feed moves in the air above the stock, 2 mm apart: the region covers the whole plate,
    // more than the 64 M cells of the cap at 0.01 mm.
    let mut body = vec!["G0 X-4 Y0".to_owned(), "G0 Z1".to_owned()];
    let mut y = 0.0;
    let mut right = true;
    while y <= 100.0 {
        body.push(format!("G1 Y{} F1000", f(y)));
        body.push(format!("G1 X{} F1000", if right { "104" } else { "-4" }));
        right = !right;
        y += 2.0;
    }
    let r = verify(&text(&program(&body)), &inp);
    assert!(r.pass, "{:?}", blocks(&r));
    assert!(r.count(code::GRID_COARSENED) > 0);
    assert_eq!(r.metrics.fine_cell_mm, None);
}

/// The opening at one XY for a cone (oracle.md §2, "Opening at one XY"): over a flat top it is
/// the top; beside a vertical wall it is the wall's top less the profile at the distance from
/// the axis to the wall.
#[test]
fn the_opening_of_a_cone_matches_closed_forms() {
    let part = box_mesh(v(0.0, 0.0, -5.0), v(10.0, 10.0, 0.0));
    let ex = ExactPart::new(&part);
    let s = shape(vbit(60.0, 0.0));
    let top = ex.opening(&s, 5.0, 5.0).unwrap().unwrap();
    assert!(top.abs() < 1e-8, "{top}");
    // Axis 1 mm outside the block's x = 10 face: the flank at r = 1 is 1 / tan 30° above the
    // tip, so the tip stops that far below the top.
    let side = ex.opening(&s, 11.0, 5.0).unwrap().unwrap();
    let want = -1.0 / tan_half(60.0);
    assert!((side - want).abs() < 1e-8, "{side} vs {want}");
    // Beyond the radius nothing is in reach.
    assert_eq!(ex.opening(&s, 13.5, 5.0).unwrap(), None);
}

/// An arc engraved with a V-bit on its path in a ring groove passes; the same arc 0.05 mm too
/// deep is a gouge. The arc's chords are swept with the cone grown by the chord error.
#[test]
fn an_arc_engraved_with_a_v_bit_is_judged_with_its_chord_error() {
    let part = box_mesh(v(0.0, 0.0, -5.0), v(20.0, 20.0, 0.0));
    let arc = |z: f64| {
        program(&[
            "G0 X14 Y10".to_owned(),
            "G0 Z1".to_owned(),
            format!("G1 Z{} F300", f(z)),
            "G2 X6 Y10 I-4 J0 F800".to_owned(),
            "G0 Z5".to_owned(),
        ])
    };
    let inp = groove_input(part, vbit(60.0, 0.0));
    // Into a plain block every engraving is a gouge of the exact check, and the report states
    // the chord error.
    let r = verify(&text(&arc(-0.2)), &inp);
    assert!(!r.pass);
    assert!(r.metrics.sweep_error_mm > 0.0);
    let ex = r
        .with_code(code::GOUGE)
        .find(|g| g.detail.as_deref() == Some("exact"))
        .unwrap();
    // The tip 0.2 below the top, the cone grown by the chord error: at least 0.2 deep.
    assert!(ex.value.unwrap() >= 0.2 - 1e-9, "{ex:?}");
    assert!(
        ex.value.unwrap() <= 0.2 + 2.0 * r.metrics.sweep_error_mm + 1e-6,
        "{ex:?}"
    );
    // Above the part the arc touches nothing.
    let r = verify(&text(&arc(0.5)), &inp);
    assert_eq!(r.count(code::GOUGE), 0, "{:?}", blocks(&r));
}

/// A wider fine-cell tile (0.01 mm cells, 8 mm square) over a plate 4 mm either side of the
/// origin.
fn wide_tile() -> Heightmap {
    let g = Grid {
        cell: 0.01,
        i0: -400,
        j0: -400,
        nx: 800,
        ny: 800,
    };
    let stock = StockShape::Box {
        min: v(-4.0, -4.0, -5.0),
        max: v(4.0, 4.0, 0.0),
    };
    Heightmap::tile(&stock, g).unwrap()
}

/// Issue #13, owner decision: a rapid along the tool axis sweeps the cutter's own profile. A
/// rapid straight up (or down) on the groove's line out of the groove the cutter just cut
/// touches nothing; the cylinder of the full radius would have reached into both walls.
#[test]
fn a_rapid_along_the_axis_out_of_its_own_groove_touches_nothing() {
    let noise = tolerances().height_noise_mm;
    let ball = CutterShape::Ball {
        radius: 3.0,
        flute_length: 10.0,
        shank_radius: 3.0,
    };
    let bull = CutterShape::Bull {
        radius: 3.0,
        corner: 1.0,
        flute_length: 10.0,
        shank_radius: 3.0,
    };
    for (s, d) in [
        (shape(vbit(90.0, 0.0)), 2.6),
        (shape(vbit(60.0, 0.2)), 1.0),
        (ball, 1.5),
        (bull, 1.5),
    ] {
        let mut hm = wide_tile();
        // The groove ends off the cell centres: a cell exactly one radius from the end is the
        // rim, which the cut and the sweep may round apart (as with the cylinder).
        let (xe, yc) = (0.0123, 0.005);
        hm.cut(&s, &seg(v(-3.5, yc, -d), v(xe, yc, -d)), 1, 0.0)
            .unwrap();
        let (low, high) = (v(xe, yc, -d), v(xe, yc, 5.0));
        for (a, b) in [(low, high), (high, low)] {
            let rc = hm
                .rapid_contact(&s, &seg(a, b), RapidSweep::ProfileAlongAxis, noise)
                .unwrap();
            assert_eq!(rc.cells, 0, "{s:?} {a} -> {b}: {rc:?}");
            // The cylinder of the full radius reaches into the walls: what the profile fixes.
            let rc = hm
                .rapid_contact(&s, &seg(a, b), RapidSweep::Cylinder, noise)
                .unwrap();
            assert!(rc.cells > 0, "{s:?}");
        }
    }
}

/// The counter-tests of issue #13 (AGENTS.md, a relaxed check): a rapid straight up whose cone
/// grazes a wall just past the noise limit is still reported, one just inside it is not, and a
/// rapid that is not along the tool axis keeps the cylinder and is reported.
#[test]
fn rapids_that_graze_a_wall_or_leave_the_axis_are_still_reported() {
    let noise = tolerances().height_noise_mm;
    let s = shape(vbit(90.0, 0.0));
    let d = 1.0;
    let yc = 0.005;
    let mut hm = wide_tile();
    hm.cut(&s, &seg(v(-3.5, yc, -d), v(3.5, yc, -d)), 1, 0.0)
        .unwrap();
    // The 90° cone moved sideways by `e` reaches `e` vertically into the far wall.
    let up = |e: f64| {
        hm.rapid_contact(
            &s,
            &seg(v(0.005, yc + e, -d), v(0.005, yc + e, 5.0)),
            RapidSweep::ProfileAlongAxis,
            noise,
        )
        .unwrap()
    };
    let past = up(noise + 0.0002);
    assert!(past.cells > 0, "{past:?}");
    let w = past.worst.unwrap();
    assert!((w[2] - (noise + 0.0002)).abs() < 1e-5, "{w:?}");
    assert!(w[1] > yc, "the far wall: {w:?}");
    assert_eq!(up(noise - 0.0002).cells, 0);
    // Not along the axis: the dog-leg box with the cylinder, from the groove's floor.
    for b in [
        v(0.5, yc, 5.0),
        v(0.006, yc, 5.0),
        v(0.005, yc + 0.001, 5.0),
    ] {
        let rc = hm
            .rapid_contact(
                &s,
                &seg(v(0.005, yc, -d), b),
                RapidSweep::ProfileAlongAxis,
                noise,
            )
            .unwrap();
        assert!(rc.cells > 0, "to {b}: {rc:?}");
        // Up to the groove's depth into the walls, as the cylinder measures it.
        assert!(rc.worst.unwrap()[2] > d - 0.02, "to {b}: {rc:?}");
    }
}

/// End to end (the issue's sketch): a V-groove cut, the cutter back along it, and a G0 straight
/// up out of it passes; the same retract with a small XY step is `rapid_contact`.
#[test]
fn a_g0_straight_up_out_of_a_v_groove_passes_and_a_slanted_one_does_not() {
    let retract = |last: &str| {
        program(&[
            "G0 X-4 Y10".to_owned(),
            "G0 Z1".to_owned(),
            "G1 Z-0.5 F300".to_owned(),
            "G1 X24 F1000".to_owned(),
            "G1 X10".to_owned(),
            last.to_owned(),
        ])
    };
    let inp = groove_input(grooved_block(10.0, 0.5, 60.0), vbit(60.0, 0.0));
    let r = verify(&text(&retract("G0 Z5")), &inp);
    assert!(r.pass, "{:?}", blocks(&r));
    assert_eq!(r.count(code::RAPID_CONTACT), 0);
    let lines = retract("G0 X10.5 Z5");
    let r = verify(&text(&lines), &inp);
    assert!(!r.pass);
    let rc = r.with_code(code::RAPID_CONTACT).next().unwrap();
    assert_eq!(rc.line, line_of(&lines, "G0 X10.5 Z5"));
}
