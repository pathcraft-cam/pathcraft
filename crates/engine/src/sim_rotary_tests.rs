//! Simulation of a rotary setup (M6.17, `engine::sim_rotary`): `sim.stock`, `sim.advance` and
//! `sim.render_png` show the oracle's tri-dexel stock, the stock a rotary setup is judged on.
//! The mesh a front end draws from the returned columns (`sim_region::RegionColumns::mesh`) is
//! the oracle's stock: a vertical line through each Z ray's cell crosses it exactly at the ray's
//! interval ends (to f32). The path's `rotary` block turns each point's tool axis onto +Z, and
//! at each index rotation the angle is the index angle. The job is M6.14's square bar on the
//! library's 4-axis LinuxCNC mill, faced from A = 0, 90, 180 and 270.

use crate::load;
use crate::pipeline;
use crate::sim_region_tests::assert_mesh_is;
use crate::sim_region_tests::decode;
use crate::*;
use pathcraft_geom::Vec3;
use pathcraft_oracle::ProgramFile;
use pathcraft_oracle::SnapshotAt;
use pathcraft_oracle::tridexel::TriDexel;
use serde_json::json;
use std::sync::Arc;

/// A session holding the square bar's simulation, made from its posted program and the
/// oracle's input for the setup as `job.run` keeps them, without the oracle's judgement, which
/// playback does not read (the stock is the oracle's own snapshot pass).
fn session() -> Ctx {
    let files = crate::rotary_tests::square_bar(|_| {});
    let (mut ctx, _) = crate::rotary_tests::ctx(&files);
    let loaded = load::load_job(
        &ctx,
        &load::JobSource {
            path: Some("w/job.json".to_owned()),
            job: None,
            session: false,
        },
    )
    .unwrap();
    let g = pipeline::generate(&ctx, &loaded, None).unwrap();
    let machine = pipeline::machine(&ctx, &loaded).unwrap().clone();
    let (posted, _) = pipeline::post_mapped(&loaded, &machine, &g).unwrap();
    let (input, _) = pipeline::verify_input_for(
        &ctx,
        &loaded,
        &machine,
        g.setup_index,
        &g.context,
        &g.parts,
        g.start,
    )
    .unwrap();
    assert!(crate::sim_rotary::is_rotary(&input));
    let tools: Vec<u32> = posted.files.iter().map(|f| f.tool).collect();
    let files: Arc<[ProgramFile]> = posted
        .files
        .iter()
        .zip(crate::verified::file_labels(&tools))
        .map(|(f, name)| ProgramFile {
            name,
            text: f.text.clone().into_bytes(),
            tool: Some(f.tool),
        })
        .collect();
    ctx.session.simulations.insert(
        (loaded.label(), g.setup_id.clone()),
        sim::Simulation {
            setup: g.setup_id,
            files,
            input: Arc::new(input),
            pass: false,
            // A rotary setup has no heightmap: the oracle judges it on the tri-dexel stock.
            final_stock: None,
            limits: crate::cycle_time::Limits::of_machine(&machine),
            play: None,
        },
    );
    ctx
}

/// The oracle's tri-dexel stock of the session's simulation after `k` steps.
fn oracle_stock(ctx: &Ctx, k: usize) -> TriDexel {
    let sim = ctx.session.simulations.values().next().unwrap();
    let steps = sim::timeline(sim, 10.0, crate::preview::MAX_SEGMENTS)
        .unwrap()
        .steps;
    let at = if k >= steps.len() {
        SnapshotAt {
            file: sim.files.len() - 1,
            line: usize::MAX,
        }
    } else {
        sim::snapshot_at(&steps, k)
    };
    pathcraft_oracle::tri_dexel_snapshots(&sim.files, &sim.input, &[at], &Cancel::never())
        .unwrap()
        .remove(0)
        .expect("a rotary setup's tri-dexel stock")
}

/// Every Z ray of `t` with material, as columns of its lattice.
fn z_columns(t: &TriDexel) -> crate::sim_region_tests::Columns {
    let g = t.grid;
    let mut out = Vec::new();
    for j in 0..g.ny {
        for i in 0..g.nx {
            let iv = t.z_ray(i, j);
            if !iv.is_empty() {
                out.push((
                    (g.i0 + i as i64, g.j0 + j as i64),
                    iv.iter()
                        .map(|&[a, b]| (f64::from(a), f64::from(b)))
                        .collect(),
                ));
            }
        }
    }
    out
}

fn f32s(v: &Value) -> Vec<f32> {
    base64::decode(v.as_str().unwrap())
        .unwrap()
        .as_chunks::<4>()
        .0
        .iter()
        .map(|b| f32::from_le_bytes(*b))
        .collect()
}

fn u32s(v: &Value) -> Vec<u32> {
    base64::decode(v.as_str().unwrap())
        .unwrap()
        .as_chunks::<4>()
        .0
        .iter()
        .map(|b| u32::from_le_bytes(*b))
        .collect()
}

