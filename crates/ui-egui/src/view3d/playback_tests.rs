//! Tests of simulation playback (M2.6): decoding and rejecting `sim.stock` results, the player
//! and the stock request policy, the vertex data, and the playback in the shell through the
//! headless harness.

use super::playback::*;
use super::scene::Bounds;
use super::scene::PathPoint;
use super::*;
use crate::Shell;
use crate::harness::EngineDispatch;
use crate::harness::Harness;
use crate::harness::MemHost;
use crate::harness::NodeT;
use crate::harness::Queryable;
use crate::harness::harness;
use pathcraft_engine::base64;
use serde_json::json;

fn f32_b64(values: &[f32]) -> String {
    let bytes: Vec<u8> = values.iter().flat_map(|v| v.to_le_bytes()).collect();
    base64::encode(&bytes)
}

fn u32_b64(values: &[u32]) -> String {
    let bytes: Vec<u8> = values.iter().flat_map(|v| v.to_le_bytes()).collect();
    base64::encode(&bytes)
}

/// A 4 × 3 grid of 1 mm cells, the middle row cut to -2, a corner without material.
fn heights() -> Vec<f32> {
    vec![
        -10.0, 0.0, 0.0, 0.0, //
        -2.0, -2.0, -2.0, -2.0, //
        0.0, 0.0, 0.0, 0.0,
    ]
}

/// A `sim.stock` value: three steps (a rapid, a plunge, an arc of two chords) on lines 8 to
/// 10 of one file, and its stock after `at` steps.
fn sim_value(at: usize) -> Value {
    let mut pts = Vec::new();
    for p in [
        [0.0, 0.0, 5.0],
        [10.0, 0.0, 5.0],
        [10.0, 0.0, -1.0],
        [15.0, 5.0, -1.0],
        [20.0, 0.0, -1.0],
    ] {
        pts.extend(p);
        pts.extend([0.0, 0.0, 1.0]);
    }
    json!({
        "setup": "top",
        "pass": true,
        "files": [{ "name": "T1", "tool": 1, "first_step": 0, "steps": 3 }],
        "tools": [{ "number": 1, "diameter": 6.0, "flute_length": 20.0 }],
        "steps": 3,
        "at": at,
        "stock": {
            "nx": 4, "ny": 3, "stride": 1, "cell_mm": 1.0, "oracle_cell_mm": 1.0,
            "origin": [0.5, 0.5], "bottom": -10.0, "top": 0.0,
            "heights_f32": f32_b64(&heights()), "material_cells": 11
        },
        "path": {
            "segments": 4,
            "points_f32": f32_b64(&pts),
            "classes_u8": base64::encode(&[0, 1, 1 | 16, 1 | 16]),
            "step_ends_u32": u32_b64(&[1, 2, 4]),
            "step_files_u32": u32_b64(&[0, 0, 0]),
            "step_lines_u32": u32_b64(&[8, 9, 10]),
            "tool_changes": [{ "step": 0, "tool": 1 }],
            "tolerance": 0.01
        }
    })
}

/// A minimal `view.scene` value: the stock box, no parts, no toolpath.
fn scene_value(setup: &str) -> Value {
    json!({
        "value": {
            "setup": setup, "frame": "workpiece", "wcs_origin": [0.0, 0.0, 0.0],
            "stock": { "min": [0.0, 0.0, -10.0], "max": [4.0, 3.0, 0.0] },
            "parts": []
        },
        "diagnostics": []
    })
}

