//! Job editing in the session: undo and redo, and the M2 property test (roadmap M2.2).

use crate::tests::MemHost;
use crate::*;
use serde_json::json;

const MACHINE: &str = include_str!("../../../machines/generic-grbl-300x300.json");
const JOB_PATH: &str = "jobs/plate.pcjob.json";

/// SplitMix64 (Steele, Lea and Flood, "Fast splittable pseudorandom number generators", 2014):
/// a seeded generator, so every run makes the same sequences (architecture §10, no getrandom).
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }

    fn chance(&mut self, percent: u64) -> bool {
        self.next() % 100 < percent
    }

    /// A value from `lo` to `hi` in steps of 1/8, so numbers are exact in binary and JSON.
    fn eighths(&mut self, lo: f64, hi: f64) -> f64 {
        let steps = ((hi - lo) * 8.0) as u64;
        lo + (self.next() % (steps + 1)) as f64 / 8.0
    }

    fn pick<'a>(&mut self, items: &'a [&'a str]) -> &'a str {
        items[self.below(items.len())]
    }
}

/// A plate drawing with one operation of every M1 kind: facing, profile, pocket and drill.
fn base_job() -> Value {
    json!({
        "schema": "pathcraft.job/1",
        "meta": { "name": "plate" },
        "machine": { "ref": { "id": "generic-grbl-300x300" } },
        "tools": [
            { "id": "flat6", "tool": {
                "number": 1, "name": "6 mm flat", "cutter": { "kind": "flat", "d": 6 },
                "flute_length": 20, "shank_d": 6, "stickout": 30, "gauge_length": 70,
                "flutes": 2, "center_cutting": true } },
            { "id": "flat3", "tool": {
                "number": 2, "name": "3 mm flat", "cutter": { "kind": "flat", "d": 3 },
                "flute_length": 12, "shank_d": 3, "stickout": 20, "gauge_length": 50,
                "flutes": 2, "center_cutting": true } }
        ],
        "parts": [{
            "id": "plate",
            "source": { "path": "part.dxf", "sha256": "0".repeat(64), "format": "dxf" },
            "transform": [[1, 0, 0, 10], [0, 1, 0, 10], [0, 0, 1, 15]]
        }],
        "setups": [{
            "id": "top",
            "stock": { "shape": { "box": { "min": [0, 0, 0], "max": [80, 60, 16] } }, "material": "aluminium" },
            "wcs": { "register": "G54", "origin": { "stock_corner": { "x": "min", "y": "min", "z": "top" } } },
            "operations": [
                { "id": "face", "tool": "flat6", "kind": { "facing": {} },
                  "feeds": { "rpm": 18000, "cut": 1200, "plunge": 300 } },
                { "id": "profile", "tool": "flat6", "kind": { "profile": { "side": "outside" } },
                  "feeds": { "rpm": 18000, "cut": 1000, "plunge": 300 },
                  "heights": { "bottom": -6, "step_down": 2 } },
                { "id": "pocket", "tool": "flat3", "kind": { "pocket": { "stepover": 0.4 } },
                  "feeds": { "rpm": 20000, "cut": 800, "plunge": 200 },
                  "heights": { "bottom": -4 } },
                { "id": "drill", "tool": "flat3", "kind": { "drill": { "cycle": { "peck": { "depth": 2 } } } },
                  "feeds": { "rpm": 20000, "cut": 800, "plunge": 200 },
                  "heights": { "bottom": -10 } }
            ]
        }]
    })
}

const KINDS: [&str; 4] = ["facing", "profile", "pocket", "drill"];

fn kind_params(rng: &mut Rng, kind: &str) -> Value {
    match kind {
        "facing" => json!({
            "stepover": rng.eighths(0.125, 1.0),
            "pattern": rng.pick(&["zigzag", "one_way"]),
            "angle": rng.eighths(0.0, 90.0),
        }),
        "profile" => {
            let mut p = json!({
                "side": rng.pick(&["outside", "inside", "on"]),
                "direction": rng.pick(&["climb", "conventional"]),
            });
            if rng.chance(30) {
                p["tabs"] = json!({ "count": 1 + rng.below(4), "width": rng.eighths(2.0, 6.0), "height": 1 });
            }
            p
        }
        "pocket" => json!({
            "stepover": rng.eighths(0.125, 0.75),
            "pattern": rng.pick(&["offset", "zigzag"]),
            "direction": rng.pick(&["climb", "conventional"]),
        }),
        _ => match rng.below(3) {
            0 => json!({ "cycle": "simple" }),
            1 => json!({ "cycle": { "dwell": { "seconds": rng.eighths(0.125, 2.0) } } }),
            _ => json!({ "cycle": { "peck": { "depth": rng.eighths(0.5, 4.0) } }, "clearance": 3 }),
        },
    }
}

fn random_op(rng: &mut Rng, kind: &str) -> Value {
    let mut op = json!({
        "tool": rng.pick(&["flat6", "flat3"]),
        "kind": { kind: kind_params(rng, kind) },
        "feeds": { "rpm": 10000 + 1000 * rng.below(10), "cut": rng.eighths(100.0, 1500.0), "plunge": 250 },
    });
    if kind != "facing" {
        op["heights"] = json!({ "bottom": -rng.eighths(1.0, 12.0) });
    }
    op
}

/// The operations of the open job: (id, kind).
fn ops(ctx: &Ctx) -> Vec<(String, &'static str)> {
    let job = ctx.session.job.as_ref().unwrap().job();
    job.setups
        .iter()
        .flat_map(|s| s.operations.iter())
        .map(|o| (o.id.clone(), o.kind.name()))
        .collect()
}

fn bytes(ctx: &Ctx) -> String {
    ctx.session.job.as_ref().unwrap().job().to_json()
}

fn depth(ctx: &Ctx) -> (usize, usize) {
    let d = ctx.session.job.as_ref().unwrap();
    (d.undo_len(), d.redo_len())
}

