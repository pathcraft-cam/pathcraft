//! Simulation of a rotary setup (M6.17, `engine::sim_rotary`): `sim.stock`, `sim.advance` and
//! `sim.render_png` show the oracle's tri-dexel stock, the stock a rotary setup is judged on.
//! The mesh a front end draws from the returned columns (`sim_region::RegionColumns::mesh`) is
//! the oracle's stock: a vertical line through each Z ray's cell crosses it exactly at the ray's
//! interval ends (to f32). The path's `rotary` block gives the program's own A values and turns
//! each point's tool axis onto +Z; a rotary setup on a chain without a single part-side rotary
//! joint is refused. The job is a small square bar on the library's 4-axis LinuxCNC mill, faced
//! from A = 0, 90, 180 and 270 with T1 and again at A = 90 with T2, so its program is two files,
//! the second read from A = 0 again while the part stands at 270.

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
    let (mut ctx, _) = crate::rotary_tests::ctx(&bar_files());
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
            line_moves: Default::default(),
            blank: None,
        },
    );
    ctx
}

/// A 16 mm square bar 12 mm long on the A axis, faced to 14 mm from four sides with T1, then
/// at A = 90 down to the 12 mm square part with T2 (module docs). Small, so a pass of the
/// oracle's sweep stays short (D111).
fn bar_files() -> Vec<(&'static str, Vec<u8>)> {
    let stl = crate::tests::box_stl(Vec3::new(0.0, -6.0, -6.0), Vec3::new(12.0, 6.0, 6.0));
    let hash = sha256::hex(&stl);
    let mut files = crate::rotary_tests::square_bar(|job| {
        let feeds = json!({ "rpm": 18000, "cut": 1000, "plunge": 300 });
        let face = |id: &str, tool: &str, a: f64, bottom: f64| {
            json!({ "id": id, "tool": tool, "kind": { "facing": {} }, "feeds": feeds,
                    "tool_axis": { "indexed": { "joints": { "A": a } } },
                    "heights": { "bottom": bottom } })
        };
        let mut t2 = job["tools"][0].clone();
        t2["id"] = json!("t2");
        t2["tool"]["number"] = json!(2);
        job["tools"].as_array_mut().unwrap().push(t2);
        job["parts"][0]["source"]["sha256"] = json!(hash);
        let s = &mut job["setups"][0];
        s["stock"]["shape"] = json!({ "box": { "min": [0, -8, -8], "max": [12, 8, 8] } });
        s["operations"] = json!([
            face("a0", "t", 0.0, 7.0),
            face("a90", "t", 90.0, 7.0),
            face("a180", "t", 180.0, 7.0),
            face("a270", "t", 270.0, 7.0),
            face("again", "t2", 90.0, 6.0)
        ]);
    });
    files.retain(|f| f.0 != "w/bar.stl");
    files.push(("w/bar.stl", stl));
    files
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

pub(crate) fn f32s(v: &Value) -> Vec<f32> {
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
pub(crate) fn turned(v: Vec3, d: Vec3, deg: f64) -> Vec3 {
    let r = deg.to_radians();
    let (s, c) = (pathcraft_geom::m::sin(r), pathcraft_geom::m::cos(r));
    v * c + d.cross(v) * s + d * (d.dot(v) * (1.0 - c))
}

/// The comparison of M5.49 on a rotary setup: `sim.stock` draws the tri-dexel stock, before the
/// first move and after the last, and its mesh is the oracle's stock (`tri_dexel_snapshots` on
/// the simulation's own files and input), ray for ray; the grid holds each Z ray's top. The
/// bar's top drops from 8 to 7 (A = 0's facing; T2 faces the side at A = 90).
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
        let want = if k == 0 { 8.0 } else { 7.0 };
        assert!(
            (f64::from(top) - want).abs() < 0.05,
            "top {top} at step {k}"
        );
    }
}

/// The part turns in playback: the path's `rotary` block names A, its axis through the WCS
/// origin (no Y or Z) along the joint's direction (-X), and at the end of every step whose line
/// writes an A word the angle is that word's value, in both files: the second file's reading
/// starts from A = 0, its first rapid commands A270 (where the part stands, M6.13), and its
/// `G0 A90` is 90 (not 450, which an angle unwrapped along the path would give). Every point's angle turns its tool axis onto +Z.
#[test]
fn the_path_turns_the_part_by_the_programs_a_values() {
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
    // The A word of every step's line, against the angle at the step's end.
    let texts: Vec<String> = {
        let sim = ctx.session.simulations.values().next().unwrap();
        sim.files
            .iter()
            .map(|f| String::from_utf8(f.text.clone()).unwrap())
            .collect()
    };
    assert_eq!(texts.len(), 2, "one file per tool");
    let ends = u32s(&path["step_ends_u32"]);
    let files = u32s(&path["step_files_u32"]);
    let lines = u32s(&path["step_lines_u32"]);
    let mut words = Vec::new();
    for ((&e, &f), &l) in ends.iter().zip(&files).zip(&lines) {
        let line = texts[f as usize].lines().nth(l as usize - 1).unwrap();
        let Some(a) = line
            .split_whitespace()
            .find_map(|w| w.strip_prefix('A'))
            .map(|a| a.parse::<f32>().unwrap())
        else {
            continue;
        };
        assert_eq!(angles[e as usize], a, "file {f} line {l}: {line}");
        words.push((f, a));
    }
    assert_eq!(
        words,
        [
            (0, 0.0),
            (0, 90.0),
            (0, 180.0),
            (0, 270.0),
            (1, 270.0),
            (1, 90.0)
        ]
    );
}

