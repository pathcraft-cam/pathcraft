//! Z-level roughing (M3.9) end to end, before its operation kind exists (M3.10): the strategy
//! planned on a job's context, linked, posted and judged by the oracle like `job.run` does,
//! on a hemisphere on a block generated here.

use crate::commands;
use crate::load::JobSource;
use crate::load::PartGeom;
use crate::load::load_job;
use crate::pipeline;
use crate::sha256;
use crate::tests::ctx_with;
use pathcraft_geom::Vec3;
use pathcraft_geom::m;
use pathcraft_ir::AxisMode;
use pathcraft_ir::Block;
use pathcraft_ir::Item;
use pathcraft_ir::OpRef;
use pathcraft_ir::SpindleDir;
use pathcraft_linking::LinkParams;
use pathcraft_mesh::Mesh;
use pathcraft_strategy::zlevel;
use serde_json::json;

/// A hemisphere of radius `r` on the top (z = `zb`) of the block `[-half, half]² × [0, zb]`,
/// `n` (a multiple of 8) segments around and `rings` rings up to the apex, faces outwards.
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
    let hash = sha256::hex(&stl);
    let job = commands::job::example_job_with(|v| {
        v["meta"]["name"] = json!("dome");
        v["parts"][0]["source"] = json!({ "path": "dome.stl", "sha256": hash, "format": "stl" });
        v["tools"][0]["tool"]["flute_length"] = json!(30);
        v["tools"][0]["tool"]["stickout"] = json!(45);
        v["setups"][0]["stock"]["shape"] =
            json!({ "box": { "min": [-40, -40, 0], "max": [40, 40, 36] } });
        // The operation stands in for the zlevel kind of M3.10: its tool, feeds and heights
        // are the ones the strategy plans with.
        v["setups"][0]["operations"][0]["heights"] = json!({
            "step_down": 2.5, "allowance_xy": allowance, "allowance_z": allowance
        });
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
    let c = g.context.clone();
    let Some(PartGeom::Solid(part)) = g.parts.get("block") else {
        panic!("no mesh part");
    };
    // The part in the workpiece frame, as the engine hands drawings over (`planar`).
    let wp = Mesh::new(
        part.vertices().iter().map(|&p| p - c.wcs_origin).collect(),
        part.triangles().to_vec(),
    )
    .unwrap();
    let plan = zlevel::plan(&zlevel::ZLevel::default(), &c, &wp).unwrap();
    let op = &loaded.job.setups[0].operations[0];
    let params = LinkParams {
        op_pointer: c.op_pointer.clone(),
        setup_pointer: c.setup_pointer.clone(),
        safe_z: c.safe_z,
        feeds: op.feeds,
        linking: op.linking.clone(),
        ramp_limit: c.tool.ramp_limit(),
        tool_radius: c.tool.effective_diameter() / 2.0,
    };
    let linked = pathcraft_linking::link(&plan.toolpath, &params, g.start).unwrap();
    let mut items = vec![
        Item::ToolChange {
            tool: op.tool.clone(),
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
    let report = judged.report();
    let blocking: Vec<_> = report.blocking().collect();
    assert!(report.pass, "{blocking:#?}");
    assert_eq!(report.count("gouge"), 0);
    assert_eq!(report.metrics.max_gouge_mm, 0.0);

    // The leftover the oracle's stock model shows: nowhere less than the allowance (less the
    // gouge tolerance), and the allowance itself where the block top was cut at its own level.
    let (_, stock) = judged.into_report_and_stock();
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