/// A random edit: a valid one most of the time, sometimes one that must be rejected. Returns the
/// command, its params, whether it must fail, and the op kind it touches (for the coverage count).
fn random_edit(rng: &mut Rng, ctx: &Ctx) -> (&'static str, Value, bool, Option<&'static str>) {
    let ops = ops(ctx);
    let some_op = |rng: &mut Rng| ops.get(rng.below(ops.len())).cloned();
    match rng.below(20) {
        0..=3 => {
            let kind = KINDS[rng.below(4)];
            let mut p = json!({ "op": random_op(rng, kind) });
            if rng.chance(50) {
                p["index"] = json!(rng.below(ops.len() + 1));
            }
            ("op.add", p, false, Some(kind))
        }
        4..=8 => match some_op(rng) {
            Some((id, kind)) => {
                let changes = match rng.below(6) {
                    0 => json!({ "feeds": { "cut": rng.eighths(100.0, 1500.0) } }),
                    // A merge patch keeps an enum's old variant beside a new one (a drill cycle),
                    // so new kind parameters replace the whole kind through job.edit.
                    1 => {
                        let i = ops.iter().position(|o| o.0 == id).unwrap_or(0);
                        let patch = json!([{ "op": "replace", "path": format!("/setups/0/operations/{i}/kind"), "value": { kind: kind_params(rng, kind) } }]);
                        return ("job.edit", json!({ "patch": patch }), false, Some(kind));
                    }
                    2 => {
                        json!({ "name": format!("pass {}", rng.below(100)), "enabled": rng.chance(80) })
                    }
                    // A drill takes no step down (D165).
                    3 if kind != "facing" => {
                        json!({ "heights": { "bottom": -rng.eighths(1.0, 12.0), "step_down": if kind == "drill" || rng.chance(50) { json!(null) } else { json!(rng.eighths(0.5, 3.0)) } } })
                    }
                    3 => json!({ "heights": { "step_down": rng.eighths(0.5, 3.0) } }),
                    4 => {
                        json!({ "tool": rng.pick(&["flat6", "flat3"]), "linking": { "retract": rng.pick(&["full", "minimum"]) } })
                    }
                    _ => {
                        // Turn it into another kind.
                        let others: Vec<&str> = KINDS.into_iter().filter(|k| *k != kind).collect();
                        let to = others[rng.below(others.len())];
                        let mut k = json!({ kind: null });
                        k[to] = kind_params(rng, to);
                        let mut c = json!({ "kind": k });
                        if to != "facing" {
                            c["heights"] = json!({ "bottom": -rng.eighths(1.0, 12.0) });
                        }
                        // A drill takes no step down (D165): the merge patch removes one.
                        if to == "drill" {
                            c["heights"]["step_down"] = json!(null);
                        }
                        return (
                            "op.update",
                            json!({ "id": id, "changes": c }),
                            false,
                            Some(to),
                        );
                    }
                };
                (
                    "op.update",
                    json!({ "id": id, "changes": changes }),
                    false,
                    Some(kind),
                )
            }
            None => (
                "job.edit",
                json!({ "patch": [{ "op": "replace", "path": "/meta/name", "value": "empty" }] }),
                false,
                None,
            ),
        },
        9 => match some_op(rng) {
            Some((id, kind)) => ("op.remove", json!({ "id": id }), false, Some(kind)),
            None => (
                "op.add",
                json!({ "op": random_op(rng, "drill") }),
                false,
                Some("drill"),
            ),
        },
        10..=11 => match some_op(rng) {
            Some((id, kind)) => (
                "op.move",
                json!({ "id": id, "index": rng.below(ops.len()) }),
                false,
                Some(kind),
            ),
            None => (
                "op.add",
                json!({ "op": random_op(rng, "pocket") }),
                false,
                Some("pocket"),
            ),
        },
        12..=14 => {
            let patch = match rng.below(5) {
                0 => {
                    json!([{ "op": "replace", "path": "/setups/0/stock/shape/box/max/2", "value": rng.eighths(16.0, 30.0) }])
                }
                1 => {
                    json!([{ "op": "replace", "path": "/parts/0/transform/0/3", "value": rng.eighths(0.0, 20.0) },
                            { "op": "replace", "path": "/parts/0/transform/1/3", "value": rng.eighths(0.0, 20.0) }])
                }
                2 => {
                    json!([{ "op": "add", "path": "/setups/0/clearance", "value": { "plane": { "safe_z": rng.eighths(20.0, 40.0) } } }])
                }
                3 => {
                    json!([{ "op": "replace", "path": "/meta/name", "value": format!("plate {}", rng.below(1000)) }])
                }
                _ => {
                    json!([{ "op": "replace", "path": "/setups/0/wcs/register", "value": rng.pick(&["G54", "G55", "G56"]) }])
                }
            };
            ("job.edit", json!({ "patch": patch }), false, None)
        }
        // Edits that must be rejected and leave everything as it was.
        _ => match rng.below(7) {
            0 => (
                "op.add",
                json!({ "op": { "tool": "missing", "kind": { "pocket": {} }, "feeds": { "rpm": 1, "cut": 1, "plunge": 1 }, "heights": { "bottom": -1 } } }),
                true,
                Some("pocket"),
            ),
            1 => match some_op(rng) {
                Some((id, _)) => (
                    "op.update",
                    json!({ "id": id, "changes": { "feeds": { "cut": -5 } } }),
                    true,
                    None,
                ),
                None => ("op.remove", json!({ "id": "nope" }), true, None),
            },
            2 => (
                "op.update",
                json!({ "id": "no-such-op", "changes": {} }),
                true,
                None,
            ),
            3 => (
                "job.edit",
                json!({ "patch": [{ "op": "replace", "path": "/machine/ref/id", "value": "no-such-machine" }] }),
                true,
                None,
            ),
            4 => (
                "job.edit",
                json!({ "patch": [{ "op": "replace", "path": "/meta/name", "value": "x" }, { "op": "remove", "path": "/setups/9" }] }),
                true,
                None,
            ),
            5 => (
                "op.move",
                json!({ "id": ops.first().map_or("x".to_owned(), |o| o.0.clone()), "index": ops.len() + 3 }),
                true,
                None,
            ),
            _ => match some_op(rng) {
                Some((id, _)) => (
                    "op.update",
                    json!({ "id": id, "changes": { "tool_axis": { "indexed": { "joints": { "A": 90 } } } } }),
                    true,
                    None,
                ),
                None => ("op.update", json!({ "id": "x", "changes": {} }), true, None),
            },
        },
    }
}

fn open_ctx() -> (Ctx, MemHost, String) {
    let host = MemHost::default();
    let machine = Machine::from_json(MACHINE).unwrap();
    let machines = BTreeMap::from([(machine.id.clone(), machine)]);
    // The file as PathCraft writes it, so saving it unchanged gives the same bytes.
    let text = pathcraft_job::Job::from_json(&base_job().to_string(), &machines)
        .unwrap()
        .to_json();
    host.0
        .borrow_mut()
        .insert(JOB_PATH.into(), text.clone().into_bytes());
    let mut ctx = Ctx::new(Box::new(host.clone()), machines);
    Registry::new()
        .invoke(&mut ctx, "job.open", json!({ "path": JOB_PATH }))
        .unwrap();
    (ctx, host, text)
}