/// `v` turned by `deg` about the unit axis `d` (right-hand rule; Rodrigues' formula).
fn turned(v: Vec3, d: Vec3, deg: f64) -> Vec3 {
    let r = deg.to_radians();
    let (s, c) = (pathcraft_geom::m::sin(r), pathcraft_geom::m::cos(r));
    v * c + d.cross(v) * s + d * (d.dot(v) * (1.0 - c))
}

/// The comparison of M5.49 on a rotary setup: `sim.stock` draws the tri-dexel stock, before the
/// first move and after the last, and its mesh is the oracle's stock (`tri_dexel_snapshots` on
/// the simulation's own files and input), ray for ray; the grid holds each Z ray's top. The
/// bar's 30 mm square is faced to 24 mm: its top drops from 15 to 12.
#[test]
fn the_drawn_rotary_stock_is_the_oracles_tri_dexel_stock() {
    let mut ctx = session();
    let v = Registry::new()
        .invoke(
            &mut ctx,
            "sim.stock",
            json!({ "path": "w/job.json", "include_path": false, "at_many": [0], "stride": 1 }),
        )
        .unwrap_or_else(|e| panic!("{e}\n{:#?}", e.diagnostics));
    let value = &v["value"];
    let steps = value["steps"].as_u64().unwrap() as usize;
    assert!(steps > 0);
    assert!(value["max_stocks"].as_u64().unwrap() >= 2);
    for (k, stock) in [(steps, &value["stock"]), (0, &value["stocks"][0]["stock"])] {
        let oracle = oracle_stock(&ctx, k);
        let region = &stock["region"];
        assert!(region.get("unsupported").is_none(), "{region:#}");
        assert_mesh_is(&decode(region), oracle.grid.cell, &z_columns(&oracle));
        // The grid: the Z rays' tops, the bottom where a ray holds no material.
        let g = oracle.grid;
        assert_eq!(stock["nx"], json!(g.nx));
        assert_eq!(stock["ny"], json!(g.ny));
        assert_eq!(stock["bottom"], json!(oracle.bottom()));
        let heights = f32s(&stock["heights_f32"]);
        for j in 0..g.ny {
            for i in 0..g.nx {
                let want = oracle.z_top(i, j).map_or(oracle.bottom() as f32, |z| {
                    f64::from(z).clamp(oracle.bottom(), oracle.stock_top()) as f32
                });
                assert_eq!(heights[j * g.nx + i], want, "cell ({i}, {j}) at {k}");
            }
        }
        let top = heights.iter().copied().fold(f32::NEG_INFINITY, f32::max);
        let want = if k == 0 { 15.0 } else { 12.0 };
        assert!(
            (f64::from(top) - want).abs() < 0.05,
            "top {top} at step {k}"
        );
    }
}

/// The part turns in playback: the path's `rotary` block names A, its axis through the WCS
/// origin along the joint's direction (-X), and an angle per point that turns the point's tool
/// axis onto +Z; after each index rotation the angle is the index angle (0, 90, 180, 270,
/// continuous along the path).
#[test]
fn the_path_turns_the_part_to_each_index_angle() {
    let mut ctx = session();
    let v = Registry::new()
        .invoke(
            &mut ctx,
            "sim.stock",
            json!({ "path": "w/job.json", "at": 0 }),
        )
        .unwrap_or_else(|e| panic!("{e}\n{:#?}", e.diagnostics));
    let path = &v["value"]["path"];
    let rotary = &path["rotary"];
    assert_eq!(rotary["joint"], "A");
    // The axis runs through the WCS origin (D63): its point has no Y or Z.
    assert_eq!(rotary["axis_point"][1], json!(0.0));
    assert_eq!(rotary["axis_point"][2], json!(0.0));
    assert_eq!(rotary["axis_dir"], json!([-1.0, 0.0, 0.0]));
    let d = Vec3::new(-1.0, 0.0, 0.0);
    let points = f32s(&path["points_f32"]);
    let angles = f32s(&rotary["angles_f32"]);
    assert_eq!(angles.len() * 6, points.len());
    for (k, (p, &a)) in points.as_chunks::<6>().0.iter().zip(&angles).enumerate() {
        let axis = Vec3::new(f64::from(p[3]), f64::from(p[4]), f64::from(p[5]));
        let up = turned(axis, d, f64::from(a));
        assert!(
            (up - Vec3::new(0.0, 0.0, 1.0)).length() < 1e-5,
            "point {k}: axis {axis:?} turned by {a} is {up:?}"
        );
    }
    // The angle at the end of each step that turns A alone (`G0 A…`), in program order.
    let text = {
        let sim = ctx.session.simulations.values().next().unwrap();
        String::from_utf8(sim.files[0].text.clone()).unwrap()
    };
    let lines: Vec<&str> = text.lines().collect();
    let ends = u32s(&path["step_ends_u32"]);
    let step_lines = u32s(&path["step_lines_u32"]);
    let turns: Vec<f32> = step_lines
        .iter()
        .zip(&ends)
        .filter(|(l, _)| {
            let t = lines[**l as usize - 1].trim();
            t.starts_with("G0 A")
        })
        .map(|(_, &e)| angles[e as usize])
        .collect();
    assert_eq!(turns, [0.0, 90.0, 180.0, 270.0]);
}

