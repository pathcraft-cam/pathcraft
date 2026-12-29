//! Z-level roughing (M3.9) end to end as a `zlevel` operation (M3.10): the job generated,
//! posted and judged by the oracle as `job.run` does, on a hemisphere on a block generated here;
//! and the helpers the other 3D operations' end-to-end tests share.

use crate::commands;
use crate::load::JobSource;
use crate::load::load_job;
use crate::pipeline;
use crate::sha256;
use crate::tests::ctx_with;
use pathcraft_geom::Vec3;
use pathcraft_geom::m;
use pathcraft_mesh::Mesh;
use serde_json::Value;
use serde_json::json;

/// A job on the mesh `stl` (part `block`, file `dome.stl`) with its stock box `[min, max]`, a
/// second tool `finisher` (T2, `cutter`, long enough to reach the block from the stock top), and
/// the operations `ops` (each with `tool`, `kind`, `feeds` and whatever else it sets).
pub(crate) fn mesh_job(
    stl: &[u8],
    min: [f64; 3],
    max: [f64; 3],
    cutter: Value,
    ops: Value,
) -> Value {
    let hash = sha256::hex(stl);
    commands::job::example_job_with(|v| {
        v["meta"]["name"] = json!("dome");
        v["parts"][0]["source"] = json!({ "path": "dome.stl", "sha256": hash, "format": "stl" });
        v["tools"][0]["tool"]["flute_length"] = json!(30);
        v["tools"][0]["tool"]["stickout"] = json!(45);
        let mut finisher = v["tools"][0].clone();
        finisher["id"] = json!("finisher");
        finisher["tool"]["number"] = json!(2);
        finisher["tool"]["name"] = json!("finisher");
        finisher["tool"]["cutter"] = cutter.clone();
        v["tools"].as_array_mut().unwrap().push(finisher);
        v["setups"][0]["stock"]["shape"] = json!({ "box": { "min": min, "max": max } });
        v["setups"][0]["operations"] = ops.clone();
    })
}

/// Generates, posts and verifies `job` (its part `dome.stl` is `stl`) as `job.run` does.
pub(crate) fn check(stl: Vec<u8>, job: Value) -> pipeline::Checked {
    let ctx = ctx_with(&[("dome.stl", stl)]);
    let loaded = load_job(
        &ctx,
        &JobSource {
            path: None,
            job: Some(job),
            session: false,
        },
    )
    .unwrap();
    pipeline::check_setup(&ctx, &loaded, None).unwrap()
}

/// Asserts that the oracle passed the program with no gouge.
pub(crate) fn assert_passes(report: &pathcraft_oracle::Report) {
    let blocking: Vec<_> = report.blocking().collect();
    assert!(report.pass, "{blocking:#?}");
    assert_eq!(report.count("gouge"), 0);
    assert_eq!(report.metrics.max_gouge_mm, 0.0);
}

/// The program's cutting runs: each stretch of consecutive cutting moves (feeds of class `cut`)
/// as the points from where it starts to where each move ends.
pub(crate) fn cut_runs(program: &pathcraft_ir::Program) -> Vec<Vec<Vec3>> {
    let mut runs: Vec<Vec<Vec3>> = Vec::new();
    let mut run: Vec<Vec3> = Vec::new();
    let mut at: Option<Vec3> = None;
    for item in program.blocks.iter().flat_map(|b| &b.items) {
        let pathcraft_ir::Item::Move(mv) = item else {
            continue;
        };
        let cut = matches!(
            mv.kind,
            pathcraft_ir::MoveKind::Feed {
                class: pathcraft_ir::FeedClass::Cut,
                ..
            }
        );
        if cut {
            if run.is_empty() {
                run.extend(at);
            }
            run.push(mv.to.p);
        } else if !run.is_empty() {
            runs.push(std::mem::take(&mut run));
        }
        at = Some(mv.to.p);
    }
    if !run.is_empty() {
        runs.push(run);
    }
    runs
}