/// The M2 exit criterion "Undo/redo round-trips for all M1 ops": 100 seeded random sequences of
/// 60 commands each (edits of every M1 operation kind, setup and part edits, edits that must be
/// rejected, and undo and redo in between). Every state on the way is checked byte for byte
/// against a model of the history; undoing everything returns the original job byte for byte
/// (and saving it writes the original file), redoing everything returns the edited job.
#[test]
fn random_edit_sequences_undo_and_redo_byte_for_byte() {
    const SEQUENCES: u64 = 100;
    const STEPS: usize = 60;
    let r = Registry::new();
    let mut touched = BTreeMap::<&str, usize>::new();
    let (mut accepted, mut rejected, mut walked) = (0usize, 0usize, 0usize);
    for seed in 0..SEQUENCES {
        let mut rng = Rng(seed);
        let (mut ctx, host, original) = open_ctx();
        assert_eq!(bytes(&ctx), original);
        // The states along the undo history; `at` is the current one.
        let mut model = vec![original.clone()];
        let mut at = 0usize;
        for step in 0..STEPS {
            let ctx_msg = format!("seed {seed}, step {step}");
            if rng.chance(12) {
                let back = rng.chance(60);
                let id = if back { "job.undo" } else { "job.redo" };
                let res = r.invoke(&mut ctx, id, json!({}));
                let possible = if back { at > 0 } else { at + 1 < model.len() };
                assert_eq!(res.is_ok(), possible, "{ctx_msg}: {id}: {res:?}");
                if possible {
                    at = if back { at - 1 } else { at + 1 };
                    walked += 1;
                }
                assert_eq!(bytes(&ctx), model[at], "{ctx_msg}: {id}");
                continue;
            }
            let (id, params, must_fail, kind) = random_edit(&mut rng, &ctx);
            let before = (bytes(&ctx), depth(&ctx));
            match r.invoke(&mut ctx, id, params.clone()) {
                Ok(v) => {
                    assert!(!must_fail, "{ctx_msg}: {id} {params} was accepted");
                    accepted += 1;
                    if let Some(k) = kind {
                        *touched.entry(k).or_default() += 1;
                    }
                    let changed = !v["value"]["changed"].as_array().unwrap().is_empty();
                    assert_eq!(changed, bytes(&ctx) != before.0, "{ctx_msg}: {id} {params}");
                    if changed {
                        model.truncate(at + 1);
                        model.push(bytes(&ctx));
                        at += 1;
                    } else {
                        assert_eq!(depth(&ctx), before.1, "{ctx_msg}: a no-op edit is no step");
                    }
                }
                Err(e) => {
                    assert!(must_fail, "{ctx_msg}: {id} {params} was rejected: {e:?}");
                    assert!(e.location.is_some(), "{ctx_msg}: {id}: no location: {e:?}");
                    rejected += 1;
                    assert_eq!(
                        (bytes(&ctx), depth(&ctx)),
                        before,
                        "{ctx_msg}: {id} changed the session"
                    );
                }
            }
            assert_eq!(depth(&ctx).0, at, "{ctx_msg}");
        }
        let edited = bytes(&ctx);
        let (undo, redo) = depth(&ctx);
        assert_eq!(undo + redo + 1, model.len(), "seed {seed}");
        // Undo everything, checking each state on the way.
        for i in (0..undo).rev() {
            r.invoke(&mut ctx, "job.undo", json!({})).unwrap();
            assert_eq!(bytes(&ctx), model[i], "seed {seed}: undo to {i}");
        }
        assert_eq!(
            r.invoke(&mut ctx, "job.undo", json!({})).unwrap_err().code,
            code::NOTHING_TO_UNDO
        );
        assert_eq!(bytes(&ctx), original, "seed {seed}: undo all");
        let got = r.invoke(&mut ctx, "job.get", json!({})).unwrap();
        assert_eq!(got["value"]["modified"], json!(false), "seed {seed}");
        r.invoke(&mut ctx, "job.save", json!({})).unwrap();
        assert_eq!(
            host.0.borrow()[JOB_PATH],
            original.as_bytes(),
            "seed {seed}: saved"
        );
        // Redo everything that was done, then the rest of the redo list.
        for (i, state) in model.iter().enumerate().take(undo + 1).skip(1) {
            r.invoke(&mut ctx, "job.redo", json!({})).unwrap();
            assert_eq!(bytes(&ctx), *state, "seed {seed}: redo to {i}");
        }
        assert_eq!(bytes(&ctx), edited, "seed {seed}: redo all");
        for _ in 0..redo {
            r.invoke(&mut ctx, "job.redo", json!({})).unwrap();
        }
        assert_eq!(bytes(&ctx), *model.last().unwrap(), "seed {seed}");
        assert_eq!(
            r.invoke(&mut ctx, "job.redo", json!({})).unwrap_err().code,
            code::NOTHING_TO_REDO
        );
    }
    println!("accepted {accepted}, rejected {rejected}, undo/redo {walked}, by kind {touched:?}");
    // Every M1 operation kind was edited many times; edits were accepted and rejected.
    for k in KINDS {
        assert!(
            touched.get(k).copied().unwrap_or(0) >= 200,
            "{k}: {touched:?}"
        );
    }
    assert!(
        accepted >= 3000 && rejected >= 1000 && walked >= 300,
        "{accepted} {rejected} {walked}"
    );
}

#[test]
fn rejected_edits_point_at_the_problem() {
    let r = Registry::new();
    let (mut ctx, _, _) = open_ctx();
    let e = r
        .invoke(
            &mut ctx,
            "op.update",
            json!({ "id": "pocket", "changes": { "kind": { "pocket": { "stepover": 2 } } } }),
        )
        .unwrap_err();
    assert_eq!(e.code, code::INVALID_JOB);
    assert_eq!(
        e.location,
        Some(Location::Job {
            pointer: "/setups/0/operations/2/kind/pocket/stepover".into(),
            at: None,
        })
    );
    let e = r
        .invoke(
            &mut ctx,
            "job.edit",
            json!({ "patch": [{ "op": "add", "path": "/setups/0/nonsense", "value": 1 }] }),
        )
        .unwrap_err();
    assert_eq!(e.code, code::INVALID_JOB);
    assert_eq!(
        e.location,
        Some(Location::Param {
            pointer: "/patch".into()
        })
    );
    let e = r
        .invoke(
            &mut ctx,
            "job.edit",
            json!({ "patch": [{ "op": "test", "path": "/meta/name", "value": "plate" },
                              { "op": "move", "from": "/tools/7", "path": "/tools/0" }] }),
        )
        .unwrap_err();
    assert_eq!(
        e.location,
        Some(Location::Param {
            pointer: "/patch/1/from".into()
        })
    );
    assert_eq!(depth(&ctx), (0, 0));
}

