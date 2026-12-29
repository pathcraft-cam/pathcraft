//! Tests of simulation playback (M2.6, M2e.2): decoding and rejecting `sim.stock` and
//! `sim.advance` results, the player and the clock waiting for the stock, the vertex data and its
//! partial updates, and the playback in the shell through the headless harness.

use super::playback::*;
use super::scene::Bounds;
use super::scene::PathPoint;
use super::timeline;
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
/// 10 of one file, and its stock after `at` steps. In machine time: a rest of 2 s at the start
/// (the spindle's spin-up), the rapid 1 s, the plunge 0.5 s, each chord 1 s.
pub(super) fn sim_value(at: usize) -> Value {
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
        "max_stocks": 22,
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
            "tolerance": 0.01,
            "seconds_f32": f32_b64(&[1.0, 0.5, 1.0, 1.0]),
            "waits": [{ "segments": 0, "seconds": 2.0 }],
            "timing": { "model": "estimate", "total_s": 5.5 }
        }
    })
}

/// A minimal `view.scene` value: the stock box, no parts, no toolpath.
pub(super) fn scene_value(setup: &str) -> Value {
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
    // The clock: the steps end at 3, 3.5 and 5.5 s.
    assert_eq!(&d.step_times[..], [0.0, 3.0, 3.5, 5.5]);
    assert_eq!(d.total, 5.5);
    assert_eq!(d.timing_note, None);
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
        ("/max_stocks", Box::new(|v| v["max_stocks"] = json!(0))),
        (
            "seconds_f32",
            Box::new(|v| v["path"]["seconds_f32"] = json!(f32_b64(&[1.0, 1.0, 1.0]))),
        ),
        (
            "seconds_f32",
            Box::new(|v| v["path"]["seconds_f32"] = json!(f32_b64(&[1.0, -1.0, 1.0, 1.0]))),
        ),
        (
            "seconds_f32",
            Box::new(|v| v["path"]["seconds_f32"] = json!(f32_b64(&[1.0, f32::NAN, 1.0, 1.0]))),
        ),
        (
            "finite total",
            Box::new(|v| {
                v["path"]["waits"] = json!([
                    { "segments": 0, "seconds": f64::MAX },
                    { "segments": 2, "seconds": f64::MAX }
                ])
            }),
        ),
        (
            "/waits/0",
            Box::new(|v| v["path"]["waits"] = json!([{ "segments": 5, "seconds": 1.0 }])),
        ),
        (
            "/waits/0",
            Box::new(|v| v["path"]["waits"] = json!([{ "segments": 1, "seconds": -1.0 }])),
        ),
        (
            "/timing/model",
            Box::new(|v| v["path"]["timing"]["model"] = json!("guess")),
        ),
        (
            "/timing",
            Box::new(|v| v["path"]["timing"] = json!({ "model": "feed" })),
        ),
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

/// M2e.3: the clock runs on machine time at speed × the frame's time, the position is the
/// last step whose moves have ended by then, several at once at a high speed; Back and Forward
/// go step by step to a step's end.
#[test]
fn playing_runs_on_machine_time() {
    // Steps end at 3, 3.5 and 5.5 s; the program rests half a second more at its end.
    let mut p = Player::timed(vec![0.0, 3.0, 3.5, 5.5].into(), 6.0, 0);
    assert_eq!((p.steps(), p.total(), p.time()), (3, 6.0, 0.0));
    p.set_speed(2.0);
    p.play();
    assert!(!p.advance(1.0), "2 s of the first step's 3");
    assert_eq!((p.position(), p.time()), (0, 2.0));
    assert!(!p.at_step(), "on the way to step 1");
    assert!(p.advance(0.6));
    assert_eq!(p.position(), 1);
    assert!(p.advance(0.2));
    assert_eq!(p.position(), 2);
    // Two steps in one frame at 100×.
    p.seek(0);
    p.set_speed(100.0);
    assert!(p.advance(0.04));
    assert_eq!((p.position(), p.time()), (2, 4.0));
    assert!(p.advance(0.016));
    assert_eq!(p.position(), 3);
    assert!(p.playing(), "the last rest is still to run");
    assert!(!p.advance(0.01));
    assert_eq!((p.position(), p.time(), p.playing()), (3, 6.0, false));
    // Back and Forward: a step at a time, at the step's end.
    p.step_back();
    assert_eq!((p.position(), p.time()), (2, 3.5));
    assert!(p.at_step());
    p.step_forward();
    assert_eq!((p.position(), p.time()), (3, 5.5));
    // Playing from the end starts over.
    p.to_end();
    p.play();
    assert_eq!((p.position(), p.time()), (0, 0.0));
    // Times that are not finite or decrease never run the clock backwards.
    let q = Player::timed(vec![1.0, f64::NAN, 2.0, 1.5].into(), f64::INFINITY, 9);
    assert_eq!(
        (q.steps(), q.position(), q.time(), q.total()),
        (3, 3, 2.0, 2.0)
    );
    assert_eq!(q.time_of(1), 0.0);
    let empty = Player::timed(Vec::new().into(), 1.0, 0);
    assert_eq!(empty.steps(), 0);
}

/// M2e.3: within a step the tool moves along its segment in proportion to the segment's time;
/// it rests where a dwell is; the path drawn holds the segments that have ended.
#[test]
fn the_tool_moves_along_the_segment_it_is_on() {
    let d = SimData::from_value(&sim_value(3)).unwrap();
    let tip = |t: f64| d.pose_at_time(t).unwrap().tip;
    // The rest at the start: 2 s at the program start.
    assert_eq!(tip(0.0), [0.0, 0.0, 5.0]);
    assert_eq!(tip(1.5), [0.0, 0.0, 5.0]);
    // Halfway along the rapid, a quarter down the plunge, at the arc's middle point.
    assert_eq!(tip(2.5), [5.0, 0.0, 5.0]);
    assert_eq!(tip(3.125), [10.0, 0.0, 3.5]);
    assert_eq!(tip(4.5), [15.0, 5.0, -1.0]);
    assert_eq!(tip(99.0), [20.0, 0.0, -1.0]);
    assert_eq!(d.pose_at_time(2.5).unwrap().axis, [0.0, 0.0, 1.0]);
    assert_eq!(
        [0.0, 2.5, 3.0, 3.4, 4.6, 99.0].map(|t| d.segments_by(t)),
        [0, 0, 1, 1, 3, 4]
    );
    // In the view: on the way, the tool between the points and the segments ended; at a step's
    // end, that step's.
    let mut v = View3d::new();
    v.load(Ok(scene_value("top")));
    v.load_playback(Ok(json!({ "value": sim_value(0) })));
    let p = v.playback_mut().unwrap();
    p.player.set_speed(1.0);
    p.player.play();
    p.player.advance(3.25);
    assert_eq!(p.player.position(), 1);
    assert_eq!(p.tool_pose().unwrap().tip, [10.0, 0.0, 2.0]);
    assert_eq!(p.segments_shown(), 1);
    p.player.advance(1.75);
    assert_eq!((p.player.position(), p.segments_shown()), (2, 3));
    p.player.step_back();
    assert_eq!(p.tool_pose().unwrap().tip, [10.0, 0.0, 5.0]);
    assert_eq!(p.segments_shown(), 1);
}

/// M2e.3: the speeds in words, and the clock in minutes and seconds, the elapsed time as wide
/// as the total.
#[test]
fn speeds_and_times_read_as_the_owner_asked() {
    assert_eq!(
        SPEEDS.map(speed_text),
        ["1×", "2×", "5×", "10×", "20×", "50×", "100×"]
    );
    assert!(SPEEDS.contains(&DEFAULT_SPEED));
    assert_eq!(time_text(42.9), "0:42");
    assert_eq!(time_text(725.0), "12:05");
    assert_eq!(time_text(3729.0), "1:02:09");
    for bad in [f64::NAN, -3.0, f64::NEG_INFINITY] {
        assert_eq!(time_text(bad), "0:00");
    }
    assert_eq!(clock_text(42.0, 725.0), " 0:42 / 12:05");
    assert_eq!(clock_text(725.0, 725.0), "12:05 / 12:05");
    assert_eq!(clock_text(5.0, 3729.0), "   0:05 / 1:02:09");
    assert_eq!(
        clock_text(0.0, 9.0).chars().count(),
        clock_text(9.0, 9.0).chars().count()
    );
}

/// A stock field for step `at` (the 4 × 3 grid of [`sim_value`]).
fn field_at(at: usize) -> StockField {
    let mut s = StockField::from_value(&sim_value(3)).unwrap();
    s.at = at;
    s
}

/// M2e.2: past the step whose stock is there, the clock waits at that step's end, so the
/// tool is where the stock has it; it moves on from there on the next frame.
#[test]
fn the_clock_waits_for_the_stock() {
    // 100 steps of half a second each.
    let times: Vec<f64> = (0..=100).map(|k| f64::from(k) * 0.5).collect();
    let mut p = Player::timed(times.into(), 50.0, 10);
    p.set_speed(10.0);
    p.play();
    assert!(!p.hold(10), "nothing to wait for");
    p.advance(0.25);
    assert_eq!((p.position(), p.time()), (15, 7.5));
    // The stock got to step 12: the clock goes back to the end of step 12.
    assert!(p.hold(12));
    assert_eq!((p.position(), p.time()), (12, 6.0));
    assert!(p.at_step() && p.playing());
    // The next frame plays on from there.
    p.advance(0.25);
    assert_eq!(p.position(), 17);
    assert!(!p.hold(17) && !p.hold(40));
}

/// M2e.2: the bar says the speed the stock limits playing to once the clock has waited over
/// part of a second, rounded, and changes what it says at most every `Pace::STEADY`: it neither
/// comes nor goes from frame to frame.
#[test]
fn the_limited_speed_is_measured_and_steady() {
    let mut pace = Pace::default();
    let dt = 1.0 / 60.0;
    let mut now = 0.0;
    let mut shown = Vec::new();
    // 10× chosen; the stock lets 6 s of machine time play per second, waiting on every frame
    // but one in four (where it kept up with 10×).
    for f in 0..240 {
        now += dt;
        let (played, held) = if f % 4 == 0 {
            (10.0 * dt, false)
        } else {
            (dt * (6.0 * 4.0 - 10.0) / 3.0, true)
        };
        pace.record(now, dt, played, 10.0, held);
        shown.push(pace.limited());
    }
    assert_eq!(shown.last(), Some(&Some(6.0)), "{shown:?}");
    assert_eq!(limited_text(10.0, 6.0), "10× (limited to 6×)");
    // What is shown changes rarely: never twice within `Pace::STEADY`.
    let changes: Vec<usize> = (1..shown.len())
        .filter(|&i| shown[i] != shown[i - 1])
        .collect();
    assert!(
        changes
            .windows(2)
            .all(|w| (w[1] - w[0]) as f64 * dt >= Pace::STEADY),
        "{changes:?} {shown:?}"
    );
    assert!(changes.len() <= 4, "{changes:?} {shown:?}");
    // Keeping up again: the note goes, once.
    for _ in 0..240 {
        now += dt;
        pace.record(now, dt, 10.0 * dt, 10.0, false);
    }
    assert_eq!(pace.limited(), None);
    // Below 1×, one decimal.
    assert_eq!(round_speed(0.44), 0.4);
    assert_eq!(round_speed(6.4), 6.0);
    pace.reset();
    assert_eq!(pace, Pace::default());
}

/// A `sim.advance` value for the 4 × 3 grid of [`sim_value`]: the stock after `at` steps as
/// the rectangle `(i, j, nx, ny)` with `heights`.
fn change_value(at: usize, rect: [usize; 4], heights: &[f32]) -> Value {
    let full = rect == [0, 0, 4, 3];
    json!({
        "setup": "top", "steps": 3, "at": at, "full": full,
        "grid": {
            "nx": 4, "ny": 3, "stride": 1, "cell_mm": 1.0, "oracle_cell_mm": 1.0,
            "origin": [0.5, 0.5], "bottom": -10.0, "top": 0.0
        },
        "rect": { "i": rect[0], "j": rect[1], "nx": rect[2], "ny": rect[3] },
        "heights_f32": f32_b64(heights)
    })
}

/// M2e.2: a change decodes against the stock shown and writes its rectangle into it; a change
/// for another grid, a rectangle outside the grid, a wrong count or a non-finite height is an
/// error, never a panic or a part of it.
#[test]
fn a_stock_change_is_checked_and_written() {
    let mut s = field_at(1);
    let c = StockChange::from_value(
        &change_value(2, [1, 0, 2, 2], &[-1.0, -2.0, -3.0, -4.0]),
        &s,
    )
    .unwrap();
    assert_eq!(
        s.apply(&c),
        Some(CellBox {
            i: 1,
            j: 0,
            nx: 2,
            ny: 2
        })
    );
    assert_eq!(s.at, 2);
    assert_eq!(&s.heights[0..4], &[-10.0, -1.0, -2.0, 0.0]);
    assert_eq!(&s.heights[4..8], &[-2.0, -3.0, -4.0, -2.0]);
    // Nothing changed: the step moves, no cell.
    let none = StockChange::from_value(&change_value(3, [0, 0, 0, 0], &[]), &s).unwrap();
    assert_eq!(s.apply(&none), None);
    assert_eq!(s.at, 3);
    let bad = |v: Value| StockChange::from_value(&v, &s).unwrap_err();
    let mut other = change_value(2, [0, 0, 1, 1], &[0.0]);
    other["grid"]["nx"] = json!(5);
    assert!(bad(other).contains("not the grid"));
    let mut moved = change_value(2, [0, 0, 1, 1], &[0.0]);
    moved["grid"]["origin"] = json!([0.5, 0.75]);
    assert!(bad(moved).contains("not the grid"));
    assert!(bad(change_value(2, [3, 0, 2, 1], &[0.0, 0.0])).contains("outside"));
    assert!(bad(change_value(2, [usize::MAX, 0, 2, 1], &[0.0, 0.0])).contains("outside"));
    assert!(bad(change_value(2, [0, 0, 2, 1], &[0.0])).contains("bytes for 2 cells"));
    assert!(bad(change_value(2, [0, 0, 1, 1], &[f32::NAN])).contains("heights_f32"));
    let mut part = change_value(2, [0, 0, 1, 1], &[0.0]);
    part["full"] = json!(true);
    assert!(bad(part).contains("whole grid"));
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
        [
            sim_class(MoveClass::Rapid),
            sim_class(MoveClass::Cut),
            sim_class(MoveClass::Cut)
        ]
    );
    // The stock box covers the first three columns of cells; the fourth is the tool margin.
    let stock_box = Some(Bounds {
        min: [0.0, 0.0, -10.0],
        max: [3.0, 3.0, 0.0],
    });
    let m = field_mesh(&s, origin, stock_box).unwrap();
    assert_eq!((m.nx, m.ny), (4, 3));
    assert_eq!(m.vertices.len(), 12 * STOCK_VERTEX_BYTES);
    // Six squares in fixed places; none has four corners without material.
    assert_eq!(m.index_count, 36);
    assert_eq!(triangles(&m), 12);
    assert_eq!(m.stock_z, [5.0, -5.0]);
    let floats = |m: &FieldMesh| -> Vec<f32> {
        m.vertices
            .chunks(4)
            .map(|c| f32::from_le_bytes(c.try_into().unwrap()))
            .collect()
    };
    let cut = |m: &FieldMesh, cell: usize| floats(m)[cell * 7 + 6];
    // Cut through inside the stock, cut below the top, uncut at the top.
    assert_eq!([cut(&m, 0), cut(&m, 5), cut(&m, 1)], [1.0, 1.0, 0.0]);
    // A corner square whose four corners are all at the bottom draws nothing; a cell without
    // material outside the stock box is its side, not a cut.
    let mut holed = s.clone();
    for i in [0, 1, 4, 5, 7] {
        holed.heights[i] = -10.0;
    }
    let m = field_mesh(&holed, origin, stock_box).unwrap();
    assert_eq!(m.index_count, 36);
    assert_eq!(triangles(&m), 10);
    assert_eq!(cut(&m, 7), 0.0);
    let f = floats(&m);
    assert!(f.iter().all(|x| x.is_finite()));
    // Vertex 5 (cell (1, 1)) sits at its cell centre, its height, relative to the origin.
    assert_eq!(&f[5 * 7..5 * 7 + 3], &[1.5 - 2.0, 1.5 - 1.5, -10.0 + 5.0]);
}