#[test]
fn a_simulation_decodes() {
    let v = sim_value(3);
    let d = SimData::from_value(&v).unwrap();
    assert_eq!(d.steps(), 3);
    assert_eq!(d.setup, "top");
    assert!(d.pass);
    assert_eq!(d.files[0].name, "T1");
    assert_eq!(d.segments_at(0), 0);
    assert_eq!(d.segments_at(2), 2);
    assert_eq!(d.segments_at(3), 4);
    assert_eq!(d.pose_at(0).unwrap().tip, [0.0, 0.0, 5.0]);
    assert_eq!(d.pose_at(2).unwrap().tip, [10.0, 0.0, -1.0]);
    assert_eq!(d.line_at(0), None);
    assert_eq!(d.line_at(1), Some((0, 8)));
    assert_eq!(d.line_at(3), Some((0, 10)));
    assert_eq!(d.tool_at(2).unwrap().diameter, 6.0);
    let s = StockField::from_value(&v).unwrap();
    assert_eq!((s.at, s.nx, s.ny, s.stride), (3, 4, 3, 1));
    assert_eq!(s.height(1, 1), Some(-2.0));
    assert_eq!(s.height(4, 0), None);
}

/// Every way the data can be wrong is an error naming its place, never a panic (rule 3).
#[test]
fn bad_simulation_data_is_rejected() {
    type Edit = Box<dyn Fn(&mut Value)>;
    let cases: Vec<(&str, Edit)> = vec![
        (
            "heights_f32",
            Box::new(|v| {
                let mut h = heights();
                h[3] = f32::NAN;
                v["stock"]["heights_f32"] = json!(f32_b64(&h));
            }),
        ),
        (
            "heights_f32",
            Box::new(|v| v["stock"]["heights_f32"] = json!(f32_b64(&[0.0; 5]))),
        ),
        (
            "heights_f32",
            Box::new(|v| v["stock"]["heights_f32"] = json!("not base64!")),
        ),
        (
            "/stock",
            Box::new(|v| v["stock"]["nx"] = json!(100_000_000u64)),
        ),
        ("/stock", Box::new(|v| v["stock"]["cell_mm"] = json!(0.0))),
        ("/stock", Box::new(|v| v["stock"]["top"] = json!(-20.0))),
        ("origin", Box::new(|v| v["stock"]["origin"] = json!([1.0]))),
        ("stride", Box::new(|v| v["stock"]["stride"] = json!(0))),
        (
            "points_f32",
            Box::new(|v| v["path"]["points_f32"] = json!(f32_b64(&[f32::INFINITY; 30]))),
        ),
        (
            "points_f32",
            Box::new(|v| v["path"]["points_f32"] = json!(f32_b64(&[0.0; 24]))),
        ),
        (
            "classes_u8",
            Box::new(|v| v["path"]["classes_u8"] = json!(base64::encode(&[0, 1, 7, 1]))),
        ),
        (
            "classes_u8",
            Box::new(|v| v["path"]["classes_u8"] = json!(base64::encode(&[0, 1]))),
        ),
        (
            "step_ends_u32",
            Box::new(|v| v["path"]["step_ends_u32"] = json!(u32_b64(&[2, 1, 4]))),
        ),
        (
            "step_ends_u32",
            Box::new(|v| v["path"]["step_ends_u32"] = json!(u32_b64(&[1, 2, 9]))),
        ),
        (
            "step_ends_u32",
            Box::new(|v| v["path"]["step_ends_u32"] = json!(u32_b64(&[1, 2]))),
        ),
        (
            "step_files_u32",
            Box::new(|v| v["path"]["step_files_u32"] = json!(u32_b64(&[0, 1, 0]))),
        ),
        (
            "step_lines_u32",
            Box::new(|v| v["path"]["step_lines_u32"] = json!(u32_b64(&[8, 0, 10]))),
        ),
        (
            "tool_changes",
            Box::new(|v| v["path"]["tool_changes"] = json!([{ "step": 9, "tool": 1 }])),
        ),
        ("/path", Box::new(|v| v["steps"] = json!(10))),
        (
            "/path",
            Box::new(|v| v["path"]["segments"] = json!(u64::MAX)),
        ),
        (
            "/tools/0",
            Box::new(|v| v["tools"][0]["diameter"] = json!(-6.0)),
        ),
        ("/files/0", Box::new(|v| v["files"][0]["name"] = json!(3))),
        ("/pass", Box::new(|v| v["pass"] = json!("yes"))),
    ];
    for (key, edit) in cases {
        let mut v = sim_value(3);
        edit(&mut v);
        let e = SimData::from_value(&v)
            .and_then(|_| StockField::from_value(&v))
            .unwrap_err();
        assert!(e.contains(key), "{key}: {e}");
    }
}

