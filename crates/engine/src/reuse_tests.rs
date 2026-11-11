//! Tests of M2e.11 (`engine::reuse`, `engine::parts_cache`): a judged run is reused, never run
//! again, by `job.run` (an export), `sim.render_png` and `sim.stock` on identical inputs, with
//! results byte for byte those of a fresh run; any change to what the run depends on misses;
//! imported parts are reused while their file and placement are the same.

use crate::Ctx;
use crate::Registry;
use crate::tests::MemHost;
use crate::tests::block_ctx;
use crate::tests::block_files;
use crate::tests::box_stl;
use crate::verified::probe;
use pathcraft_geom::Vec3;
use serde_json::Value;
use serde_json::json;

const JOB: &str = "corpus/block/job.json";
const PART: &str = "corpus/block/part.stl";

fn call(ctx: &mut Ctx, id: &str, params: Value) -> Result<Value, crate::CommandError> {
    Registry::new().invoke(ctx, id, params)
}

fn ok(ctx: &mut Ctx, id: &str, params: Value) -> Value {
    call(ctx, id, params).unwrap_or_else(|e| panic!("{id}: {e:?}"))
}

/// Pipeline runs of `ctx` so far, and oracle runs on this thread (of every context the test
/// made: compare it only around calls on one).
fn runs(ctx: &Ctx) -> (u64, usize) {
    (ctx.session.runs.pipeline_runs(), probe::count())
}

/// The block job, with a clamp in the facing passes' way when `failing` (`fixture_contact`),
/// open in the session.
fn opened(failing: bool) -> (Ctx, MemHost) {
    let (_, mut job) = block_files();
    if failing {
        job["setups"][0]["fixtures"] = json!([{
            "name": "clamp",
            "shape": { "box": { "min": [40, -10, 0], "max": [50, 0.5, 25] } }
        }]);
    }
    let (mut ctx, host) = block_ctx(&[(JOB, serde_json::to_vec(&job).unwrap())]);
    ok(&mut ctx, "job.open", json!({ "path": JOB }));
    (ctx, host)
}

fn render(ctx: &mut Ctx) -> Result<Value, crate::CommandError> {
    call(
        ctx,
        "sim.render_png",
        json!({ "session": true, "setup": "top", "size": 64 }),
    )
}

fn stock(ctx: &mut Ctx) -> Value {
    ok(
        ctx,
        "sim.stock",
        json!({ "session": true, "setup": "top", "max_cells": 100_000 }),
    )
}

/// R1: after `job.run` fails verification, the report and stock (`sim.render_png`) and the
/// failing program (`sim.stock`) come from its judged run, byte for byte what a session that
/// never ran `job.run` computes.
#[test]
fn a_failing_run_is_reported_and_played_back_without_running_again() {
    let (mut ctx, _) = opened(true);
    let before = runs(&ctx);
    let e = call(
        &mut ctx,
        "job.run",
        json!({ "session": true, "setup": "top" }),
    )
    .unwrap_err();
    assert_eq!(e.code, "verification_failed");
    let after_run = runs(&ctx);
    assert_eq!(after_run, (before.0 + 1, before.1 + 1));
    let png = render(&mut ctx).unwrap();
    assert_eq!(png["value"]["pass"], json!(false));
    let played = stock(&mut ctx);
    assert_eq!(
        runs(&ctx),
        after_run,
        "neither ran the pipeline nor the oracle again"
    );

    // A session without the job.run computes the same: the picture and report fresh ...
    let (mut fresh, _) = opened(true);
    let f0 = runs(&fresh);
    assert_eq!(render(&mut fresh).unwrap(), png);
    assert_eq!(runs(&fresh), (f0.0 + 1, f0.1 + 1));
    // ... and the playback from that run (sim.stock's note says it was simulated here).
    let from_render = stock(&mut fresh);
    assert_eq!(runs(&fresh), (f0.0 + 1, f0.1 + 1));
    let (mut cold, _) = opened(true);
    assert_eq!(stock(&mut cold), from_render);
    // The playback after job.run is the same program and stock, without the note.
    assert_eq!(played["value"], from_render["value"]);
    // The failure itself is reported again on every job.run, from the same report.
    let n = runs(&ctx);
    let again = call(
        &mut ctx,
        "job.run",
        json!({ "session": true, "setup": "top" }),
    )
    .unwrap_err();
    assert_eq!(again, e);
    assert_eq!(runs(&ctx), n);
}

