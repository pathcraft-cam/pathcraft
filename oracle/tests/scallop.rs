//! Ball-end scallops against known answers (oracle.md §4): a raster on a flat floor, on a slope
//! (effective stepover `s / cos θ`), and on the hemisphere R25 with a ball R3, where the swept
//! ball's lower envelope has a closed form, so every cell is checked, not only the cusps. The
//! measured scallop must lie in the analytic band of oracle.md §3:
//! `h_true − m·cell/2 − e − 1e-4 ≤ h_meas ≤ h_true + 1e-4`, with `m` the slope of the stock
//! above the surface at the cusp and `e` the sag of the program's chords (0 for straight passes).

mod common;
use common::*;
use pathcraft_geom::Pose;
use pathcraft_geom::UnitVec3;
use pathcraft_geom::Vec3;
use pathcraft_geom::m;
use pathcraft_oracle::StockShape;
use pathcraft_oracle::fk::PoseSegment;
use pathcraft_oracle::heightmap::Heightmap;
use pathcraft_oracle::heightmap::StockModel;
use pathcraft_oracle::profile::CutterShape;

const R: f64 = 3.0;

fn ball() -> CutterShape {
    CutterShape::Ball {
        radius: R,
        flute_length: 40.0,
        shank_radius: R,
    }
}

fn sq(x: f64) -> f64 {
    x * x
}

fn seg(a: Vec3, b: Vec3) -> PoseSegment {
    PoseSegment {
        from: Pose::new(a, UnitVec3::Z),
        to: Pose::new(b, UnitVec3::Z),
    }
}

fn stock(min: Vec3, max: Vec3) -> Heightmap {
    let t = tolerances();
    Heightmap::from_stock(
        &StockShape::Box { min, max },
        &pathcraft_oracle::Resolution::owner(&t),
        R,
        t.cell_cap,
        &t.cell_coarsening_mm,
    )
    .unwrap()
}

/// The largest `h − surface` over the cells in the box, with its cell centre.
fn measured(
    hm: &Heightmap,
    x: (f64, f64),
    y: (f64, f64),
    surface: &dyn Fn(f64, f64) -> f64,
) -> (f64, f64, f64) {
    let g = hm.grid;
    let mut best = (f64::NEG_INFINITY, 0.0, 0.0);
    for j in 0..g.ny {
        for i in 0..g.nx {
            let (cx, cy) = (g.cx(i), g.cy(j));
            if cx < x.0 || cx > x.1 || cy < y.0 || cy > y.1 {
                continue;
            }
            let h = hm.cell(i, j).unwrap().0 as f64;
            let d = h - surface(cx, cy);
            if d > best.0 {
                best = (d, cx, cy);
            }
        }
    }
    best
}

fn band(what: &str, h_meas: f64, h_true: f64, m: f64, sag: f64) {
    let cell = tolerances().cell_mm;
    let lo = h_true - m * cell / 2.0 - sag - 1e-4;
    let hi = h_true + 1e-4;
    println!("{what}: measured {h_meas:.6} mm, true {h_true:.6} mm, band [{lo:.6}, {hi:.6}]");
    assert!(
        (lo..=hi).contains(&h_meas),
        "{what}: {h_meas} outside [{lo}, {hi}]"
    );
}

#[test]
fn ball_scallop_on_a_flat_floor_is_in_the_band() {
    // Passes along X at stepover s on the floor z = −1; with the passes on cell centres the
    // cusps fall on cell centres too (s a whole number of cells).
    let s = 1.0;
    let h_true = R - (R * R - sq(s / 2.0)).sqrt();
    // The stock's slope across the cusp: one sphere's at s/2 from its centre.
    let m = (s / 2.0) / (R * R - sq(s / 2.0)).sqrt();
    for (what, y0) in [("cusp on a centre", 0.025), ("cusp off centres", 0.037)] {
        let mut hm = stock(v(0.0, 0.0, -5.0), v(20.0, 10.0, 0.0));
        for k in 0..10 {
            let y = y0 + k as f64 * s;
            hm.cut(
                &ball(),
                &seg(v(-4.0, y, -1.0), v(24.0, y, -1.0)),
                k + 1,
                0.0,
            )
            .unwrap();
        }
        let (h, _, _) = measured(&hm, (4.0, 16.0), (y0 + 1.0, y0 + 8.0), &|_, _| -1.0);
        band(what, h, h_true, m, 0.0);
        if y0 == 0.025 {
            // On a centre the cusp is measured exactly (f32 heights).
            assert!((h - h_true).abs() < 2e-6, "{h} vs {h_true}");
        }
    }
}