#[test]
fn op_add_names_operations_by_their_kind_and_op_move_reorders() {
    // The job has a `drill`: new drills are `drill-2`, `drill-3` (M2l.7).
    let r = Registry::new();
    let (mut ctx, _, _) = open_ctx();
    let mut rng = Rng(7);
    let v = r
        .invoke(
            &mut ctx,
            "op.add",
            json!({ "op": random_op(&mut rng, "drill"), "index": 0 }),
        )
        .unwrap();
    assert_eq!(v["value"]["op_id"], json!("drill-2"));
    let v = r
        .invoke(
            &mut ctx,
            "op.add",
            json!({ "op": random_op(&mut rng, "drill") }),
        )
        .unwrap();
    assert_eq!(v["value"]["op_id"], json!("drill-3"));
    r.invoke(&mut ctx, "op.move", json!({ "id": "drill-3", "index": 1 }))
        .unwrap();
    let order: Vec<String> = ops(&ctx).into_iter().map(|o| o.0).collect();
    assert_eq!(
        order,
        ["drill-2", "drill-3", "face", "profile", "pocket", "drill"]
    );
    let v = r.invoke(&mut ctx, "job.get", json!({})).unwrap();
    assert_eq!(v["value"]["undo"][0]["summary"], json!("move drill-3"));
    assert_eq!(v["value"]["undo"].as_array().unwrap().len(), 3);
}

#[test]
fn unsaved_edits_are_kept_until_discarded() {
    let r = Registry::new();
    let (mut ctx, host, _) = open_ctx();
    r.invoke(&mut ctx, "op.remove", json!({ "id": "drill" }))
        .unwrap();
    let e = r
        .invoke(
            &mut ctx,
            "job.new",
            json!({ "machine": "generic-grbl-300x300" }),
        )
        .unwrap_err();
    assert_eq!(e.code, code::UNSAVED_CHANGES);
    // Saving clears `modified`; undo makes it modified again, redo back to saved.
    r.invoke(&mut ctx, "job.save", json!({})).unwrap();
    assert!(
        !host.0.borrow()[JOB_PATH]
            .windows(7)
            .any(|w| w == b"\"drill\"")
    );
    r.invoke(&mut ctx, "job.undo", json!({})).unwrap();
    assert!(ctx.session.job.as_ref().unwrap().modified());
    r.invoke(&mut ctx, "job.redo", json!({})).unwrap();
    assert!(!ctx.session.job.as_ref().unwrap().modified());
    let v = r
        .invoke(
            &mut ctx,
            "job.new",
            json!({ "machine": "generic-grbl-300x300" }),
        )
        .unwrap();
    assert!(v["diagnostics"].as_array().unwrap().is_empty());
    assert_eq!(v["value"]["job"]["setups"], json!([]));
    r.invoke(
        &mut ctx,
        "job.edit",
        json!({ "patch": [{ "op": "replace", "path": "/meta/name", "value": "n" }] }),
    )
    .unwrap();
    let v = r
        .invoke(
            &mut ctx,
            "job.open",
            json!({ "path": JOB_PATH, "discard": true }),
        )
        .unwrap();
    assert_eq!(v["diagnostics"][0]["code"], json!(code::UNSAVED_CHANGES));
}

#[test]
fn a_no_op_edit_records_no_step() {
    let r = Registry::new();
    let (mut ctx, _, _) = open_ctx();
    let v = r
        .invoke(
            &mut ctx,
            "op.update",
            json!({ "id": "face", "changes": { "kind": { "facing": { "stepover": 0.6 } } } }),
        )
        .unwrap();
    assert_eq!(v["value"]["changed"], json!([]));
    assert_eq!(v["diagnostics"][0]["code"], json!(code::NO_CHANGE));
    assert_eq!(depth(&ctx), (0, 0));
}

#[test]
fn the_history_is_capped() {
    let r = Registry::new();
    let (mut ctx, _, _) = open_ctx();
    let mut last = Value::Null;
    for i in 0..=edit::MAX_HISTORY {
        last = r
            .invoke(&mut ctx, "job.edit", json!({ "patch": [{ "op": "replace", "path": "/meta/name", "value": format!("n{i}") }] }))
            .unwrap();
    }
    assert_eq!(last["diagnostics"][0]["code"], json!(code::UNDO_TRIMMED));
    assert_eq!(depth(&ctx), (edit::MAX_HISTORY, 0));
}

#[test]
fn pipeline_commands_read_the_session_job() {
    let r = Registry::new();
    let (mut ctx, _, _) = open_ctx();
    // The part file is not in the host; the error proves the session job was read, relative to
    // its file.
    let e = r
        .invoke(&mut ctx, "toolpath.generate", json!({ "session": true }))
        .unwrap_err();
    assert_eq!(e.code, code::IO);
    assert!(e.message.contains("jobs/part.dxf"), "{e:?}");
    let v = r
        .invoke(&mut ctx, "job.validate", json!({ "session": true }))
        .unwrap();
    assert_eq!(v["value"]["operations"], json!(4));
    let e = r
        .invoke(
            &mut ctx,
            "job.validate",
            json!({ "session": true, "path": JOB_PATH }),
        )
        .unwrap_err();
    assert_eq!(e.code, code::INVALID_PARAMS);
    ctx.session.job = None;
    let e = r
        .invoke(&mut ctx, "job.run", json!({ "session": true }))
        .unwrap_err();
    assert_eq!(e.code, code::NO_OPEN_JOB);
}