/// R2: an export after a Calculate writes the files the Calculate judged, byte for byte, and
/// returns the same report without running the pipeline; after an edit it runs again.
#[test]
fn an_export_after_a_calculation_writes_the_judged_files() {
    let (mut ctx, host) = opened(false);
    let calc = ok(
        &mut ctx,
        "job.run",
        json!({ "session": true, "setup": "top" }),
    );
    let text = calc["value"]["files"][0]["text"]
        .as_str()
        .unwrap()
        .to_owned();
    let after_calc = runs(&ctx);
    let export = ok(
        &mut ctx,
        "job.run",
        json!({ "session": true, "setup": "top", "output": "out.nc" }),
    );
    assert_eq!(runs(&ctx), after_calc, "the export reused the calculation");
    assert_eq!(
        host.0.borrow().get("out.nc").map(Vec::as_slice),
        Some(text.as_bytes())
    );
    // The same result as a fresh export, but for nothing.
    let (mut fresh, fresh_host) = opened(false);
    let want = ok(
        &mut fresh,
        "job.run",
        json!({ "session": true, "setup": "top", "output": "out.nc" }),
    );
    assert_eq!(export, want);
    assert_eq!(
        fresh_host.0.borrow().get("out.nc"),
        host.0.borrow().get("out.nc")
    );
    // The picture of a passing program comes from the same run.
    let n = runs(&ctx);
    let png = render(&mut ctx).unwrap();
    assert_eq!(runs(&ctx), n);
    assert_eq!(render(&mut fresh).unwrap(), png);

    // An edit: the export runs the pipeline again and writes the new program.
    let n = runs(&ctx);
    ok(
        &mut ctx,
        "op.update",
        json!({ "id": "op-1", "changes": { "feeds": { "cut": 1000 } } }),
    );
    let edited = ok(
        &mut ctx,
        "job.run",
        json!({ "session": true, "setup": "top", "output": "out.nc" }),
    );
    assert_eq!(runs(&ctx), (n.0 + 1, n.1 + 1));
    let written = host.0.borrow().get("out.nc").cloned().unwrap();
    assert_ne!(written, text.as_bytes());
    assert!(String::from_utf8(written).unwrap().contains("F1000"));
    assert_ne!(edited["value"]["files"], export["value"]["files"]);
}

/// Anything a run depends on misses: the job (an operation, a tool), the machine, a part file
/// on disk, another setup.
#[test]
fn any_change_to_what_a_run_depends_on_runs_it_again() {
    let (mut ctx, host) = opened(false);
    let run = |ctx: &mut Ctx| call(ctx, "job.run", json!({ "session": true, "setup": "top" }));
    run(&mut ctx).unwrap();
    let n = std::cell::Cell::new(runs(&ctx));
    let expect_run = |ctx: &mut Ctx, what: &str| {
        let r = run(ctx);
        let (p, o) = n.get();
        n.set((p + 1, o + usize::from(r.is_ok())));
        assert_eq!(runs(ctx), n.get(), "{what}");
        r
    };
    let expect_reuse = |ctx: &mut Ctx, what: &str| {
        run(ctx).unwrap();
        assert_eq!(runs(ctx), n.get(), "{what}");
    };
    expect_reuse(&mut ctx, "nothing changed");

    // An operation.
    ok(
        &mut ctx,
        "op.update",
        json!({ "id": "op-1", "changes": { "feeds": { "rpm": 17000 } } }),
    );
    expect_run(&mut ctx, "an operation").unwrap();
    // A tool.
    ok(
        &mut ctx,
        "job.edit",
        json!({ "patch": [{ "op": "replace", "path": "/tools/0/tool/flutes", "value": 3 }] }),
    );
    expect_run(&mut ctx, "a tool").unwrap();
    // The job's name, which the post writes.
    ok(
        &mut ctx,
        "job.edit",
        json!({ "patch": [{ "op": "replace", "path": "/meta/name", "value": "other" }] }),
    );
    expect_run(&mut ctx, "the job's name").unwrap();
    // The machine in the library.
    for m in ctx.machines.values_mut() {
        m.spindle.max_rpm -= 1.0;
    }
    expect_run(&mut ctx, "the machine").unwrap();
    // The part file on disk: the run fails as without reuse, and nothing is kept.
    let original = host.0.borrow().get(PART).cloned().unwrap();
    let other = box_stl(Vec3::new(0.0, 0.0, 0.0), Vec3::new(100.0, 60.0, 19.0));
    host.0.borrow_mut().insert(PART.to_owned(), other);
    let e = expect_run(&mut ctx, "a part file").unwrap_err();
    assert_eq!(e.code, "part_changed");
    let e = expect_run(&mut ctx, "a part file, again").unwrap_err();
    assert_eq!(e.code, "part_changed");
    // The file back as it was: the last judged run is the one of these inputs again.
    host.0.borrow_mut().insert(PART.to_owned(), original);
    expect_reuse(&mut ctx, "the part file back");
    // A missing part file fails as without reuse.
    host.0.borrow_mut().remove(PART);
    assert_eq!(expect_run(&mut ctx, "no part file").unwrap_err().code, "io");
}

