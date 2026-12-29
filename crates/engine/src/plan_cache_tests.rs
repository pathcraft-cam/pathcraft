//! Tests of M2e.13 (`engine::plan_cache`): after an edit only the operations it reaches plan
//! again, the results byte for byte those of a fresh session; the key covers every input of a
//! strategy; errors and cancelled plans are never kept; the bounds hold.

use super::*;
use crate::Ctx;
use crate::Registry;
use crate::load::JobSource;
use crate::load::load_job;
use crate::pipeline::tests_hook;
use crate::tests::block_ctx;
use crate::tests::block_files;
use crate::tests::box_stl;
use pathcraft_geom::Aabb3;
use pathcraft_geom::Vec3;
use pathcraft_strategy::Chain;
use pathcraft_strategy::Toolpath;
use serde_json::Value;
use serde_json::json;

fn call(ctx: &mut Ctx, id: &str, params: Value) -> Result<Value, crate::CommandError> {
    Registry::new().invoke(ctx, id, params)
}

fn ok(ctx: &mut Ctx, id: &str, params: Value) -> Value {
    call(ctx, id, params).unwrap_or_else(|e| panic!("{id}: {e:?}"))
}

/// The operations planned (not taken from the cache) on this thread since the last call.
fn planned() -> Vec<String> {
    tests_hook::take().into_iter().map(|(id, _)| id).collect()
}

const PLATE: &str = "corpus/15-plate-two-tools/job.json";

/// `corpus/15-plate-two-tools` (face, holes, pocket, outline) open in a session, after `edits`
/// (`op.update` calls: operation id and changes).
fn plate(edits: &[(&str, Value)]) -> Ctx {
    let mut ctx = crate::corpus_tests::ctx();
    ok(&mut ctx, "job.open", json!({ "path": PLATE }));
    for (id, changes) in edits {
        ok(
            &mut ctx,
            "op.update",
            json!({ "id": id, "changes": changes }),
        );
    }
    ctx
}

fn run(ctx: &mut Ctx) -> Result<Value, crate::CommandError> {
    call(ctx, "job.run", json!({ "session": true }))
}

/// What a session that never planned this job returns after the same edits.
fn fresh(edits: &[(&str, Value)]) -> Value {
    let mut ctx = plate(edits);
    let v = run(&mut ctx).unwrap();
    tests_hook::take();
    v
}

/// The edit of the last operation of a 4-operation job plans only that operation again; an
/// edit no strategy reads (feeds) plans none; every result equals a fresh session's.
#[test]
fn an_edit_of_the_last_operation_plans_only_it_again() {
    let mut ctx = plate(&[]);
    tests_hook::take();
    let first = run(&mut ctx).unwrap();
    assert_eq!(planned(), ["face", "holes", "pocket", "outline"]);
    assert_eq!(ctx.session.plans_made(), 4);
    assert_eq!(ctx.session.plan_cache.len(), 4);

    // Its feeds: linking and the post read them, no strategy does.
    let feed = ("outline", json!({ "feeds": { "cut": 900 } }));
    ok(
        &mut ctx,
        "op.update",
        json!({ "id": feed.0, "changes": feed.1 }),
    );
    let fed = run(&mut ctx).unwrap();
    assert_eq!(planned(), Vec::<String>::new());
    assert_eq!(ctx.session.plans_made(), 4);
    assert_eq!(ctx.session.runs.pipeline_runs(), 2, "the whole run is new");
    assert_ne!(fed["value"]["files"], first["value"]["files"]);
    let texts = |v: &Value| -> String {
        let files = v["value"]["files"].as_array().unwrap();
        files.iter().map(|f| f["text"].as_str().unwrap()).collect()
    };
    assert!(texts(&fed).contains("F900"));
    assert_eq!(fed, fresh(std::slice::from_ref(&feed)));

    // Its direction: the strategy reads it. (Not its tabs: the setup's `verify_part`, the finished
    // plate with its two tabs, holds the job to them; a conventional cut sweeps the same band.)
    let tabs = (
        "outline",
        json!({ "kind": { "profile": { "direction": "conventional" } } }),
    );
    ok(
        &mut ctx,
        "op.update",
        json!({ "id": tabs.0, "changes": tabs.1 }),
    );
    let tabbed = run(&mut ctx).unwrap();
    assert_eq!(planned(), ["outline"]);
    assert_eq!(ctx.session.plans_made(), 5);
    assert_ne!(tabbed["value"]["files"], fed["value"]["files"]);
    assert_eq!(tabbed, fresh(&[feed, tabs]));

    // Undo, undo: every plan is kept, the first result comes back without planning.
    ok(&mut ctx, "job.undo", json!({}));
    ok(&mut ctx, "job.undo", json!({}));
    assert_eq!(run(&mut ctx).unwrap(), first);
    assert_eq!(planned(), Vec::<String>::new());
}