/// `job.rename` (M2c.1): the tool and every operation cutting with it in one undo step, which
/// undo takes back byte for byte; `job.references` lists the operations first; a taken name
/// changes nothing.
#[test]
fn a_rename_is_one_step_with_its_references() {
    let r = Registry::new();
    let (mut ctx, _, text) = open_ctx();
    let refs = r
        .invoke(
            &mut ctx,
            "job.references",
            json!({ "kind": "tool", "id": "flat3" }),
        )
        .unwrap();
    assert_eq!(
        refs["value"],
        json!({ "id": "/tools/1/id", "references": [
            "/setups/0/operations/2/tool", "/setups/0/operations/3/tool"
        ] })
    );
    let v = r
        .invoke(
            &mut ctx,
            "job.rename",
            json!({ "kind": "tool", "from": "flat3", "to": "small" }),
        )
        .unwrap();
    assert_eq!(depth(&ctx), (1, 0));
    assert_eq!(
        v["value"]["changed"],
        json!([
            "/setups/0/operations/2/tool",
            "/setups/0/operations/3/tool",
            "/tools/1/id"
        ])
    );
    let job = ctx.session.job.as_ref().unwrap().job();
    assert_eq!(job.tool("small").map(|t| t.tool.number), Some(2));
    assert!(
        job.setups[0].operations[2..]
            .iter()
            .all(|o| o.tool == "small")
    );
    let undo = r.invoke(&mut ctx, "job.undo", json!({})).unwrap();
    assert_eq!(
        undo["diagnostics"][0]["message"],
        json!("undid job.rename: rename tool flat3 to small")
    );
    assert_eq!(bytes(&ctx), text);
    let e = r
        .invoke(
            &mut ctx,
            "job.rename",
            json!({ "kind": "tool", "from": "flat3", "to": "flat6" }),
        )
        .unwrap_err();
    assert_eq!(e.code, code::DUPLICATE_ID);
    assert_eq!(bytes(&ctx), text);
}

/// `job.open` with a job and a path (M2i.10, the app's recovery of an autosaved job): the
/// inline job opens unsaved for that file, which is not read, and `job.save` writes it.
#[test]
fn an_inline_job_opens_unsaved_for_its_file() {
    let r = Registry::new();
    let (mut ctx, host, text) = open_ctx();
    let mut job = base_job();
    job["meta"]["name"] = json!("recovered");
    let v = r
        .invoke(
            &mut ctx,
            "job.open",
            json!({ "job": job, "path": JOB_PATH, "discard": true }),
        )
        .unwrap();
    assert_eq!(v["value"]["path"], json!(JOB_PATH));
    assert_eq!(v["value"]["modified"], json!(true));
    assert_eq!(v["value"]["job"]["meta"]["name"], json!("recovered"));
    // The file was not read, nor written.
    assert_eq!(host.0.borrow()[JOB_PATH], text.as_bytes());
    r.invoke(&mut ctx, "job.save", json!({})).unwrap();
    assert!(!ctx.session.job.as_ref().unwrap().modified());
    let saved = String::from_utf8(host.0.borrow()[JOB_PATH].clone()).unwrap();
    assert!(saved.contains("\"recovered\""), "{saved}");
    // A path that is not there is fine: the job is the inline one.
    let v = r
        .invoke(
            &mut ctx,
            "job.open",
            json!({ "job": base_job(), "path": "jobs/new.pcjob.json" }),
        )
        .unwrap();
    assert_eq!(v["value"]["modified"], json!(true));
}

/// A recovered job whose part file changed since it was autosaved (M2i.10): the part is found
/// beside the job's file and its hash is checked as for the job opened from that file, with
/// the same error.
#[test]
fn a_recovered_job_checks_its_changed_part_as_its_file_would() {
    let r = Registry::new();
    let dxf = include_bytes!("../../../corpus/07-pocket-rect/part.dxf");
    let generate = |inline: bool| {
        let (mut ctx, host, _) = open_ctx();
        // The part beside the job's file, not the one whose hash the job recorded.
        host.0
            .borrow_mut()
            .insert("jobs/part.dxf".into(), dxf.to_vec());
        let params = if inline {
            json!({ "job": base_job(), "path": JOB_PATH, "discard": true })
        } else {
            json!({ "path": JOB_PATH, "discard": true })
        };
        r.invoke(&mut ctx, "job.open", params).unwrap();
        r.invoke(&mut ctx, "toolpath.generate", json!({ "session": true }))
            .unwrap_err()
    };
    let recovered = generate(true);
    let from_file = generate(false);
    assert_eq!(recovered.code, code::PART_CHANGED, "{recovered}");
    assert_eq!(recovered.code, from_file.code);
    assert_eq!(recovered.message, from_file.message);
    assert!(recovered.message.contains("jobs/part.dxf"), "{recovered}");
}

/// `job.close` leaves no job open and the file as it was: an unchanged job closes, one with
/// unsaved edits is refused until `discard`, which says the edits were dropped; closing again
/// changes nothing; afterwards `job.get` is `no_open_job` and `job.open` opens again without
/// `discard`.
#[test]
fn close_leaves_no_job_open_and_guards_unsaved_edits() {
    let r = Registry::new();
    let (mut ctx, host, text) = open_ctx();
    let v = r.invoke(&mut ctx, "job.close", json!({})).unwrap();
    assert_eq!(v["value"], json!({ "closed": true, "path": JOB_PATH }));
    assert_eq!(v["diagnostics"], json!([]));
    let e = r.invoke(&mut ctx, "job.get", json!({})).unwrap_err();
    assert_eq!(e.code, code::NO_OPEN_JOB);
    let again = r.invoke(&mut ctx, "job.close", json!({})).unwrap();
    assert_eq!(again["value"], json!({ "closed": false }));

    r.invoke(&mut ctx, "job.open", json!({ "path": JOB_PATH }))
        .unwrap();
    r.invoke(
        &mut ctx,
        "job.edit",
        json!({ "patch": [{ "op": "replace", "path": "/meta/name", "value": "changed" }] }),
    )
    .unwrap();
    let e = r.invoke(&mut ctx, "job.close", json!({})).unwrap_err();
    assert_eq!(e.code, code::UNSAVED_CHANGES);
    assert!(
        r.invoke(&mut ctx, "job.get", json!({})).is_ok(),
        "still open"
    );
    let v = r
        .invoke(&mut ctx, "job.close", json!({ "discard": true }))
        .unwrap();
    assert_eq!(v["value"]["closed"], json!(true));
    assert_eq!(v["diagnostics"][0]["code"], json!(code::UNSAVED_CHANGES));
    assert_eq!(v["diagnostics"][0]["severity"], json!("warning"));
    // The file is untouched; nothing is open to guard the next open.
    assert_eq!(
        host.0.borrow().get(JOB_PATH).cloned(),
        Some(text.into_bytes())
    );
    r.invoke(&mut ctx, "job.open", json!({ "path": JOB_PATH }))
        .unwrap();
}