/// Each setup has its own run; another setup misses, and both are kept.
#[test]
fn each_setup_keeps_its_own_run() {
    let (mut ctx, _) = opened(false);
    let mut second = block_files().1["setups"][0].clone();
    second["id"] = json!("again");
    second["operations"][0]["id"] = json!("op-2");
    second["operations"][0]["feeds"]["cut"] = json!(900);
    ok(
        &mut ctx,
        "job.edit",
        json!({ "patch": [{ "op": "add", "path": "/setups/-", "value": second }] }),
    );
    let run =
        |ctx: &mut Ctx, setup: &str| ok(ctx, "job.run", json!({ "session": true, "setup": setup }));
    let top = run(&mut ctx, "top");
    let n = runs(&ctx);
    let again = run(&mut ctx, "again");
    assert_eq!(runs(&ctx), (n.0 + 1, n.1 + 1), "another setup missed");
    assert_ne!(top["value"]["files"], again["value"]["files"]);
    assert_eq!(run(&mut ctx, "top"), top);
    assert_eq!(run(&mut ctx, "again"), again);
    assert_eq!(runs(&ctx), (n.0 + 1, n.1 + 1), "both kept");
    assert_eq!(ctx.session.runs.len(), 2);
}

/// The same job from its file, inline and open in the session are different sources: their
/// diagnostics point into different places, so none reuses another's run.
#[test]
fn job_sources_do_not_share_runs() {
    let (mut ctx, _) = opened(false);
    let (_, job) = block_files();
    let session = ok(&mut ctx, "job.run", json!({ "session": true }));
    let path = ok(&mut ctx, "job.run", json!({ "path": JOB }));
    assert_eq!(runs(&ctx).0, 2);
    assert_eq!(session["value"], path["value"]);
    // Inline, part paths are as given: the part must be at `part.stl`.
    let e = call(&mut ctx, "job.run", json!({ "job": job })).unwrap_err();
    assert_eq!(e.code, "io");
    assert_eq!(runs(&ctx).0, 3);
    assert_eq!(ok(&mut ctx, "job.run", json!({ "path": JOB })), path);
    assert_eq!(runs(&ctx).0, 3);
}