/// A hemisphere of radius `r` on the top (z = `zb`) of the block `[-half, half]² × [0, zb]`,
/// `n` (a multiple of 8) segments around and `rings` rings up to the apex, faces outwards. It
/// also generates the corpus part `corpus/17-hemisphere-r25` (`corpus_tests`), whose committed
/// STL must stay its output.
pub(crate) fn dome(r: f64, zb: f64, half: f64, n: usize, rings: usize) -> Mesh {
    let mut vs: Vec<Vec3> = Vec::new();
    let mut ts: Vec<[u32; 3]> = Vec::new();
    let v = |p: Vec3, vs: &mut Vec<Vec3>| {
        vs.push(p);
        (vs.len() - 1) as u32
    };
    let ang = |i: usize| 2.0 * m::PI * (i % n) as f64 / n as f64;
    let ring: Vec<Vec<u32>> = (0..rings)
        .map(|k| {
            let phi = m::PI / 2.0 * k as f64 / rings as f64;
            let (rr, z) = (r * m::cos(phi), zb + r * m::sin(phi));
            (0..n)
                .map(|i| {
                    v(
                        Vec3::new(rr * m::cos(ang(i)), rr * m::sin(ang(i)), z),
                        &mut vs,
                    )
                })
                .collect()
        })
        .collect();
    let apex = v(Vec3::new(0.0, 0.0, zb + r), &mut vs);
    let square = |i: usize, z: f64| {
        let (c, s) = (m::cos(ang(i)), m::sin(ang(i)));
        let k = half / c.abs().max(s.abs());
        let snap = |x: f64| {
            if (x.abs() - half).abs() < 1e-9 {
                half * x.signum()
            } else {
                x
            }
        };
        Vec3::new(snap(c * k), snap(s * k), z)
    };
    let top: Vec<u32> = (0..n).map(|i| v(square(i, zb), &mut vs)).collect();
    let low: Vec<u32> = (0..n).map(|i| v(square(i, 0.0), &mut vs)).collect();
    let centre = v(Vec3::new(0.0, 0.0, 0.0), &mut vs);
    let mut quad = |a: u32, b: u32, c: u32, d: u32| {
        ts.push([a, b, c]);
        ts.push([a, c, d]);
    };
    for i in 0..n {
        let j = (i + 1) % n;
        for k in 0..rings - 1 {
            quad(ring[k][i], ring[k][j], ring[k + 1][j], ring[k + 1][i]);
        }
        quad(ring[0][i], top[i], top[j], ring[0][j]);
        quad(low[i], low[j], top[j], top[i]);
    }
    for i in 0..n {
        let j = (i + 1) % n;
        ts.push([ring[rings - 1][i], ring[rings - 1][j], apex]);
        ts.push([centre, low[j], low[i]]);
    }
    Mesh::new(vs, ts).unwrap()
}

#[test]
fn zlevel_roughing_of_a_hemisphere_on_a_block_passes_the_oracle_with_its_allowance() {
    let allowance = 0.3;
    let stl = pathcraft_mesh::stl::write_binary(&dome(25.0, 10.0, 40.0, 64, 16));
    let job = mesh_job(
        &stl,
        [-40.0, -40.0, 0.0],
        [40.0, 40.0, 36.0],
        json!({ "kind": "flat", "d": 6 }),
        json!([{
            "id": "rough", "tool": "flat6", "kind": { "zlevel": {} },
            "feeds": { "rpm": 18000, "cut": 1200, "plunge": 300 },
            "heights": { "step_down": 2.5, "allowance_xy": allowance, "allowance_z": allowance }
        }]),
    );
    let checked = check(stl, job);
    assert_passes(checked.judged.report());
    // Roughing declares no scallop: the oracle's default for finishing applies.
    assert_eq!(checked.input.expect.scallop_max, 0.01);

    // The leftover the oracle's stock model shows: nowhere less than the allowance (less the
    // gouge tolerance), and the allowance itself where the block top was cut at its own level.
    let input = checked.input;
    let (_, stock) = checked.judged.into_report_and_stock();
    let stock = stock.unwrap();
    let part_h = pathcraft_oracle::heightmap::part_heights(&input.part, &stock.grid);
    let mut least = f64::INFINITY;
    for (&s, &p) in stock.heights().iter().zip(&part_h) {
        if p.is_finite() && s.is_finite() {
            least = least.min(f64::from(s) - f64::from(p));
        }
    }
    assert!(least >= allowance - 0.01, "{least}");
    assert!(least <= allowance + 0.05, "{least}");
}