/// The id of an operation added without one (M2l.7): its kind's name, numbered from 2 where
/// the job uses it, and `op` for a kind whose name is no id.
#[test]
fn a_new_operation_is_named_by_its_kind() {
    use crate::commands::edit::free_op_id;
    let used = ["pocket", "pocket-2", "drill"];
    let has = |id: &str| used.contains(&id);
    assert_eq!(free_op_id(has, &json!({ "facing": {} })), "facing");
    assert_eq!(free_op_id(has, &json!({ "drill": {} })), "drill-2");
    assert_eq!(free_op_id(has, &json!({ "pocket": {} })), "pocket-3");
    assert_eq!(free_op_id(has, &json!({ "no such/kind": {} })), "op");
    assert_eq!(free_op_id(has, &serde_json::Value::Null), "op");
}

/// M2m.15: `job.save` names each part file relative to the job's new file, so a job saved
/// into a sibling directory reads the same part (same hash) when opened again; an absolute part
/// path becomes relative too, and where none leads there (another drive) it stays absolute
/// with a `part_paths_relative` warning. The open job takes the paths written.
#[test]
fn save_names_the_parts_relative_to_the_new_file() {
    let r = Registry::new();
    let dxf = include_bytes!("../../../corpus/07-pocket-rect/part.dxf");
    let (mut ctx, host, _) = open_ctx();
    host.0
        .borrow_mut()
        .insert("jobs/part.dxf".into(), dxf.to_vec());
    // The facing alone: it reads the part, and cuts whatever the drawing is.
    let base = || {
        let mut job = base_job();
        job["setups"][0]["operations"]
            .as_array_mut()
            .unwrap()
            .truncate(1);
        job
    };
    let mut job = base();
    job["parts"][0]["source"]["sha256"] = json!(sha256::hex(dxf));
    r.invoke(
        &mut ctx,
        "job.open",
        json!({ "job": job, "path": JOB_PATH, "discard": true }),
    )
    .unwrap();
    r.invoke(&mut ctx, "toolpath.generate", json!({ "session": true }))
        .unwrap();
    let to = "other/plate.pcjob.json";
    let v = r
        .invoke(&mut ctx, "job.save", json!({ "path": to }))
        .unwrap();
    assert!(!v["diagnostics"].to_string().contains("part_paths_relative"));
    let saved: Value = serde_json::from_slice(&host.0.borrow()[to]).unwrap();
    assert_eq!(saved["parts"][0]["source"]["path"], "../jobs/part.dxf");
    assert_eq!(saved["parts"][0]["source"]["sha256"], sha256::hex(dxf));
    let open = &ctx.session.job.as_ref().unwrap().job().parts[0].source.path;
    assert_eq!(open, "../jobs/part.dxf");
    // Opened again from there, the part loads with the same hash. (The test host is a map: it
    // does not resolve `..` as a file system does, so the file is put where it looks.)
    host.0
        .borrow_mut()
        .insert("other/../jobs/part.dxf".into(), dxf.to_vec());
    r.invoke(&mut ctx, "job.open", json!({ "path": to, "discard": true }))
        .unwrap();
    r.invoke(&mut ctx, "toolpath.generate", json!({ "session": true }))
        .unwrap();

    // An absolute part path in the job's folder: relative to the job's file once saved; one
    // outside it stays absolute (a `..` path would resolve elsewhere under a linked folder).
    for (part, want) in [
        ("/w/jobs/parts/part.dxf", "parts/part.dxf"),
        ("/w/parts/part.dxf", "/w/parts/part.dxf"),
    ] {
        let mut job = base();
        job["parts"][0]["source"]["path"] = json!(part);
        job["parts"][0]["source"]["sha256"] = json!(sha256::hex(dxf));
        host.0.borrow_mut().insert(part.into(), dxf.to_vec());
        r.invoke(&mut ctx, "job.open", json!({ "job": job, "discard": true }))
            .unwrap();
        let v = r
            .invoke(&mut ctx, "job.save", json!({ "path": "/w/jobs/a.json" }))
            .unwrap();
        assert!(!v["diagnostics"].to_string().contains("part_paths_relative"));
        let saved: Value = serde_json::from_slice(&host.0.borrow()["/w/jobs/a.json"]).unwrap();
        assert_eq!(saved["parts"][0]["source"]["path"], want);
        r.invoke(
            &mut ctx,
            "job.open",
            json!({ "path": "/w/jobs/a.json", "discard": true }),
        )
        .unwrap();
        r.invoke(&mut ctx, "toolpath.generate", json!({ "session": true }))
            .unwrap();
    }

    // A job opened from a relative path saved to an absolute one: no path between them is
    // known, so the part path stays and the warning says it is now read beside the new file.
    r.invoke(
        &mut ctx,
        "job.open",
        json!({ "path": JOB_PATH, "discard": true }),
    )
    .unwrap();
    let v = r
        .invoke(
            &mut ctx,
            "job.save",
            json!({ "path": "/abs/out/plate.json" }),
        )
        .unwrap();
    let saved: Value = serde_json::from_slice(&host.0.borrow()["/abs/out/plate.json"]).unwrap();
    assert_eq!(saved["parts"][0]["source"]["path"], "part.dxf");
    let d = v["diagnostics"].to_string();
    assert!(
        d.contains("part_paths_relative") && d.contains("now read from the folder of /abs/out"),
        "{d}"
    );

    // Another drive: written as it is, said.
    let mut job = base();
    job["parts"][0]["source"]["path"] = json!("C:/parts/part.dxf");
    r.invoke(&mut ctx, "job.open", json!({ "job": job, "discard": true }))
        .unwrap();
    let v = r
        .invoke(&mut ctx, "job.save", json!({ "path": "D:/jobs/a.json" }))
        .unwrap();
    let saved: Value = serde_json::from_slice(&host.0.borrow()["D:/jobs/a.json"]).unwrap();
    assert_eq!(saved["parts"][0]["source"]["path"], "C:/parts/part.dxf");
    let d = v["diagnostics"].to_string();
    assert!(
        d.contains("part_paths_relative") && d.contains("C:/parts/part.dxf"),
        "{d}"
    );
}

