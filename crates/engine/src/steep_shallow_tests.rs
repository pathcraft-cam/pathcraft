//! The steep-and-shallow job of D53 end to end: raster finishing (`dropcutter`, slope up to 45°)
//! and waterline finishing (`waterline`, slope from 45°) on one part, judged together by the
//! oracle as `job.run` does. On the hemisphere R25 with a ball R3 at stepover 1.0 mm this is the
//! setup of the M3 exit criterion (coverage ≥ 99 % within scallop_max + tol); M3.11's corpus
//! part measures it, these tests report it.

use crate::dropcutter_tests::dome;
use crate::dropcutter_tests::phis;
use crate::zlevel_tests::assert_passes;
use crate::zlevel_tests::check;
use crate::zlevel_tests::mesh_job;
use pathcraft_geom::m;
use serde_json::json;

/// What a run measured.
struct Split {
    chains: [usize; 2],
    coverage: f64,
    scallop: Option<f64>,
}

/// A hemisphere of radius `rho` on a block `[-half, half]² × [0, 10]`, its stock `[-half,
/// half]² × [0, 10 + rho + 1]`: a ball R3 raster at `stepover` where the slope is at most 45°,
/// then a waterline at `step` mm where it is at least 45°, down to the block top. Prints the
/// oracle's coverage and scallop, and the share of the dome's cells within the declared
/// scallop + tol by slope.
fn split(rho: f64, half: f64, stepover: f64, step: f64) -> Split {
    let stl = pathcraft_mesh::stl::write_binary(&dome(
        rho,
        10.0,
        half,
        &phis(m::PI / 64.0, 0.3, 0.02),
        0.5,
    ));
    let top = 10.0 + rho + 1.0;
    let job = mesh_job(
        &stl,
        [-half, -half, 0.0],
        [half, half, top],
        json!({ "kind": "ball", "d": 6 }),
        json!([
            {
                "id": "shallow", "tool": "finisher",
                "kind": { "dropcutter": { "stepover": stepover, "slope": { "max_deg": 45 } } },
                "feeds": { "rpm": 18000, "cut": 2000, "plunge": 300 }
            },
            {
                "id": "steep", "tool": "finisher",
                "kind": { "waterline": { "slope": { "min_deg": 45 } } },
                "feeds": { "rpm": 18000, "cut": 2000, "plunge": 300 },
                // Down to the block top (the WCS's zero is the stock top).
                "heights": { "step_down": step, "bottom": 10.0 - top }
            }
        ]),
    );
    let checked = check(stl, job);
    let g = &checked.generated;
    let chains = [g.summaries[0].chains, g.summaries[1].chains];
    assert!(chains[0] > 0 && chains[1] > 0, "{chains:?}");
    let report = checked.judged.report();
    assert_passes(report);
    let coverage = report.metrics.coverage_pct;
    let scallop = report.metrics.scallop_mm;
    let declared = checked.input.expect.scallop_max;

    // The dome's cells by slope: within declared + tol of the part, or not.
    let input = checked.input;
    let (_, stock) = checked.judged.into_report_and_stock();
    let stock = stock.unwrap();
    let part_h = pathcraft_oracle::heightmap::part_heights(&input.part, &stock.grid);
    let grid = &stock.grid;
    let mut bands = [(0usize, 0usize); 18];
    for j in 0..grid.ny {
        for i in 0..grid.nx {
            // The sphere's axis is the stock's centre: the WCS origin is its top corner.
            let (x, y) = (grid.cx(i) - half, grid.cy(j) - half);
            let r = (x * x + y * y).sqrt();
            if r >= rho {
                continue;
            }
            let theta = m::atan2(r, (rho * rho - r * r).sqrt()) * 180.0 / m::PI;
            let k = ((theta / 5.0) as usize).min(17);
            let (Some(s), Some(&p)) = (stock.cell(i, j), part_h.get(j * grid.nx + i)) else {
                continue;
            };
            let left = f64::from(s.0) - f64::from(p);
            bands[k].0 += 1;
            if left <= declared + 0.02 {
                bands[k].1 += 1;
            }
        }
    }
    let shares: Vec<String> = bands
        .iter()
        .enumerate()
        .filter(|(_, b)| b.0 > 0)
        .map(|(k, b)| {
            format!(
                "{}–{}°: {:.1} %",
                5 * k,
                5 * k + 5,
                100.0 * b.1 as f64 / b.0 as f64
            )
        })
        .collect();
    println!(
        "steep and shallow, hemisphere R{rho}, ball R3, raster stepover {stepover} up to 45°, \
         waterline step {step} from 45°: {} raster chains, {} waterline chains; oracle: coverage \
         {coverage:.3} % within scallop_max {declared:.4} + tol, scallop_mm {scallop:?}; the \
         dome's cells within it of the part (not of the achievable surface: the ball leaves its \
         radius where the dome meets the block) by slope: {}",
        chains[0],
        chains[1],
        shares.join(", ")
    );
    Split {
        chains,
        coverage,
        scallop,
    }
}

#[test]
fn raster_below_45_and_waterline_above_pass_the_oracle_together() {
    // A small hemisphere, coarse passes: both operations cut and the oracle passes them as one
    // program with no gouge.
    let s = split(6.0, 8.0, 2.5, 2.5);
    assert!(s.chains.iter().all(|&c| c > 0));
    assert!(s.coverage > 0.0);
}

#[test]
#[ignore = "about 20 minutes: the oracle sweeps the whole hemisphere R25 (M3.11's corpus part measures it)"]
fn the_d53_job_on_the_hemisphere_r25() {
    // The M3 exit criterion's setup (D53): coverage and scallop are reported, not asserted.
    let s = split(25.0, 30.0, 1.0, 1.0);
    assert!(s.scallop.is_some());
}
