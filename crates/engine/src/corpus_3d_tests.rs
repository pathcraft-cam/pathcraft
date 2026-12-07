//! M3's exit criteria on the 3D corpus (M3.11, `corpus/17-*` to `corpus/20-*`): each corpus
//! job (or a job made from it) generated, posted and judged by the oracle as `job.run` does,
//! and the measured values held to the criteria's bands.

use crate::corpus_tests::ctx;
use crate::load::JobSource;
use crate::load::load_job;
use crate::pipeline;
use pathcraft_geom::Vec3;
use pathcraft_ir::FeedClass;
use pathcraft_ir::Item;
use pathcraft_ir::MoveKind;
use pathcraft_ir::Shape;
use serde_json::Value;
use serde_json::json;

/// The 3D corpus parts.
const PARTS_3D: [&str; 4] = [
    "17-hemisphere-r25",
    "18-stepped-bosses",
    "19-thin-wall",
    "20-freeform",
];

/// The hemisphere's radius, its centre in the part file (on the block top) and the ball's radius.
const RHO: f64 = 25.0;
const CENTRE: [f64; 3] = [0.0, 0.0, 10.0];
const BALL_R: f64 = 3.0;

/// The job of a corpus part, its part's path made relative to the repository root.
pub(crate) fn job_value(name: &str) -> Value {
    let path = format!("corpus/{name}/job.json");
    let text = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .join(&path),
    )
    .unwrap();
    let mut job: Value = serde_json::from_str(&text).unwrap();
    let source = &mut job["parts"][0]["source"]["path"];
    *source = json!(format!("corpus/{name}/{}", source.as_str().unwrap()));
    job
}

fn loaded(job: Value) -> crate::load::Loaded {
    load_job(
        &ctx(),
        &JobSource {
            path: None,
            job: Some(job),
            session: false,
        },
    )
    .unwrap()
}

/// The job's setup generated (no post, no oracle).
fn generate(job: Value) -> pipeline::Generated {
    pipeline::generate(&ctx(), &loaded(job), None).unwrap()
}

/// The job's setup generated, posted and judged.
fn check(job: Value) -> pipeline::Checked {
    pipeline::check_setup(&ctx(), &loaded(job), None).unwrap()
}

/// The cutting feed moves of the operation `op` as (from, to, shape).
fn cuts(program: &pathcraft_ir::Program, op: &str) -> Vec<(Vec3, Vec3, Shape)> {
    let mut out = Vec::new();
    let mut at: Option<Vec3> = None;
    for b in &program.blocks {
        for item in &b.items {
            let Item::Move(mv) = item else { continue };
            let cut = matches!(
                mv.kind,
                MoveKind::Feed {
                    class: FeedClass::Cut,
                    ..
                }
            );
            if let (true, true, Some(from)) = (cut, b.source.op_id == op, at) {
                out.push((from, mv.to.p, mv.shape));
            }
            at = Some(mv.to.p);
        }
    }
    out
}

