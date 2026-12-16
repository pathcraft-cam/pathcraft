//! Tests of playback on the resumable stock (M2e.2, `sim.advance`): the stocks equal
//! `sim.stock`'s (the oracle's `stocks_after`) forward and after backward seeks, only the
//! changed rectangle comes back, the keyframes stay within their cap, and a call's result
//! depends only on its parameters.

use super::*;
use crate::Registry;
use crate::base64;
use serde_json::Value;
use serde_json::json;

fn f32s(v: &Value) -> Vec<f32> {
    base64::decode(v.as_str().unwrap())
        .unwrap()
        .chunks(4)
        .map(|c| f32::from_le_bytes(c.try_into().unwrap()))
        .collect()
}

fn invoke(ctx: &mut crate::Ctx, id: &str, params: Value) -> Value {
    Registry::new()
        .invoke(ctx, id, params)
        .unwrap_or_else(|e| panic!("{id}: {e:?}"))
}

/// The reported grid as `sim.stock` gives it after `k` steps.
fn stock_at(ctx: &mut crate::Ctx, job: &str, stride: u32, k: usize) -> Vec<f32> {
    let v = invoke(
        ctx,
        "sim.stock",
        json!({ "path": job, "include_path": false, "stride": stride, "max_cells": 64_000_000, "at": k }),
    );
    f32s(&v["value"]["stock"]["heights_f32"])
}

/// A grid the caller keeps up to date from `sim.advance` results.
struct Kept {
    nx: usize,
    heights: Vec<f32>,
    at: usize,
}

impl Kept {
    /// Writes a result's rectangle into the grid; returns the rectangle `(i, j, nx, ny)`.
    fn apply(&mut self, v: &Value) -> (usize, usize, usize, usize) {
        let v = &v["value"];
        let g = |k: &str| v["rect"][k].as_u64().unwrap() as usize;
        let (i, j, nx, ny) = (g("i"), g("j"), g("nx"), g("ny"));
        let gnx = v["grid"]["nx"].as_u64().unwrap() as usize;
        let gny = v["grid"]["ny"].as_u64().unwrap() as usize;
        if v["full"] == json!(true) {
            assert_eq!((i, j, nx, ny), (0, 0, gnx, gny));
            self.nx = gnx;
            self.heights = vec![f32::NAN; gnx * gny];
        }
        assert_eq!(self.nx, gnx);
        let h = f32s(&v["heights_f32"]);
        assert_eq!(h.len(), nx * ny);
        for r in 0..ny {
            let dst = (j + r) * self.nx + i;
            self.heights[dst..dst + nx].copy_from_slice(&h[r * nx..(r + 1) * nx]);
        }
        self.at = v["at"].as_u64().unwrap() as usize;
        (i, j, nx, ny)
    }
}

fn bits(h: &[f32]) -> Vec<u32> {
    h.iter().map(|x| x.to_bits()).collect()
}

/// Forward in steps of several sizes (capped by `max_steps`), then back to earlier steps and on
/// again: after every call the grid kept from the rectangles is `sim.stock`'s at that step, bit
/// for bit, on two files (05) and on a pocket with helical entries and arcs (07), at the full
/// oracle grid and reduced.
#[test]
fn advancing_gives_the_stocks_of_sim_stock_forward_and_back() {
    for (name, stride) in [("05-two-tools", 1), ("07-pocket-rect", 3)] {
        let mut ctx = crate::corpus_tests::ctx();
        let job = format!("corpus/{name}/job.json");
        let p = |extra: Value| {
            let mut p = json!({ "path": job, "stride": stride, "max_cells": 64_000_000 });
            for (k, v) in extra.as_object().unwrap() {
                p[k] = v.clone();
            }
            p
        };
        let first = invoke(&mut ctx, "sim.advance", p(json!({ "to": 0 })));
        let steps = first["value"]["steps"].as_u64().unwrap() as usize;
        assert!(steps > 40, "{name}: {steps}");
        let mut kept = Kept {
            nx: 0,
            heights: Vec::new(),
            at: 0,
        };
        kept.apply(&first);
        let mut checked = 0;
        let mut check = |ctx: &mut crate::Ctx, kept: &Kept| {
            let want = stock_at(ctx, &job, stride, kept.at);
            assert_eq!(bits(&kept.heights), bits(&want), "{name}: step {}", kept.at);
            checked += 1;
        };
        check(&mut ctx, &kept);
        // Forward: one step, a few, a long run in calls of at most 7 steps, to the end.
        for (to, max) in [
            (1, 1),
            (4, 9),
            (steps / 2, 7),
            (steps / 2 + 7, 1000),
            (steps, 1000),
        ] {
            while kept.at < to {
                let v = invoke(
                    &mut ctx,
                    "sim.advance",
                    p(json!({ "from": kept.at, "to": to, "max_steps": max })),
                );
                assert_eq!(v["value"]["full"], json!(false));
                let before = kept.at;
                kept.apply(&v);
                assert_eq!(kept.at, to.min(before + max));
                if kept.at == to || kept.at.is_multiple_of(13) {
                    check(&mut ctx, &kept);
                }
            }
        }
        assert_eq!(kept.at, steps);
        // Back: the whole grid at once, from a keyframe; then forward again from there.
        for (back, on) in [(steps / 3, steps / 3 + 5), (3, 20), (10, steps)] {
            let v = invoke(
                &mut ctx,
                "sim.advance",
                p(json!({ "from": kept.at, "to": back })),
            );
            assert_eq!(v["value"]["full"], json!(true));
            kept.apply(&v);
            assert_eq!(kept.at, back);
            check(&mut ctx, &kept);
            let v = invoke(
                &mut ctx,
                "sim.advance",
                p(json!({ "from": back, "to": on })),
            );
            kept.apply(&v);
            check(&mut ctx, &kept);
        }
        // Without `from`: the whole grid.
        let v = invoke(&mut ctx, "sim.advance", p(json!({ "to": 10 })));
        kept.apply(&v);
        check(&mut ctx, &kept);
        assert!(checked > 10, "{checked}");
        let sim = ctx.session.simulations.values().next().unwrap();
        let play = sim.play.as_deref().unwrap();
        assert!(!play.keyframe_steps().is_empty(), "{play:?}");
    }
}