/// The triangles a mesh draws: its squares with corners that differ.
fn triangles(m: &FieldMesh) -> usize {
    index_list(&m.indices)
        .chunks(3)
        .filter(|t| !(t[0] == t[1] && t[1] == t[2]))
        .count()
}

/// M2e.2: the mesh rewritten around a changed rectangle is, byte for byte, the mesh made whole
/// from the changed stock: the vertices (their normals reach one cell around), the squares
/// (one drawn or not as its corners have material), on a grid of 40 × 30 cells; the rows it
/// names are the ones that differ, and only those rows reach the GPU.
#[test]
fn the_mesh_rewritten_around_a_change_equals_a_whole_rebuild() {
    let (nx, ny) = (40, 30);
    let mut s = StockField {
        at: 0,
        nx,
        ny,
        stride: 1,
        cell: 0.5,
        origin: [0.25, 0.25],
        bottom: -10.0,
        top: 0.0,
        heights: vec![0.0; nx * ny],
        region: None,
        drawn: None,
    };
    let origin = [1.0, 2.0, -3.0];
    let stock_box = Some(Bounds {
        min: [0.0, 0.0, -10.0],
        max: [15.0, 12.0, 0.0],
    });
    let mut m = field_mesh(&s, origin, stock_box).unwrap();
    // Cuts: a slot, a hole through, the grid's corner and edge, a cell back up.
    let cuts: [(CellBox, f32); 5] = [
        (
            CellBox {
                i: 5,
                j: 4,
                nx: 12,
                ny: 3,
            },
            -2.0,
        ),
        (
            CellBox {
                i: 20,
                j: 10,
                nx: 4,
                ny: 4,
            },
            -10.0,
        ),
        (
            CellBox {
                i: 0,
                j: 0,
                nx: 2,
                ny: 2,
            },
            -10.0,
        ),
        (
            CellBox {
                i: 35,
                j: 25,
                nx: 5,
                ny: 5,
            },
            -4.5,
        ),
        (
            CellBox {
                i: 21,
                j: 11,
                nx: 1,
                ny: 1,
            },
            -1.0,
        ),
    ];
    for (k, (r, z)) in cuts.into_iter().enumerate() {
        let before = m.clone();
        let heights: Vec<f32> = (0..r.nx * r.ny).map(|c| z - c as f32 * 0.01).collect();
        let c = StockChange {
            at: k + 1,
            full: false,
            rect: r,
            heights,
            region: None,
        };
        let written = s.apply(&c).unwrap();
        let rows = update_field_mesh(&mut m, &s, written).unwrap();
        let whole = field_mesh(&s, origin, stock_box).unwrap();
        assert_eq!(m.vertices, whole.vertices, "cut {k}: vertices");
        assert_eq!(m.indices, whole.indices, "cut {k}: squares");
        assert_eq!(
            rows,
            r.j.saturating_sub(1)..(r.j + r.ny + 1).min(ny),
            "cut {k}"
        );
        // Outside the rows, nothing changed; the GPU gets the rows named.
        let row = nx * STOCK_VERTEX_BYTES;
        let (at, bytes) = m.vertex_rows(&rows).unwrap();
        assert_eq!((at, bytes.len()), (rows.start * row, rows.len() * row));
        assert_eq!(&m.vertices[..at], &before.vertices[..at], "cut {k}");
        assert_eq!(
            &m.vertices[at + bytes.len()..],
            &before.vertices[at + bytes.len()..]
        );
        let (at, bytes) = m.square_rows(&rows).unwrap();
        assert_eq!(&m.indices[..at], &before.indices[..at], "cut {k}");
        assert_eq!(
            &m.indices[at + bytes.len()..],
            &before.indices[at + bytes.len()..]
        );
    }
    // A mesh of another grid is refused.
    let other = StockField {
        nx: 3,
        ny: 3,
        heights: vec![0.0; 9],
        ..s.clone()
    };
    assert!(
        update_field_mesh(
            &mut m,
            &other,
            CellBox {
                i: 0,
                j: 0,
                nx: 1,
                ny: 1
            }
        )
        .is_err()
    );
}