/// The relative path from a job file to a part file (M2m.15).
#[test]
fn relative_paths_lead_from_the_job_to_its_parts() {
    use crate::load::relative_path as rel;
    let some = |s: &str| Some(s.to_owned());
    assert_eq!(rel("/w/a/job.json", "/w/a/part.stl"), some("part.stl"));
    assert_eq!(rel("/w/b/job.json", "/w/a/part.stl"), some("../a/part.stl"));
    assert_eq!(rel("/w/job.json", "/w/a/b/part.stl"), some("a/b/part.stl"));
    assert_eq!(
        rel("/w/b/c/job.json", "/w/a/../a/./part.stl"),
        some("../../a/part.stl")
    );
    assert_eq!(
        rel(r"C:\w\b\job.json", r"c:\w\a\part.stl"),
        some("../a/part.stl")
    );
    assert_eq!(
        rel(r"\\?\C:\w\job.json", r"C:\w\part.stl"),
        some("part.stl")
    );
    assert_eq!(
        rel(r"\\srv\share\job.json", r"\\SRV\share\p\part.stl"),
        some("p/part.stl")
    );
    assert_eq!(rel("jobs/job.json", "jobs/part.dxf"), some("part.dxf"));
    assert_eq!(
        rel("jobs/job.json", "other/part.dxf"),
        some("../other/part.dxf")
    );
    // No relative path: another drive or share, absolute against relative, climbing above
    // the root, a base that climbs.
    assert_eq!(rel("D:/jobs/a.json", "C:/parts/part.dxf"), None);
    assert_eq!(rel(r"\\a\s\job.json", r"\\b\s\part.stl"), None);
    assert_eq!(rel("/w/job.json", "part.stl"), None);
    assert_eq!(rel("/w/job.json", "/../part.stl"), None);
    assert_eq!(rel("../job.json", "part.stl"), None);
    // A built-in example's part has no path from a file on disk: it keeps its own.
    assert_eq!(rel("/w/job.json", "builtin:examples/07/part.dxf"), None);
    assert_eq!(rel("sub/job.json", "builtin:examples/07/part.dxf"), None);
    assert_eq!(
        rel(
            "builtin:examples/07/job.json",
            "builtin:examples/07/part.dxf"
        ),
        some("part.dxf")
    );
}

/// M2m.15: the undo and redo steps follow a save into another folder: an edit of the part's
/// path, saved elsewhere and undone, names the part relative to the new file, and it loads.
#[test]
fn an_undo_after_save_as_still_finds_the_part() {
    let r = Registry::new();
    let dxf = include_bytes!("../../../corpus/07-pocket-rect/part.dxf");
    let (mut ctx, host, _) = open_ctx();
    for f in ["jobs/part.dxf", "jobs/copy.dxf", "other/../jobs/part.dxf"] {
        host.0.borrow_mut().insert(f.into(), dxf.to_vec());
    }
    let mut job = base_job();
    job["setups"][0]["operations"]
        .as_array_mut()
        .unwrap()
        .truncate(1);
    job["parts"][0]["source"]["sha256"] = json!(sha256::hex(dxf));
    r.invoke(
        &mut ctx,
        "job.open",
        json!({ "job": job, "path": JOB_PATH, "discard": true }),
    )
    .unwrap();
    r.invoke(
        &mut ctx,
        "job.edit",
        json!({ "patch": [{ "op": "replace", "path": "/parts/0/source/path", "value": "copy.dxf" }] }),
    )
    .unwrap();
    r.invoke(
        &mut ctx,
        "job.save",
        json!({ "path": "other/plate.pcjob.json" }),
    )
    .unwrap();
    let path = |ctx: &Ctx| {
        ctx.session.job.as_ref().unwrap().job().parts[0]
            .source
            .path
            .clone()
    };
    assert_eq!(path(&ctx), "../jobs/copy.dxf");
    r.invoke(&mut ctx, "job.undo", json!({})).unwrap();
    assert_eq!(path(&ctx), "../jobs/part.dxf");
    r.invoke(&mut ctx, "toolpath.generate", json!({ "session": true }))
        .unwrap();
    r.invoke(&mut ctx, "job.redo", json!({})).unwrap();
    assert_eq!(path(&ctx), "../jobs/copy.dxf");
}

/// M2m.15: a built-in example saved elsewhere names its part by its `builtin:` path, which is
/// absolute (never read beside the new file), and the saved job opens again and generates.
#[test]
fn a_saved_example_reads_its_built_in_part() {
    let r = Registry::new();
    let dxf = include_bytes!("../../../corpus/07-pocket-rect/part.dxf");
    let (mut ctx, host, _) = open_ctx();
    let mut job = base_job();
    job["setups"][0]["operations"]
        .as_array_mut()
        .unwrap()
        .truncate(1);
    job["parts"][0]["source"]["sha256"] = json!(sha256::hex(dxf));
    let example = "builtin:examples/x/job.json";
    host.0
        .borrow_mut()
        .insert(example.into(), serde_json::to_vec(&job).unwrap());
    host.0
        .borrow_mut()
        .insert("builtin:examples/x/part.dxf".into(), dxf.to_vec());
    r.invoke(
        &mut ctx,
        "job.open",
        json!({ "path": example, "discard": true }),
    )
    .unwrap();
    let v = r
        .invoke(&mut ctx, "job.save", json!({ "path": "/w/x.json" }))
        .unwrap();
    assert!(v["diagnostics"].to_string().contains("part_paths_relative"));
    let saved: Value = serde_json::from_slice(&host.0.borrow()["/w/x.json"]).unwrap();
    assert_eq!(
        saved["parts"][0]["source"]["path"],
        "builtin:examples/x/part.dxf"
    );
    r.invoke(
        &mut ctx,
        "job.open",
        json!({ "path": "/w/x.json", "discard": true }),
    )
    .unwrap();
    r.invoke(&mut ctx, "toolpath.generate", json!({ "session": true }))
        .unwrap();
    assert!(crate::load::is_absolute("builtin:examples/x/part.dxf"));
    assert!(!crate::load::is_absolute("part.dxf"));
    // Only the schemes PathCraft serves: any other `name:` is a relative path, read beside the
    // job file.
    assert!(!crate::load::is_absolute("ab:c/part.stl"));
    assert_eq!(
        crate::load::sibling(Some("/w/jobs/a.json"), "ab:c/part.stl"),
        "/w/jobs/ab:c/part.stl"
    );
    assert_eq!(
        crate::load::relative_path("/w/jobs/a.json", "/w/jobs/ab:c/part.stl").as_deref(),
        Some("ab:c/part.stl")
    );
}