/// Z-level roughing of a hemisphere whose rings have different point counts, joined by zippers
/// of triangles: at the rings' seam the sections have nearly straight reflex corners, and
/// offsetting them left a spike of zero width that failed the next offset ("offsetting failed
/// to close a curve", at step-downs of 0.5, 1 and 2 mm).
#[test]
fn zlevel_roughing_of_a_zipper_meshed_hemisphere_passes_the_oracle() {
    use crate::dropcutter_tests::phis;
    let mesh = crate::dropcutter_tests::dome(25.0, 10.0, 30.0, &phis(0.6 / 25.0, 0.3, 0.02), 0.5);
    let stl = pathcraft_mesh::stl::write_binary(&mesh);
    let job = mesh_job(
        &stl,
        [-30.0, -30.0, 0.0],
        [30.0, 30.0, 36.0],
        json!({ "kind": "flat", "d": 6 }),
        json!([{
            "id": "rough", "tool": "flat6", "kind": { "zlevel": {} },
            "feeds": { "rpm": 18000, "cut": 1200, "plunge": 300 },
            "heights": { "step_down": 1.0, "allowance_xy": 0.3, "allowance_z": 0.3 }
        }]),
    );
    assert_passes(check(stl, job).judged.report());
}

/// A 3D operation on a drawing: job validation refuses it at the operation's part, and the
/// verification reference, which derives a part from drawings only (D36), refuses it at its
/// kind (the catch-all arm of #92), for every 3D kind.
#[test]
fn a_3d_operation_on_a_drawing_is_unsupported_by_the_job_and_the_reference() {
    use pathcraft_geom::Polyline;
    use pathcraft_geom::Vec2;
    use pathcraft_geom::Vertex;
    let square = Polyline::new(
        [(0.0, 0.0), (50.0, 0.0), (50.0, 30.0), (0.0, 30.0)]
            .iter()
            .map(|&(x, y)| Vertex::line(Vec2::new(x, y)))
            .collect(),
        true,
    )
    .unwrap();
    let curves = vec![square];
    for kind in [
        json!({ "dropcutter": { "stepover": 1 } }),
        json!({ "waterline": {} }),
        json!({ "zlevel": {} }),
    ] {
        let job = commands::job::example_job_with(|v| {
            v["parts"][0]["source"] =
                json!({ "path": "plate.dxf", "sha256": "0".repeat(64), "format": "dxf" });
            v["setups"][0]["operations"][0]["kind"] = kind.clone();
        });
        let machines = crate::tests::ctx_with(&[]).machines;
        let errs = pathcraft_job::Job::from_json(&job.to_string(), &machines).unwrap_err();
        assert_eq!(
            errs.iter()
                .map(|e| (e.code, e.location.to_string()))
                .collect::<Vec<_>>(),
            [(
                "unsupported",
                "/setups/0/operations/0/geometry/part".to_owned()
            )],
            "{kind}"
        );
        // The reference reads the job as it is, unvalidated.
        let job: pathcraft_job::Job = serde_json::from_value(job).unwrap();
        let view = |_: &str| {
            Some(pathcraft_reference::PartView {
                curves: Some(curves.as_slice()),
                top: 0.0,
                solid: None,
            })
        };
        let e = pathcraft_reference::setup_cuts(&job, 0, &view).unwrap_err();
        assert_eq!(
            (e.code, e.pointer.as_str()),
            ("unsupported", "/setups/0/operations/0/kind"),
            "{kind}"
        );
        assert!(e.message.contains("verify_part"), "{}", e.message);
    }
}

/// A tier of a stepped part: its rectangle `(x0, y0, x1, y1)` and the height of its top.
type Tier = ((f64, f64, f64, f64), f64);

