//! Finishing leftover measured normal to the part's surface (D54, oracle.md §2 step 4): a ball
//! raster on planes from flat to 75° leaves the same normal cusp on every slope when its
//! stepover keeps the spacing along the surface fixed, and the oracle reports that cusp as
//! `scallop_mm` with full coverage, where the axial measure counted it `1 / cos θ` higher. The
//! relaxation is exact, not wider: a layer just past `scallop_max + tol.leftover` normal to
//! the surface is still unexpected leftover.

mod common;
use common::*;
use pathcraft_geom::m;
use pathcraft_mesh::Mesh;
use pathcraft_oracle::code;
use pathcraft_oracle::verify;
use pathcraft_tool::Cutter;

const R: f64 = 3.0;

fn ball_tool() -> pathcraft_tool::Tool {
    let mut t = flat_tool(1, 2.0 * R);
    t.cutter = Cutter::Ball { d: 2.0 * R };
    // Long enough for the uncut stock beside a deep pass on the 75° plane.
    t.flute_length = 60.0;
    t.stickout = 80.0;
    t.gauge_length = 100.0;
    t
}

/// The plane the part's top lies on, rising in +Y at `deg`: `z = tan θ·(y − 10) − 10`.
fn plane(t: f64, y: f64) -> f64 {
    t * (y - 10.0) - 10.0
}

/// A box over x ∈ [−10, 30], y ∈ [−10, 20] from z = −100 up to the plane.
fn sloped_block(t: f64) -> Mesh {
    let (x0, x1, y0, y1, zb) = (-10.0, 30.0, -10.0, 20.0, -100.0);
    let c = |i: usize| {
        let x = if i & 1 == 0 { x0 } else { x1 };
        let y = if i & 2 == 0 { y0 } else { y1 };
        v(x, y, if i & 4 == 0 { zb } else { plane(t, y) })
    };
    let verts = (0..8).map(c).collect();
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
    Mesh::new(verts, tris).unwrap()
}

/// A raster along X over the plane, passes stepped by `s` in Y from y = 10 down to y = −4 (each
/// pass a step down the slope, so no move climbs into the plane), the ball touching the plane
/// (its tip `R / cos θ − R` above it), raised by `lift(y)` mm along Z. Coordinates carry five
/// decimals: at three, rounding alone moves a pass 1.3e-4 mm off a 75° plane.
fn raster(t: f64, s: f64, lift: &dyn Fn(f64) -> f64) -> Vec<String> {
    let c = 1.0 / (1.0 + t * t).sqrt();
    let tip = |y: f64| plane(t, y) + R / c - R + lift(y);
    let f = |x: f64| format!("{x:.5}");
    let mut body = vec![
        "G0 X-5 Y10".to_owned(),
        format!("G1 Z{} F300", f(tip(10.0))),
    ];
    let n = (14.0 / s).round() as usize;
    let mut right = true;
    for k in 0..=n {
        let y = 10.0 - k as f64 * s;
        if k > 0 {
            body.push(format!("G1 Y{} F1000", f(y)));
            body.push(format!("G1 Z{} F300", f(tip(y))));
        }
        body.push(format!("G1 X{} F1000", if right { "25" } else { "-5" }));
        right = !right;
    }
    body.push("G0 Z5".to_owned());
    body
}

fn sloped_input(t: f64) -> pathcraft_oracle::VerifyInput {
    let mut inp = input(sloped_block(t), v(0.0, 0.0, -60.0), v(20.0, 6.0, 0.0));
    inp.tools.insert(1, ball_tool());
    inp
}

