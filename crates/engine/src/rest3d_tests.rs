//! 3D rest machining (M4.9) end to end: a rough and a rest pass with a smaller tool on a
//! hemisphere generated here, generated, posted and judged by the oracle as `job.run` does; the
//! oracle's own stock measures what each leaves.

use crate::load::JobSource;
use crate::load::load_job;
use crate::pipeline;
use crate::tests::ctx_with;
use crate::zlevel_tests::assert_passes;
use crate::zlevel_tests::check;
use crate::zlevel_tests::dome;
use crate::zlevel_tests::mesh_job;
use pathcraft_geom::Vec3;
use pathcraft_ir::FeedClass;
use pathcraft_ir::Item;
use pathcraft_ir::MoveKind;
use serde_json::Value;
use serde_json::json;

/// A hemisphere R10 on the block `[-15, 15]² × [0, 2]`, as binary STL.
fn stl() -> Vec<u8> {
    pathcraft_mesh::stl::write_binary(&dome(10.0, 2.0, 15.0, 64, 16))
}

const MIN: [f64; 3] = [-15.0, -15.0, 0.0];
const MAX: [f64; 3] = [15.0, 15.0, 14.0];

/// The job with the tools `flat6` (T1), `finisher` (T2, `cutter`) and `ball8` (T3), and `ops`.
fn job(cutter: Value, ops: Value) -> Value {
    let mut job = mesh_job(&stl(), MIN, MAX, cutter, ops);
    let mut ball = job["tools"][1].clone();
    ball["id"] = json!("ball8");
    ball["tool"]["number"] = json!(3);
    ball["tool"]["name"] = json!("8 mm ball");
    ball["tool"]["cutter"] = json!({ "kind": "ball", "d": 8 });
    ball["tool"]["shank_d"] = json!(8);
    job["tools"].as_array_mut().unwrap().push(ball);
    job
}

fn feeds() -> Value {
    json!({ "rpm": 18000, "cut": 1200, "plunge": 300 })
}

/// The Z-level rough of `17-hemisphere-r25`'s job, scaled: a 6 mm flat end mill at step-down
/// 2 mm, leaving 0.3 mm.
fn rough() -> Value {
    json!({
        "id": "rough", "tool": "flat6", "kind": { "zlevel": {} }, "feeds": feeds(),
        "heights": { "step_down": 2, "allowance_xy": 0.3, "allowance_z": 0.3 }
    })
}

/// The job's setup generated (no post, no oracle).
fn generate(job: Value) -> pipeline::Generated {
    let ctx = ctx_with(&[("dome.stl", stl())]);
    let loaded = load_job(
        &ctx,
        &JobSource {
            path: None,
            job: Some(job),
            session: false,
        },
    )
    .unwrap();
    pipeline::generate(&ctx, &loaded, None).unwrap()
}

/// The program's cutting feed moves of operation `op` as (from, to).
fn cuts(program: &pathcraft_ir::Program, op: &str) -> Vec<(Vec3, Vec3)> {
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
                out.push((from, mv.to.p));
            }
            at = Some(mv.to.p);
        }
    }
    out
}

fn length(c: &[(Vec3, Vec3)]) -> f64 {
    c.iter().map(|(a, b)| (*b - *a).length()).sum()
}

/// What the oracle's stock leaves on the part: the volume (mm³) standing more than `over`
/// above it, where the dome is no steeper than 53° or the block top lies 4 mm or more from the
/// dome (a height above a steep flank says little), and the oracle's metrics.
struct Left {
    volume: f64,
    removed: f64,
    coverage: f64,
    leftover: f64,
}

fn left(checked: pipeline::Checked, over: f64) -> Left {
    let origin = checked.generated.context.wcs_origin;
    let input = checked.input;
    let (report, stock) = checked.judged.into_report_and_stock();
    let stock = stock.unwrap();
    let part = pathcraft_oracle::heightmap::part_heights(&input.part, &stock.grid);
    let g = stock.grid;
    let mut volume = 0.0;
    for j in 0..g.ny {
        for i in 0..g.nx {
            let (Some((s, _)), Some(&p)) = (stock.cell(i, j), part.get(j * g.nx + i)) else {
                continue;
            };
            let rho = (Vec3::new(g.cx(i), g.cy(j), 0.0) + origin).xy().length();
            if p.is_finite() && (rho <= 8.0 || rho >= 14.0) {
                volume += (f64::from(s) - f64::from(p) - over).max(0.0) * g.cell * g.cell;
            }
        }
    }
    Left {
        volume,
        removed: report.metrics.removed_volume_mm3,
        coverage: report.metrics.coverage_pct,
        leftover: report.metrics.max_leftover_mm,
    }
}