/// A stepped part as one closed mesh: tier k is the rectangle `(x0, y0, x1, y1)` from the top of
/// the tier under it (z = 0 for the first) up to its `top`, each strictly inside the one under
/// it.
fn steps(tiers: &[Tier]) -> Mesh {
    let mut vs: Vec<Vec3> = Vec::new();
    let mut ts: Vec<[u32; 3]> = Vec::new();
    let sq = |r: (f64, f64, f64, f64), z: f64, vs: &mut Vec<Vec3>| -> Vec<u32> {
        [(r.0, r.1), (r.2, r.1), (r.2, r.3), (r.0, r.3)]
            .iter()
            .map(|&(x, y)| {
                vs.push(Vec3::new(x, y, z));
                (vs.len() - 1) as u32
            })
            .collect()
    };
    let mut quad = |a: u32, b: u32, c: u32, d: u32| {
        ts.push([a, b, c]);
        ts.push([a, c, d]);
    };
    let mut low = sq(tiers[0].0, 0.0, &mut vs);
    quad(low[0], low[3], low[2], low[1]);
    for (k, &(rect, top)) in tiers.iter().enumerate() {
        let high = sq(rect, top, &mut vs);
        for i in 0..4 {
            let j = (i + 1) % 4;
            quad(low[i], low[j], high[j], high[i]);
        }
        match tiers.get(k + 1) {
            Some(&(next, _)) => {
                let inner = sq(next, top, &mut vs);
                for i in 0..4 {
                    let j = (i + 1) % 4;
                    quad(high[i], high[j], inner[j], inner[i]);
                }
                low = inner;
            }
            None => quad(high[0], high[1], high[2], high[3]),
        }
    }
    Mesh::new(vs, ts).unwrap()
}