/// An edit of an early operation plans again every later operation that reads the in-process
/// material (here the pocket, with feed modulation) and none that does not.
#[test]
fn an_early_edit_plans_again_the_operations_that_read_the_material() {
    let modulated = (
        "pocket",
        json!({ "kind": { "pocket": { "feed_modulation": true } } }),
    );
    let mut ctx = plate(std::slice::from_ref(&modulated));
    tests_hook::take();
    run(&mut ctx).unwrap();
    assert_eq!(planned(), ["face", "holes", "pocket", "outline"]);

    let face = ("face", json!({ "kind": { "facing": { "angle": 90 } } }));
    ok(
        &mut ctx,
        "op.update",
        json!({ "id": face.0, "changes": face.1 }),
    );
    let edited = run(&mut ctx).unwrap();
    assert_eq!(planned(), ["face", "pocket"]);
    assert_eq!(edited, fresh(&[modulated.clone(), face]));

    // The pocket's own feeds change no plan, modulated or not: the scales are on the feed.
    let feed = ("pocket", json!({ "feeds": { "cut": 800 } }));
    ok(
        &mut ctx,
        "op.update",
        json!({ "id": feed.0, "changes": feed.1 }),
    );
    run(&mut ctx).unwrap();
    assert_eq!(planned(), Vec::<String>::new());

    // The holes (between face and pocket): the pocket's material holds their cut.
    let holes = ("holes", json!({ "heights": { "bottom": -7 } }));
    ok(
        &mut ctx,
        "op.update",
        json!({ "id": holes.0, "changes": holes.1 }),
    );
    run(&mut ctx).unwrap();
    assert_eq!(planned(), ["holes", "pocket"]);

    // Disabling the face: the pocket's material changes, the outline's plan does not.
    ok(
        &mut ctx,
        "op.update",
        json!({ "id": "face", "changes": { "enabled": false } }),
    );
    run(&mut ctx).unwrap();
    assert_eq!(planned(), ["pocket"]);
}

/// The block job (one facing operation) open in a memory host.
fn block() -> (Ctx, crate::tests::MemHost) {
    let (_, job) = block_files();
    let (mut ctx, host) =
        block_ctx(&[("corpus/block/job.json", serde_json::to_vec(&job).unwrap())]);
    ok(
        &mut ctx,
        "job.open",
        json!({ "path": "corpus/block/job.json" }),
    );
    (ctx, host)
}

fn block_run(ctx: &mut Ctx) -> Result<Value, crate::CommandError> {
    call(ctx, "job.run", json!({ "session": true, "setup": "top" }))
}

fn patch(ctx: &mut Ctx, path: &str, value: Value) {
    ok(
        ctx,
        "job.edit",
        json!({ "patch": [{ "op": "add", "path": path, "value": value }] }),
    );
}