#[test]
fn the_player_steps_scrubs_and_stops_at_the_end() {
    let mut p = Player::new(10, 99);
    assert_eq!(p.position(), 10, "a position past the end is the end");
    p.step_forward();
    assert_eq!(p.position(), 10);
    p.step_back();
    assert_eq!(p.position(), 9);
    p.to_start();
    p.step_back();
    assert_eq!(p.position(), 0);
    p.seek(4);
    assert_eq!(p.position(), 4);
    p.seek(usize::MAX);
    assert_eq!(p.position(), 10);
    // Play at the end starts over; it advances by speed × time and stops at the end.
    p.set_speed(f64::NAN);
    p.set_speed(-1.0);
    assert_eq!(p.speed(), DEFAULT_SPEED);
    p.set_speed(5.0);
    p.play();
    assert!(p.playing());
    assert_eq!(p.position(), 0);
    assert!(!p.advance(0.1), "half a step owed");
    assert!(p.advance(0.1));
    assert_eq!(p.position(), 1);
    assert!(!p.advance(f64::NAN));
    assert!(p.advance(1.0));
    assert_eq!(p.position(), 6);
    p.toggle();
    assert!(!p.playing());
    assert!(!p.advance(1.0), "paused, nothing moves");
    p.toggle();
    assert!(p.advance(1e12));
    assert_eq!(p.position(), 10);
    assert!(!p.playing(), "playing stops at the end");
    // Stepping pauses.
    p.play();
    p.step_back();
    assert!(!p.playing());
    // Without steps there is nothing to play.
    let mut empty = Player::new(0, 0);
    empty.play();
    assert!(!empty.playing());
}

#[test]
fn the_stock_is_asked_for_when_the_position_settles() {
    let mut player = Player::new(100, 100);
    let mut policy = StockPolicy::default();
    assert_eq!(
        policy.want(&player, 100, 10.0),
        None,
        "the stock shown is current"
    );
    player.seek(40);
    policy.changed = 10.0;
    assert_eq!(policy.want(&player, 100, 10.05), None, "still scrubbing");
    assert!(policy.wait(&player, 10.05) > 0.0);
    assert_eq!(policy.want(&player, 100, 10.2), Some(40));
    // A failed step is not asked again until the position moves.
    policy.failed = Some(40);
    assert_eq!(policy.want(&player, 100, 11.0), None);
    // Playing: at most every PLAY_INTERVAL, and at most a quarter of the time.
    policy.failed = None;
    player.play();
    policy.requested = 20.0;
    policy.cost = 0.01;
    assert_eq!(policy.want(&player, 100, 20.1), None);
    assert_eq!(policy.want(&player, 100, 20.3), Some(40));
    policy.cost = 0.9;
    assert_eq!(policy.want(&player, 100, 23.0), None);
    assert_eq!(policy.want(&player, 100, 23.7), Some(40));
    // A request that took seconds (a long program): the stock is updated on demand only.
    policy.cost = 1.5;
    assert!(!policy.automatic());
    assert_eq!(policy.want(&player, 100, 100.0), None);
    player.pause();
    assert_eq!(policy.want(&player, 100, 100.0), None);
}

fn index_list(bytes: &[u8]) -> Vec<u32> {
    bytes
        .chunks(4)
        .map(|c| u32::from_le_bytes(c.try_into().unwrap()))
        .collect()
}

