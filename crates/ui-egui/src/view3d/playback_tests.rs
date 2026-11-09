//! Tests of simulation playback (M2.6): decoding and rejecting `sim.stock` results, the player
//! and the stock request policy, the vertex data, and the playback in the shell through the
//! headless harness.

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
    // The stock policy's look ahead: what 3.5 s at 1× runs from the start.
    p.set_speed(1.0);
    assert_eq!(p.steps_in(3.5), 2);
    assert_eq!(p.steps_in(f64::NAN), 0);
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

#[test]
fn the_stock_is_asked_for_when_the_position_settles() {
    let mut player = Player::new(100, 100);
    let mut policy = StockPolicy::default();
    let mut cache = StockCache::default();
    cache.insert(field_at(100), 100);
    assert!(
        !policy.want(&player, 100, &cache, 16, 10.0),
        "the stock shown is current"
    );
    player.seek(40);
    policy.changed = 10.0;
    assert!(
        !policy.want(&player, 100, &cache, 16, 10.05),
        "still scrubbing"
    );
    assert!(policy.wait(&player, 10.05) > 0.0);
    assert!(policy.want(&player, 100, &cache, 16, 10.2));
    // A kept stock needs no request.
    cache.insert(field_at(40), 40);
    assert!(!policy.want(&player, 100, &cache, 16, 10.2));
    // A failed position is not asked again until the position moves.
    player.seek(41);
    policy.failed = Some(41);
    assert!(!policy.want(&player, 100, &cache, 16, 11.0));
    // Playing: when nothing is kept for the next `gap` steps, at most every PLAY_INTERVAL and
    // at most a quarter of the time.
    policy.failed = None;
    player.set_speed(20.0);
    player.play();
    policy.requested = 20.0;
    policy.cost = 0.01;
    assert_eq!(
        policy.gap(&player, 16),
        1,
        "20× over steps of 1 s: 5 steps in 0.25 s over 16 stocks"
    );
    assert!(!policy.want(&player, 100, &cache, 16, 20.1));
    assert!(policy.want(&player, 100, &cache, 16, 20.3));
    cache.insert(field_at(42), 41);
    assert!(
        !policy.want(&player, 100, &cache, 16, 20.3),
        "the next step is kept"
    );
    policy.cost = 0.9;
    assert_eq!(
        policy.gap(&player, 16),
        4,
        "20× over steps of 1 s for 3.6 s is past the end: the 59 steps left over 16 stocks"
    );
    player.seek(50);
    assert!(!policy.want(&player, 100, &cache, 16, 23.0));
    assert!(policy.want(&player, 100, &cache, 16, 23.7));
    // A request that took seconds (a long program): stocks are asked for on demand only.
    policy.cost = 1.5;
    assert!(!policy.automatic());
    assert!(!policy.want(&player, 100, &cache, 16, 100.0));
    player.pause();
    assert!(!policy.want(&player, 100, &cache, 16, 100.0));
    // At the end there is nothing ahead to ask for.
    policy.cost = 0.0;
    player.seek(100);
    player.play();
    player.seek(100);
    assert!(!policy.want(&player, 100, &cache, 16, 200.0));
}

#[test]
fn a_batch_is_the_steps_around_or_ahead_without_the_kept_ones() {
    let mut cache = StockCache::default();
    // Paused: the position, then nearest first on both sides.
    assert_eq!(
        stock_batch(10, 100, false, 1, 5, &cache),
        [10, 11, 9, 12, 8]
    );
    // At the ends of the program, the side that is left.
    assert_eq!(stock_batch(0, 100, false, 1, 4, &cache), [0, 1, 2, 3]);
    assert_eq!(stock_batch(100, 100, false, 1, 3, &cache), [100, 99, 98]);
    assert_eq!(stock_batch(1, 2, false, 1, 16, &cache), [1, 2, 0]);
    // Kept steps are not asked again.
    cache.insert(field_at(11), 10);
    cache.insert(field_at(9), 10);
    assert_eq!(stock_batch(10, 100, false, 1, 3, &cache), [10, 12, 8]);
    // Playing: every `gap` steps from the position on, within the program.
    assert_eq!(stock_batch(10, 100, true, 1, 3, &cache), [10, 12, 13]);
    assert_eq!(stock_batch(90, 100, true, 4, 16, &cache), [90, 94, 98]);
    assert_eq!(stock_batch(500, 100, true, 4, 16, &cache), [100]);
    assert_eq!(stock_batch(10, 100, true, usize::MAX, 16, &cache), [10]);
    assert!(stock_batch(10, 100, false, 1, 0, &cache).is_empty());
    let mut all = StockCache::default();
    for k in 0..=3 {
        all.insert(field_at(k), 0);
    }
    assert!(stock_batch(1, 3, false, 1, 16, &all).is_empty());
}

