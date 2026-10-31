//! Waterline finishing (M3.8) end to end, before its operation kind exists (M3.10): the strategy
//! planned on a job's context, linked, posted and judged by the oracle like `job.run` does, on
//! a hemisphere on a block (the Z-level test's part, smaller: the oracle's sweep of a rounded
//! cutter over thousands of short moves takes most of the time), with each cutter, the ball
//! with arc lead-ins.

use crate::commands;
use crate::load::JobSource;
use crate::load::PartGeom;
use crate::load::load_job;
use crate::pipeline;
use crate::sha256;
use crate::tests::ctx_with;
use crate::zlevel_tests::dome;
use pathcraft_ir::AxisMode;
use pathcraft_ir::Block;
use pathcraft_ir::Item;
use pathcraft_ir::OpRef;
use pathcraft_ir::SpindleDir;
use pathcraft_linking::LinkParams;
use pathcraft_mesh::Mesh;
use pathcraft_strategy::waterline;
use serde_json::Value;
use serde_json::json;

/// Plans the waterline for `cutter` on the dome, links, posts and verifies it; returns the
/// number of chains and the oracle's report.
fn run(cutter: Value, linking: Value, bottom: f64) -> (usize, pathcraft_oracle::Report) {
    let stl = pathcraft_mesh::stl::write_binary(&dome(6.0, 4.0, 10.0, 64, 16));
    let hash = sha256::hex(&stl);
    let job = commands::job::example_job_with(|v| {
        v["meta"]["name"] = json!("dome");
        v["parts"][0]["source"] = json!({ "path": "dome.stl", "sha256": hash, "format": "stl" });
        // The facing operation the job is generated with keeps its flat end mill; the
        // waterline cuts with the second tool.
        let mut finisher = v["tools"][0].clone();
        finisher["id"] = json!("finisher");
        finisher["tool"]["number"] = json!(2);
        finisher["tool"]["name"] = json!("finisher");
        finisher["tool"]["cutter"] = cutter.clone();
        finisher["tool"]["flute_length"] = json!(30);
        finisher["tool"]["stickout"] = json!(45);
        v["tools"].as_array_mut().unwrap().push(finisher);
        v["setups"][0]["stock"]["shape"] =
            json!({ "box": { "min": [-10, -10, 0], "max": [10, 10, 11] } });
        // The operation stands in for the waterline kind of M3.10: its feeds are the ones the
        // strategy links with.
    });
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
    let mut g = pipeline::generate(&ctx, &loaded, None).unwrap();
    let linking: pathcraft_job::Linking = serde_json::from_value(linking).unwrap();
    let mut c = g.context.clone();
    c.tool = loaded.job.tool("finisher").unwrap().tool.clone();
    c.wants_leads = linking.lead_in.is_some() || linking.lead_out.is_some();
    // Down to `bottom` (the block top is 7 mm below the stock top, the WCS's zero).
    c.heights = pathcraft_job::Heights {
        step_down: Some(3.0),
        bottom: Some(bottom),
        ..Default::default()
    };
    let Some(PartGeom::Solid(part)) = g.parts.get("block") else {
        panic!("no mesh part");
    };
    // The part in the workpiece frame, as the engine hands drawings over (`planar`).
    let wp = Mesh::new(
        part.vertices().iter().map(|&p| p - c.wcs_origin).collect(),
        part.triangles().to_vec(),
    )
    .unwrap();
    let plan = waterline::plan(&waterline::Waterline::default(), &c, &wp).unwrap();
    let op = &loaded.job.setups[0].operations[0];
    let params = LinkParams {
        op_pointer: c.op_pointer.clone(),
        setup_pointer: c.setup_pointer.clone(),
        safe_z: c.safe_z,
        feeds: op.feeds,
        linking,
        ramp_limit: c.tool.ramp_limit(),
        tool_radius: c.tool.effective_diameter() / 2.0,
    };
    let linked = pathcraft_linking::link(&plan.toolpath, &params, g.start).unwrap();
    let mut items = vec![
        Item::ToolChange {
            tool: "finisher".into(),
            number: c.tool.number,
        },
        Item::Spindle {
            rpm: op.feeds.rpm,
            dir: SpindleDir::Cw,
        },
        Item::Dwell { seconds: 3.0 },
    ];
    items.extend(linked.items);
    items.push(Item::Spindle {
        rpm: 0.0,
        dir: SpindleDir::Off,
    });
    g.program.blocks = vec![Block {
        source: OpRef {
            op_id: op.id.clone(),
            region: None,
        },
        axis_mode: AxisMode::Fixed,
        items,
    }];
    pathcraft_ir::validate(&g.program, g.start).unwrap();
    let machine = pipeline::machine(&ctx, &loaded).unwrap();
    let (posted, _) = pipeline::post(&loaded, machine, &g).unwrap();
    let (input, _) =
        pipeline::verify_input(&loaded, machine, 0, &g.context, &g.parts, g.start).unwrap();
    let judged = crate::verified::judge(
        posted.into_iter().map(|f| (f.tool, f.text)).collect(),
        &input,
    );
    (plan.toolpath.chains.len(), judged.report().clone())
}

/// Plans and verifies with `cutter`: `chains` loops, passing with no gouge.
fn passes(cutter: Value, linking: Value, bottom: f64, chains: usize) {
    let (n, report) = run(cutter.clone(), linking, bottom);
    assert_eq!(n, chains, "{cutter}");
    let blocking: Vec<_> = report.blocking().collect();
    assert!(report.pass, "{cutter}: {blocking:#?}");
    assert_eq!(report.count("gouge"), 0);
    assert_eq!(report.metrics.max_gouge_mm, 0.0, "{cutter}");
}

// The levels down to the block top: one step below the dome's top, the block top and the block
// top's own level (its height plus the margin); the bull-nose (the oracle's slowest sweep) has
// the first only. On the block top's height the block blocks the tool; a flat end
// mill then reaches its radius beyond the block, outside the stock, and has no loop there, a
// rounded one only its corner's reach, and runs round the block's edge.

#[test]
fn waterline_with_a_ball_and_arc_lead_ins_passes_the_oracle() {
    passes(
        json!({ "kind": "ball", "d": 6 }),
        json!({ "lead_in": { "arc": { "r": 2 } } }),
        -7.0,
        3,
    );
}

#[test]
fn waterline_with_a_flat_end_mill_passes_the_oracle() {
    passes(json!({ "kind": "flat", "d": 6 }), json!({}), -7.0, 2);
}

#[test]
fn waterline_with_a_bull_nose_passes_the_oracle() {
    passes(
        json!({ "kind": "bull", "d": 6, "r": 1 }),
        json!({}),
        -4.0,
        1,
    );
}