/// Only the changed cells come back: every reported cell outside the rectangle is the same in
/// the stocks before and after, the rectangle holds every cell that changed, and a step that
/// cuts a little returns a little.
#[test]
fn only_the_changed_rectangle_comes_back() {
    let mut ctx = crate::corpus_tests::ctx();
    let job = "corpus/07-pocket-rect/job.json";
    let p = json!({ "path": job, "stride": 2, "max_cells": 64_000_000, "to": 0 });
    let v = invoke(&mut ctx, "sim.advance", p);
    let steps = v["value"]["steps"].as_u64().unwrap() as usize;
    let (gnx, gny) = (
        v["value"]["grid"]["nx"].as_u64().unwrap() as usize,
        v["value"]["grid"]["ny"].as_u64().unwrap() as usize,
    );
    let mut small = 0;
    let mut empty = 0;
    for from in (0..steps).step_by(steps / 25 + 1) {
        let to = (from + 2).min(steps);
        let before = stock_at(&mut ctx, job, 2, from);
        let after = stock_at(&mut ctx, job, 2, to);
        let v = invoke(
            &mut ctx,
            "sim.advance",
            json!({ "path": job, "stride": 2, "max_cells": 64_000_000, "from": from, "to": to }),
        );
        let r = &v["value"]["rect"];
        let g = |k: &str| r[k].as_u64().unwrap() as usize;
        let (i0, j0, nx, ny) = (g("i"), g("j"), g("nx"), g("ny"));
        let inside = |i: usize, j: usize| (i0..i0 + nx).contains(&i) && (j0..j0 + ny).contains(&j);
        let h = f32s(&v["value"]["heights_f32"]);
        for j in 0..gny {
            for i in 0..gnx {
                let k = j * gnx + i;
                if inside(i, j) {
                    let got = h[(j - j0) * nx + (i - i0)];
                    assert_eq!(got.to_bits(), after[k].to_bits(), "({i}, {j})");
                } else {
                    assert_eq!(
                        before[k].to_bits(),
                        after[k].to_bits(),
                        "({i}, {j}) changed"
                    );
                }
            }
        }
        if nx * ny == 0 {
            empty += 1;
        } else if nx * ny * 4 < gnx * gny {
            small += 1;
        }
    }
    assert!(small > 5, "{small} small rectangles");
    assert!(empty > 0, "a step that cuts nothing returns nothing");
}

/// The keyframes stay within their cap, spread over the steps played (multiples of an interval
/// that doubles as they are thinned), and a seek back from them still gives the oracle's stock.
/// The cap comes from the memory budget.
#[test]
fn the_keyframes_stay_within_their_cap() {
    // The hemisphere's 1.44 M cells: 11 keyframes of 11.5 MB in 128 MiB.
    assert_eq!(keyframe_cap(1_440_000), 11);
    assert_eq!(keyframe_cap(1_000), MAX_KEYFRAMES);
    assert_eq!(keyframe_cap(64_000_000), 0);
    let mut ctx = crate::corpus_tests::ctx();
    let job = "corpus/07-pocket-rect/job.json";
    invoke(
        &mut ctx,
        "sim.stock",
        json!({ "path": job, "include_path": false }),
    );
    let sim = ctx.session.simulations.values().next().cloned().unwrap();
    let t = crate::sim::timeline(&sim, 0.01, 1_000_000).unwrap();
    let mut play = Play::new(&sim, &t, &Cancel::never()).unwrap();
    let cells = play.stock().unwrap().grid.cells();
    assert_eq!(play.cap(), keyframe_cap(cells));
    play.cap = 3;
    play.interval = 4;
    let n = play.steps();
    assert!(n > 40, "{n}");
    for k in 1..=n {
        play.serve(Some(k - 1), k, 1, &Cancel::never()).unwrap();
        let ks = play.keyframe_steps();
        assert!(ks.len() <= 3, "{ks:?}");
        assert!(ks.iter().all(|k| k % play.interval == 0), "{ks:?}");
        assert!(play.keyframe_bytes() <= 3 * cells * KEYFRAME_BYTES_PER_CELL);
    }
    assert!(
        play.interval > 4 && play.keyframe_steps().len() >= 2,
        "{play:?}"
    );
    // Back to a step just after a keyframe and before it: the oracle's stock.
    let kf = play.keyframe_steps()[1];
    for k in [kf + 1, kf - 1, 0, n] {
        play.serve(Some(n), k, usize::MAX, &Cancel::never())
            .unwrap();
        let want = crate::sim::stocks_after(&sim, &t.steps, &[k], &crate::Cancel::never()).unwrap();
        let (got, want) = (play.stock().unwrap(), want[0].as_ref().unwrap());
        assert_eq!(bits(got.heights()), bits(want.heights()), "step {k}");
    }
}