/// The steep-and-shallow finishing job of D53 (the M3 exit criterion's setup): the finishing
/// operations of the corpus job of `17-hemisphere-r25` without its rough, so its part is
/// finished from fresh stock with a 6 mm ball long enough to reach the block top, by raster
/// finishing (`dropcutter`) at stepover 1.0 mm where the part is shallower than 45° and
/// waterline at step-down 0.8 mm where it is steeper, down to the block top. The waterline's step-down keeps its passes at most 1.0 mm apart along the
/// sphere where it starts (0.8 / sin 45° · 25 / 28 mm), so it declares no larger scallop than
/// the raster.
pub(crate) fn d53_job() -> Value {
    let mut job = job_value("17-hemisphere-r25");
    let top = job["setups"][0]["stock"]["shape"]["box"]["max"][2]
        .as_f64()
        .unwrap();
    // The corpus job roughs with an 8 mm end mill first and finishes the dome's foot with it;
    // the criterion is the ball's finishing alone.
    let ids: Vec<&str> = job["setups"][0]["operations"]
        .as_array()
        .unwrap()
        .iter()
        .map(|o| o["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["rough", "foot", "shallow", "steep"]);
    job["setups"][0]["operations"]
        .as_array_mut()
        .unwrap()
        .retain(|o| o["tool"] == json!("ball6"));
    job["tools"]
        .as_array_mut()
        .unwrap()
        .retain(|t| t["id"] == json!("ball6"));
    let ops = &job["setups"][0]["operations"];
    let raster = &ops[0]["kind"]["dropcutter"];
    assert_eq!(raster["stepover"].as_f64(), Some(1.0));
    assert_eq!(raster["slope"]["max_deg"].as_f64(), Some(45.0));
    assert_eq!(
        ops[1]["kind"]["waterline"]["slope"]["min_deg"].as_f64(),
        Some(45.0)
    );
    assert_eq!(ops[1]["heights"]["step_down"].as_f64(), Some(0.8));
    // Down to the block top (the WCS's zero is the stock top).
    assert_eq!(ops[1]["heights"]["bottom"].as_f64(), Some(CENTRE[2] - top));
    let cutter = &job["tools"][0]["tool"]["cutter"];
    assert_eq!(cutter["kind"], json!("ball"));
    assert_eq!(cutter["d"].as_f64(), Some(2.0 * BALL_R));
    job
}

/// Z-level roughing of the hemisphere R25 (the part and stock of `17-hemisphere-r25`, whose
/// corpus job roughs it in adaptive passes and finishes it): a 6 mm end mill level by level in
/// offset passes at step-down 2 mm, leaving 0.3 mm.
/// The terraces it leaves on the dome are leftover above the allowance.
pub(crate) fn hemisphere_rough_job() -> Value {
    let mut job = job_value("17-hemisphere-r25");
    job["tools"] = json!([{
        "id": "flat6",
        "tool": {
            "number": 1, "name": "6 mm flat", "cutter": { "kind": "flat", "d": 6 },
            "flute_length": 30, "shank_d": 6, "stickout": 45, "gauge_length": 85,
            "flutes": 2, "center_cutting": true
        }
    }]);
    job["setups"][0]["operations"] = json!([{
        "id": "rough", "tool": "flat6", "kind": { "zlevel": {} },
        "feeds": { "rpm": 18000, "cut": 1200, "plunge": 300 },
        "heights": { "step_down": 2, "allowance_xy": 0.3, "allowance_z": 0.3 }
    }]);
    job
}

/// M3 exit criterion: the waterline on the hemisphere R25 (the steep half of the D53 job on
/// `17-hemisphere-r25`, ball R3) runs on the analytic circles. At every level of the dome (the
/// level on the block top itself runs round the block), the ball's centre on the sphere of
/// radius R + r: each loop vertex, and the middle of each move between them (the chord's sag),
/// within ±0.005 mm of that circle's radius; at 10 Z levels or more (27 here, from 45° down).
#[test]
fn waterline_loop_radii_on_the_hemisphere_match_the_analytic_circles_at_ten_levels() {
    let mut job = d53_job();
    let ops = job["setups"][0]["operations"].as_array_mut().unwrap();
    ops.retain(|o| o["id"] == "steep");
    let g = generate(job);
    let c = Vec3::new(CENTRE[0], CENTRE[1], CENTRE[2]) - g.context.wcs_origin;
    let analytic = |z: f64| {
        let dz = z + BALL_R - c.z;
        ((RHO + BALL_R) * (RHO + BALL_R) - dz * dz).sqrt()
    };
    let radius = |p: Vec3| ((p.x - c.x) * (p.x - c.x) + (p.y - c.y) * (p.y - c.y)).sqrt();
    // Per level (by its height in µm): height, largest vertex error, largest error of a move's
    // middle, moves.
    let mut levels: std::collections::BTreeMap<i64, (f64, f64, f64, usize)> = Default::default();
    for (a, b, shape) in cuts(&g.program, "steep") {
        // The level moves (not the exits up to the stock top), above the block top.
        if a.z != b.z || b.z <= c.z {
            continue;
        }
        assert!(matches!(shape, Shape::Line), "{shape:?}");
        let want = analytic(b.z);
        let e = levels
            .entry((b.z * 1e6).round() as i64)
            .or_insert((b.z, 0.0, 0.0, 0));
        e.1 = e.1.max((radius(b) - want).abs());
        e.2 = e.2.max((radius((a + b) * 0.5) - want).abs());
        e.3 += 1;
    }
    let mut worst = (0.0f64, 0.0f64);
    for (z, vertex, middle, n) in levels.values() {
        println!(
            "waterline on the hemisphere R25 at z {z:.4} (WCS): analytic radius {:.4} mm, {n} \
             moves, largest error {vertex:.5} mm at a vertex, {middle:.5} mm at a move's middle",
            analytic(*z)
        );
        worst = (worst.0.max(*vertex), worst.1.max(*middle));
        assert!(*n > 100, "z {z}: {n} moves");
    }
    println!(
        "{} levels: largest error {:.5} mm at a vertex, {:.5} mm at a move's middle",
        levels.len(),
        worst.0,
        worst.1
    );
    assert!(levels.len() >= 10, "{} levels", levels.len());
    assert!(worst.0.max(worst.1) <= 0.005, "{worst:?}");
}

/// M3 exit criterion: Z-level roughing leaves the allowance 0.3 ± 0.05 mm on the 3D corpus part
/// `name` (its corpus job; on the hemisphere, whose corpus job finishes it,
/// [`hemisphere_rough_job`]), with no gouge. The allowance left is the least distance from the
/// roughed stock to the part: for a part that is a height field the removed space nearest to it
/// is the top of a stock column, so it is the least distance from the cell centres at their
/// final heights to the mesh, measured exactly (not along the axis, so walls count as floors
/// do). Roughing leaves more elsewhere (terraces); the least distance is the allowance.
fn zlevel_leaves_the_allowance(name: &str) {
    let allowance = 0.3;
    let job = if name == "17-hemisphere-r25" {
        hemisphere_rough_job()
    } else {
        job_value(name)
    };
    let op = &job["setups"][0]["operations"][0];
    assert!(op["kind"].get("zlevel").is_some(), "{name}: {op}");
    assert_eq!(op["heights"]["allowance_xy"], json!(allowance));
    assert_eq!(op["heights"]["allowance_z"], json!(allowance));
    let checked = check(job);
    {
        let report = checked.judged.report();
        let blocking: Vec<_> = report.blocking().collect();
        assert!(report.pass, "{name}: {blocking:#?}");
        assert_eq!(report.count(pathcraft_oracle::code::GOUGE), 0, "{name}");
        assert_eq!(report.metrics.max_gouge_mm, 0.0, "{name}");
    }
    let input = checked.input;
    let (report, stock) = checked.judged.into_report_and_stock();
    let stock = stock.unwrap();
    let part = pathcraft_oracle::solid::Bvh::new(&input.part);
    let g = stock.grid;
    let (mut least, mut at) = (f64::INFINITY, Vec3::ZERO);
    for j in 0..g.ny {
        for i in 0..g.nx {
            let Some((h, _)) = stock.cell(i, j) else {
                continue;
            };
            let p = Vec3::new(g.cx(i), g.cy(j), f64::from(h));
            assert!(
                !part.inside(p),
                "{name}: the stock at {p} lies inside the part"
            );
            let d = part.distance(p);
            if d < least {
                (least, at) = (d, p);
            }
        }
    }
    println!(
        "{name}: Z-level roughing, allowance {allowance}: least distance from the roughed stock \
         to the part {least:.4} mm at {at} (WCS); oracle: 0 gouges, coverage {:.3} %, max \
         leftover {:.4} mm",
        report.metrics.coverage_pct, report.metrics.max_leftover_mm
    );
    assert!(
        (least - allowance).abs() <= 0.05,
        "{name}: {least} mm left, not {allowance} ± 0.05"
    );
}

/// One test per 3D corpus part, so that they run in parallel.
macro_rules! zlevel_allowance {
    ($($test:ident: $name:expr),* $(,)?) => {
        mod zlevel_roughing_leaves_0_3_mm_allowance_with_no_gouge {
            use super::*;
            $(
                #[test]
                fn $test() {
                    zlevel_leaves_the_allowance($name);
                }
            )*
            #[test]
            fn on_every_corpus_3d_part() {
                let names: Vec<&str> = vec![$($name),*];
                assert_eq!(names, PARTS_3D);
            }
        }
    };
}

zlevel_allowance! {
    c17_hemisphere_r25: "17-hemisphere-r25",
    c18_stepped_bosses: "18-stepped-bosses",
    c19_thin_wall: "19-thin-wall",
    c20_freeform: "20-freeform",
}

/// M3 exit criterion on `17-hemisphere-r25`: its D53 job (ball R3, raster at stepover 1.0 mm up
/// to 45°, waterline from 45°) leaves near the top the scallop of the closed form within the
/// band of oracle.md §3, and covers ≥ 99 % of the stock within scallop_max + tol, both measured
/// normal to the surface (D54): the band from the sphere's centre outwards (the normal of a
/// sphere), the coverage by the oracle.
#[test]
fn the_d53_job_on_the_hemisphere_r25_leaves_the_analytic_scallop_and_covers_99_percent() {
    let checked = check(d53_job());
    let g = &checked.generated;
    let declared = checked.input.expect.scallop_max;
    let s = 1.0;
    assert!((declared - (BALL_R - (BALL_R * BALL_R - s * s / 4.0).sqrt())).abs() < 1e-12);
    let report = checked.judged.report();
    let blocking: Vec<_> = report.blocking().collect();
    assert!(report.pass, "{blocking:#?}");
    assert_eq!(report.metrics.max_gouge_mm, 0.0);
    let coverage = report.metrics.coverage_pct;
    let scallop = report.metrics.scallop_mm;
    let leftover = report.metrics.max_leftover_mm;
    let skipped = report.metrics.achievable_skipped_cells;
    let cells = report.metrics.grid_cells;
    let c = Vec3::new(CENTRE[0], CENTRE[1], CENTRE[2]) - g.context.wcs_origin;

    // The closed form near the top (oracle.md §3, §4): the ball's centre runs on circles of the
    // sphere of radius R + r in the planes of the passes; its lower envelope over a column is
    // the inner surface of a torus. Measured from the sphere's centre.
    let p = RHO + BALL_R;
    let mut ys: Vec<f64> = cuts(&g.program, "shallow")
        .iter()
        .map(|(_, b, _)| *b - c)
        .filter(|q| q.x.abs() < 5.0 && q.y.abs() <= 6.0)
        .map(|q| q.y)
        .collect();
    ys.sort_by(f64::total_cmp);
    ys.dedup_by(|a, b| (*a - *b).abs() < 1e-9);
    assert!(ys.len() >= 9, "{ys:?}");
    let envelope = |x: f64, y: f64| -> f64 {
        let mut z = f64::INFINITY;
        for &yk in &ys {
            let dy = y - yk;
            if dy.abs() > BALL_R {
                continue;
            }
            let (q, w) = ((p * p - yk * yk).sqrt(), (BALL_R * BALL_R - dy * dy).sqrt());
            let r_in = q - w;
            if r_in > x.abs() {
                z = z.min((r_in * r_in - x * x).sqrt());
            }
        }
        z
    };
    let normal = |x: f64, y: f64, z: f64| (x * x + y * y + z * z).sqrt() - RHO;
    let f = |x: f64, y: f64| normal(x, y, envelope(x, y));
    let (bx, by) = (1.5, 2.0);
    let (mut h_true, mut at) = (f64::NEG_INFINITY, (0.0, 0.0));
    let k = 400;
    for a in 0..=k {
        for b in 0..=k {
            let (x, y) = (
                -bx + 2.0 * bx * a as f64 / k as f64,
                -by + 2.0 * by * b as f64 / k as f64,
            );
            if f(x, y) > h_true {
                (h_true, at) = (f(x, y), (x, y));
            }
        }
    }
    let dd = 1e-4;
    let slope = ((f(at.0, at.1 + dd) - f(at.0, at.1)) / dd)
        .abs()
        .max(((f(at.0, at.1) - f(at.0, at.1 - dd)) / dd).abs())
        .max(((f(at.0 + dd, at.1) - f(at.0, at.1)) / dd).abs());
    // How far the program's moves lie inside the ball's ideal circles near the top (the chords'
    // and the facets' sag): the band's `e`.
    let mut sag = 0.0f64;
    for (a, b, _) in cuts(&g.program, "shallow") {
        let mid = (a + b) * 0.5 - c;
        if mid.x.abs() > bx + 3.0 || mid.y.abs() > by + 3.0 {
            continue;
        }
        let exact = (p * p - mid.x * mid.x - mid.y * mid.y).sqrt() - BALL_R;
        sag = sag.max(exact - mid.z);
    }
    let input = checked.input;
    let (_, stock) = checked.judged.into_report_and_stock();
    let stock = stock.unwrap();
    let grid = stock.grid;
    let mut h_meas = f64::NEG_INFINITY;
    for j in 0..grid.ny {
        for i in 0..grid.nx {
            let (x, y) = (grid.cx(i) - c.x, grid.cy(j) - c.y);
            if x.abs() > bx || y.abs() > by {
                continue;
            }
            let z = f64::from(stock.cell(i, j).unwrap().0) - c.z;
            h_meas = h_meas.max(normal(x, y, z));
        }
    }
    let lo = h_true - slope * grid.cell / 2.0 - sag - 1e-4;
    let hi = h_true + 1e-4;
    println!(
        "17-hemisphere-r25, D53 job: scallop near the top {h_meas:.6} mm normal to the sphere, \
         closed form {h_true:.6} mm, band [{lo:.6}, {hi:.6}] (slope {slope:.4}, moves inside \
         the ideal passes by {sag:.2e}); oracle: coverage {coverage:.3} % within scallop_max \
         {declared:.4} + tol.leftover, scallop_mm {scallop:?}, max leftover {leftover:.4} mm, \
         {skipped} of {cells} cells past the achievable surface's work cap; part {} triangles",
        input.part.triangles().len()
    );
    assert!((lo..=hi).contains(&h_meas), "{h_meas} outside [{lo}, {hi}]");
    assert!(coverage >= 99.0, "coverage {coverage} %");
}

/// M2e.12: the strategies' work on several cores changes nothing. `job.run` of two 3D corpus
/// jobs (Z-level) returns the same result, the program's text included, on one thread and on
/// eight, and `toolpath.generate` of a coarse D53 job (raster and waterline) the same toolpaths.
#[test]
fn the_runs_are_the_same_on_one_and_eight_threads() {
    use crate::Registry;
    let on = |threads: usize, id: &'static str, params: Value| {
        pathcraft_strategy::par::with_threads(threads, move || {
            let r = Registry::new().invoke(&mut ctx(), id, params).unwrap();
            serde_json::to_string(&r).unwrap()
        })
        .unwrap()
    };
    for case in ["19-thin-wall", "20-freeform"] {
        let params = json!({ "path": format!("corpus/{case}/job.json") });
        let one = on(1, "job.run", params.clone());
        assert!(one.contains("G1"), "{case}");
        assert_eq!(one, on(8, "job.run", params), "{case}");
    }
    let mut job = d53_job();
    job["setups"][0]["operations"][0]["kind"]["dropcutter"]["stepover"] = json!(3.0);
    job["setups"][0]["operations"][1]["heights"]["step_down"] = json!(3.0);
    let params = json!({ "job": job });
    let one = on(1, "toolpath.generate", params.clone());
    assert_eq!(one, on(8, "toolpath.generate", params));
}