/// Z-level rest roughing: after the 6 mm rough, a 3 mm flat end mill at step-down 0.5 mm with
/// `rest` cuts only near the rough's steps, a small part of what a full rough with it would cut;
/// the oracle passes both programs with no gouge, and the material left shrinks.
#[test]
fn zlevel_rest_after_a_rough_passes_the_oracle_and_takes_the_steps() {
    let rest = |on: bool| {
        json!({
            "id": "rest", "tool": "finisher", "kind": { "zlevel": { "rest": on } },
            "feeds": feeds(),
            "heights": { "step_down": 0.5, "allowance_xy": 0.3, "allowance_z": 0.3 }
        })
    };
    let flat3 = json!({ "kind": "flat", "d": 3 });
    let before = check(stl(), job(flat3.clone(), json!([rough()])));
    assert_passes(before.judged.report());
    let after = check(stl(), job(flat3.clone(), json!([rough(), rest(true)])));
    assert_passes(after.judged.report());
    let full = generate(job(flat3, json!([rough(), rest(false)])));
    let (lr, lf) = (
        length(&cuts(&after.generated.program, "rest")),
        length(&cuts(&full.program, "rest")),
    );
    // Every rest cut within the 6 mm tool's diameter of the dome, at its height.
    let origin = after.generated.context.wcs_origin;
    for (_, b) in cuts(&after.generated.program, "rest") {
        let p = b + origin;
        let out = p.xy().length() - (100.0 - (p.z - 2.0) * (p.z - 2.0)).max(0.0).sqrt();
        assert!(out < 6.0, "{p}");
    }
    let (b, a) = (left(before, 0.8), left(after, 0.8));
    println!(
        "zlevel rest: cut {lr:.0} mm (a full 3 mm rough: {lf:.0} mm); oracle before → after: \
         removed {:.0} → {:.0} mm³, coverage {:.2} → {:.2} %, max leftover {:.3} → {:.3} mm, \
         material more than 0.5 mm above the allowance {:.1} → {:.1} mm³",
        b.removed, a.removed, b.coverage, a.coverage, b.leftover, a.leftover, b.volume, a.volume
    );
    assert!(lr < 0.25 * lf, "{lr} of {lf}");
    assert!(a.removed > b.removed);
    assert!(a.volume < 0.2 * b.volume, "{} → {}", b.volume, a.volume);
}

/// Drop-cutter rest finishing: after an 8 mm ball raster, a 3 mm ball raster with `rest` cuts
/// only in the fillet at the dome's foot that the 8 mm ball cannot reach (the 8 mm ball touches
/// the block top 13.4 mm from the axis and the dome 9.6 mm from it); the oracle passes it.
#[test]
fn dropcutter_rest_after_a_ball_raster_passes_the_oracle_and_takes_the_fillet() {
    let raster = |id: &str, tool: &str, rest: bool| {
        json!({
            "id": id, "tool": tool, "kind": { "dropcutter": { "stepover": 0.5, "rest": rest } },
            "feeds": feeds()
        })
    };
    let ball3 = json!({ "kind": "ball", "d": 3 });
    let ops = json!([raster("big", "ball8", false)]);
    let before = check(stl(), job(ball3.clone(), ops));
    assert_passes(before.judged.report());
    let ops = json!([
        rough(),
        raster("big", "ball8", false),
        raster("rest", "finisher", true)
    ]);
    let after = check(stl(), job(ball3, ops));
    assert_passes(after.judged.report());
    let origin = after.generated.context.wcs_origin;
    let rest = cuts(&after.generated.program, "rest");
    assert!(!rest.is_empty());
    for (a, b) in &rest {
        for p in [*a + origin, *b + origin] {
            let rho = p.xy().length();
            // Cutting moves only (the feeds up off the surface are plunge feeds).
            assert!((8.5..=14.5).contains(&rho), "{p}");
        }
    }
    let big = length(&cuts(&after.generated.program, "big"));
    let (b, a) = (before.judged.report(), after.judged.report());
    let (b, a) = (&b.metrics, &a.metrics);
    println!(
        "dropcutter rest: cut {:.0} mm (the 8 mm raster: {big:.0} mm); oracle before → after: \
         removed {:.0} → {:.0} mm³, coverage {:.2} → {:.2} %, max leftover {:.3} → {:.3} mm",
        length(&rest),
        b.removed_volume_mm3,
        a.removed_volume_mm3,
        b.coverage_pct,
        a.coverage_pct,
        b.max_leftover_mm,
        a.max_leftover_mm
    );
    assert!(a.removed_volume_mm3 > b.removed_volume_mm3);
    assert!(a.coverage_pct > b.coverage_pct);
    assert!(a.max_leftover_mm < b.max_leftover_mm);
    assert!(length(&rest) < 0.2 * big);
}

/// `rest` on the setup's first operation is an error at the option, and `"rest": false` is
/// the program without the option, byte for byte.
#[test]
fn rest_without_an_earlier_operation_is_an_error_and_off_changes_nothing() {
    let ctx = ctx_with(&[("dome.stl", stl())]);
    let run = |job: Value| {
        let loaded = load_job(
            &ctx,
            &JobSource {
                path: None,
                job: Some(job),
                session: false,
            },
        )
        .unwrap();
        pipeline::generate(&ctx, &loaded, None)
    };
    let flat3 = json!({ "kind": "flat", "d": 3 });
    let mut first = rough();
    first["kind"]["zlevel"]["rest"] = json!(true);
    let Err(e) = run(job(flat3.clone(), json!([first]))) else {
        panic!("rest on the first operation planned")
    };
    assert_eq!(e.code, "invalid_value", "{e:?}");
    let at = format!("{:?}", e.location);
    assert!(
        at.contains("/setups/0/operations/0/kind/zlevel/rest"),
        "{at}"
    );
    // A disabled rough before it counts for nothing.
    let mut disabled = rough();
    disabled["enabled"] = json!(false);
    let mut second = rough();
    second["id"] = json!("again");
    second["kind"]["zlevel"]["rest"] = json!(true);
    let Err(e) = run(job(flat3.clone(), json!([disabled, second]))) else {
        panic!("rest after a disabled operation planned")
    };
    assert_eq!(e.code, "invalid_value", "{e:?}");

    let mut off = rough();
    off["kind"]["zlevel"]["rest"] = json!(false);
    let a = run(job(flat3.clone(), json!([off]))).unwrap();
    let b = run(job(flat3, json!([rough()]))).unwrap();
    assert_eq!(a.program, b.program);
}