/// M2n.5: `job.rename` of a carving takes the pocket linked to it along. Corpus 32's `carve`
/// with a pocket that clears its floor (`pocket.clears`): `job.references` lists the link, the
/// rename to `carve2` changes it with the id in one step, the job stays valid, and undo gives
/// the file back byte for byte.
#[test]
fn renaming_a_carving_renames_the_pocket_linked_to_it() {
    let text = std::fs::read_to_string("../../corpus/32-vcarve-flat-drawing/job.json").unwrap();
    let mut job: Value = serde_json::from_str(&text).unwrap();
    let ops = job["setups"][0]["operations"].as_array_mut().unwrap();
    ops.remove(1);
    ops[0]["kind"]["pocket"] = json!({ "clears": "carve" });
    ops[0].as_object_mut().unwrap().remove("geometry");
    ops[0]["heights"] = json!({ "step_down": 1 });
    let r = Registry::new();
    let host = MemHost::default();
    let machine = Machine::from_json(MACHINE).unwrap();
    job["machine"] = json!({ "ref": { "id": machine.id } });
    let machines = BTreeMap::from([(machine.id.clone(), machine)]);
    let text = pathcraft_job::Job::from_json(&job.to_string(), &machines)
        .unwrap()
        .to_json();
    host.0
        .borrow_mut()
        .insert(JOB_PATH.into(), text.clone().into_bytes());
    let mut ctx = Ctx::new(Box::new(host.clone()), machines);
    r.invoke(&mut ctx, "job.open", json!({ "path": JOB_PATH }))
        .unwrap();
    let link = "/setups/0/operations/0/kind/pocket/clears";
    let refs = r
        .invoke(
            &mut ctx,
            "job.references",
            json!({ "kind": "operation", "id": "carve" }),
        )
        .unwrap();
    assert_eq!(
        refs["value"],
        json!({ "id": "/setups/0/operations/1/id", "references": [link] })
    );
    let v = r
        .invoke(
            &mut ctx,
            "job.rename",
            json!({ "kind": "operation", "from": "carve", "to": "carve2" }),
        )
        .unwrap();
    assert_eq!(depth(&ctx), (1, 0));
    let changed = v["value"]["changed"].as_array().unwrap();
    assert!(changed.contains(&json!(link)), "{changed:?}");
    let now = ctx.session.job.as_ref().unwrap().job().clone();
    assert_eq!(now.setups[0].operations[1].id, "carve2");
    assert!(matches!(
        &now.setups[0].operations[0].kind,
        pathcraft_job::OpKind::Pocket(p) if p.clears.as_deref() == Some("carve2")
    ));
    r.invoke(&mut ctx, "job.validate", json!({ "session": true }))
        .unwrap();
    r.invoke(&mut ctx, "job.undo", json!({})).unwrap();
    assert_eq!(bytes(&ctx), text);
}

/// M2l.18 (D165 with D155): a pocket added with the default helix entry turns into a drill with
/// `op.update`: the entry, which a drill does not read, goes with the pocket, and an info names
/// it; undo brings the pocket back with its helix. A change that sets such a field itself is
/// still refused (the seed-3 random edit of the merge queue).
#[test]
fn a_kind_change_drops_the_fields_the_new_kind_ignores() {
    let (mut ctx, _, _) = open_ctx();
    let r = Registry::new();
    let pocket = json!({
        "id": "p", "tool": "flat6", "kind": { "pocket": {} },
        "heights": { "bottom": -2.0, "step_down": 1.0 },
        "feeds": { "rpm": 18000, "cut": 1200, "plunge": 300 }
    });
    r.invoke(&mut ctx, "op.add", json!({ "op": pocket }))
        .unwrap();
    let get = |ctx: &mut Ctx| {
        let v = r.invoke(ctx, "job.get", json!({})).unwrap();
        let ops = v["value"]["job"]["setups"][0]["operations"].clone();
        ops.as_array()
            .and_then(|o| o.iter().find(|x| x["id"] == "p").cloned())
            .unwrap()
    };
    let helix = get(&mut ctx)["linking"]["entry"].clone();
    assert!(helix.get("helix").is_some(), "{helix}");

    let v = r
        .invoke(
            &mut ctx,
            "op.update",
            json!({ "id": "p", "changes": {
                "kind": { "pocket": null, "drill": { "clearance": 3, "cycle": { "peck": { "depth": 0.875 } } } },
                "heights": { "step_down": null }
            } }),
        )
        .unwrap_or_else(|e| panic!("{e:?}"));
    let op = get(&mut ctx);
    assert_eq!(op["linking"]["entry"], json!("plunge"), "{op}");
    let notes: Vec<&Value> = v["diagnostics"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|d| d["code"] == code::KIND_CHANGE_DROPPED)
        .collect();
    assert_eq!(notes.len(), 1, "{}", v["diagnostics"]);
    assert_eq!(notes[0]["severity"], "info");
    assert!(
        notes[0]["message"]
            .as_str()
            .is_some_and(|m| m.contains("`linking.entry`") && m.contains("`drill`")),
        "{}",
        notes[0]
    );
    // At the field's pointer in the job: the pocket was added last, after the base job's.
    let n = r.invoke(&mut ctx, "job.get", json!({})).unwrap()["value"]["job"]["setups"][0]
        ["operations"]
        .as_array()
        .map_or(0, Vec::len);
    assert_eq!(
        notes[0]["location"],
        json!({
            "kind": "job",
            "pointer": format!("/setups/0/operations/{}/linking/entry", n - 1)
        }),
        "{}",
        notes[0]
    );
    let drilled = get(&mut ctx);
    r.invoke(&mut ctx, "job.undo", json!({})).unwrap();
    assert_eq!(get(&mut ctx)["linking"]["entry"], helix);
    // Redo: the drill again, without the entry.
    r.invoke(&mut ctx, "job.redo", json!({})).unwrap();
    assert_eq!(get(&mut ctx), drilled);
    r.invoke(&mut ctx, "job.undo", json!({})).unwrap();

    // Setting an ignored field in the same change is refused, naming it.
    let e = r
        .invoke(
            &mut ctx,
            "op.update",
            json!({ "id": "p", "changes": {
                "kind": { "pocket": null, "drill": { "clearance": 3, "cycle": { "peck": { "depth": 0.875 } } } },
                "heights": { "step_down": null },
                "linking": { "entry": { "helix": null, "ramp": { "angle": 3 } } }
            } }),
        )
        .unwrap_err();
    assert!(
        e.diagnostics
            .iter()
            .any(|d| d.code == pathcraft_job::code::IGNORED_FIELD),
        "{e:?}"
    );
}