/// Z-level roughing with adaptive passes (M4.7) through `job.run`: two bosses on a base, every
/// level cleared within the engagement target. The program passes the oracle without a gouge,
/// the operation's target reaches the oracle (`pipeline::engagement_target`), and the
/// engagement the oracle measures on its own stock, entries included, is within the target
/// plus 5° (D71): no `engagement_over_target`. The same part with offset passes declares no
/// target and slots.
#[test]
fn zlevel_with_adaptive_passes_runs_within_its_engagement_target() {
    let part = steps(&[
        ((0.0, 0.0, 40.0, 30.0), 3.0),
        ((8.0, 6.0, 32.0, 24.0), 6.0),
        ((14.0, 10.0, 26.0, 20.0), 10.0),
    ]);
    let stl = pathcraft_mesh::stl::write_binary(&part);
    let job_with = |kind: Value| {
        mesh_job(
            &stl,
            [0.0, 0.0, 0.0],
            [40.0, 30.0, 10.0],
            json!({ "kind": "flat", "d": 6 }),
            json!([{
                "id": "rough", "tool": "flat6", "kind": kind,
                "feeds": { "rpm": 18000, "cut": 1200, "plunge": 300 },
                // The work origin is on the stock top: the base's top is at z = -7.
                "heights": { "step_down": 1.5, "bottom": -7.0,
                             "allowance_xy": 0.2, "allowance_z": 0.2 }
            }]),
        )
    };
    let run = |kind: Value| {
        let job = serde_json::to_vec(&job_with(kind)).unwrap();
        let mut ctx = ctx_with(&[("dome.stl", stl.clone()), ("job.json", job)]);
        crate::Registry::new()
            .invoke(&mut ctx, "job.run", json!({ "path": "job.json" }))
            .unwrap_or_else(|e| panic!("{e}\n{:#?}", e.diagnostics))
    };
    let v = run(json!({ "zlevel": { "adaptive": {} } }));
    let report = &v["value"]["report"];
    assert_eq!(report["pass"], json!(true), "{report:#}");
    assert_eq!(report["counts"].get("gouge"), None);
    assert_eq!(report["counts"].get("engagement_over_target"), None);
    let ops = report["engagement"]["operations"].as_array().unwrap();
    assert_eq!(ops.len(), 1, "{report:#}");
    let o = &ops[0];
    assert_eq!(o["name"], json!("rough"));
    assert_eq!(
        (&o["target_deg"], &o["limit_deg"]),
        (&json!(90.0), &json!(95.0))
    );
    let max = o["max"]["deg"].as_f64().unwrap();
    assert!(max <= 95.0 && max > 60.0, "{o:#}");
    assert!(
        o.get("moves_over_limit").is_none_or(|n| *n == json!(0)),
        "{o:#}"
    );
    let cycle = |v: &Value| v["value"]["cycle_time"]["total_s"].as_f64().unwrap();
    let adaptive_cycle = cycle(&v);
    eprintln!(
        "adaptive levels: the oracle reads {max:.1}° at {}, cycle time {adaptive_cycle:.0} s",
        o["max"]["at"]
    );
    let warnings = |v: &Value| -> Vec<String> {
        v["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|d| d["severity"] == json!("warning"))
            .map(|d| d["code"].as_str().unwrap().to_owned())
            .collect()
    };
    let adaptive_warnings = warnings(&v);

    // Offset passes on the same part: no target, and full-width cuts.
    let v = run(json!({ "zlevel": {} }));
    // The adaptive passes warn of nothing the offset passes do not (the oracle reads a cell
    // of leftover at each boss corner, with either): all of this part could be cut.
    assert_eq!(adaptive_warnings, warnings(&v));
    let offset_cycle = cycle(&v);
    eprintln!("offset levels: cycle time {offset_cycle:.0} s");
    // The pieces of the passes around the stock go on round the bosses' walls without a
    // retract: the adaptive levels' cycle is 376 s against the offset levels' 138 s. The bound
    // is taken from the offset levels' 144 s before M2l.20 joined their passes within a level
    // (161 s before they left out their pass along the stock edge, `zlevel::edge`), so it
    // guards the adaptive levels' cycle only. The adaptive levels took 350 s before D152 kept
    // each level's morphed passes up to `MORPH_MARGIN` dearer than its cheapest other plan, so
    // the bound of 2.5 times the 144 s grows by that margin, the cost D152 accepts; it adds no
    // value of its own. The joins never make the offset levels slower.
    let offset_before_joins = 144.0;
    assert!(
        adaptive_cycle
            < (1.0 + pathcraft_strategy::zlevel::MORPH_MARGIN) * 2.5 * offset_before_joins,
        "{adaptive_cycle:.0} s against {offset_cycle:.0} s"
    );
    assert!(
        offset_cycle <= offset_before_joins,
        "the offset levels take {offset_cycle:.0} s"
    );
    let o = &v["value"]["report"]["engagement"]["operations"][0];
    assert!(o.get("target_deg").is_none(), "{o:#}");
    assert!(o["max"]["deg"].as_f64().unwrap() > 170.0, "{o:#}");

    // The job format refuses what the adaptive passes would drop (rule 2).
    for (change, pointer) in [
        (json!({ "adaptive": {}, "rest": true }), "/kind/zlevel/rest"),
        (
            json!({ "adaptive": {}, "pattern": "zigzag" }),
            "/kind/zlevel/pattern",
        ),
        (
            json!({ "adaptive": {}, "stepover": 0.3 }),
            "/kind/zlevel/stepover",
        ),
        (
            json!({ "adaptive": { "target_engagement_deg": 5 } }),
            "/kind/zlevel/adaptive/target_engagement_deg",
        ),
    ] {
        let job = serde_json::to_vec(&job_with(json!({ "zlevel": change }))).unwrap();
        let mut ctx = ctx_with(&[("dome.stl", stl.clone()), ("job.json", job)]);
        let e = crate::Registry::new()
            .invoke(&mut ctx, "job.run", json!({ "path": "job.json" }))
            .unwrap_err();
        let at = format!("/setups/0/operations/0{pointer}");
        assert!(
            e.diagnostics.iter().any(|d| matches!(
                &d.location,
                Some(crate::Location::File { pointer: Some(p), .. }) if *p == at
            )),
            "{pointer}: {:#?}",
            e.diagnostics
        );
    }
}