/// M2e.2: the GPU rewrites the rows changed since the version it has, or uploads the mesh whole
/// when the changes it keeps do not reach back that far.
#[test]
fn the_gpu_rewrites_the_rows_changed_since_its_version() {
    let f = FieldFrame {
        mesh: Arc::new(FieldMesh::default()),
        layout: 1,
        version: 7,
        edits: vec![(5, 10..12), (6, 0..0), (7, 3..6)],
        region: None,
    };
    assert_eq!(f.rows_since(7), Some(0..0));
    assert_eq!(f.rows_since(6), Some(3..6));
    assert_eq!(f.rows_since(5), Some(3..6));
    assert_eq!(f.rows_since(4), Some(3..12));
    assert_eq!(f.rows_since(3), None, "version 4's rows are gone");
    assert_eq!(f.rows_since(9), None);
}

/// The tool is drawn about its own axis (rule 7), never assumed +Z.
#[test]
fn the_tool_outline_follows_the_tool_axis() {
    let tool = SimTool {
        number: 1,
        diameter: 6.0,
        flute_length: 20.0,
        profile: Vec::new(),
    };
    let s = std::f32::consts::FRAC_1_SQRT_2;
    let pose = PathPoint {
        tip: [1.0, 2.0, 3.0],
        axis: [s, 0.0, s],
    };
    let bytes = tool_lines(pose, &tool, [0.0; 3]);
    // Without a profile, a cylinder: two rings and four lines along the axis.
    assert_eq!(
        bytes.len(),
        (2 * 48 + 4 * 2 * 2) * buffers::LINE_VERTEX_BYTES
    );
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
    assert_ne!(mask & 1 << sim_class(MoveClass::Cut), 0);
    assert_ne!(mask & 1 << CLASS_TOOL, 0);
    v.playback_mut().unwrap().player.step_back();
    assert_eq!(v.current_line().unwrap().line, 9);
    v.playback_mut().unwrap().player.to_start();
    assert_eq!(v.current_line(), None);
    // A stock for another program, or that does not decode, is refused and shown, and the
    // step's stock is not asked for again; the playback pauses there.
    let p = v.playback_mut().unwrap();
    assert_eq!(p.stock_wanted(), Some((3, 0)));
    let mut other = change_value(0, [0, 0, 4, 3], &heights());
    other["steps"] = json!(7);
    let e = p.take_stock(Ok(json!({ "value": other }))).unwrap_err();
    assert!(e.contains("program changed"), "{e}");
    assert_eq!((p.failed, p.stock.at), (Some(0), 3));
    assert_eq!(p.stock_wanted(), None);
    assert_eq!(p.stock_state(), StockState::Behind);
    let e = p
        .take_stock(Err(CommandError::new("invalid_params", "no step 9")))
        .unwrap_err();
    assert!(e.contains("invalid_params: no step 9"), "{e}");
    // The step's stock: the whole grid, written into the stock and the mesh, a new version.
    let version = p.field_version;
    let mut cut = heights();
    cut[2] = -7.0;
    let ran = p
        .take_stock(Ok(json!({ "value": change_value(0, [0, 0, 4, 3], &cut) })))
        .unwrap();
    assert_eq!(ran, 3);
    assert_eq!((p.stock.at, p.error.as_deref(), p.failed), (0, None, None));
    assert_eq!(p.stock_state(), StockState::Following);
    p.flush_stock();
    assert_eq!(p.field_version, version + 1);
    assert_eq!(p.field_edits.last(), Some(&(version + 1, 0..3)));
    assert_eq!(
        p.field.vertices,
        field_mesh(&p.stock, p.origin, p.stock_box)
            .unwrap()
            .vertices
    );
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

/// The last `sim.advance` entry of the Commands tab: its params and how many calls it stands
/// for.
fn last_advance(h: &Harness<'_, Shell>) -> Option<(Value, usize)> {
    h.state()
        .log()
        .iter()
        .rev()
        .find(|r| r.id == "sim.advance")
        .map(|r| (r.params.clone(), r.count))
}

/// The step shown and the step of the stock shown.
fn steps_shown(h: &Harness<'_, Shell>) -> (usize, usize) {
    let p = h.state().view().playback().unwrap();
    (p.player.position(), p.stock.at)
}

/// M2.6, M2b.22 and M2e.2 through the harness: Simulate shows the playback at step 0, the stock
/// before the first move; going to the end, stepping, scrubbing and playing change the step shown
/// and the line the G-code tab follows, and the stock is the step's in the same frame, from
/// `sim.advance` (no *Refresh stock*).
#[test]
fn playback_shows_and_scrubbing_changes_the_step() {
    let mut h = shell_with_job();
    // Nothing to simulate before a calculation: the program bar offers Calculate only (M2g.10).
    assert!(h.query_by_label("Simulate").is_none());
    h.get_by_label("Calculate all").click();
    h.run();
    assert!(!h.get_by_label("Simulate").accesskit_node().is_disabled());
    h.get_by_label("Simulate").click();
    h.run();
    assert_eq!(
        sim_calls(&h),
        [json!({ "session": true, "setup": "top", "max_cells": VIEW_MAX_CELLS, "at": 0 })]
    );
    assert_eq!(
        last_advance(&h),
        None,
        "the stock at step 0 came with the path"
    );
    let p = h.state().view().playback().expect("the playback").clone();
    let steps = p.player.steps();
    assert!(steps > 20, "{steps}");
    // Playback starts at step 0 (review finding S1), paused, on the stock before the first move.
    assert_eq!((p.player.position(), p.stock.at), (0, 0));
    assert!(!p.player.playing());
    assert!(p.data.pass);
    h.get_by_label(timeline::TIMELINE);
    h.get_by_label_contains(&format!("Step 0 of {steps} · before the first move · "));
    h.get_by_label_contains(" · Stock after step 0");
    assert_eq!(h.state().current_line(), None);

    // To the end: the last line and the final stock, at once, the cells changed from step 0.
    h.get_by_label("End").click();
    h.run();
    let last = h.state().current_line().unwrap();
    assert_eq!(
        (last.setup.as_str(), last.file, last.name.as_str()),
        ("top", 0, "T1")
    );
    assert_eq!(steps_shown(&h), (steps, steps));
    let (params, _) = last_advance(&h).unwrap();
    assert_eq!(
        params,
        json!({ "session": true, "setup": "top", "max_cells": VIEW_MAX_CELLS, "from": 0, "to": steps })
    );
    h.get_by_label_contains(&format!(" · Stock after step {steps}"));
    // The stock is the oracle's: `sim.stock` at the end gives the same heights.
    let want = h
        .state_mut()
        .call(
            "sim.stock",
            json!({ "session": true, "setup": "top", "max_cells": VIEW_MAX_CELLS, "include_path": false }),
        )
        .unwrap();
    let want = StockField::from_value(&want["value"]).unwrap();
    assert_eq!(
        h.state().view().playback().unwrap().stock.heights,
        want.heights
    );

    // One step back: the line moves up, and its stock comes at once (a keyframe going back).
    h.get_by_label("Back").click();
    h.run();
    let back = h.state().current_line().unwrap();
    assert!(back.line < last.line, "{back:?} {last:?}");
    // The G-code tab (M2.5) follows the step shown.
    assert_eq!(h.state().gcode_line(), (back.file, Some(back.line)));
    assert_eq!(steps_shown(&h), (steps - 1, steps - 1));
    assert_eq!(last_advance(&h).unwrap().0["from"], json!(steps));
    for _ in 0..3 {
        h.get_by_label("Back").click();
        h.run();
    }
    h.get_by_label(FORWARD).click();
    h.run();
    assert_eq!(steps_shown(&h), (steps - 3, steps - 3));
    assert!(h.state().view().playback().unwrap().error.is_none());

    // Scrub to the start: the stock before the first move, and no line yet.
    h.state_mut()
        .view_mut()
        .playback_mut()
        .unwrap()
        .player
        .seek(0);
    h.run();
    assert_eq!(h.state().current_line(), None);
    assert_eq!(steps_shown(&h), (0, 0));
    h.get_by_label_contains(&format!("Step 0 of {steps} · before the first move · "));

    // Play: the step advances frame by frame, the line follows, and on every frame the stock is
    // the step's; the calls are one entry of the Commands tab.
    let entries = h.state().log().len();
    h.get_by_label("Play").click();
    for _ in 0..4 {
        h.step();
        let (k, at) = steps_shown(&h);
        assert_eq!(k, at);
    }
    let (k, _) = steps_shown(&h);
    assert!(k > 0);
    let (params, count) = last_advance(&h).unwrap();
    assert!(count >= 2, "{count}");
    assert_eq!(params["to"], json!(k));
    assert!(
        h.state().log().len() <= entries + 1,
        "one entry for the playing"
    );
    let playing = h.state().current_line().unwrap();
    assert!(playing.line >= 8, "{playing:?}");
    assert_eq!(
        h.state().gcode_line().1,
        Some(h.state().current_line().unwrap().line)
    );
    h.get_by_label("Pause").click();
    h.run();
    assert!(!h.state().view().playback().unwrap().player.playing());
    let (k, at) = steps_shown(&h);
    assert_eq!(k, at);

    // End, then Close: the playback goes away.
    h.get_by_label("End").click();
    h.run();
    assert_eq!(h.state().current_line(), Some(last));
    assert_eq!(steps_shown(&h), (steps, steps));
    h.get_by_label("Close playback").click();
    h.run();
    assert!(h.state().view().playback().is_none());
    assert!(h.query_by_label(timeline::TIMELINE).is_none());
    assert!(h.state().log().iter().all(|r| r.error.is_none()));

    // A new calculation ends a playback, which showed the program before it.
    h.get_by_label("Simulate").click();
    h.run();
    assert!(h.state().view().playback().is_some());
    // A verified program's bar offers no Calculate (M2g.10): the shell calculates it as the
    // button would.
    h.state_mut().calculate(vec!["top".to_owned()]);
    h.run();
    assert!(h.state().view().playback().is_none());
}

/// The facing job with a second facing pass, named, after the first: two operations in one
/// program.
pub(crate) fn two_ops_job() -> Value {
    let stl = crate::tests::box_stl();
    let mut job = crate::tests::facing_job(&stl);
    let mut second = job["setups"][0]["operations"][0].clone();
    second["id"] = json!("op-2");
    // The format's free-text name is not shown: an operation's one name is its id (M2c.1).
    second["name"] = json!("second pass");
    job["setups"][0]["operations"]
        .as_array_mut()
        .unwrap()
        .push(second);
    job
}

pub(crate) fn shell_with<'a>(job: Value) -> Harness<'a, Shell> {
    let stl = crate::tests::box_stl();
    let mut host = MemHost::default();
    host.files.insert("part.stl".into(), stl);
    let mut h = harness(Shell::new(Box::new(EngineDispatch::new(host))));
    h.state_mut()
        .call("job.open", json!({ "job": job }))
        .unwrap();
    h.state_mut().refresh();
    h.run();
    h
}

/// M2b.22: the timeline has one span per operation in run order, named after it, holding the
/// steps that run the lines `job.run` says the operation wrote; the step shown names its
/// operation; a click on the timeline goes to the step under the pointer.
#[test]
fn the_timeline_splits_the_program_by_operation_and_seeks() {
    let mut h = shell_with(two_ops_job());
    h.get_by_label("Calculate all").click();
    h.run();
    let runs = h.state().verify_report().unwrap().runs.clone();
    assert_eq!(
        runs.iter().map(|r| r.op.as_str()).collect::<Vec<_>>(),
        ["op-1", "op-2"]
    );
    h.get_by_label("Simulate").click();
    h.run();
    let p = h.state().view().playback().unwrap().clone();
    let t = &p.timeline;
    assert_eq!(t.steps, p.data.steps());
    assert_eq!(t.labels, ["op-1 · Facing", "op-2 · Facing"]);
    // The spans cover the steps in order; the operations' come in run order.
    assert_eq!(t.spans.first().map(|s| s.from), Some(0));
    assert_eq!(t.spans.last().map(|s| s.to), Some(t.steps));
    assert!(t.spans.windows(2).all(|w| w[0].to == w[1].from));
    let ops: Vec<usize> = t.spans.iter().filter_map(|s| s.op).collect();
    assert_eq!(ops, [0, 1], "{:?}", t.spans);
    // Each operation's steps run its lines, and every step on its lines is in its span.
    for s in &t.spans {
        for i in 0..t.steps {
            let (file, line) = (p.data.step_files[i] as usize, p.data.step_lines[i] as usize);
            let inside = s.from <= i && i < s.to;
            if let Some(o) = s.op {
                let r = &runs[o];
                let on_its_lines = file == r.file && r.first <= line && line <= r.last;
                assert_eq!(inside, on_its_lines, "step {i} {s:?}");
            }
        }
    }
    // The spans are on screen by their operations' names.
    let first = h.get_by_label("op-1 · Facing").rect();
    let second = h.get_by_label("op-2 · Facing").rect();
    assert!(first.right() <= second.left() + 0.5, "{first:?} {second:?}");

    // A click on the second operation's span goes to the step under the pointer: the step
    // shown is the second operation's.
    let bar = h.get_by_label(timeline::TIMELINE).rect();
    let at = second.center();
    click_at(&mut h, at);
    let p = h.state().view().playback().unwrap();
    let k = p.player.position();
    assert_eq!(
        k,
        timeline::step_at(bar.left(), bar.width(), p.timeline.steps, at.x)
    );
    assert_eq!(p.timeline.op_at(k), Some("op-2 · Facing"));
    h.get_by_label_contains(&format!(
        "Step {k} of {} · op-2 · Facing · T1 line ",
        p.timeline.steps
    ));
    // A click near the start goes back to the first steps.
    click_at(&mut h, egui::pos2(bar.left() + 1.0, bar.center().y));
    assert!(h.state().view().playback().unwrap().player.position() <= 1);
    // Clicks ran nothing but the stock's follow.
    assert!(h.state().log().iter().all(|r| r.error.is_none()));
}

/// Presses and releases the primary button at `pos`.
fn click_at(h: &mut Harness<'_, Shell>, pos: egui::Pos2) {
    h.hover_at(pos);
    h.run();
    for pressed in [true, false] {
        h.event(egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
    }
    h.run();
}

/// M2b.22, M2e.3: the speed is chosen from the bar as a multiple of real time; the keys step
/// the playback back and on while nothing has focus.
#[test]
fn the_speed_is_chosen_and_the_arrows_step() {
    let mut h = shell_with_job();
    h.get_by_label("Calculate all").click();
    h.run();
    h.get_by_label("Simulate").click();
    h.run();
    assert_eq!(
        h.get_by_role_and_label(egui::accesskit::Role::ComboBox, SPEED)
            .accesskit_node()
            .value()
            .as_deref(),
        Some("10×")
    );
    h.get_by_role_and_label(egui::accesskit::Role::ComboBox, SPEED)
        .click();
    h.run();
    h.get_by_label("50×").click();
    h.run();
    let p = h.state().view().playback().unwrap();
    assert_eq!(p.player.speed(), 50.0);
    assert_eq!(
        h.get_by_role_and_label(egui::accesskit::Role::ComboBox, SPEED)
            .accesskit_node()
            .value()
            .as_deref(),
        Some("50×")
    );

    // Right steps on, Left back, while no widget has focus.
    h.key_press(egui::Key::ArrowRight);
    h.run();
    h.key_press(egui::Key::ArrowRight);
    h.run();
    assert_eq!(h.state().view().playback().unwrap().player.position(), 2);
    h.key_press(egui::Key::ArrowLeft);
    h.run();
    assert_eq!(h.state().view().playback().unwrap().player.position(), 1);
    assert!(!h.state().view().playback().unwrap().player.playing());
}

/// M2e.3 in the shell: the bar's clock starts at 0 of the program's machine time, which is the
/// cycle-time estimate's total; playing a few frames moves it on by the frames' time × the
/// speed, and the step shown is the last one run by then.
#[test]
fn the_clock_plays_in_machine_time() {
    let mut h = shell_with_job();
    h.get_by_label("Calculate all").click();
    h.run();
    let estimate = h.state().ws.calcs["top"].outcome.as_ref().unwrap()["cycle_time"]["total_s"]
        .as_f64()
        .expect("the cycle-time estimate");
    h.get_by_label("Simulate").click();
    h.run();
    let total = h.state().view().playback().unwrap().player.total();
    assert!((total - estimate).abs() < 0.01, "{total} {estimate}");
    assert!(total > 5.0, "{total}");
    h.get_by_label(&clock_text(0.0, total));
    h.get_by_label("Play").click();
    h.step();
    let start = h.state().view().playback().unwrap().player.time();
    for _ in 0..2 {
        h.step();
    }
    let p = h.state().view().playback().unwrap();
    // Two frames of a quarter second at 10×.
    let ran = p.player.time() - start;
    assert!(
        (ran - 5.0).abs() < 1e-9 || p.player.time() == total,
        "{ran}"
    );
    assert_eq!(p.player.position(), p.player.position_at(p.player.time()));
    let shown = clock_text(p.player.time(), total);
    h.get_by_label(&shown);
}

/// M2e.4, the owner's flicker: playing, the line under the controls stays where it is and says
/// the same thing from frame to frame. Before, *Refresh stock* stood in front of the text on
/// every frame whose step had no stock of its own and went on the next with one, so the text
/// jumped sideways by the button's width and changed colour many times a second. Since M2e.2
/// the stock is the step's on every frame, without a button.
#[test]
fn the_line_under_the_controls_is_steady_while_playing() {
    let mut h = shell_with(two_ops_job());
    h.get_by_label("Calculate all").click();
    h.run();
    h.get_by_label("Simulate").click();
    h.run();
    let steps = h.state().view().playback().unwrap().player.steps();
    let line = |h: &Harness<'_, Shell>| {
        let n = h.get_by_label_contains(" · Stock after step");
        (
            n.rect().left(),
            n.accesskit_node().label().unwrap_or_default(),
        )
    };
    let left = line(&h).0;
    // In machine time at 20×: a few steps a frame.
    h.get_by_role_and_label(egui::accesskit::Role::ComboBox, SPEED)
        .click();
    h.run();
    h.get_by_label("20×").click();
    h.run();
    h.get_by_label("Play").click();
    h.step();
    let mut frames = Vec::new();
    while h.state().view().playback().unwrap().player.playing() {
        h.step();
        let (k, at) = steps_shown(&h);
        let (x, label) = line(&h);
        let text: String = label.chars().filter(|c| !c.is_ascii_digit()).collect();
        frames.push((k, at, x, text));
        assert!(frames.len() < 1000, "playing does not end");
    }
    assert!(frames.len() > 6, "{frames:?}");
    assert_eq!(frames.last().map(|f| f.0), Some(steps));
    assert!(frames.iter().all(|f| f.2 == left), "{frames:?}");
    // The stock is the step's on every frame.
    assert!(frames.iter().all(|f| f.0 == f.1), "{frames:?}");
    assert!(h.query_by_label("Refresh stock").is_none());
    // The words stay; only the numbers run (the operation's name changes once, between the
    // operations).
    let changes = frames.windows(2).filter(|w| w[0].3 != w[1].3).count();
    assert!(changes <= 2, "{frames:?}");
}

/// A work clock that moves on by `step` seconds each time it is read: each `sim.advance` call
/// "takes" a read's time.
struct Ticking(std::rc::Rc<std::cell::Cell<f64>>, f64);

impl crate::WorkClock for Ticking {
    fn seconds(&self) -> f64 {
        let t = self.0.get() + self.1;
        self.0.set(t);
        t
    }
}

/// M2e.2: when the stock cannot keep up with the speed, the clock waits for it: on every frame
/// the stock is the step's and the tool is at that step, the clock runs slower than the speed
/// chosen, and the bar says so steadily (`100× (limited to …)`), once it has measured it,
/// without coming and going.
#[test]
fn the_clock_waits_for_a_slow_stock_and_the_bar_says_so() {
    let mut h = shell_with(two_ops_job());
    h.get_by_label("Calculate all").click();
    h.run();
    h.get_by_label("Simulate").click();
    h.run();
    // Each read of the clock takes 5 ms: one call a frame spends the budget, and the chunk of
    // steps halves as calls take more than half of it.
    h.state_mut().work_clock = Some(Box::new(Ticking(Default::default(), 0.005)));
    h.get_by_role_and_label(egui::accesskit::Role::ComboBox, SPEED)
        .click();
    h.run();
    h.get_by_label("100×").click();
    h.run();
    h.get_by_label("Play").click();
    h.step();
    let mut frames = Vec::new();
    for _ in 0..40 {
        h.step();
        let p = h.state().view().playback().unwrap();
        if !p.player.playing() {
            break;
        }
        let limited = h.query_by_label_contains("100× (limited to ").is_some();
        frames.push((
            p.player.position(),
            p.stock.at,
            p.player.at_step(),
            p.player.time(),
            limited,
        ));
    }
    assert!(frames.len() > 10, "{frames:?}");
    // The stock and the tool are in step on every frame: the clock waits at the step's end.
    assert!(frames.iter().all(|f| f.0 == f.1 && f.2), "{frames:?}");
    // Each frame runs one call of the chunk; the clock is far below 100×.
    assert!(
        frames.windows(2).all(|w| w[1].0 - w[0].0 <= FIRST_CHUNK),
        "{frames:?}"
    );
    assert_eq!(h.state().view().playback().unwrap().chunk, 1);
    let played = frames.last().unwrap().3 - frames[0].3;
    let wall = (frames.len() - 1) as f64 * 0.25;
    assert!(played < 100.0 * wall / 2.0, "{played} s in {wall} s");
    // The bar says so, once measured, then on every frame.
    let first = frames
        .iter()
        .position(|f| f.4)
        .expect("the limited speed is shown");
    assert!(frames[first..].iter().all(|f| f.4), "{frames:?}");
    let p = h.state().view().playback().unwrap();
    let limited = p.pace.limited().unwrap();
    assert!(limited < 100.0, "{limited}");
    // A pause ends it.
    h.get_by_label("Pause").click();
    h.run();
    assert!(h.query_by_label_contains("(limited to ").is_none());
}

/// A `region` value (D92): columns `[i, j, intervals]` and their intervals, cells of `cell` mm.
fn region_value(cols: &[[i32; 3]], ivs: &[f32], cell: f64) -> Value {
    let c: Vec<u8> = cols
        .iter()
        .flatten()
        .flat_map(|v| v.to_le_bytes())
        .collect();
    json!({
        "cell_mm": cell, "columns": cols.len(), "intervals": ivs.len() / 2,
        "columns_i32": base64::encode(&c), "intervals_f32": f32_b64(ivs)
    })
}

/// M5.49: a stock with a thread region decodes its columns, the grid leaves the squares over
/// them out (the region's mesh stands in, `tridexel`), and a change brings a new region, keeps
/// the one shown, or (a whole grid without one) drops it. Region data that does not add up is
/// an error, never a part of a region.
#[test]
fn the_thread_region_stands_in_for_the_grid_over_its_cells() {
    // Four 0.5 mm columns over x 1 to 2, y 1 to 2: the square between the first four cell
    // centres of the 1 mm grid (its centre (1, 1)).
    let region = region_value(
        &[[2, 2, 1], [3, 2, 2], [2, 3, 1], [3, 3, 1]],
        &[-10.0, 0.0, -10.0, -6.0, -5.0, 0.0, -10.0, 0.0, -10.0, 0.0],
        0.5,
    );
    let mut v = sim_value(3);
    v["stock"]["region"] = region.clone();
    let s = StockField::from_value(&v).unwrap();
    let r = s.region.as_deref().unwrap();
    assert_eq!((r.columns.len(), r.intervals()), (4, 5));
    let plain = StockField::from_value(&sim_value(3)).unwrap();
    let without = field_mesh(&plain, [0.0; 3], None).unwrap();
    // A region whose mesh is not drawn hides nothing (golden rule 2: never a hole); a drawn
    // one hides the square over its cells.
    assert!(s.drawn.is_none());
    assert_eq!(
        triangles(&field_mesh(&s, [0.0; 3], None).unwrap()),
        triangles(&without)
    );
    let mut shown = s.clone();
    shown.drawn = shown.region.clone();
    let with = field_mesh(&shown, [0.0; 3], None).unwrap();
    assert_eq!(triangles(&with), triangles(&without) - 2);
    // The region's own mesh: every face a quad of the stock's vertices.
    let d = tridexel::region_draw(r, [0.0; 3], s.bottom, s.top);
    assert!(d.note.is_none() && d.index_count > 0);
    assert_eq!(d.vertices.len() % (4 * playback::STOCK_VERTEX_BYTES), 0);

    // Changes: a step forward with a region replaces it, one without keeps it, a whole grid
    // without one drops it.
    let mut s = s;
    let mut c = change_value(3, [0, 0, 0, 0], &[]);
    c["region"] = region_value(&[[2, 2, 1]], &[-10.0, -1.0], 0.5);
    s.apply(&StockChange::from_value(&c, &s).unwrap());
    assert_eq!(s.region.as_deref().unwrap().columns.len(), 1);
    s.apply(&StockChange::from_value(&change_value(3, [0, 0, 0, 0], &[]), &s).unwrap());
    assert!(s.region.is_some());
    s.apply(&StockChange::from_value(&change_value(3, [0, 0, 4, 3], &heights()), &s).unwrap());
    assert!(s.region.is_none());

    // Bad data: a count beyond the intervals given, a falling interval, a non-finite one.
    let bad = |region: Value| {
        let mut v = sim_value(3);
        v["stock"]["region"] = region;
        StockField::from_value(&v).unwrap_err()
    };
    assert!(bad(region_value(&[[0, 0, 3]], &[0.0, 1.0], 0.5)).contains("more intervals"));
    assert!(bad(region_value(&[[0, 0, 1]], &[1.0, 0.0], 0.5)).contains("interval"));
    assert!(bad(region_value(&[[0, 0, 1]], &[0.0, f32::NAN], 0.5)).contains("intervals_f32"));
    assert!(bad(region_value(&[[0, 0, 1]], &[0.0, 1.0], 0.0)).contains("cell"));
}

/// M5.49 B1: the view builds the region's mesh (off the frame) and leaves the grid out over
/// its cells only once the mesh is there; a region whose mesh is past the cap keeps the grid
/// and says why in the bar, never a hole. Each mesh gets a version no other playback has.
#[test]
fn a_region_without_a_mesh_keeps_the_grid_and_says_why() {
    let mut v = View3d::new();
    v.load(Ok(scene_value("top")));
    let mut value = sim_value(3);
    value["stock"]["region"] = region_value(
        &[[2, 2, 1], [3, 2, 2], [2, 3, 1], [3, 3, 1]],
        &[-10.0, 0.0, -10.0, -6.0, -5.0, 0.0, -10.0, 0.0, -10.0, 0.0],
        0.5,
    );
    let plain = {
        let mut v2 = View3d::new();
        v2.load(Ok(scene_value("top")));
        v2.load_playback(Ok(json!({ "value": sim_value(3) })));
        triangles(&v2.playback().unwrap().field)
    };
    // Past the cap: no mesh, the grid stays, the bar's note says why.
    v.load_playback(Ok(json!({ "value": value.clone() })));
    let p = v.playback_mut().unwrap();
    p.region_cap = 3;
    p.finish_region();
    assert!(p.region.is_none() && p.stock.drawn.is_none());
    assert!(
        p.region_note
            .as_deref()
            .unwrap()
            .contains("more than 3 triangles")
    );
    assert_eq!(triangles(&p.field), plain);
    assert!(p.field_frame().region.is_none());
    let capped_version = p.region_version;
    // Within the cap: the mesh is drawn, the grid leaves out the square under it.
    v.load_playback(Ok(json!({ "value": value })));
    let p = v.playback_mut().unwrap();
    p.finish_region();
    assert!(p.region_note.is_none(), "{:?}", p.region_note);
    assert!(p.stock.drawn.is_some());
    assert_eq!(triangles(&p.field), plain - 2);
    let (draw, version) = p.field_frame().region.unwrap();
    assert!(draw.index_count > 0);
    assert_ne!(version, capped_version);
    // Review S3a: a new region keeps the mesh shown while the next one is built, and the bar
    // says it is being built; then the new mesh replaces it.
    let mut c = change_value(3, [0, 0, 0, 0], &[]);
    c["region"] = region_value(&[[2, 2, 1]], &[-10.0, -1.0], 0.5);
    p.take_stock(Ok(json!({ "value": c }))).unwrap();
    // The frame starts the build and goes on (the job is only taken on a later frame).
    p.flush_stock();
    assert!(p.region_building());
    assert!(
        p.region.is_some(),
        "the mesh shown went while the next was built"
    );
    assert_eq!(p.stock.drawn.as_ref().unwrap().columns.len(), 4);
    assert_eq!(triangles(&p.field), plain - 2);
    p.finish_region();
    assert!(!p.region_building());
    assert_eq!(p.stock.drawn.as_ref().unwrap().columns.len(), 1);
    let (_, newer) = p.field_frame().region.unwrap();
    assert_ne!(newer, version);
    // A seek to before the thread (a whole grid without a region) while a mesh is being
    // built: the mesh goes in that frame, and the one being built is never shown.
    let mut c = change_value(3, [0, 0, 0, 0], &[]);
    c["region"] = region_value(&[[3, 3, 1]], &[-10.0, -2.0], 0.5);
    p.take_stock(Ok(json!({ "value": c }))).unwrap();
    p.flush_stock();
    assert!(p.region_building());
    p.take_stock(Ok(
        json!({ "value": change_value(3, [0, 0, 4, 3], &heights()) }),
    ))
    .unwrap();
    p.flush_stock();
    assert!(p.region.is_none() && p.stock.drawn.is_none());
    assert_eq!(triangles(&p.field), plain);
    p.finish_region();
    assert!(p.region.is_none() && p.stock.drawn.is_none() && p.region_note.is_none());
    assert!(p.field_frame().region.is_none());
}

/// [`sim_value`] of a rotary setup (M6.17): A about -X through (0, 0, 0) turns from 0 to 90°
/// during the plunge (step 2) and stays there.
fn rotary_value() -> Value {
    let mut v = sim_value(0);
    v["path"]["rotary"] = json!({
        "joint": "A",
        "axis_point": [0.0, 0.0, 0.0],
        "axis_dir": [-1.0, 0.0, 0.0],
        "angles_f32": f32_b64(&[0.0, 0.0, 90.0, 90.0, 90.0]),
    });
    v
}

/// A rotary path's `rotary` block decodes into the scene's turn at each step and on the way:
/// half way through the plunge the part has turned 45°; the turn takes a point as the joint
/// turns it (right-hand about -X: +Z goes to +Y). A table path has none, and bad blocks are
/// rejected with their place.
#[test]
fn a_rotary_path_turns_the_scene_with_the_part() {
    let d = SimData::from_value(&rotary_value()).unwrap();
    let close = |a: [f64; 3], b: [f64; 3]| (0..3).all(|k| (a[k] - b[k]).abs() < 1e-9);
    let z = [0.0, 0.0, 1.0];
    assert!(close(d.turn_at(1).unwrap().apply(z), z));
    assert!(close(d.turn_at(2).unwrap().apply(z), [0.0, 1.0, 0.0]));
    // The plunge runs from 3 s to 3.5 s (after the rest and the rapid).
    let half = d.turn_at_time(3.25).unwrap().apply(z);
    let s = std::f64::consts::FRAC_1_SQRT_2;
    assert!(close(half, [0.0, s, s]), "{half:?}");
    assert!(SimData::from_value(&sim_value(0)).unwrap().turn.is_none());
    for (key, bad, says) in [
        ("angles_f32", json!(f32_b64(&[0.0, 90.0])), "for 5 points"),
        ("axis_dir", json!([0.0, 0.0, 2.0]), "not a unit vector"),
        ("axis_point", json!([0.0, 1.0]), "not three numbers"),
        (
            "angles_f32",
            json!(f32_b64(&[0.0, 0.0, f32::NAN, 0.0, 0.0])),
            "angles_f32",
        ),
    ] {
        let mut v = rotary_value();
        v["path"]["rotary"][key] = bad;
        let e = SimData::from_value(&v).unwrap_err();
        assert!(e.contains("/path/rotary") && e.contains(says), "{key}: {e}");
    }
}

/// The camera draws the turned scene: with a turn, a point projects where the turned point
/// projects without one, and the ray through a pixel runs through the point turned back.
#[test]
fn the_camera_sees_the_scene_turned() {
    let mut c = camera::Camera::default();
    let turn = camera::SceneTurn::about([0.0, 5.0, 0.0], [-1.0, 0.0, 0.0], 30.0);
    let p = [3.0, 2.0, 7.0];
    let plain = c.project(turn.apply(p), 1.5);
    c.turn = Some(turn);
    let turned = c.project(p, 1.5);
    for k in 0..3 {
        assert!((plain[k] - turned[k]).abs() < 1e-9, "{plain:?} {turned:?}");
    }
    let ray = c.ray([turned[0], turned[1]], 1.5);
    // The ray passes through `p`: its distance from the line is zero.
    let w = [
        p[0] - ray.origin[0],
        p[1] - ray.origin[1],
        p[2] - ray.origin[2],
    ];
    let t = w[0] * ray.dir[0] + w[1] * ray.dir[1] + w[2] * ray.dir[2];
    let q = ray.at(t);
    assert!((0..3).all(|k| (q[k] - p[k]).abs() < 1e-9), "{q:?}");
}

/// M2l.9: the tool is drawn with its own shape: its half outline in four planes through the
/// axis and rings where its end flat ends, where it reaches its diameter and at its top, for
/// every cutter kind; a profile that is no outline is refused.
#[test]
fn the_tool_is_drawn_with_its_profile() {
    use pathcraft_tool::Cutter;
    let vertices = |bytes: &[u8]| -> Vec<[f64; 3]> {
        bytes
            .chunks(buffers::LINE_VERTEX_BYTES)
            .map(|c| {
                [0, 1, 2]
                    .map(|i| f64::from(f32::from_le_bytes(c[4 * i..4 * i + 4].try_into().unwrap())))
            })
            .collect()
    };
    let cutters = [
        Cutter::Flat { d: 6.0 },
        Cutter::Ball { d: 6.0 },
        Cutter::Bull { d: 6.0, r: 1.0 },
        Cutter::Vbit {
            d: 6.0,
            angle: 90.0,
            tip_d: 0.0,
        },
    ];
    for cutter in cutters {
        let o = pathcraft_tool::outline::outline(&cutter, 3.0, 12.0).unwrap();
        let tool = SimTool {
            number: 1,
            diameter: 6.0,
            flute_length: 12.0,
            profile: o.points.clone(),
        };
        let pose = PathPoint {
            tip: [1.0, 2.0, 3.0],
            axis: [0.0, 0.0, 1.0],
        };
        let v = vertices(&tool_lines(pose, &tool, [0.0; 3]));
        assert!(v.len() <= TOOL_VERTICES, "{cutter:?}");
        // Every vertex lies on the outline: its distance from the axis is the outline's
        // radius at its height.
        for p in &v {
            let h = p[2] - 3.0;
            let (dx, dy) = (p[0] - 1.0, p[1] - 2.0);
            let rho = (dx * dx + dy * dy).sqrt();
            let on = o
                .points
                .iter()
                .any(|q| (q[1] - h).abs() < 1e-4 && (q[0] - rho).abs() < 1e-4);
            assert!(on, "{cutter:?}: {p:?} is off the outline");
        }
        // The silhouette reaches the tip on the axis and the top at the diameter.
        assert!(
            v.iter()
                .any(|p| (p[0] - 1.0).abs() < 1e-6 && (p[2] - 3.0).abs() < 1e-6)
        );
        assert!(
            v.iter()
                .any(|p| (p[2] - 15.0).abs() < 1e-4 && (p[0] - 4.0).abs() < 1e-4)
        );
        let rings = (v.len() - 4 * 2 * (o.points.len() - 1)) / 48;
        // A bull-nose's flat end ends before its corner reaches the diameter.
        let want = if matches!(cutter, Cutter::Bull { .. }) {
            3
        } else {
            2
        };
        assert_eq!(rings, want, "{cutter:?}");
    }
    // A flat end mill's tip ring is where it reaches its diameter; a V-bit with a tip flat has
    // three rings: the flat, the diameter, the top.
    let flat = pathcraft_tool::outline::outline(
        &Cutter::Vbit {
            d: 6.0,
            angle: 90.0,
            tip_d: 1.0,
        },
        3.0,
        12.0,
    )
    .unwrap();
    assert_eq!(tool_rings(&flat.points).len(), 3);

    // A profile that is no outline is refused.
    let mut bad = sim_value(3);
    for (profile, why) in [
        (json!("x"), "not a list"),
        (json!([[0.0, 0.0], [1.0]]), "not a point"),
        (json!([[0.0, -1.0]]), "not a point"),
        (json!([[0.0, "1"]]), "not a point"),
    ] {
        bad["tools"][0]["profile"] = profile;
        let e = SimData::from_value(&bad).unwrap_err();
        assert!(e.contains("/tools/0/profile") && e.contains(why), "{e}");
    }
    bad["tools"][0]["profile"] = json!(vec![[0.0, 0.0]; pathcraft_tool::outline::MAX_POINTS + 1]);
    assert!(SimData::from_value(&bad).unwrap_err().contains("more than"));
    bad["tools"][0]["profile"] = json!([[0.0, 0.0], [3.0, 0.0], [3.0, 20.0]]);
    let d = SimData::from_value(&bad).unwrap();
    assert_eq!(d.tool_at(1).unwrap().profile.len(), 3);
}

/// A dispatcher whose background `sim.advance` runs when the test releases it (the app's
/// engine thread, without a thread): every call of it waits beside the frames.
struct Beside {
    inner: EngineDispatch,
    pending: Option<Value>,
    release: std::rc::Rc<std::cell::Cell<bool>>,
}

impl crate::Dispatch for Beside {
    fn invoke(&mut self, id: &str, params: Value) -> Result<Value, CommandError> {
        self.inner.invoke(id, params)
    }

    fn start_background(&mut self, id: &str, params: Value, _wait: f64) -> crate::Started {
        assert_eq!(id, "sim.advance");
        assert!(self.pending.is_none(), "one advance at a time");
        self.pending = Some(params);
        crate::Started::Running
    }

    fn poll_background(&mut self, block: bool) -> Option<Result<Value, CommandError>> {
        if !(block || self.release.get()) {
            return None;
        }
        let params = self.pending.take()?;
        Some(self.inner.invoke("sim.advance", params))
    }
}

/// M2l.11: playing, a `sim.advance` slower than the frame's budget runs beside the frames:
/// the frames go on, the clock (and the tool and path with it) moves into the steps the call
/// brings while the stock stays where it was, and waits at the call's last step; once the call
/// is in, the stock is that step's and the next call starts.
#[test]
fn a_slow_advance_runs_beside_the_frames() {
    let stl = crate::tests::box_stl();
    let mut host = MemHost::default();
    host.files.insert("part.stl".into(), stl);
    let release = std::rc::Rc::new(std::cell::Cell::new(false));
    let beside = Beside {
        inner: EngineDispatch::new(host),
        pending: None,
        release: release.clone(),
    };
    let mut h = harness(Shell::new(Box::new(beside)));
    h.state_mut()
        .call("job.open", json!({ "job": two_ops_job() }))
        .unwrap();
    h.state_mut().refresh();
    h.run();
    h.get_by_label("Calculate all").click();
    h.run();
    h.get_by_label("Simulate").click();
    h.run();
    h.state_mut().work_clock = Some(Box::new(Ticking(Default::default(), 0.001)));
    h.get_by_label("Play").click();
    let mut times = Vec::new();
    for _ in 0..30 {
        h.step();
        let p = h.state().view().playback().unwrap();
        times.push((
            p.player.time(),
            p.player.position(),
            p.stock.at,
            p.advancing,
        ));
    }
    let (_, _, at, Some(a)) = *times.last().unwrap() else {
        panic!("no call beside the frames: {times:?}");
    };
    assert_eq!((at, a.from), (0, 0), "{times:?}");
    // The clock moved on while the call ran, into its steps and no further.
    assert!(times.last().unwrap().0 > times[0].0, "{times:?}");
    assert!(times.iter().all(|t| t.1 <= a.to), "{times:?}");
    assert!(times.iter().any(|t| t.1 > 0), "{times:?}");
    assert!(!h.state().busy());
    // Released: the stock comes, and the next call starts from it.
    release.set(true);
    h.step();
    let p = h.state().view().playback().unwrap();
    assert!(p.stock.at >= a.to.min(1), "{:?}", p.stock.at);
    assert!(p.error.is_none(), "{:?}", p.error);
    let advances = h
        .state()
        .log()
        .iter()
        .filter(|r| r.id == "sim.advance")
        .map(|r| r.count)
        .sum::<usize>();
    assert!(advances >= 1);
}

/// M2l.8: the path's segments take the move classes `sim.stock` sends, coloured as the preview
/// colours them; a jump is hidden; a hidden move class hides its playback segments too; and
/// the playback's classes share no number with the stock, rotary or drawing classes.
#[test]
fn the_path_is_drawn_in_its_move_classes() {
    let mut value = sim_value(3);
    let plunge = MoveClass::Plunge.id();
    let link = MoveClass::Link.id();
    value["path"]["classes_u8"] = json!(base64::encode(&[0, 1, 1 | 16, 2]));
    value["path"]["moves_u8"] = json!(base64::encode(&[0, plunge, link, 255]));
    let d = SimData::from_value(&value).unwrap();
    let mut b = PlaybackBuffers::default();
    build_path(&d, [0.0; 3], &mut b).unwrap();
    let class = |i: usize| {
        let at = i * buffers::LINE_VERTEX_BYTES + 12;
        u32::from_le_bytes(b.path[at..at + 4].try_into().unwrap())
    };
    assert_eq!(
        [class(0), class(1), class(2), class(3)],
        [
            sim_class(MoveClass::Rapid),
            sim_class(MoveClass::Plunge),
            sim_class(MoveClass::Link),
            CLASS_HIDDEN
        ]
    );
    let p = buffers::palette();
    for c in MoveClass::ALL {
        assert_eq!(p[sim_class(c) as usize], buffers::class_color(c), "{c:?}");
    }
    // Every class number is one class's.
    let mut numbers = vec![
        CLASS_TOOL,
        CLASS_HIDDEN,
        buffers::CLASS_DRAWING,
        buffers::CLASS_STOCK,
        buffers::CLASS_ROTARY,
    ];
    numbers.extend(MoveClass::ALL.map(|c| u32::from(c.id())));
    numbers.extend(sim_classes());
    let n = numbers.len();
    numbers.sort_unstable();
    numbers.dedup();
    assert_eq!(numbers.len(), n);
    assert!(numbers.iter().all(|&c| (c as usize) < buffers::PALETTE_LEN));
    // A jump stays hidden with the stock and rotary axis shown.
    let mask = buffers::visible_mask(&[], true, true);
    assert_eq!(mask & 1 << CLASS_HIDDEN, 0);

    // In the view: the links hidden in the key hide the playback's links, not its plunges.
    let mut v = View3d::default();
    v.load(Ok(scene_value("top")));
    v.load_playback(Ok(json!({ "value": value })));
    assert!(v.playback_error().is_none(), "{:?}", v.playback_error());
    let mask = v.visible_mask();
    assert_ne!(mask & 1 << sim_class(MoveClass::Link), 0);
    v.set_hidden(MoveClass::Link, true);
    let mask = v.visible_mask();
    assert_eq!(mask & 1 << sim_class(MoveClass::Link), 0);
    assert_ne!(mask & 1 << sim_class(MoveClass::Plunge), 0);
    assert_eq!(mask & 1 << CLASS_HIDDEN, 0);

    // A move class that is none, or a count that does not match, is refused.
    let mut bad = sim_value(3);
    bad["path"]["moves_u8"] = json!(base64::encode(&[0, 1, 17, 1]));
    assert!(SimData::from_value(&bad).unwrap_err().contains("moves_u8"));
    bad["path"]["moves_u8"] = json!(base64::encode(&[0, 1]));
    assert!(SimData::from_value(&bad).unwrap_err().contains("moves_u8"));
}