/// `sim.advance` gives the tri-dexel stock as `sim.stock` does: a caller that applies every
/// result (the changed cells of the grid, and the region whenever a ray changed) holds, after
/// each call, the grid and the region of `sim.stock` at that step, bit for bit; a whole result
/// is the same as well. A run of steps that changes no ray (the start) returns no cells and no
/// region.
#[test]
fn sim_advance_follows_the_rotary_stock_step_by_step() {
    let mut ctx = session();
    let reg = Registry::new();
    let stock_at = |ctx: &mut Ctx, k: usize| -> Value {
        reg.invoke(
            ctx,
            "sim.stock",
            json!({ "path": "w/job.json", "include_path": false, "at": k, "stride": 2 }),
        )
        .unwrap()["value"]["stock"]
            .clone()
    };
    let advance = |ctx: &mut Ctx, from: Option<usize>, to: usize| -> Value {
        let mut p = json!({ "path": "w/job.json", "to": to, "stride": 2 });
        if let Some(f) = from {
            p["from"] = json!(f);
        }
        reg.invoke(ctx, "sim.advance", p)
            .unwrap_or_else(|e| panic!("{e}\n{:#?}", e.diagnostics))["value"]
            .clone()
    };
    let start = advance(&mut ctx, None, 0);
    assert_eq!(start["full"], true);
    let steps = start["steps"].as_u64().unwrap() as usize;
    let (nx, ny) = (
        start["grid"]["nx"].as_u64().unwrap() as usize,
        start["grid"]["ny"].as_u64().unwrap() as usize,
    );
    let mut grid = f32s(&start["heights_f32"]);
    let mut region = start["region"].clone();
    assert_eq!(grid.len(), nx * ny);
    // The first step is the first rapid: no ray changes.
    let first = advance(&mut ctx, Some(0), 1);
    assert_eq!(first["rect"]["nx"], 0, "{first:#}");
    assert!(first.get("region").is_none());
    let stride = steps.div_ceil(6).max(1);
    let mut at = 1;
    let mut checked = 0;
    while at < steps {
        let to = (at + stride).min(steps);
        let r = advance(&mut ctx, Some(at), to);
        assert_eq!(r["full"], false);
        assert_eq!(r["at"], json!(to));
        let (i0, j0) = (
            r["rect"]["i"].as_u64().unwrap() as usize,
            r["rect"]["j"].as_u64().unwrap() as usize,
        );
        let w = r["rect"]["nx"].as_u64().unwrap() as usize;
        let h = f32s(&r["heights_f32"]);
        for (n, z) in h.iter().enumerate() {
            grid[(j0 + n / w.max(1)) * nx + i0 + n % w.max(1)] = *z;
        }
        if r.get("region").is_some() {
            region = r["region"].clone();
        }
        let want = stock_at(&mut ctx, to);
        assert_eq!(grid, f32s(&want["heights_f32"]), "the grid at step {to}");
        assert_eq!(region, want["region"], "the region at step {to}");
        checked += 1;
        at = to;
    }
    assert!(checked >= 3);
    // A whole result at the end is the same stock.
    let whole = advance(&mut ctx, None, steps);
    assert_eq!(whole["full"], true);
    assert_eq!(f32s(&whole["heights_f32"]), grid);
    assert_eq!(whole["region"], region);
}

/// `sim.render_png` draws a rotary setup's final tri-dexel stock from above, the same bytes on
/// every call: the faced bar is cut all over its top, and around it lies the background.
#[test]
fn sim_render_png_draws_the_rotary_stock_from_above() {
    let mut ctx = session();
    // `sim.render_png` runs the pipeline of `job.run` (with the oracle's judgement); the
    // simulation in the session is not its source. The picture is drawn either way.
    let png = |ctx: &mut Ctx| {
        Registry::new()
            .invoke(
                ctx,
                "sim.render_png",
                json!({ "path": "w/job.json", "size": 64 }),
            )
            .unwrap_or_else(|e| panic!("{e}\n{:#?}", e.diagnostics))["value"]
            .clone()
    };
    let a = png(&mut ctx);
    assert_eq!(a["pass"], true, "{:#}", a["report"]);
    assert!(a["width"].as_u64().unwrap() > 0);
    let oracle = oracle_stock(&ctx, usize::MAX);
    assert_eq!(a["cell_mm"], json!(oracle.grid.cell));
    let initial = oracle_stock(&ctx, 0);
    let img = crate::commands::render::hillshade_tri_dexel(&oracle, &initial, 64);
    let bytes = crate::commands::render::encode_png(&img).unwrap();
    assert_eq!(a["sha256"], json!(sha256::hex(&bytes)));
    // The bar's top is cut (blue), the background lies around it, and nothing is uncut.
    let px: Vec<[u8; 3]> = img.rgb.as_chunks::<3>().0.to_vec();
    let bg = [40, 44, 52];
    let background = px.iter().filter(|p| **p == bg).count();
    let cut = px.iter().filter(|p| **p != bg && p[2] > p[0]).count();
    assert!(background > 0 && cut > 0, "{background} {cut}");
    assert_eq!(background + cut, px.len());
}