#[test]
fn the_vertex_data_follows_the_oracle_data() {
    let v = sim_value(3);
    let d = SimData::from_value(&v).unwrap();
    let s = StockField::from_value(&v).unwrap();
    let origin = [2.0, 1.5, -5.0];
    let mut b = PlaybackBuffers::default();
    build_path(&d, origin, &mut b).unwrap();
    assert_eq!(b.path_vertices, 5);
    assert_eq!(b.path.len(), 5 * buffers::LINE_VERTEX_BYTES);
    // Segment k is indices 2k and 2k + 1: the first k segments are a prefix.
    assert_eq!(index_list(&b.path_indices), [0, 1, 1, 2, 2, 3, 3, 4]);
    let class = |i: usize| {
        let at = i * buffers::LINE_VERTEX_BYTES + 12;
        u32::from_le_bytes(b.path[at..at + 4].try_into().unwrap())
    };
    assert_eq!(
        [class(0), class(1), class(2)],
        [CLASS_SIM_RAPID, CLASS_SIM_FEED, CLASS_SIM_FEED]
    );
    // The stock box covers the first three columns of cells; the fourth is the tool margin.
    let stock_box = Some(Bounds {
        min: [0.0, 0.0, -10.0],
        max: [3.0, 3.0, 0.0],
    });
    field_mesh(&s, origin, stock_box, &mut b).unwrap();
    assert_eq!(b.field_vertices, 12);
    assert_eq!(b.field.len(), 12 * STOCK_VERTEX_BYTES);
    // Six squares; none has four corners without material.
    assert_eq!(b.field_index_count, 36);
    assert_eq!(b.stock_z, [5.0, -5.0]);
    let floats = |b: &PlaybackBuffers| -> Vec<f32> {
        b.field
            .chunks(4)
            .map(|c| f32::from_le_bytes(c.try_into().unwrap()))
            .collect()
    };
    let cut = |b: &PlaybackBuffers, cell: usize| floats(b)[cell * 7 + 6];
    // Cut through inside the stock, cut below the top, uncut at the top.
    assert_eq!([cut(&b, 0), cut(&b, 5), cut(&b, 1)], [1.0, 1.0, 0.0]);
    // A corner square whose four corners are all at the bottom is left out; a cell without
    // material outside the stock box is its side, not a cut.
    let mut holed = s.clone();
    for i in [0, 1, 4, 5, 7] {
        holed.heights[i] = -10.0;
    }
    field_mesh(&holed, origin, stock_box, &mut b).unwrap();
    assert_eq!(b.field_index_count, 30);
    assert_eq!(cut(&b, 7), 0.0);
    let f = floats(&b);
    assert!(f.iter().all(|x| x.is_finite()));
    // Vertex 5 (cell (1, 1)) sits at its cell centre, its height, relative to the origin.
    assert_eq!(&f[5 * 7..5 * 7 + 3], &[1.5 - 2.0, 1.5 - 1.5, -10.0 + 5.0]);
}

/// The tool is drawn about its own axis (rule 7), never assumed +Z.
#[test]
fn the_tool_outline_follows_the_tool_axis() {
    let tool = SimTool {
        number: 1,
        diameter: 6.0,
        flute_length: 20.0,
    };
    let s = std::f32::consts::FRAC_1_SQRT_2;
    let pose = PathPoint {
        tip: [1.0, 2.0, 3.0],
        axis: [s, 0.0, s],
    };
    let bytes = tool_lines(pose, tool, [0.0; 3]);
    assert_eq!(bytes.len(), TOOL_VERTICES * buffers::LINE_VERTEX_BYTES);
    // The first circle: every point 3 mm from the tip, across the axis.
    for k in 0..48 {
        let at = k * buffers::LINE_VERTEX_BYTES;
        let p: Vec<f64> = (0..3)
            .map(|i| {
                f64::from(f32::from_le_bytes(
                    bytes[at + 4 * i..at + 4 * i + 4].try_into().unwrap(),
                ))
            })
            .collect();
        let d = [p[0] - 1.0, p[1] - 2.0, p[2] - 3.0];
        let r = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
        assert!((r - 3.0).abs() < 1e-5, "{r}");
        let along = (d[0] + d[2]) * f64::from(s);
        assert!(along.abs() < 1e-5, "{along}");
    }
}