/// R4: a part is imported once while its file and placement stay; an edited file, another
/// placement or another part is imported again, and a file that does not import is never kept.
#[test]
fn imported_parts_are_reused_while_the_file_is_the_same() {
    let (mut ctx, host) = opened(false);
    let scene = json!({ "session": true });
    let first = ok(&mut ctx, "view.scene", scene.clone());
    let n = ctx.session.part_imports();
    assert_eq!(n, 1);
    assert_eq!(ok(&mut ctx, "view.scene", scene.clone()), first);
    ok(&mut ctx, "toolpath.generate", json!({ "session": true }));
    ok(&mut ctx, "job.run", json!({ "session": true }));
    assert_eq!(ctx.session.part_imports(), 1, "every command reused it");
    // The same scene as a session that imports it.
    let (mut fresh, _) = opened(false);
    assert_eq!(ok(&mut fresh, "view.scene", scene.clone()), first);

    // Another placement: imported again.
    ok(
        &mut ctx,
        "part.transform",
        json!({ "part": "block", "steps": [{ "turn": { "axis": "z", "degrees": 90.0 } }] }),
    );
    let moved = ok(&mut ctx, "view.scene", scene.clone());
    assert_eq!(ctx.session.part_imports(), 2);
    assert_ne!(moved, first);
    ok(&mut ctx, "job.undo", json!({}));
    // (The scene has a toolpath now: compare the part.)
    let back = ok(&mut ctx, "view.scene", scene.clone());
    assert_eq!(back["value"]["parts"], first["value"]["parts"]);
    assert_eq!(back["diagnostics"][0], first["diagnostics"][0]);
    assert_eq!(
        ctx.session.part_imports(),
        2,
        "the first placement is still kept"
    );

    // The file edited on disk (and the job told its new hash): imported again.
    let other = box_stl(Vec3::new(0.0, 0.0, 0.0), Vec3::new(100.0, 60.0, 19.0));
    let hash = crate::sha256::hex(&other);
    host.0.borrow_mut().insert(PART.to_owned(), other);
    ok(
        &mut ctx,
        "job.edit",
        json!({ "patch": [{ "op": "replace", "path": "/parts/0/source/sha256", "value": hash }] }),
    );
    let changed = ok(&mut ctx, "view.scene", scene.clone());
    assert_eq!(ctx.session.part_imports(), 3);
    assert_ne!(changed["value"]["parts"], first["value"]["parts"]);
    assert!(
        changed["diagnostics"][0]["message"]
            .as_str()
            .unwrap()
            .contains("to (100, 60, 19) mm")
    );

    // A malformed file errors every time and is never kept.
    let bad = b"solid x\nfacet nonsense".to_vec();
    let hash = crate::sha256::hex(&bad);
    host.0.borrow_mut().insert(PART.to_owned(), bad);
    ok(
        &mut ctx,
        "job.edit",
        json!({ "patch": [{ "op": "replace", "path": "/parts/0/source/sha256", "value": hash }] }),
    );
    let kept = ctx.session.part_cache.len();
    for i in 0..2 {
        let e = call(&mut ctx, "view.scene", scene.clone()).unwrap_err();
        assert_eq!(e.code, "import_failed", "{e:?}");
        assert_eq!(ctx.session.part_imports(), 4 + i);
    }
    assert_eq!(ctx.session.part_cache.len(), kept);
}

/// A cancelled `job.run` keeps no run, so the next `job.run` runs the pipeline again with the
/// same result as an uncancelled one. The part it imported before the cancel stays cached (the
/// exception to "a cancelled command changes nothing", architecture §9), so the next command
/// does not import it again.
#[test]
fn a_cancelled_run_keeps_its_imported_parts_and_no_run() {
    let (mut whole_ctx, _host) = opened(false);
    whole_ctx.cancel = crate::Cancel::new();
    let whole = ok(&mut whole_ctx, "job.run", json!({ "session": true }));
    let n = whole_ctx.cancel.checks();
    assert!(n > 2, "{n} checkpoints");

    let (mut ctx, _host) = opened(false);
    let imports = ctx.session.part_imports();
    // The last checkpoint comes after the oracle: the part is imported by then.
    ctx.cancel = crate::Cancel::after(n - 1);
    let e = call(&mut ctx, "job.run", json!({ "session": true })).unwrap_err();
    assert_eq!(e.code, crate::code::CANCELLED);
    let imported = ctx.session.part_imports();
    assert!(imported > imports, "the cancelled run imported the part");

    ctx.cancel = crate::Cancel::new();
    let (pipeline, _) = runs(&ctx);
    assert_eq!(ok(&mut ctx, "job.run", json!({ "session": true })), whole);
    assert_eq!(
        runs(&ctx).0,
        pipeline + 1,
        "no run was kept from the cancel"
    );
    assert_eq!(
        ctx.session.part_imports(),
        imported,
        "the cached part was reused"
    );
}
