//! `57-ruler-slopes` cuts no slot beside the ruler (M2m.14, D160, D166): the M2m exit criterion
//! "a slope-limited raster on the ruler leaves the stock beside the part uncut", read from the
//! ball's file of its golden program, which `corpus_tests::goldens_match` keeps equal to what
//! `job.run` writes.
//!
//! The bar lies in a stock 6 mm wider on either long side; the rough clears down to the edges'
//! height (z = 2) there. The raster is limited to slopes of 5° to 45°, so by contact (D160) it
//! keeps the passes whose ball touches one of the two sloped faces. Beside the bar the ball
//! touches nothing in the range: a pass kept there rides down to the stock's bottom and cuts a
//! slot along the bar, which is what the owner's ruler showed. Where the ball rolls off the
//! foot of a slope, stock lies beyond the edge, so that pass is left out too (D166). Beyond
//! the bar's two ends the stock ends with the bar: there the ball rolls off over air, which is
//! kept, and below the foot it cuts nothing.

use crate::corpus_tests::RULER;
use crate::corpus_tests::ruler_z;
use pathcraft_geom::m;
use serde_json::Value;

const JOB: &str = "corpus/55-ruler/job.json";
const GOLDEN: &str = "tests/golden/57-ruler-slopes/expected.T2.nc";
/// The 6 mm ball's radius, mm.
const R: f64 = 3.0;

/// The feed moves' end points of a program, in the order cut.
fn feed_points(program: &str) -> Vec<[f64; 3]> {
    let (mut x, mut y, mut z) = (0.0_f64, 0.0_f64, 0.0_f64);
    let mut out = Vec::new();
    for line in program.lines() {
        let word = |c: char| {
            line.split_whitespace()
                .find_map(|w| w.strip_prefix(c).and_then(|v| v.parse::<f64>().ok()))
        };
        x = word('X').unwrap_or(x);
        y = word('Y').unwrap_or(y);
        z = word('Z').unwrap_or(z);
        if line.starts_with("G1 ") {
            out.push([x, y, z]);
        }
    }
    out
}

#[test]
fn the_slope_limited_raster_cuts_no_slot_beside_the_ruler() {
    let root = crate::corpus_tests::root();
    let job: Value =
        serde_json::from_str(&std::fs::read_to_string(root.join(JOB)).unwrap()).unwrap();
    let setup = &job["setups"][2];
    assert_eq!(setup["id"], "slopes");
    // The stock stands 6 mm beside the bar on either long side and ends with it.
    let [l, w, t, s, e] = RULER;
    let corner = |name: &str| -> Vec<f64> {
        setup["stock"]["shape"]["box"][name]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_f64().unwrap())
            .collect()
    };
    assert_eq!(corner("min"), [0.0, -6.0, 0.0]);
    assert_eq!(corner("max"), [l, w + 6.0, t]);
    let finish = &setup["operations"][1];
    assert_eq!(finish["tool"], "ball6");
    let slope = &finish["kind"]["dropcutter"]["slope"];
    assert_eq!(slope["min_deg"].as_f64(), Some(5.0));
    assert_eq!(slope["max_deg"].as_f64(), Some(45.0));
    // The workpiece origin is the stock's corner at its top: the bar's y is the program's
    // less 6, its z the program's plus the thickness.
    let program = std::fs::read_to_string(root.join(GOLDEN)).unwrap();
    let points: Vec<[f64; 3]> = feed_points(&program)
        .into_iter()
        .map(|[x, y, z]| [x, y - 6.0, z + t])
        .collect();
    assert!(points.len() > 1000, "{}", points.len());
    // A ball touching a slope has its tip no lower than where it touches the slope's foot.
    let theta = m::atan2(t - e, s);
    let low = e - R * (1.0 - m::cos(theta));
    let side = R * m::sin(theta);
    let over_stock = |p: &[f64; 3]| (0.0..=l).contains(&p[0]);
    let (mut lowest, mut front, mut back) = (f64::INFINITY, 0usize, 0usize);
    for p in points.iter().filter(|p| over_stock(p)) {
        assert!(
            p[2] >= low - 0.002,
            "the ball's tip at {p:?} lies below the foot of the slopes ({low}): a slot"
        );
        lowest = lowest.min(p[2]);
        // On a slope: the centre lies `side` further out than the place it touches.
        let on = |y: f64| (-side - 0.01..=s - side + 0.01).contains(&y);
        if on(p[1]) && (p[2] - (ruler_z(p[1] + side) - R * (1.0 - m::cos(theta)))).abs() < 0.01 {
            front += 1;
        }
        if on(w - p[1]) && (p[2] - (ruler_z(p[1] - side) - R * (1.0 - m::cos(theta)))).abs() < 0.01
        {
            back += 1;
        }
    }
    // Both slopes are finished, down to their feet: the passes run along the bar, two ends
    // each, 0.5 mm apart across 8 mm of slope.
    assert!(front >= 30 && back >= 30, "{front} {back}");
    // The lowest pass kept touches the slope within one stepover (0.5 mm) of its foot: the pass
    // below it would touch the foot's edge with stock beyond it, and is left out (D166).
    let step_rise = 0.5 * (t - e) / s;
    assert!(lowest < low + step_rise + 0.01, "{lowest} {low}");
    // Beyond the bar's ends the ball rolls off over air, lower than the foot (D166).
    assert!(points.iter().any(|p| !over_stock(p) && p[2] < low - 0.1));
}
