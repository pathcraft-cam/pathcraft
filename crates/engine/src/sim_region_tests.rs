//! The thread region's stock in simulation (M5.49, D92): `sim.stock` and `sim.advance` return
//! the tri-dexel columns the oracle judged a thread mill on, and the mesh a front end draws from
//! them (`sim_region::RegionColumns::mesh`) is the oracle's stock: a vertical line through each
//! column meets it exactly at the ends of the column's intervals (to f32), and its cells are
//! the region's. `sim.render_png`'s top view shows the region's column tops.

use crate::load;
use crate::pipeline;
use crate::sim_region::RegionColumns;
use crate::tests::ctx_with;
use crate::*;
use pathcraft_oracle::ProgramFile;
use pathcraft_oracle::RegionStock;
use pathcraft_oracle::SnapshotAt;
use serde_json::json;
use std::sync::Arc;

/// A session holding the M6 × 1 tapped block's simulation, made from its posted program and
/// the oracle's input for the setup as `job.run` keeps it, but without the oracle's judgement,
/// which playback does not read (the stock and the region are the oracle's own passes): the
/// judgement of the thread takes minutes, the stock and the region seconds.
fn session() -> Ctx {
    session_with(|_| {})
}

/// [`session`] of the M6 block's job after `edit`.
fn session_with(edit: impl Fn(&mut Value)) -> Ctx {
    let mut files = crate::thread_tests::m6_block_files();
    if let Some(f) = files.iter_mut().find(|f| f.0 == "j/job.json") {
        let mut job: Value = serde_json::from_slice(&f.1).unwrap();
        edit(&mut job);
        f.1 = serde_json::to_vec(&job).unwrap();
    }
    let mut ctx = ctx_with(&files);
    let loaded = load::load_job(
        &ctx,
        &load::JobSource {
            path: Some("j/job.json".to_owned()),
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
    let end = SnapshotAt {
        file: files.len() - 1,
        line: usize::MAX,
    };
    let final_stock = pathcraft_oracle::stock_snapshots(&files, &input, &[end])
        .unwrap()
        .pop()
        .flatten()
        .map(Arc::new);
    ctx.session.simulations.insert(
        (loaded.label(), g.setup_id.clone()),
        sim::Simulation {
            setup: g.setup_id,
            files,
            input: Arc::new(input),
            pass: false,
            final_stock,
            limits: crate::cycle_time::Limits::of_machine(&machine),
            play: None,
            line_moves: Default::default(),
            blank: None,
        },
    );
    ctx
}

/// The region of a `region` value, read back as a front end reads it.
pub(crate) fn decode(region: &Value) -> RegionColumns {
    let bytes = |k: &str| base64::decode(region[k].as_str().unwrap()).unwrap();
    let cols: Vec<i32> = bytes("columns_i32")
        .as_chunks::<4>()
        .0
        .iter()
        .map(|b| i32::from_le_bytes(*b))
        .collect();
    let ivs: Vec<f32> = bytes("intervals_f32")
        .as_chunks::<4>()
        .0
        .iter()
        .map(|b| f32::from_le_bytes(*b))
        .collect();
    RegionColumns::from_flat(region["cell_mm"].as_f64().unwrap(), &cols, &ivs, None).unwrap()
}

/// The heights at which the vertical line through `(x, y)` crosses the triangles `t`, rising.
fn crossings<'a>(
    p: &[[f32; 3]],
    t: impl Iterator<Item = &'a [u32; 3]>,
    x: f64,
    y: f64,
) -> Vec<f64> {
    let mut zs = Vec::new();
    for tri in t {
        let [a, b, c] = tri.map(|k| p[k as usize].map(f64::from));
        let d = (b[0] - a[0]) * (c[1] - a[1]) - (c[0] - a[0]) * (b[1] - a[1]);
        if d.abs() < 1e-12 {
            continue; // a side face
        }
        let u = ((x - a[0]) * (c[1] - a[1]) - (c[0] - a[0]) * (y - a[1])) / d;
        let v = ((b[0] - a[0]) * (y - a[1]) - (x - a[0]) * (b[1] - a[1])) / d;
        if u > 0.0 && v > 0.0 && u + v < 1.0 {
            zs.push(a[2] + u * (b[2] - a[2]) + v * (c[2] - a[2]));
        }
    }
    zs.sort_by(f64::total_cmp);
    zs
}

/// Asserts that the mesh drawn from `drawn` is the oracle's region `oracle` (module docs).
fn assert_drawn_is(drawn: &RegionColumns, oracle: &RegionStock) {
    let columns: Columns = oracle.columns().map(|(k, iv)| (k, iv.to_vec())).collect();
    assert_eq!(drawn.intervals() as u64, oracle.intervals());
    assert_mesh_is(drawn, oracle.cell(), &columns);
}

/// Columns of a stock by cell: each cell's material intervals, rising.
pub(crate) type Columns = Vec<((i64, i64), Vec<(f64, f64)>)>;

/// Asserts that the mesh drawn from `drawn` is the stock of `oracle`'s columns of cell `c`
/// (module docs): its cells are theirs, and a vertical line through a point of each crosses
/// the mesh exactly at its intervals' ends (to f32).
pub(crate) fn assert_mesh_is(drawn: &RegionColumns, c: f64, oracle: &Columns) {
    let mesh = drawn.mesh(crate::sim_region::MAX_REGION_TRIANGLES);
    assert!(mesh.unsupported.is_none(), "{:?}", mesh.unsupported);
    let p: Vec<[f32; 3]> = mesh.positions.as_chunks::<3>().0.to_vec();
    let t: Vec<[u32; 3]> = mesh.indices.as_chunks::<3>().0.to_vec();
    assert!(!t.is_empty());
    assert_eq!(drawn.cell, c);
    assert_eq!(drawn.columns.len(), oracle.len());
    let mut cells: Vec<(i64, i64)> = Vec::new();
    for s in drawn.spans() {
        for i in s[1]..s[2] {
            cells.push((i, s[0]));
        }
    }
    cells.sort_unstable();
    let mut want: Vec<(i64, i64)> = oracle.iter().map(|(k, _)| *k).collect();
    want.sort_unstable();
    assert_eq!(cells, want);
    // The faces seen from above, under each cell they reach (a face is a run of cells along a
    // row, two triangles): a vertical line inside a cell can cross no other.
    let mut by_cell: std::collections::BTreeMap<(i64, i64), Vec<[u32; 3]>> = Default::default();
    for tri in &t {
        let [a, b, d] = tri.map(|k| p[k as usize].map(f64::from));
        let area = (b[0] - a[0]) * (d[1] - a[1]) - (d[0] - a[0]) * (b[1] - a[1]);
        if area.abs() < 1e-3 * c * c {
            continue; // a side face
        }
        let cells = |k: usize| {
            let lo = a[k].min(b[k]).min(d[k]) / c;
            let hi = a[k].max(b[k]).max(d[k]) / c;
            (lo.round() as i64)..(hi.round() as i64)
        };
        for i in cells(0) {
            for j in cells(1) {
                by_cell.entry((i, j)).or_default().push(*tri);
            }
        }
    }
    for &((i, j), ref iv) in oracle {
        // A point inside the cell, off its quads' diagonals.
        let (x, y) = ((i as f64 + 0.3) * c, (j as f64 + 0.6) * c);
        let zs = crossings(&p, by_cell.get(&(i, j)).into_iter().flatten(), x, y);
        let ends: Vec<f64> = iv.iter().flat_map(|&(lo, hi)| [lo, hi]).collect();
        assert_eq!(zs.len(), ends.len(), "column ({i}, {j}): {zs:?} vs {iv:?}");
        for (a, b) in zs.iter().zip(&ends) {
            assert!(
                (a - b).abs() <= 1e-5 * b.abs().max(1.0),
                "column ({i}, {j}): {zs:?} vs {iv:?}"
            );
        }
    }
}

/// The oracle's region of the session's simulation after `k` steps.
fn oracle_region(ctx: &Ctx, k: usize) -> Option<RegionStock> {
    let sim = ctx.session.simulations.values().next().unwrap();
    let steps = sim::timeline(sim, 10.0, crate::preview::MAX_SEGMENTS)
        .unwrap()
        .steps;
    pathcraft_oracle::region_snapshots(
        &sim.files,
        &sim.input,
        &[sim::snapshot_at(&steps, k.min(steps.len()))],
        &Cancel::never(),
    )
    .unwrap()
    .remove(0)
}

/// M5.49's comparison: on the M6 × 1 tapped block, `sim.stock` after the last step draws the
/// thread region, and its mesh is the oracle's region stock (`region_snapshots` on the
/// simulation's own files and input), column for column: the line through a point of each
/// column crosses the mesh at its intervals' ends (to f32), nowhere else; its cells are the
/// region's, and some column holds the thread's grooves. Before any move there is no region.
#[test]
fn the_drawn_thread_region_is_the_oracles_stock() {
    let mut ctx = session();
    let v = Registry::new()
        .invoke(
            &mut ctx,
            "sim.stock",
            json!({ "path": "j/job.json", "include_path": false, "at_many": [0] }),
        )
        .unwrap_or_else(|e| panic!("{e}\n{:#?}", e.diagnostics));
    let value = &v["value"];
    let region = &value["stock"]["region"];
    assert!(region.is_object(), "no region: {value:#}");
    assert!(region.get("unsupported").is_none(), "{region:#}");
    assert!(value["stocks"][0]["stock"].get("region").is_none());
    let steps = value["steps"].as_u64().unwrap() as usize;
    let oracle = oracle_region(&ctx, steps).expect("the oracle's region");
    assert!(oracle.columns().any(|(_, iv)| iv.len() > 1));
    assert_eq!(region["columns"], json!(oracle.columns().count()));
    assert_eq!(region["intervals"], json!(oracle.intervals()));
    assert_drawn_is(&decode(region), &oracle);
}

/// `sim.advance` gives the region as `sim.stock` does: with a whole grid (`full`) the region at
/// `to`; stepping forward, the region only when one of its columns changed since `from`, so a
/// caller that applies every result holds the oracle's region at each step; none before the
/// thread mill's first move.
#[test]
fn sim_advance_brings_the_region_when_it_changes() {
    let mut ctx = session();
    let r = Registry::new();
    let advance = |ctx: &mut Ctx, from: Option<usize>, to: usize| {
        let mut p = json!({ "path": "j/job.json", "to": to });
        if let Some(f) = from {
            p["from"] = json!(f);
        }
        r.invoke(ctx, "sim.advance", p)
            .unwrap_or_else(|e| panic!("{e}"))["value"]
            .clone()
    };
    let start = advance(&mut ctx, None, 0);
    assert!(start.get("region").is_none());
    let steps = start["steps"].as_u64().unwrap() as usize;
    let whole = advance(&mut ctx, None, steps);
    assert_eq!(whole["full"], json!(true));
    assert_drawn_is(
        &decode(&whole["region"]),
        &oracle_region(&ctx, steps).unwrap(),
    );
    // Forward in chunks from the start: the held region is the oracle's after every chunk.
    let chunk = steps.div_ceil(6).max(1);
    let (mut held, mut at, mut sent) = (None, 0, 0);
    while at < steps {
        let to = (at + chunk).min(steps);
        let v = advance(&mut ctx, Some(at), to);
        assert_eq!(v["full"], json!(false));
        if let Some(region) = v.get("region") {
            held = Some(decode(region));
            sent += 1;
        }
        match (oracle_region(&ctx, to), &held) {
            (Some(o), Some(h)) => assert_drawn_is(h, &o),
            (None, None) => {}
            (o, h) => panic!("at {to}: oracle {}, held {}", o.is_some(), h.is_some()),
        }
        at = to;
    }
    assert!(sent >= 1);
    // The keyframes, with the region's tiles their players carry, stay within the budget.
    let play = ctx
        .session
        .simulations
        .values()
        .next()
        .and_then(|s| s.play.as_deref())
        .unwrap();
    assert!(
        play.keyframe_bytes() <= crate::play::KEYFRAME_BUDGET,
        "{} bytes",
        play.keyframe_bytes()
    );
    // A call that runs no step changes no column and sends no region.
    let v = advance(&mut ctx, Some(steps), steps);
    assert!(v.get("region").is_none(), "{v:#}");
}

/// `sim.render_png`'s top view draws the region's column tops where it has them: the image with
/// the region differs from the heightmap's alone.
#[test]
fn the_hillshade_shows_the_region_from_above() {
    let ctx = session();
    let sim = ctx.session.simulations.values().next().unwrap();
    let hm = sim.final_stock.as_deref().unwrap();
    let region = crate::sim_region::final_region(&sim.files, &sim.input, &Cancel::never())
        .unwrap()
        .unwrap()
        .expect("a region");
    // The WCS is at the stock's top.
    let with = crate::commands::render::hillshade(hm, 0.0, 4096, Some(&region));
    let without = crate::commands::render::hillshade(hm, 0.0, 4096, None);
    assert_eq!((with.width, with.height), (without.width, without.height));
    let differ = with
        .rgb
        .chunks(3)
        .zip(without.rgb.chunks(3))
        .filter(|(a, b)| a != b)
        .count();
    assert!(differ > 0, "the region changes nothing");
}

/// Review N1 and S1 of #613: once there is a region, every tool's moves are replayed into its
/// tiles, so a facing with the drill after the thread changes the region's columns (it caps
/// them at −0.5). `sim.advance`, stepped forward in chunks, brings those changes too: the
/// region it holds is the oracle's after every chunk, the facing's chunks included. The
/// program is longer than the first keyframe interval, so keyframes are kept, and with the
/// region's tiles and move log they carry they stay within the budget.
#[test]
fn another_tool_after_the_thread_changes_the_region_too() {
    let mut ctx = session_with(|job| {
        job["setups"][0]["operations"]
            .as_array_mut()
            .unwrap()
            .push(json!({
                "id": "face", "tool": "drill", "kind": { "facing": {} },
                "feeds": { "rpm": 18000, "cut": 1000, "plunge": 300 },
                "heights": { "bottom": -0.5 }
            }));
    });
    let r = Registry::new();
    let advance = |ctx: &mut Ctx, from: Option<usize>, to: usize| {
        let mut p = json!({ "path": "j/job.json", "to": to });
        if let Some(f) = from {
            p["from"] = json!(f);
        }
        r.invoke(ctx, "sim.advance", p)
            .unwrap_or_else(|e| panic!("{e}"))["value"]
            .clone()
    };
    let steps = advance(&mut ctx, None, 0)["steps"].as_u64().unwrap() as usize;
    assert!(steps > crate::play::FIRST_INTERVAL, "{steps} steps");
    // The thread's last step: the drill (T1) is loaded again after it.
    let sim = ctx.session.simulations.values().next().unwrap();
    let t = sim::timeline(sim, 10.0, crate::preview::MAX_SEGMENTS).unwrap();
    let thread_end = t.tools.last().unwrap().0;
    assert!(thread_end < steps);
    let (mut held, mut at, mut after) = (None, 0, 0);
    while at < steps {
        let to = (at + 8).min(steps);
        let v = advance(&mut ctx, Some(at), to);
        if let Some(region) = v.get("region") {
            held = Some(decode(region));
            if at >= thread_end {
                after += 1;
            }
        }
        match (oracle_region(&ctx, to), &held) {
            (Some(o), Some(h)) => assert_drawn_is(h, &o),
            (None, None) => {}
            (o, h) => panic!("at {to}: oracle {}, held {}", o.is_some(), h.is_some()),
        }
        at = to;
    }
    assert!(after >= 1, "the facing's change to the region never came");
    // A fresh player answers as the warmed one (review B1(a)): the region's reach is known
    // from the timeline, not from an earlier result.
    let keep = ctx
        .session
        .simulations
        .values_mut()
        .next()
        .unwrap()
        .play
        .take();
    let v = advance(&mut ctx, Some(thread_end), steps);
    let o = oracle_region(&ctx, steps).unwrap();
    assert_ne!(Some(&o), oracle_region(&ctx, thread_end).as_ref());
    let region = v
        .get("region")
        .expect("a fresh player's run over the facing has the region");
    assert_drawn_is(&decode(region), &o);
    ctx.session.simulations.values_mut().next().unwrap().play = keep;
    let play = ctx
        .session
        .simulations
        .values()
        .next()
        .and_then(|s| s.play.as_deref())
        .unwrap();
    assert!(!play.keyframe_steps().is_empty());
    assert!(
        play.keyframe_bytes() <= crate::play::KEYFRAME_BUDGET,
        "{} bytes in {:?}",
        play.keyframe_bytes(),
        play.keyframe_steps()
    );
}

/// The M6 session with one more file for T1 (the drill), its preamble and spindle start taken
/// from the program's T1 file, then `body`.
fn with_t1_file(ctx: &mut Ctx, body: &str) {
    with_file(ctx, 1, body);
}

/// The M6 session with one more file for tool `tool` (1 the drill, 2 the thread mill), its
/// preamble and spindle start taken from the program's file for that tool, then `body`.
fn with_file(ctx: &mut Ctx, tool: u32, body: &str) {
    let sim = ctx.session.simulations.values_mut().next().unwrap();
    let t1 = sim.files.iter().find(|f| f.tool == Some(tool)).unwrap();
    let text = String::from_utf8(t1.text.clone()).unwrap();
    let mut out = String::new();
    for line in text.lines() {
        let moves = line.starts_with("G0") || line.starts_with("G1");
        if moves && (line.contains('X') || line.contains('Y')) {
            break;
        }
        out.push_str(line);
        out.push('\n');
    }
    out.push_str(body);
    out.push_str("G0 Z5\nM5\nM30\n");
    let mut files: Vec<ProgramFile> = sim.files.to_vec();
    files.push(ProgramFile {
        name: format!("T{tool}-extra-{}.nc", sim.files.len()),
        text: out.into_bytes(),
        tool: Some(tool),
    });
    sim.files = files.into();
    sim.play = None;
}

/// Review B1(b): an arc is judged where it runs, not where its timeline chords (10 mm) do. A
/// T1 arc of radius 32 whose top passes over the hole, while its one chord lies 9.4 mm below,
/// caps the thread's columns; one-step `sim.advance` calls bring that change.
#[test]
fn an_arc_over_the_region_changes_it_where_it_runs() {
    let mut ctx = session();
    let r = Registry::new();
    let advance = |ctx: &mut Ctx, from: Option<usize>, to: usize| {
        let mut p = json!({ "path": "j/job.json", "to": to });
        if let Some(f) = from {
            p["from"] = json!(f);
        }
        r.invoke(ctx, "sim.advance", p)
            .unwrap_or_else(|e| panic!("{e}"))["value"]
            .clone()
    };
    let before = advance(&mut ctx, None, 0)["steps"].as_u64().unwrap() as usize;
    with_t1_file(
        &mut ctx,
        "G0 Z5\nG0 X32.627 Y-1.873\nG1 Z-0.5 F300\nG3 X-12.627 Y-1.873 I-22.627 J-22.627 F1000\n",
    );
    let steps = advance(&mut ctx, None, 0)["steps"].as_u64().unwrap() as usize;
    assert!(steps > before, "{before} → {steps}");
    let v = advance(&mut ctx, None, before);
    let mut held = v.get("region").map(decode);
    for k in before..steps {
        let v = advance(&mut ctx, Some(k), k + 1);
        if let Some(region) = v.get("region") {
            held = Some(decode(region));
        }
    }

    let o = oracle_region(&ctx, steps).unwrap();
    assert_ne!(
        Some(&o),
        oracle_region(&ctx, before).as_ref(),
        "the arc changes nothing"
    );
    assert_drawn_is(held.as_ref().unwrap(), &o);
}

/// Review S1: a keyframe's player carries the region's move log, which holds an arc as the
/// oracle's fine chords (about 56 for each of these semicircles, 168 k entries in all). A seek
/// that never asks for the region keeps keyframes within the budget all the same: there are
/// far fewer than the grid alone would allow (about 48 here).
#[test]
fn the_region_s_move_log_thins_the_keyframes_of_a_seek() {
    let mut ctx = session();
    let mut body = String::from("G0 Z5\nG0 X5 Y10\nG1 Z4 F1000\n");
    for _ in 0..1500 {
        body.push_str("G2 X15 Y10 I5 J0\nG2 X5 Y10 I-5 J0\n");
    }
    with_t1_file(&mut ctx, &body);
    let sim = ctx.session.simulations.values().next().unwrap();
    let t = sim::timeline(sim, 10.0, crate::preview::MAX_SEGMENTS).unwrap();
    let mut play = crate::play::Play::new(sim, &t, &Cancel::never()).unwrap();
    let steps = play.steps();
    assert!(steps > 3000, "{steps} steps");
    play.seek(steps, &Cancel::never()).unwrap();
    let kept = play.keyframe_steps();
    assert!(!kept.is_empty());
    assert!(
        play.keyframe_bytes() <= crate::play::KEYFRAME_BUDGET,
        "{} bytes in {kept:?}",
        play.keyframe_bytes()
    );
    let by_grid = (steps / crate::play::FIRST_INTERVAL).min(play.cap());
    assert!(
        kept.len() * 4 <= by_grid,
        "{} keyframes, the grid alone allows {by_grid}",
        kept.len()
    );
}

/// Review 4, S1: the oracle's region takes a thread mill's arc as its whole circle, whatever
/// the sweep. A quarter turn of the thread mill in the air, centred (10, 21) with radius 20,
/// adds the tiles round its whole circle; a facing pass of T1 along y = −0.5, far from the arc
/// itself but next to the circle's foot at (10, 1), then changes the region, and one-step
/// `sim.advance` calls bring it.
#[test]
fn a_thread_mill_arc_counts_as_its_whole_circle() {
    let mut ctx = session();
    let r = Registry::new();
    let advance = |ctx: &mut Ctx, from: Option<usize>, to: usize| {
        let mut p = json!({ "path": "j/job.json", "to": to });
        if let Some(f) = from {
            p["from"] = json!(f);
        }
        r.invoke(ctx, "sim.advance", p)
            .unwrap_or_else(|e| panic!("{e}"))["value"]
            .clone()
    };
    let before = advance(&mut ctx, None, 0)["steps"].as_u64().unwrap() as usize;
    with_file(
        &mut ctx,
        2,
        "G0 Z5\nG0 X30 Y21\nG1 Z1 F300\nG3 X10 Y41 I-20 J0 F300\n",
    );
    with_file(
        &mut ctx,
        1,
        "G0 Z5\nG0 X5 Y-0.5\nG1 Z-0.5 F300\nG1 X15 F300\n",
    );
    let steps = advance(&mut ctx, None, 0)["steps"].as_u64().unwrap() as usize;
    assert!(steps > before, "{before} → {steps}");
    let v = advance(&mut ctx, None, before);
    let mut held = v.get("region").map(decode);
    let mut changes = 0;
    let mut last = oracle_region(&ctx, before);
    for k in before..steps {
        let v = advance(&mut ctx, Some(k), k + 1);
        if let Some(region) = v.get("region") {
            held = Some(decode(region));
        }
        let o = oracle_region(&ctx, k + 1);
        if o != last {
            changes += 1;
        }
        last.clone_from(&o);
        match (o, &held) {
            (Some(o), Some(h)) => assert_drawn_is(h, &o),
            (None, None) => {}
            (o, h) => panic!("at {}: oracle {}, held {}", k + 1, o.is_some(), h.is_some()),
        }
    }
    assert!(changes >= 1, "the region never changed");
}

/// Review 4, S3: sizing the region's tiles stops on a cancel, inside its loop over the steps
/// (its cap on tile references: `play_tests::region_tiles_are_counted_as_the_oracle_adds_them`).
#[test]
fn sizing_the_region_stops_on_a_cancel() {
    let mut ctx = session();
    let mut body = String::from("G0 Z5\nG0 X-120 Y10\nG1 Z4 F1000\n");
    for _ in 0..2000 {
        body.push_str("G1 X140\nG1 X-120\n");
    }
    with_file(&mut ctx, 2, &body);
    let sim = ctx.session.simulations.values().next().unwrap();
    let t = sim::timeline(sim, 10.0, crate::preview::MAX_SEGMENTS).unwrap();
    // Set at the second checkpoint: inside the loop over the steps.
    let cancel = Cancel::after(1);
    let e = crate::play::Play::new(sim, &t, &cancel).unwrap_err();
    assert_eq!(e.code, code::CANCELLED);
    assert_eq!(cancel.checks(), 2);
    let play = crate::play::Play::new(sim, &t, &Cancel::never()).unwrap();
    assert!(play.steps() > 4000);
}