#[test]
fn the_view_plays_back_and_reports_the_line() {
    let mut v = View3d::new();
    // Without a scene there is nothing to play back over.
    v.load_playback(Ok(json!({ "value": sim_value(3) })));
    assert!(v.playback().is_none());
    assert!(v.playback_error().unwrap().contains("no scene"));
    v.load(Ok(scene_value("top")));
    v.load_playback(Err(CommandError::new("no_stock_model", "nothing to draw")));
    assert!(v.playback_error().unwrap().contains("no_stock_model"));
    let mut bad = sim_value(3);
    bad["at"] = json!(4);
    v.load_playback(Ok(json!({ "value": bad })));
    assert!(v.playback().is_none());
    v.load_playback(Ok(json!({ "value": sim_value(3) })));
    assert!(v.playback_error().is_none());
    assert_eq!(v.playback().unwrap().player.position(), 3);
    let line = v.current_line().unwrap();
    assert_eq!((line.file, line.line, line.name.as_str()), (0, 10, "T1"));
    assert_eq!(line.tool, Some(1));
    // The preview's classes give way to the playback's path and tool.
    let mask = v.visible_mask();
    assert_eq!(mask & 0x1ff, 0);
    assert_ne!(mask & 1 << CLASS_SIM_FEED, 0);
    assert_ne!(mask & 1 << CLASS_TOOL, 0);
    v.playback_mut().unwrap().player.step_back();
    assert_eq!(v.current_line().unwrap().line, 9);
    v.playback_mut().unwrap().player.to_start();
    assert_eq!(v.current_line(), None);
    // A stock for another step than asked, or for another program, is refused and shown.
    v.load_stock(0, Ok(json!({ "value": sim_value(2) })));
    let p = v.playback().unwrap();
    assert!(p.error.as_deref().unwrap().contains("asked for step 0"));
    assert_eq!(p.policy.failed, Some(0));
    assert_eq!(p.stock.at, 3);
    let mut other = sim_value(0);
    other["steps"] = json!(7);
    v.load_stock(0, Ok(json!({ "value": other })));
    assert!(
        v.playback()
            .unwrap()
            .error
            .as_deref()
            .unwrap()
            .contains("program changed")
    );
    let generation = v.playback().unwrap().generation;
    v.load_stock(0, Ok(json!({ "value": sim_value(0) })));
    let p = v.playback().unwrap();
    assert_eq!(
        (p.stock.at, p.error.as_deref(), p.policy.failed),
        (0, None, None)
    );
    assert_ne!(p.generation, generation, "new buffers for the GPU");
    // Reloading the same setup keeps the playback; another setup ends it.
    v.load(Ok(scene_value("top")));
    assert!(v.playback().is_some());
    v.load(Ok(scene_value("bottom")));
    assert!(v.playback().is_none());
}

fn shell_with_job<'a>() -> Harness<'a, Shell> {
    let stl = crate::tests::box_stl();
    let mut host = MemHost::default();
    host.files.insert("part.stl".into(), stl.clone());
    let mut h = harness(Shell::new(Box::new(EngineDispatch::new(host))));
    h.state_mut()
        .call("job.open", json!({ "job": crate::tests::facing_job(&stl) }))
        .unwrap();
    // Read the job as every action does (`job.get`): the setup selector and Calculate follow.
    h.state_mut().refresh();
    h.run();
    h
}

fn sim_calls(h: &Harness<'_, Shell>) -> Vec<Value> {
    h.state()
        .log()
        .iter()
        .filter(|r| r.id == "sim.stock")
        .map(|r| r.params.clone())
        .collect()
}