/// A call's result depends only on its parameters: the last of a run of calls gives the same
/// bytes alone in a fresh session, so the Commands tab can show such a run as one entry.
#[test]
fn a_call_gives_the_same_result_alone() {
    let job = "corpus/07-pocket-rect/job.json";
    let p = |from: Option<usize>, to: usize| {
        let mut p = json!({ "path": job, "max_cells": 100_000, "to": to });
        if let Some(f) = from {
            p["from"] = json!(f);
        }
        p
    };
    let mut ctx = crate::corpus_tests::ctx();
    invoke(
        &mut ctx,
        "sim.stock",
        json!({ "path": job, "include_path": false }),
    );
    let mut last = Value::Null;
    for (from, to) in [
        (Some(0), 30),
        (Some(30), 31),
        (Some(31), 90),
        (Some(90), 50),
    ] {
        last = invoke(&mut ctx, "sim.advance", p(from, to));
    }
    let mut fresh = crate::corpus_tests::ctx();
    invoke(
        &mut fresh,
        "sim.stock",
        json!({ "path": job, "include_path": false }),
    );
    assert_eq!(invoke(&mut fresh, "sim.advance", p(Some(90), 50)), last);
    let a = invoke(&mut ctx, "sim.advance", p(Some(50), 61));
    let b = invoke(&mut fresh, "sim.advance", p(Some(50), 61));
    assert_eq!(a, b);
    // Steps past the end are errors at their place.
    for (params, at) in [(p(None, 100_000), "/to"), (p(Some(100_000), 3), "/from")] {
        let e = Registry::new()
            .invoke(&mut ctx, "sim.advance", params)
            .unwrap_err();
        assert_eq!(e.code, "invalid_params");
        assert_eq!(
            e.location,
            Some(crate::Location::Param {
                pointer: at.to_owned()
            })
        );
    }
}

/// Review 4, S1 to S3: a thread mill's moves add region tiles as the oracle adds them
/// (`RegionLog::record_mill`): a line's rectangle and an arc's whole circle, each grown by the
/// mill's pad, every tile of the rectangle a reference; a move of more than 10⁶ tiles gives
/// the count up. The rectangle the region can be in grows by 1 mm more.
#[test]
fn region_tiles_are_counted_as_the_oracle_adds_them() {
    use crate::sim::{ARC_FLAG, Step, Timeline, TimelineArc, seg};
    use pathcraft_geom::{Pose, UnitVec3, Vec3};
    let at = |x: f64, y: f64| Pose {
        p: Vec3::new(x, y, 1.0),
        axis: UnitVec3::Z,
    };
    let t = Timeline {
        // A line (0, 0)–(10, 0), the one chord of an arc round (20, 0) of radius 10, then a
        // line across 2 000 mm in both axes.
        points: vec![
            at(0.0, 0.0),
            at(10.0, 0.0),
            at(20.0, 10.0),
            at(2020.0, 2010.0),
        ],
        classes: vec![seg::FEED, seg::FEED | ARC_FLAG, seg::FEED],
        steps: vec![
            Step {
                file: 0,
                line: 1,
                end: 1,
            },
            Step {
                file: 0,
                line: 2,
                end: 2,
            },
            Step {
                file: 0,
                line: 3,
                end: 3,
            },
        ],
        arcs: vec![TimelineArc {
            end: 2,
            chords: 40,
            circle: Some([20.0, 0.0, 10.0]),
        }],
        tol: 10.0,
        ..Timeline::default()
    };
    let g = step_geometry(&t, &[Some(3.0); 3], 4.0, 1.28, &Cancel::never()).unwrap();
    // The line: tiles −3..=10 by −3..=2. The circle [10, 30] × [−10, 10]: 5..=25 by −11..=10,
    // 36 of them shared with the line.
    assert_eq!(g.refs[..2], [84, 84 + 462]);
    assert_eq!(g.tiles[..2], [84, 84 + 462 - 36]);
    assert_eq!(g.mill_box[1], Some([-4.0, -14.0, 34.0, 14.0]));
    // The long line: about 2.4 million tiles, past what the oracle takes in one move.
    assert_eq!((g.tiles[2], g.refs[2]), (usize::MAX, usize::MAX));
}