/// A change to the tool, stock, WCS, a fixture (a strategy keeps the tool out of the fixtures
/// where it goes down beside the stock, and they move `safe_z`), the part file or the part's
/// placement plans the operation again; the machine, which no strategy reads, does not.
#[test]
fn what_a_strategy_reads_plans_it_again() {
    let (mut ctx, host) = block();
    block_run(&mut ctx).unwrap();
    let n = std::cell::Cell::new(ctx.session.plans_made());
    let expect = |ctx: &mut Ctx, what: &str, again: bool| {
        let r = block_run(ctx);
        n.set(n.get() + u64::from(again));
        assert_eq!(ctx.session.plans_made(), n.get(), "{what}");
        r
    };
    expect(&mut ctx, "nothing", false).unwrap();
    patch(&mut ctx, "/tools/0/tool/flutes", json!(3));
    expect(&mut ctx, "the tool", true).unwrap();
    patch(
        &mut ctx,
        "/setups/0/stock/shape/box/max",
        json!([100, 60, 22]),
    );
    expect(&mut ctx, "the stock", true).unwrap();
    patch(
        &mut ctx,
        "/setups/0/wcs/origin",
        json!({ "stock_corner": { "x": "max", "y": "min", "z": "top" } }),
    );
    expect(&mut ctx, "the WCS", true).unwrap();
    ok(
        &mut ctx,
        "job.edit",
        json!({ "patch": [{ "op": "add", "path": "/setups/0/fixtures", "value": [{
            "name": "low clamp", "shape": { "box": { "min": [-30, 0, 0], "max": [-20, 10, 15] } }
        }] }] }),
    );
    expect(&mut ctx, "a fixture below the stock top", true).unwrap();
    patch(
        &mut ctx,
        "/setups/0/fixtures/0/shape/box/max",
        json!([-20, 10, 30]),
    );
    expect(&mut ctx, "a fixture above it (safe_z)", true).unwrap();
    for m in ctx.machines.values_mut() {
        m.spindle.max_rpm -= 1.0;
    }
    expect(&mut ctx, "the machine", false).unwrap();
    let other = box_stl(Vec3::new(0.0, 0.0, 0.0), Vec3::new(100.0, 60.0, 19.0));
    let hash = crate::sha256::hex(&other);
    host.0
        .borrow_mut()
        .insert("corpus/block/part.stl".to_owned(), other);
    patch(&mut ctx, "/parts/0/source/sha256", json!(hash));
    expect(&mut ctx, "the part file", true).unwrap();
    patch(
        &mut ctx,
        "/parts/0/transform",
        json!([[1, 0, 0, 0], [0, 1, 0, 0], [0, 0, 1, 0.5]]),
    );
    expect(&mut ctx, "the part's placement", true).unwrap();
    // The result is a fresh session's: the job as edited, the part file and the machine.
    let last = block_run(&mut ctx).unwrap();
    let job = ok(&mut ctx, "job.get", json!({}));
    let (mut cold, cold_host) = block();
    *cold_host.0.borrow_mut() = host.0.borrow().clone();
    cold.machines = ctx.machines.clone();
    cold_host.0.borrow_mut().insert(
        "corpus/block/job.json".to_owned(),
        serde_json::to_vec(&job["value"]["job"]).unwrap(),
    );
    ok(
        &mut cold,
        "job.open",
        json!({ "path": "corpus/block/job.json" }),
    );
    assert_eq!(block_run(&mut cold).unwrap(), last);
}

/// A strategy error is never kept: the next run plans again and fails the same way.
#[test]
fn an_error_is_never_kept() {
    let (mut ctx, _) = block();
    patch(
        &mut ctx,
        "/tools/0/tool/cutter",
        json!({ "kind": "ball", "d": 6 }),
    );
    let e = block_run(&mut ctx).unwrap_err();
    assert_eq!(e.code, "unsupported", "{e:?}");
    assert_eq!(ctx.session.plans_made(), 1);
    assert!(ctx.session.plan_cache.is_empty());
    assert_eq!(block_run(&mut ctx).unwrap_err(), e);
    assert_eq!(ctx.session.plans_made(), 2);
    assert!(ctx.session.plan_cache.is_empty());
}

/// A cancel at any checkpoint keeps only the plans that finished before it; the retry plans the
/// rest and returns what an uncancelled run returns.
#[test]
fn a_cancel_keeps_finished_plans_and_the_retry_is_the_same() {
    let mut whole_ctx = plate(&[]);
    // Whether each checkpoint is the oracle's: the plans are made before the first of those.
    let seen: std::sync::Arc<std::sync::Mutex<Vec<bool>>> = std::sync::Arc::default();
    let s = std::sync::Arc::clone(&seen);
    whole_ctx.cancel = crate::Cancel::with_probe(std::sync::Arc::new(move |at| {
        if let Ok(mut v) = s.lock() {
            v.push(at.file().replace('\\', "/").contains("oracle/src/"));
        }
    }));
    let whole = run(&mut whole_ctx).unwrap();
    let seen = seen.lock().unwrap().clone();
    let n = seen.iter().position(|&o| o).unwrap_or(seen.len()) as u64;
    tests_hook::take();
    let mut partial = 0;
    let step = usize::try_from(n / 12).unwrap().max(1);
    for k in (0..n).step_by(step).chain([n - 1]) {
        let mut ctx = plate(&[]);
        ctx.cancel = crate::Cancel::after(k);
        let e = run(&mut ctx).unwrap_err();
        assert_eq!(e.code, crate::code::CANCELLED, "at checkpoint {k}");
        let kept = ctx.session.plan_cache.len();
        let started = planned().len();
        // Every kept plan finished; at most the one that was interrupted is not kept.
        assert!(kept == started || kept + 1 == started, "at checkpoint {k}");
        if kept > 0 && kept < 4 {
            partial += 1;
        }
        ctx.cancel = crate::Cancel::new();
        assert_eq!(run(&mut ctx).unwrap(), whole, "at checkpoint {k}");
        assert_eq!(planned().len(), 4 - kept, "at checkpoint {k}");
    }
    assert!(partial > 2, "{partial} cancels kept some plans");
}