/// M2.6 through the harness: Simulate shows the playback at the oracle's final stock;
/// stepping, scrubbing and playing change the step shown and the line the G-code tab follows,
/// and once the position settles the view asks the oracle's stock for it with `sim.stock`.
#[test]
fn playback_shows_and_scrubbing_changes_the_step() {
    let mut h = shell_with_job();
    // Nothing to simulate before a calculation.
    assert!(h.get_by_label("Simulate").accesskit_node().is_disabled());
    h.get_by_label("Calculate all").click();
    h.run();
    assert!(!h.get_by_label("Simulate").accesskit_node().is_disabled());
    h.get_by_label("Simulate").click();
    h.run();
    assert_eq!(
        sim_calls(&h),
        [json!({ "session": true, "setup": "top", "max_cells": VIEW_MAX_CELLS })]
    );
    let p = h.state().view().playback().expect("the playback").clone();
    let steps = p.player.steps();
    assert!(steps > 20, "{steps}");
    assert_eq!(p.player.position(), steps);
    assert_eq!(p.stock.at, steps, "the oracle's final stock");
    assert!(p.data.pass);
    h.get_by_label("Playback");
    let last = h.state().current_line().unwrap();
    assert_eq!(
        (last.setup.as_str(), last.file, last.name.as_str()),
        ("top", 0, "T1")
    );

    // One step back: the line moves up, and once settled the stock for it is asked.
    h.get_by_label("Back").click();
    h.run();
    let back = h.state().current_line().unwrap();
    assert!(back.line < last.line, "{back:?} {last:?}");
    // The G-code tab (M2.5) follows the step shown.
    assert_eq!(h.state().gcode_line(), (back.file, Some(back.line)));
    h.run_steps(2);
    let calls = sim_calls(&h);
    assert_eq!(calls.len(), 2);
    assert_eq!(calls[1]["at"], json!(steps - 1));
    assert_eq!(calls[1]["include_path"], json!(false));
    let p = h.state().view().playback().unwrap();
    assert_eq!(p.stock.at, steps - 1);
    assert!(p.error.is_none(), "{:?}", p.error);

    // Scrub to the start: the stock before the first move, and no line yet.
    h.state_mut()
        .view_mut()
        .playback_mut()
        .unwrap()
        .player
        .seek(0);
    h.run_steps(3);
    assert_eq!(h.state().current_line(), None);
    assert_eq!(h.state().view().playback().unwrap().stock.at, 0);
    h.get_by_label(&format!("step 0 of {steps}: before the first move"));

    // Play: the step advances frame by frame, and the line follows.
    h.get_by_label("Play").click();
    h.run_steps(4);
    let p = h.state().view().playback().unwrap();
    assert!(p.player.position() > 0);
    let playing = h.state().current_line().unwrap();
    assert!(playing.line >= 8, "{playing:?}");
    assert_eq!(
        h.state().gcode_line().1,
        Some(h.state().current_line().unwrap().line)
    );
    h.get_by_label("Pause").click();
    h.run_steps(2);
    assert!(!h.state().view().playback().unwrap().player.playing());

    // After a slow request (a long program) the stock waits for Update stock.
    let calls = sim_calls(&h).len();
    {
        let p = h.state_mut().view_mut().playback_mut().unwrap();
        p.policy.cost = 5.0;
        p.policy.measuring = false;
        p.player.seek(5);
    }
    h.run_steps(3);
    assert_eq!(sim_calls(&h).len(), calls, "nothing asked by itself");
    h.get_by_label("Update stock").click();
    h.run_steps(2);
    let all = sim_calls(&h);
    assert_eq!(all.len(), calls + 1);
    assert_eq!(all[calls]["at"], json!(5));
    assert_eq!(h.state().view().playback().unwrap().stock.at, 5);

    // End, then Close: the playback goes away.
    h.get_by_label("End").click();
    h.run_steps(2);
    assert_eq!(h.state().current_line(), Some(last));
    h.get_by_label("Close playback").click();
    h.run();
    assert!(h.state().view().playback().is_none());
    assert!(h.query_by_label("Playback").is_none());
    assert!(h.state().log().iter().all(|r| r.error.is_none()));

    // A new calculation ends a playback, which showed the program before it.
    h.get_by_label("Simulate").click();
    h.run();
    assert!(h.state().view().playback().is_some());
    h.get_by_label("Calculate all").click();
    h.run();
    assert!(h.state().view().playback().is_none());
}