#[test]
fn ball_scallop_on_a_slope_uses_the_effective_stepover() {
    // The plane z = −1 − y·tan θ, passes along X stepped by s in Y (perpendicular to the
    // slope): along the surface they are s / cos θ apart, so the scallop is
    // (R − √(R² − (s / 2cos θ)²)) normal to the plane, that over cos θ vertically.
    let s = 1.0;
    for deg in [10.0f64, 20.0, 35.0] {
        let th = deg.to_radians();
        let (c, t) = (m::cos(th), m::tan(th));
        let plane = |_x: f64, y: f64| -1.0 - y * t;
        let half = s / (2.0 * c);
        let h_true = (R - (R * R - half * half).sqrt()) / c;
        let mut hm = stock(v(0.0, 0.0, -12.0), v(20.0, 10.0, 0.0));
        for k in 0..10 {
            let y = 0.025 + k as f64 * s;
            // The ball touches the plane: its centre is R from it, so the tip sits
            // R / cos θ − R above the plane's height under the centre.
            let z = plane(0.0, y) + R / c - R;
            hm.cut(&ball(), &seg(v(-4.0, y, z), v(24.0, y, z)), k + 1, 0.0)
                .unwrap();
        }
        // The stock's slope above the plane across the cusp: a sphere's slope where two of
        // them meet, less the plane's.
        let ny = (R * R - half * half).sqrt();
        let m_sphere = |side: f64| {
            // The cusp point in the sphere's frame: half a spacing along the plane, ny below the
            // centre along the normal; its slope dz/dy on the sphere, less the plane's −tan θ.
            let (py, pz) = (
                side * half * c + ny * m::sin(th),
                side * half * (-m::sin(th)) - ny * c,
            );
            (-py / pz) + t
        };
        let mm = m_sphere(1.0).abs().max(m_sphere(-1.0).abs());
        // Only between the passes: each ball touches the plane R·sin θ uphill of its centre,
        // and beyond the last contact the flank of the last ball has no cusp.
        let last_contact = 0.025 + 9.0 * s - R * m::sin(th);
        let (h, _, _) = measured(&hm, (4.0, 16.0), (1.025, last_contact), &plane);
        band(&format!("slope {deg}°"), h, h_true, mm, 0.0);
    }
}

#[test]
fn ball_raster_on_the_hemisphere_matches_the_closed_form_cell_by_cell() {
    // Hemisphere of radius 25 about the origin, a ball of radius 3 riding on it: its centre
    // on the sphere of radius P = 28. A raster pass in the plane y = y_k moves the centre on
    // the circle of radius Q_k = √(P² − y_k²) there; the ball's lower envelope over a column
    // (x, y) is then the inner surface of the torus around that circle,
    // z = √((Q_k − w)² − x²) with w = √(R² − (y − y_k)²), and the stock is the lowest over the
    // passes. The program's passes are chords of length ≤ 0.05 mm (sag ≤ 1.2e-5 mm).
    let (rho, p) = (25.0f64, 28.0f64);
    let s = 1.0;
    let ys: Vec<f64> = (-3..=3).map(|k| 0.025 + k as f64 * s).collect();
    let mut hm = stock(v(-8.0, -6.0, 15.0), v(8.0, 6.0, 26.0));
    let n = 200;
    let mut tag = 1;
    let mut sag = 0.0f64;
    for &y in &ys {
        let q = (p * p - y * y).sqrt();
        let tip = |x: f64| v(x, y, (q * q - x * x).sqrt() - R);
        for k in 0..n {
            let (x0, x1) = (
                -5.0 + 10.0 * k as f64 / n as f64,
                -5.0 + 10.0 * (k + 1) as f64 / n as f64,
            );
            let len = (tip(x1) - tip(x0)).length();
            sag = sag.max(len * len / (8.0 * q));
            hm.cut(&ball(), &seg(tip(x0), tip(x1)), tag, 0.0).unwrap();
            tag += 1;
        }
    }
    let envelope = |x: f64, y: f64| -> f64 {
        let mut z = f64::INFINITY;
        for &yk in &ys {
            let dy = y - yk;
            if dy.abs() > R {
                continue;
            }
            let (q, w) = ((p * p - yk * yk).sqrt(), (R * R - dy * dy).sqrt());
            let r_in = q - w;
            if r_in > x.abs() {
                z = z.min((r_in * r_in - x * x).sqrt());
            }
        }
        z
    };
    let part = |x: f64, y: f64| (rho * rho - x * x - y * y).sqrt();
    // Every interior cell: within the chords' sag below the closed form, never above it.
    let g = hm.grid;
    let mut cells = 0;
    for j in 0..g.ny {
        for i in 0..g.nx {
            let (x, y) = (g.cx(i), g.cy(j));
            if x.abs() > 1.5 || y.abs() > 2.0 {
                continue;
            }
            let h = hm.cell(i, j).unwrap().0 as f64;
            let want = envelope(x, y);
            assert!(
                h <= want + 2e-5 && h >= want - sag - 2e-5,
                "({x}, {y}): {h} vs {want} (sag {sag})"
            );
            cells += 1;
        }
    }
    assert!(cells > 3000, "{cells}");
    // The scallop: its true height from the closed form sampled finely, its slope there.
    let (mut h_true, mut at) = (f64::NEG_INFINITY, (0.0, 0.0));
    let k = 400;
    for a in 0..=k {
        for b in 0..=k {
            let (x, y) = (
                -1.5 + 3.0 * a as f64 / k as f64,
                -2.0 + 4.0 * b as f64 / k as f64,
            );
            let d = envelope(x, y) - part(x, y);
            if d > h_true {
                h_true = d;
                at = (x, y);
            }
        }
    }
    let dd = 1e-4;
    let f = |x: f64, y: f64| envelope(x, y) - part(x, y);
    let m = ((f(at.0, at.1 + dd) - f(at.0, at.1)) / dd)
        .abs()
        .max(((f(at.0, at.1) - f(at.0, at.1 - dd)) / dd).abs())
        .max(((f(at.0 + dd, at.1) - f(at.0, at.1)) / dd).abs());
    let (h, _, _) = measured(&hm, (-1.5, 1.5), (-2.0, 2.0), &part);
    band("hemisphere R25, ball R3, stepover 1.0", h, h_true, m, sag);
}