fn facing() -> OpKind {
    serde_json::from_value(json!({ "facing": {} })).unwrap()
}

/// A change to a context.
type Edit<'a> = dyn Fn(&mut Context) + 'a;

/// A context of the block job's operation, and its part.
fn context() -> (pathcraft_job::Job, Context) {
    let (_, job) = block_files();
    let loaded = load_job(
        &crate::tests::ctx_with(&[]),
        &JobSource {
            path: None,
            job: Some(job),
            session: false,
        },
    )
    .unwrap();
    let bbox = Aabb3 {
        min: Vec3::new(0.0, 0.0, 0.0),
        max: Vec3::new(100.0, 60.0, 20.0),
    };
    let c = Context::from_job(&loaded.job, 0, 0, &|_| Some(bbox)).unwrap();
    (loaded.job, c)
}

/// The completeness guard: every field of `Context` the pipeline resolves is in the key, the
/// part and the earlier operations stand for `planar`, `solid` and `material`, and the token is
/// not in it. A field added to `Context` fails to compile here and in [`key`] until both cover
/// it.
#[test]
fn the_key_covers_every_input_of_a_strategy() {
    let (job, c) = context();
    let part = job.parts.first().unwrap();
    let source = PartSource {
        path: "corpus/block/part.stl",
        part,
        placements: Vec::new(),
    };
    let base = key(&facing(), &c, Some(&source), None, None, None);
    let k = |c: &Context| key(&facing(), c, Some(&source), None, None, None);
    assert_eq!(k(&c), base, "deterministic");
    let changed = |f: &dyn Fn(&mut Context)| {
        let mut d = c.clone();
        f(&mut d);
        k(&d)
    };
    // Named, so that a new field fails to compile until this test covers it too.
    let Context {
        op_pointer: _,
        setup_pointer: _,
        tool: _,
        tool_axis: _,
        stock: _,
        wcs_origin: _,
        part_top: _,
        heights: _,
        safe_z: _,
        planar: _,
        solid: _,
        faces: _,
        select: _,
        wants_leads: _,
        helix_r: _,
        keep_down: _,
        material: _,
        cancel: _,
        fixtures: _,
        feed_cap: _,
        thread_faces: _,
        part_edges: _,
    } = &c;
    let resolved: [(&str, &Edit); 15] = [
        ("op_pointer", &|c| c.op_pointer.push('1')),
        ("setup_pointer", &|c| c.setup_pointer.push('1')),
        ("tool", &|c| c.tool.flutes += 1),
        ("tool_axis", &|c| {
            c.tool_axis = pathcraft_job::ToolAxis::Fixed([0.0, 0.0, -1.0]);
        }),
        ("stock", &|c| c.stock.max.z += 1e-9),
        ("wcs_origin", &|c| c.wcs_origin.x = -0.0),
        ("part_top", &|c| c.part_top = None),
        ("heights", &|c| c.heights.step_down = Some(1.0)),
        ("safe_z", &|c| c.safe_z += 1.0),
        ("select", &|c| {
            c.select = pathcraft_job::Selection::Curves(vec![0]);
        }),
        ("wants_leads", &|c| c.wants_leads = !c.wants_leads),
        ("helix_r", &|c| c.helix_r = Some(2.0)),
        ("keep_down", &|c| c.keep_down = !c.keep_down),
        ("fixtures", &|c| {
            c.fixtures.push(pathcraft_geom::Aabb3 {
                min: Vec3::ZERO,
                max: Vec3::new(1.0, 1.0, 1.0),
            });
        }),
        ("feed_cap", &|c| c.feed_cap = Some(1.5)),
    ];
    for (name, f) in resolved {
        assert_ne!(changed(f), base, "{name}");
    }
    // Set by the pipeline from what the key holds otherwise, or changing no result.
    let mesh = pathcraft_mesh::Mesh::new(
        vec![
            Vec3::ZERO,
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
        ],
        vec![[0, 1, 2]],
    );
    let derived: [(&str, &Edit<'_>); 7] = [
        ("planar", &|c| c.planar = Some(Vec::new())),
        ("solid", &|c| {
            c.solid = mesh.as_ref().ok().map(|m| std::sync::Arc::new(m.clone()));
        }),
        ("material", &|c| {
            c.material = Some(std::sync::Arc::new(
                pathcraft_strategy::material::InProcess::new("/x", c.stock, Vec::new()),
            ));
        }),
        ("cancel", &|c| c.cancel = crate::Cancel::new()),
        // From the part's file and the selection, both in the key (M2h.12).
        ("faces", &|c| {
            c.faces = Some(std::sync::Arc::from(vec![Some(0u32)]))
        }),
        // From the part's file, the selection and the heights, all in the key (D139).
        ("thread_faces", &|c| {
            c.thread_faces = Some(pathcraft_strategy::thread::ThreadOnFaces {
                cylinder: pathcraft_mesh::cylinder::Cylinder {
                    side: pathcraft_mesh::cylinder::CylinderSide::Hole,
                    base: Vec3::ZERO,
                    axis: pathcraft_geom::UnitVec3::new(Vec3::new(0.0, 0.0, 1.0)).unwrap(),
                    diameter: 5.0,
                    length: 10.0,
                },
                bottom: -10.0,
                top: 0.0,
            });
        }),
        // From the part's file and the selection, both in the key (M2j.16).
        ("part_edges", &|c| {
            c.part_edges = Some(std::sync::Arc::new(pathcraft_strategy::PartEdges::default()))
        }),
    ];
    for (name, f) in derived {
        assert_eq!(changed(f), base, "{name}");
    }

    // The kind, the part (each of its fields and its path) and the earlier operations.
    let turned: OpKind = serde_json::from_value(json!({ "facing": { "angle": 90 } })).unwrap();
    assert_ne!(key(&turned, &c, Some(&source), None, None, None), base);
    assert_ne!(key(&facing(), &c, None, None, None, None), base);
    // The part an engraving is projected onto (M5.14) is in the key as the operation's is.
    assert_ne!(
        key(&facing(), &c, Some(&source), Some(&source), None, None),
        base
    );
    // Engraved text (D78): the text and its font file's bytes (by their SHA-256).
    let text = pathcraft_job::Text {
        content: "A".to_owned(),
        font: "f".to_owned(),
        size: 5.0,
        spacing: 0.0,
        align: pathcraft_job::TextAlign::Left,
        at: [0.0, 0.0],
    };
    let t = |text: &pathcraft_job::Text, font: Option<&str>| {
        key(&facing(), &c, Some(&source), None, None, Some((text, font)))
    };
    let with_text = t(&text, Some("aa"));
    assert_ne!(with_text, base);
    assert_eq!(t(&text, Some("aa")), with_text);
    assert_ne!(t(&text, Some("bb")), with_text);
    assert_ne!(t(&text, None), with_text);
    let mut other = text.clone();
    other.content = "B".to_owned();
    assert_ne!(t(&other, Some("aa")), with_text);
    let other = |f: &dyn Fn(&mut pathcraft_job::Part)| {
        let mut p = part.clone();
        f(&mut p);
        key(
            &facing(),
            &c,
            Some(&PartSource {
                path: source.path,
                part: &p,
                placements: Vec::new(),
            }),
            None,
            None,
            None,
        )
    };
    assert_ne!(other(&|p| p.source.sha256.push('0')), base);
    assert_ne!(other(&|p| p.transform[2][3] = 1e-12), base);
    assert_ne!(
        other(&|p| p.units_in_file = pathcraft_job::Units::Inch),
        base
    );
    assert_ne!(
        other(&|p| p.source.format = pathcraft_job::PartFormat::ThreeMf),
        base
    );
    let moved = PartSource {
        path: "elsewhere/part.stl",
        part,
        placements: Vec::new(),
    };
    assert_ne!(key(&facing(), &c, Some(&moved), None, None, None), base);
    // The placements of the part's instances in the setup, each field and their order.
    let placed = |placements: Vec<pathcraft_job::Placement>| {
        let s = PartSource {
            path: source.path,
            part,
            placements,
        };
        key(&facing(), &c, Some(&s), None, None, None)
    };
    let here = pathcraft_job::Placement::default();
    let there = pathcraft_job::Placement {
        offset: [1e-12, 0.0, 0.0],
        ..here
    };
    let turned = pathcraft_job::Placement {
        rotation_deg: 90.0,
        ..here
    };
    assert_ne!(placed(vec![here]), base, "one instance where the part lies");
    assert_ne!(placed(vec![there]), placed(vec![here]));
    assert_ne!(placed(vec![turned]), placed(vec![here]));
    assert_ne!(placed(vec![here, there]), placed(vec![there, here]));
    let with = |earlier: &[Key]| key(&facing(), &c, Some(&source), None, Some(earlier), None);
    assert_ne!(with(&[]), base, "reading the material is in the key");
    assert_ne!(with(&[[1; 32]]), with(&[]));
    assert_ne!(with(&[[1; 32], [2; 32]]), with(&[[2; 32], [1; 32]]));
}

/// A plan of `n` single-point chains.
fn plan(n: usize) -> Arc<Plan> {
    let chain = Chain {
        points: vec![Vec3::ZERO],
        bends: Vec::new(),
        material_top: 0.0,
        enters_material: false,
        dwell: None,
        group: 0,
        entry_room: 0.0,
        waste: None,
        lead_room: [0.0; 2],
        line_room: [0.0; 2],
        feed_scale: Vec::new(),
        power: Vec::new(),
    };
    Arc::new(Plan {
        toolpath: Toolpath {
            axis: pathcraft_geom::UnitVec3::Z,
            chains: vec![chain; n],
            reorder: false,
            links: Vec::new(),
        },
        diagnostics: Vec::new(),
    })
}

#[test]
fn the_bounds_drop_the_least_recently_used_plan() {
    let cache = Plans::default();
    let key = |i: u8| [i; 32];
    let p = plan(2);
    let bytes = size_of(&p);
    assert!(bytes > 48, "{bytes}");
    for i in 0..3 {
        assert!(cache.get(&key(i)).is_none());
        cache.insert_within(key(i), &p, 2, 100 * bytes);
    }
    assert_eq!(cache.len(), 2);
    assert_eq!(cache.planned(), 3);
    assert!(cache.get(&key(0)).is_none(), "the oldest went first");
    // A hit makes a plan the most recently used and hands out the same plan, not a copy.
    assert!(Arc::ptr_eq(&cache.get(&key(1)).unwrap(), &p));
    cache.insert_within(key(3), &p, 2, 100 * bytes);
    assert!(cache.get(&key(1)).is_some());
    assert!(cache.get(&key(2)).is_none());
    // The byte bound: two plans do not fit in one and a half.
    let small = Plans::default();
    small.insert_within(key(0), &p, 8, bytes * 3 / 2);
    small.insert_within(key(1), &p, 8, bytes * 3 / 2);
    assert_eq!(small.len(), 1);
    assert_eq!(small.bytes(), bytes);
    assert!(small.get(&key(1)).is_some());
    // A plan larger than the bound is not kept at all.
    small.insert_within(key(2), &plan(100), 8, bytes * 3 / 2);
    assert_eq!(small.len(), 1);
    assert!(small.get(&key(2)).is_none());
    // The session's own bounds.
    let session = Plans::default();
    for i in 0..=MAX_PLANS {
        session.insert(key(i as u8), &p);
    }
    assert_eq!(session.len(), MAX_PLANS);
}

/// Pockets (which skip the levels the earlier operations cleared), Z-level rest machining and
/// drop-cutter finishing read the material; facing, profile, drill, waterline and a plain
/// Z-level do not.
#[test]
fn only_pockets_rest_machining_and_dropcutter_read_the_material() {
    let reads = |v: Value| {
        let kind: OpKind = serde_json::from_value(v.clone()).unwrap();
        (v, pathcraft_strategy::reads_material(&kind))
    };
    for (kind, want) in [
        (json!({ "facing": {} }), false),
        (json!({ "profile": {} }), false),
        (json!({ "drill": {} }), false),
        (json!({ "waterline": {} }), false),
        (json!({ "pocket": {} }), true),
        (json!({ "pocket": { "rest": true } }), true),
        (json!({ "pocket": { "feed_modulation": true } }), true),
        // The shank and the holder clear the material (`dropcutter::body`).
        (json!({ "dropcutter": { "stepover": 1 } }), true),
        (
            json!({ "dropcutter": { "stepover": 1, "rest": true } }),
            true,
        ),
        (json!({ "zlevel": {} }), false),
        (json!({ "zlevel": { "rest": true } }), true),
    ] {
        assert_eq!(reads(kind.clone()), (kind, want));
    }
}

/// Times a Calculate and, after an edit of the last operation, a Calculate again on
/// `18-stepped-bosses` and `20-freeform`: as they are (one Z-level rough; its feed
/// edited) and with a waterline finish added (its step-down edited). Then splits a run of the
/// edited job into its stages, planning every operation (without the cache) and with the kept
/// plans. Ignored; run it in a release build:
/// `cargo test --release -p pathcraft-engine --lib plan_cache::tests::edit_timings -- --ignored --nocapture`.
#[test]
#[ignore]
#[allow(clippy::disallowed_methods)] // A timing measurement, not an output path (§10).
fn edit_timings() {
    use std::time::Instant;
    let finish = json!({
        "id": "finish", "tool": "flat6", "kind": { "waterline": {} },
        "feeds": { "rpm": 18000, "cut": 1000, "plunge": 300 },
        "heights": { "step_down": 1 }
    });
    for case in ["18-stepped-bosses", "20-freeform"] {
        for (added, last, changes) in [
            (None, "rough", json!({ "feeds": { "cut": 900 } })),
            (
                Some(&finish),
                "finish",
                json!({ "heights": { "step_down": 0.8 } }),
            ),
        ] {
            let mut ctx = crate::corpus_tests::ctx();
            ok(
                &mut ctx,
                "job.open",
                json!({ "path": format!("corpus/{case}/job.json") }),
            );
            if let Some(op) = added {
                ok(&mut ctx, "op.add", json!({ "op": op }));
            }
            let time = |ctx: &mut Ctx| {
                let t = Instant::now();
                let r = run(ctx);
                let s = t.elapsed().as_secs_f64();
                if let Err(e) = &r {
                    println!("  ({}: {})", e.code, e.message);
                }
                s
            };
            let calc = time(&mut ctx);
            let planned = ctx.session.plans_made();
            ok(
                &mut ctx,
                "op.update",
                json!({ "id": last, "changes": changes }),
            );
            let edited = time(&mut ctx);
            let replanned = ctx.session.plans_made() - planned;
            // The stages of the edited job's run.
            let loaded = load_job(
                &ctx,
                &JobSource {
                    path: None,
                    job: None,
                    session: true,
                },
            )
            .unwrap();
            let kept = std::mem::take(&mut ctx.session.plan_cache);
            let t = Instant::now();
            crate::pipeline::generate(&ctx, &loaded, None).unwrap();
            let plan_all = t.elapsed().as_secs_f64();
            ctx.session.plan_cache = kept;
            let t = Instant::now();
            let g = crate::pipeline::generate(&ctx, &loaded, None).unwrap();
            let with_kept = t.elapsed().as_secs_f64();
            let machine = crate::pipeline::machine(&ctx, &loaded).unwrap();
            let t = Instant::now();
            let (posted, _) = crate::pipeline::post_mapped(&loaded, machine, &g).unwrap();
            let (input, _) = crate::pipeline::verify_input(
                &loaded,
                machine,
                g.setup_index,
                &g.context,
                &g.parts,
                g.start,
            )
            .unwrap();
            let post = t.elapsed().as_secs_f64();
            // The operations' spans, as `pipeline::check_setup` gives them to the oracle.
            let spans = crate::pipeline::op_spans(
                &crate::pipeline::op_lines(&g.program, &posted.lines),
                &loaded.job.setups[g.setup_index].operations,
            );
            let t = Instant::now();
            let judged = crate::verified::judge(
                posted.files.into_iter().map(|f| (f.tool, f.text)).collect(),
                &input,
                &spans,
                &crate::Cancel::never(),
            )
            .unwrap();
            let oracle = t.elapsed().as_secs_f64();
            drop(judged);
            let ops = if added.is_some() {
                "rough + finish"
            } else {
                "rough"
            };
            println!(
                "{case} ({ops}): Calculate {calc:.2} s; after the edit of `{last}` {edited:.2} s \
                 ({replanned} planned); the edited run's stages: generate {plan_all:.2} s \
                 planning every operation, {with_kept:.2} s with the kept plans, post and \
                 oracle inputs {post:.2} s, oracle {oracle:.2} s"
            );
        }
    }
}

/// The operations `toolpath.plans` says the next calculation plans (M2g.3).
fn to_plan(ctx: &mut Ctx) -> Vec<String> {
    let v = ok(ctx, "toolpath.plans", json!({ "session": true }));
    v["value"]["operations"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|o| o["state"] == "to_plan")
        .map(|o| o["id"].as_str().unwrap().to_owned())
        .collect()
}

/// M2g.3: after each edit `toolpath.plans` names exactly the operations the next run plans,
/// plans nothing itself and leaves the cache as it was: all of them before the first run, none
/// after it or after a feed change, the edited one and the later ones that read the material
/// after an early edit; switching one off leaves those before it and those that do not read the
/// material held, and reports it disabled.
#[test]
fn plans_names_what_the_next_run_plans() {
    let modulated = (
        "pocket",
        json!({ "kind": { "pocket": { "feed_modulation": true } } }),
    );
    let mut ctx = plate(std::slice::from_ref(&modulated));
    tests_hook::take();
    let step = |ctx: &mut Ctx, edit: Option<(&str, Value)>| -> (Vec<String>, Vec<String>) {
        if let Some((id, changes)) = edit {
            ok(ctx, "op.update", json!({ "id": id, "changes": changes }));
        }
        let made = ctx.session.plans_made();
        let said = to_plan(ctx);
        assert_eq!(ctx.session.plans_made(), made, "toolpath.plans planned");
        assert_eq!(planned(), Vec::<String>::new());
        run(ctx).unwrap();
        (said, planned())
    };
    let (said, done) = step(&mut ctx, None);
    assert_eq!(said, ["face", "holes", "pocket", "outline"]);
    assert_eq!(said, done);
    assert_eq!(to_plan(&mut ctx), Vec::<String>::new());
    for (edit, expect) in [
        (("pocket", json!({ "feeds": { "cut": 800 } })), vec![]),
        (
            ("face", json!({ "kind": { "facing": { "angle": 90 } } })),
            vec!["face", "pocket"],
        ),
        (
            ("holes", json!({ "heights": { "bottom": -7 } })),
            vec!["holes", "pocket"],
        ),
        (("outline", json!({ "enabled": false })), vec![]),
        (("face", json!({ "enabled": false })), vec!["pocket"]),
    ] {
        let (said, done) = step(&mut ctx, Some(edit));
        assert_eq!(said, expect);
        assert_eq!(said, done);
    }
    let v = ok(&mut ctx, "toolpath.plans", json!({ "session": true }));
    assert_eq!(
        v["value"]["operations"],
        json!([
            { "id": "face", "state": "disabled" },
            { "id": "holes", "state": "held" },
            { "id": "pocket", "state": "held" },
            { "id": "outline", "state": "disabled" }
        ])
    );
}

/// The one strategy that reads the feeds (`pathcraft_strategy::reads_feed_cap`): adaptive
/// Z-level counts each move at the feed the machine runs it, the machine's `max_cut` over the
/// cut feed, so an edit of its cut feed plans it again; an edit of another operation's feed
/// plans nothing (corpus 17's rough and its foot, a waterline; the plate's pocket in
/// `plans_names_what_the_next_run_plans`).
#[test]
fn a_feed_edit_plans_adaptive_z_level_again_and_nothing_else() {
    let mut ctx = crate::corpus_tests::ctx();
    ok(
        &mut ctx,
        "job.open",
        json!({ "path": "corpus/17-hemisphere-r25/job.json" }),
    );
    for id in ["shallow", "steep"] {
        ok(&mut ctx, "op.remove", json!({ "id": id }));
    }
    // Four levels instead of thirteen: which operations plan again does not depend on how many.
    ok(
        &mut ctx,
        "op.update",
        json!({ "id": "rough", "changes": { "heights": { "step_down": 8 } } }),
    );
    tests_hook::take();
    run(&mut ctx).unwrap();
    assert_eq!(planned(), ["rough", "foot"]);
    assert_eq!(to_plan(&mut ctx), Vec::<String>::new());
    // The waterline's feed: no plan changes.
    ok(
        &mut ctx,
        "op.update",
        json!({ "id": "foot", "changes": { "feeds": { "cut": 2500 } } }),
    );
    assert_eq!(to_plan(&mut ctx), Vec::<String>::new());
    // The adaptive rough's feed: its plan changes.
    ok(
        &mut ctx,
        "op.update",
        json!({ "id": "rough", "changes": { "feeds": { "cut": 2500 } } }),
    );
    assert_eq!(to_plan(&mut ctx), ["rough"]);
    run(&mut ctx).unwrap();
    assert_eq!(planned(), ["rough"]);
}

/// M2l.3: a `job.run` reports its stages to the context's progress handle, ending in the
/// verification after every operation; the operations whose plans the cache held are named.
#[test]
fn a_run_reports_its_stages_and_the_cached_plans() {
    use crate::progress::Progress;
    use crate::progress::Stage;
    let mut ctx = plate(&[]);
    ctx.progress = Progress::new();
    run(&mut ctx).unwrap();
    tests_hook::take();
    let s = ctx.progress.get().unwrap();
    assert_eq!(s.stage, Stage::Verify);
    assert_eq!((s.step, s.steps), (5, 6));
    assert!(s.cached.is_empty(), "{s:?}");

    // A feed: no strategy reads it, so every plan comes from the cache.
    ok(
        &mut ctx,
        "op.update",
        json!({ "id": "outline", "changes": { "feeds": { "cut": 900 } } }),
    );
    ctx.progress = Progress::new();
    run(&mut ctx).unwrap();
    assert_eq!(planned(), Vec::<String>::new());
    let s = ctx.progress.get().unwrap();
    assert_eq!(s.cached, ["face", "holes", "pocket", "outline"]);
    assert_eq!(s.stage, Stage::Verify);
}