/// A rotary setup whose chain has no single part-side rotary joint (here a second rotary joint
/// on the tool side) is refused as `unsupported_axis_mode`, never played back without its
/// turn; and a tri-dexel stock whose Z rays fit `max_cells` at no stride is refused at
/// `/max_cells`, never a region cut short.
#[test]
fn a_rotary_setup_playback_cannot_turn_or_hold_is_refused() {
    let mut ctx = session();
    let reg = Registry::new();
    for (cmd, params) in [
        (
            "sim.stock",
            json!({ "path": "w/job.json", "include_path": false, "max_cells": 1 }),
        ),
        (
            "sim.advance",
            json!({ "path": "w/job.json", "to": 0, "max_cells": 1 }),
        ),
    ] {
        let e = reg.invoke(&mut ctx, cmd, params).unwrap_err();
        assert_eq!(e.code, code::INVALID_PARAMS, "{cmd}: {e}");
        assert!(
            matches!(&e.location, Some(Location::Param { pointer }) if pointer == "/max_cells"),
            "{cmd}: {e:?}"
        );
    }
    // A B axis on the tool side as well: two rotary joints.
    let sim = ctx.session.simulations.values_mut().next().unwrap();
    let chain = &sim.input.kinematics;
    let mut joints = chain.joints().to_vec();
    let mut b = joints.iter().find(|j| j.is_rotary()).unwrap().clone();
    b.name = "B".into();
    b.dir = pathcraft_geom::UnitVec3::Y;
    joints.push(b);
    let mut input = (*sim.input).clone();
    input.kinematics = pathcraft_kin::Chain::new(joints, &["A"], &["X", "Y", "Z", "B"]).unwrap();
    sim.input = Arc::new(input);
    for (cmd, params) in [
        (
            "sim.stock",
            json!({ "path": "w/job.json", "include_path": false }),
        ),
        ("sim.advance", json!({ "path": "w/job.json", "to": 0 })),
    ] {
        let e = reg.invoke(&mut ctx, cmd, params).unwrap_err();
        assert_eq!(e.code, code::UNSUPPORTED_AXIS_MODE, "{cmd}: {e}");
    }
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

/// M2l.11: a tri-dexel stock with more Z rays than `max_cells` plays thinned: its region's
/// columns are the lattice's `ray_stride × ray_stride` blocks, each holding the material every
/// ray of the block holds, within `max_cells`, and the stock's outer extent moves by less than
/// one thinned cell; `sim.advance` gives the same region.
#[test]
fn more_z_rays_than_max_cells_go_out_thinned() {
    let mut ctx = session();
    let oracle = oracle_stock(&ctx, usize::MAX);
    let g = oracle.grid;
    let rays = g.nx * g.ny;
    let cap = rays - 1;
    let v = Registry::new()
        .invoke(
            &mut ctx,
            "sim.stock",
            json!({ "path": "w/job.json", "include_path": false, "max_cells": cap }),
        )
        .unwrap_or_else(|e| panic!("{e}"));
    let region = &v["value"]["stock"]["region"];
    let stride = region["ray_stride"].as_u64().unwrap() as u32;
    assert!(stride >= 2, "{region:#}");
    let drawn = decode(region);
    assert!(drawn.columns.len() <= cap);
    let lattice = [g.i0, g.j0, g.i0 + g.nx as i64, g.j0 + g.ny as i64];
    let all = crate::sim_rotary::columns(&oracle).unwrap();
    let want = crate::sim_rotary::thinned(&all, stride, lattice);
    // The stock's outer extent moves by less than one thinned cell.
    let extent = |c: &crate::sim_region::RegionColumns| {
        let lo_i = c.columns.keys().map(|k| k.0).min().unwrap() as f64 * c.cell;
        let hi_i = (c.columns.keys().map(|k| k.0).max().unwrap() + 1) as f64 * c.cell;
        let lo_j = c.columns.keys().map(|k| k.1).min().unwrap() as f64 * c.cell;
        let hi_j = (c.columns.keys().map(|k| k.1).max().unwrap() + 1) as f64 * c.cell;
        [lo_i, hi_i, lo_j, hi_j]
    };
    for (a, b) in extent(&want).iter().zip(extent(&all)) {
        assert!(
            (a - b).abs() < want.cell,
            "{:?} {:?}",
            extent(&want),
            extent(&all)
        );
    }
    assert_eq!(drawn.cell, want.cell);
    assert_eq!(
        drawn.columns.keys().collect::<Vec<_>>(),
        want.columns.keys().collect::<Vec<_>>()
    );
    for (k, iv) in &want.columns {
        let got = &drawn.columns[k];
        assert_eq!(got.len(), iv.len(), "{k:?}");
        for (a, b) in got.iter().zip(iv) {
            assert_eq!((a.0 as f32, a.1 as f32), (b.0 as f32, b.1 as f32), "{k:?}");
        }
    }
    let a = Registry::new()
        .invoke(
            &mut ctx,
            "sim.advance",
            json!({ "path": "w/job.json", "to": v["value"]["steps"], "max_cells": cap }),
        )
        .unwrap();
    assert_eq!(a["value"]["region"], *region);
    // Every ray fits: none thinned.
    let v = Registry::new()
        .invoke(
            &mut ctx,
            "sim.stock",
            json!({ "path": "w/job.json", "include_path": false, "max_cells": rays }),
        )
        .unwrap();
    assert_eq!(v["value"]["stock"]["region"]["ray_stride"], json!(1));
}

/// M2l.11: thinning keeps, per aligned block of rays, the material all of them hold; a block at
/// the lattice's edge keeps the rays it has there; a block with a ray of the lattice without
/// material has no column; stride 1 changes nothing.
#[test]
fn thinning_intersects_the_rays_of_a_block() {
    use crate::sim_region::RegionColumns;
    let mut columns = std::collections::BTreeMap::new();
    // Block (0, 0) of stride 2: cells 0..2 × 0..2, all with material.
    columns.insert((0, 0), vec![(0.0, 5.0)]);
    columns.insert((1, 0), vec![(1.0, 4.0), (4.5, 6.0)]);
    columns.insert((0, 1), vec![(0.0, 3.0), (3.5, 9.0)]);
    columns.insert((1, 1), vec![(0.5, 10.0)]);
    // Block (-1, 0): column -1 only, the lattice's edge: kept with its two rays.
    columns.insert((-1, 0), vec![(0.0, 5.0)]);
    columns.insert((-1, 1), vec![(1.0, 6.0)]);
    // Block (1, 0): cells 2..4 × 0..2 of the lattice, cell (3, 1) without material: none.
    columns.insert((2, 0), vec![(0.0, 5.0)]);
    columns.insert((3, 0), vec![(0.0, 5.0)]);
    columns.insert((2, 1), vec![(0.0, 5.0)]);
    let c = RegionColumns {
        cell: 0.5,
        columns,
        unsupported: None,
    };
    let lattice = [-1, 0, 4, 2];
    assert_eq!(crate::sim_rotary::thinned(&c, 1, lattice), c);
    let t = crate::sim_rotary::thinned(&c, 2, lattice);
    assert_eq!(t.cell, 1.0);
    assert_eq!(t.columns.len(), 2, "{:?}", t.columns);
    assert_eq!(t.columns[&(0, 0)], vec![(1.0, 3.0), (3.5, 4.0), (4.5, 5.0)]);
    assert_eq!(t.columns[&(-1, 0)], vec![(1.0, 5.0)]);
    assert_eq!(crate::sim_rotary::thinned_count(-1, 0, 3, 2, 2), 2);
    assert_eq!(crate::sim_rotary::thinned_count(0, 0, 4, 4, 2), 4);
    assert_eq!(crate::sim_rotary::thinned_count(0, 0, 0, 4, 2), 0);
}

/// M2l.11: example 51's stock, more Z rays than the app's cell cap (`1 << 18`, the 3D view's
/// `VIEW_MAX_CELLS`), plays within it: its region comes thinned.
#[test]
fn example_51_plays_within_the_view_s_cell_cap() {
    let mut ctx = crate::corpus_tests::ctx();
    let cap = 1usize << 18;
    let v = Registry::new()
        .invoke(
            &mut ctx,
            "sim.stock",
            json!({ "path": "corpus/51-stepped-bar/job.json", "include_path": false, "at": 0, "max_cells": cap }),
        )
        .unwrap_or_else(|e| panic!("{e}"));
    let stock = &v["value"]["stock"];
    let region = &stock["region"];
    assert!(region.get("unsupported").is_none(), "{region:#}");
    assert!(region["ray_stride"].as_u64().unwrap() >= 2, "{region:#}");
    let cells = stock["nx"].as_u64().unwrap() * stock["ny"].as_u64().unwrap();
    assert!(cells as usize <= cap);
    assert!(region["columns"].as_u64().unwrap() as usize <= cap);
    let a = Registry::new()
        .invoke(
            &mut ctx,
            "sim.advance",
            json!({ "path": "corpus/51-stepped-bar/job.json", "from": 0, "to": 1, "max_cells": cap }),
        )
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(a["value"]["at"], json!(1));
}