#[test]
fn a_ball_raster_leaves_the_same_normal_cusp_on_every_slope_and_covers_it() {
    // Stepover s = cos θ: the passes lie 1.0 mm apart along the surface, so the cusp normal to
    // it is R − √(R² − 0.5²) = 0.041960 mm on every slope (oracle.md §4); along Z it stands
    // 1 / cos θ higher (0.162 mm at 75°).
    let half = 0.5;
    let h_n = R - (R * R - half * half).sqrt();
    let tol = tolerances();
    let cell = tol.cell_mm;
    for deg in [0.0f64, 30.0, 60.0, 75.0] {
        let th = deg.to_radians();
        let (c, t) = (m::cos(th), m::tan(th));
        let mut inp = sloped_input(t);
        inp.expect.scallop_max = 0.045;
        let r = verify(&text(&program(&raster(t, c, &|_| 0.0))), &inp);
        assert!(r.pass, "{deg}°: {:?}", blocks(&r));
        assert_eq!(r.count(code::GOUGE), 0, "{deg}°");
        assert_eq!(
            r.count(code::UNEXPECTED_LEFTOVER),
            0,
            "{deg}°: {:?}",
            r.findings
        );
        assert_eq!(r.metrics.coverage_pct, 100.0, "{deg}°");
        // The analytic band of oracle.md §3, measured along Z and scaled by cos θ: a cusp
        // between cell centres is under-measured by at most its slope across the cusp (a
        // sphere's where two meet, less the plane's) × half a cell.
        let ny = (R * R - half * half).sqrt();
        let slope = |side: f64| {
            let (py, pz) = (
                side * half * c + ny * m::sin(th),
                -side * half * m::sin(th) - ny * c,
            );
            (-py / pz) + t
        };
        let mm = slope(1.0).abs().max(slope(-1.0).abs());
        let lo = h_n - (mm * cell / 2.0 + tol.scallop_abs_mm) * c;
        let hi = h_n + tol.scallop_abs_mm * c;
        let s = r.metrics.scallop_mm.expect("scallop for a ball");
        println!("{deg}°: scallop_mm {s:.6} (normal), true {h_n:.6}, band [{lo:.6}, {hi:.6}]");
        assert!((lo..=hi).contains(&s), "{deg}°: {s} outside [{lo}, {hi}]");
    }
}

#[test]
fn a_layer_just_past_the_limit_normal_to_the_surface_is_still_leftover() {
    // On a 60° slope, a fine raster (0.1 mm along the surface: a cusp of 4.2e-4 mm) raised
    // over y ∈ [2, 4] so that it leaves a layer of normal thickness d there. The limit is
    // scallop_max + tol.leftover = 0.03 mm normal to the surface, plus what the achievable
    // surface excuses on a slope: its cells are widened by h = cell·√2/2 (oracle.md §2 step 4),
    // which on a plane at slope θ lifts it h·tan θ above the target, h·sin θ normal to it
    // (0.031 mm at 60°).
    let th = 60.0f64.to_radians();
    let (c, t) = (m::cos(th), m::tan(th));
    let tol = tolerances();
    let mut inp = sloped_input(t);
    inp.expect.scallop_max = 0.01;
    let slack = inp.expect.scallop_max + tol.leftover_mm;
    let widened = tol.cell_mm * std::f64::consts::SQRT_2 / 2.0 * m::sin(th);
    let cusp = R - (R * R - 0.05f64 * 0.05).sqrt();
    let band = |d: f64| move |y: f64| if (2.0..=4.0).contains(&y) { d / c } else { 0.0 };
    let run = |d: f64| verify(&text(&program(&raster(t, 0.1 * c, &band(d)))), &inp);
    // Just inside the slack: covered, measured as it is, although along Z the layer stands
    // d / cos θ = 2·d above the part, past the limit (the axial measure reported it).
    let d = slack - 0.002 - cusp;
    assert!(d / c > slack);
    let r = run(d);
    assert!(r.pass, "{:?}", blocks(&r));
    assert_eq!(r.count(code::UNEXPECTED_LEFTOVER), 0, "{:?}", r.findings);
    assert_eq!(r.metrics.coverage_pct, 100.0);
    let s = r.metrics.scallop_mm.unwrap();
    assert!(
        (s - (d + cusp)).abs() < 1e-3,
        "scallop_mm {s} vs layer {}",
        d + cusp
    );
    // Past the slack but within the widening: excused by the achievable surface, as before
    // this change (then h·tan θ along Z).
    let r = run(slack + widened / 2.0);
    assert_eq!(r.count(code::UNEXPECTED_LEFTOVER), 0, "{:?}", r.findings);
    // Just past both: reported, with its height along Z above the achievable surface, which
    // stands h·tan θ above the part.
    let d = slack + widened + 0.005;
    let r = run(d);
    assert!(r.count(code::UNEXPECTED_LEFTOVER) >= 1, "{:?}", r.findings);
    assert!(r.metrics.coverage_pct < 100.0);
    let axial = r.metrics.max_leftover_mm;
    let want = (d - widened) / c;
    assert!(
        (axial - want).abs() < 0.01,
        "max_leftover_mm {axial} vs {want}"
    );
}