#[test]
fn the_cache_is_bounded_and_drops_the_farthest() {
    let mut cache = StockCache::default();
    for k in 0..CACHE_STOCKS + 10 {
        cache.insert(field_at(k), 30);
    }
    assert_eq!(cache.len(), CACHE_STOCKS);
    // About step 30, the steps farthest from it went; behind it first on a tie.
    let kept: Vec<usize> = cache.steps().collect();
    assert!(
        kept.contains(&30) && kept.contains(&7) && !kept.contains(&6),
        "{kept:?}"
    );
    assert!(kept.contains(&54) && !kept.contains(&55), "{kept:?}");
    assert_eq!(cache.latest_until(1000).unwrap().at, 54);
    assert_eq!(cache.latest_until(31).unwrap().at, 31);
    assert!(cache.latest_until(5).is_none());
    assert!(cache.any_in(54, 60) && !cache.any_in(55, 60) && !cache.any_in(9, 8));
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
    v.load_stocks(&[0], Ok(json!({ "value": sim_value(2) })));
    let p = v.playback().unwrap();
    assert!(p.error.as_deref().unwrap().contains("asked for step 0"));
    assert_eq!(p.policy.failed, Some(0));
    assert_eq!(p.stock.at, 3);
    // A batch must hold every step asked, in order: otherwise nothing of it is kept.
    let mut short = sim_value(0);
    short["stocks"] = json!([{ "at": 1, "stock": sim_value(1)["stock"] }]);
    v.load_stocks(&[0, 1, 2], Ok(json!({ "value": short })));
    assert!(
        v.playback()
            .unwrap()
            .error
            .as_deref()
            .unwrap()
            .contains("asked for step 0, 1, 2, got step 0, 1"),
        "{:?}",
        v.playback().unwrap().error
    );
    assert_eq!(v.playback().unwrap().cache.len(), 1, "only the final stock");
    let mut other = sim_value(0);
    other["steps"] = json!(7);
    v.load_stocks(&[0], Ok(json!({ "value": other })));
    assert!(
        v.playback()
            .unwrap()
            .error
            .as_deref()
            .unwrap()
            .contains("program changed")
    );
    let generation = v.playback().unwrap().generation;
    let mut batch = sim_value(0);
    batch["stocks"] = json!([
        { "at": 2, "file": 0, "line": 9, "stock": sim_value(2)["stock"] },
        { "at": 1, "file": 0, "line": 8, "stock": sim_value(1)["stock"] }
    ]);
    v.load_stocks(&[0, 2, 1], Ok(json!({ "value": batch })));
    let p = v.playback().unwrap();
    assert_eq!(
        (p.stock.at, p.error.as_deref(), p.policy.failed),
        (0, None, None)
    );
    assert_ne!(p.generation, generation, "new buffers for the GPU");
    assert_eq!(p.cache.steps().collect::<Vec<_>>(), [0, 1, 2, 3]);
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

/// M2.6 and M2b.22 through the harness: Simulate shows the playback at step 0, the stock before
/// the first move; going to the end, stepping, scrubbing and playing change the step shown and
/// the line the G-code tab follows, and once the position settles the view asks the oracle's
/// stock for it with `sim.stock`.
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
        [json!({ "session": true, "setup": "top", "max_cells": VIEW_MAX_CELLS, "at": 0 })]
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

    // To the end: the last line, and once settled the final stock and the steps before it.
    h.get_by_label("End").click();
    h.run();
    let last = h.state().current_line().unwrap();
    assert_eq!(
        (last.setup.as_str(), last.file, last.name.as_str()),
        ("top", 0, "T1")
    );
    h.run_steps(2);
    let calls = sim_calls(&h);
    assert_eq!(calls.len(), 2);
    assert_eq!(calls[1]["at"], json!(steps));
    let before: Vec<usize> = (1..BATCH).map(|d| steps - d).collect();
    assert_eq!(calls[1]["at_many"], json!(before));
    assert_eq!(calls[1]["include_path"], json!(false));
    assert_eq!(h.state().view().playback().unwrap().stock.at, steps);
    h.get_by_label_contains(&format!(" · Stock after step {steps}"));

    // One step back: the line moves up, and its stock is kept already.
    h.get_by_label("Back").click();
    h.run();
    let back = h.state().current_line().unwrap();
    assert!(back.line < last.line, "{back:?} {last:?}");
    // The G-code tab (M2.5) follows the step shown.
    assert_eq!(h.state().gcode_line(), (back.file, Some(back.line)));
    h.run_steps(2);
    let p = h.state().view().playback().unwrap();
    assert_eq!(p.stock.at, steps - 1);
    assert_eq!(p.cache.len(), BATCH + 1);
    assert!(p.error.is_none(), "{:?}", p.error);
    // Back and Forward within the kept stocks show the oracle's stock at once, without a
    // request.
    for _ in 0..3 {
        h.get_by_label("Back").click();
        h.run_steps(2);
    }
    h.get_by_label(FORWARD).click();
    h.run_steps(2);
    assert_eq!(sim_calls(&h).len(), 2);
    let p = h.state().view().playback().unwrap();
    assert_eq!((p.player.position(), p.stock.at), (steps - 3, steps - 3));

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
    h.get_by_label_contains(&format!("Step 0 of {steps} · before the first move · "));

    // Play: the step advances frame by frame, and the line follows; the stocks ahead come in
    // one call, and the stock shown follows the step from them.
    let before_play = sim_calls(&h).len();
    h.get_by_label("Play").click();
    h.run_steps(4);
    let p = h.state().view().playback().unwrap();
    assert!(p.player.position() > 0);
    assert!(
        p.stock.at > 0 && p.stock.at <= p.player.position(),
        "{}",
        p.stock.at
    );
    let calls = sim_calls(&h);
    assert!(calls.len() > before_play);
    // The steps ahead, in order.
    let c = &calls[before_play];
    let asked: Vec<u64> = std::iter::once(&c["at"])
        .chain(c["at_many"].as_array().into_iter().flatten())
        .map(|v| v.as_u64().unwrap())
        .collect();
    assert!(
        asked[0] > 0 && asked.windows(2).all(|w| w[0] < w[1]),
        "{asked:?}"
    );
    let playing = h.state().current_line().unwrap();
    assert!(playing.line >= 8, "{playing:?}");
    assert_eq!(
        h.state().gcode_line().1,
        Some(h.state().current_line().unwrap().line)
    );
    h.get_by_label("Pause").click();
    h.run_steps(2);
    assert!(!h.state().view().playback().unwrap().player.playing());

    // After a slow request (a long program) the stock waits for Refresh stock.
    let calls = sim_calls(&h).len();
    {
        let p = h.state_mut().view_mut().playback_mut().unwrap();
        p.policy.cost = 5.0;
        p.policy.measuring = false;
        p.cache = StockCache::default();
        p.player.seek(5);
    }
    h.run_steps(3);
    assert_eq!(sim_calls(&h).len(), calls, "nothing asked by itself");
    h.get_by_label_contains("(not this step)");
    h.get_by_label(REFRESH).click();
    h.run_steps(2);
    let all = sim_calls(&h);
    assert_eq!(all.len(), calls + 1);
    assert_eq!(all[calls]["at"], json!(5));
    assert_eq!(h.state().view().playback().unwrap().stock.at, 5);
    // The stocks around it came with it: a step on shows its stock without a request.
    h.get_by_label(FORWARD).click();
    h.run_steps(2);
    assert_eq!(sim_calls(&h).len(), calls + 1);
    assert_eq!(h.state().view().playback().unwrap().stock.at, 6);

    // End, then Close: the playback goes away.
    h.get_by_label("End").click();
    h.run_steps(2);
    assert_eq!(h.state().current_line(), Some(last));
    h.get_by_label("Close playback").click();
    h.run();
    assert!(h.state().view().playback().is_none());
    assert!(h.query_by_label(timeline::TIMELINE).is_none());
    assert!(h.state().log().iter().all(|r| r.error.is_none()));

    // A new calculation ends a playback, which showed the program before it.
    h.get_by_label("Simulate").click();
    h.run();
    assert!(h.state().view().playback().is_some());
    h.get_by_label("Calculate all").click();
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
    // Clicks ran nothing but the stock policy's follow.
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

/// M2e.4: the stock's state in the bar. Paused, only the position's stock is current; playing,
/// one behind it by less than the gap between the stocks asked for is the stock following.
#[test]
fn the_stock_shown_follows_within_a_gap_while_playing() {
    // 100 steps of half a second each, at step 40 (20 s).
    let times: Vec<f64> = (0..=100).map(|k| f64::from(k) * 0.5).collect();
    let mut player = Player::timed(times.into(), 50.0, 40);
    let mut policy = StockPolicy::default();
    assert_eq!(policy.stock_state(&player, 40, 16), StockState::Following);
    assert_eq!(policy.stock_state(&player, 39, 16), StockState::Updating);
    // A stock past the position is never the position's.
    assert_eq!(policy.stock_state(&player, 41, 16), StockState::Updating);
    // The gap is the clock's look-ahead: at 10× a request every 2 s runs 20 s of the program,
    // 40 steps, which 16 stocks cover every 3 steps.
    player.set_speed(10.0);
    player.play();
    policy.cost = 0.5;
    assert_eq!(player.steps_in(2.0), 40);
    let gap = policy.gap(&player, 16);
    assert_eq!(gap, 3, "40 steps over 16 stocks");
    assert_eq!(
        policy.stock_state(&player, 40 - 2, 16),
        StockState::Following
    );
    assert_eq!(
        policy.stock_state(&player, 40 - 3, 16),
        StockState::Updating
    );
    assert_eq!(policy.stock_state(&player, 41, 16), StockState::Updating);
    // Stocks on demand only: late is late, playing or not.
    policy.cost = 5.0;
    assert_eq!(policy.stock_state(&player, 39, 16), StockState::OnDemand);
    assert_eq!(policy.stock_state(&player, 40, 16), StockState::Following);
    player.pause();
    assert_eq!(policy.stock_state(&player, 39, 16), StockState::OnDemand);
}

/// M2e.4, the owner's flicker: playing, the line under the controls stays where it is and says
/// the same thing from frame to frame. Before, *Refresh stock* stood in front of the text on
/// every frame whose step had no stock of its own and went on the next with one, so the text
/// jumped sideways by the button's width and changed colour many times a second.
#[test]
fn the_line_under_the_controls_is_steady_while_playing() {
    let mut h = shell_with(two_ops_job());
    h.get_by_label("Calculate all").click();
    h.run();
    h.get_by_label("Simulate").click();
    h.run();
    let steps = h.state().view().playback().unwrap().player.steps();
    let line = |h: &Harness<'_, Shell>| h.get_by_label_contains(" · Stock after step").rect();
    let left = line(&h).left();
    // In machine time at 20×: a few steps a frame, so stocks come every other step.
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
        let p = h.state().view().playback().unwrap();
        frames.push((
            p.player.position(),
            p.stock.at,
            line(&h).left(),
            h.query_by_label(REFRESH).is_some(),
        ));
        assert!(frames.len() < 1000, "playing does not end");
    }
    assert!(frames.len() > 6, "{frames:?}");
    assert_eq!(frames.last().map(|f| f.0), Some(steps));
    assert!(frames.iter().all(|f| f.2 == left), "{frames:?}");
    // The stock follows: it is the step's own or less than a gap behind on every frame but the
    // one before a request when the batch has run out. The harness runs 4 frames a second, so a
    // request seems to take a frame (0.25 s) and the next waits a second (4 × that): a late
    // frame comes at most once a request, never two in a row.
    let late: Vec<usize> = (0..frames.len()).filter(|&i| frames[i].3).collect();
    assert!(late.len() <= 2, "{frames:?}");
    assert!(late.windows(2).all(|w| w[1] > w[0] + 1), "{frames:?}");
}
