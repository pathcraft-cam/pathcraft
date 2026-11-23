//! Nesting through the commands (M5.17): the instances of a setup's `nesting` machined by the
//! part's operations where their placements put them, judged by the oracle like any part; a job
//! without instances unchanged; instances beyond the stock refused; placements stored and
//! changed with `job.edit`.

use crate::CommandError;
use crate::Ctx;
use crate::Location;
use crate::Registry;
use crate::commands::job::example_job_with;
use crate::sha256;
use crate::tests::box_stl;
use crate::tests::ctx_with;
use crate::tests::dxf_loop;
use pathcraft_geom::Vec3;
use serde_json::Value;
use serde_json::json;

/// A tag 20 × 10 mm, drawn from its corner.
const TAG: [(f64, f64); 4] = [(0.0, 0.0), (20.0, 0.0), (20.0, 10.0), (0.0, 10.0)];

/// The docs' job (stock 100 × 60 × 21 from the job frame's zero, the origin at its top front
/// left corner, a 6 mm end mill) with the tag as its part, lying on the stock top, profiled
/// from outside 3 mm deep; `edit` changes the job.
fn tag_job(edit: impl Fn(&mut Value)) -> (Vec<(&'static str, Vec<u8>)>, Value) {
    let dxf = dxf_loop(&TAG);
    let job = example_job_with(|v| {
        v["parts"] = json!([{
            "id": "tag",
            "source": { "path": "tag.dxf", "sha256": sha256::hex(&dxf), "format": "dxf" },
            "transform": [[1, 0, 0, 0], [0, 1, 0, 0], [0, 0, 1, 21]]
        }]);
        v["setups"][0]["operations"][0]["kind"] = json!({ "profile": {} });
        v["setups"][0]["operations"][0]["heights"] = json!({ "bottom": -3.0 });
        edit(v);
    });
    (vec![("tag.dxf", dxf)], job)
}

fn instances(list: Value) -> impl Fn(&mut Value) {
    move |v| v["setups"][0]["nesting"] = json!({ "instances": list.clone() })
}

fn try_run(edit: impl Fn(&mut Value)) -> Result<Value, CommandError> {
    let (files, job) = tag_job(edit);
    let mut ctx = ctx_with(&files);
    Registry::new().invoke(&mut ctx, "job.run", json!({ "job": job }))
}

/// `job.run` on the tag job after `edit`: the output, the oracle passing without a gouge.
fn run(edit: impl Fn(&mut Value)) -> Value {
    let v = try_run(edit).unwrap_or_else(|e| panic!("{e}\n{:#?}", e.diagnostics));
    assert_eq!(v["value"]["report"]["pass"], json!(true), "{v:#}");
    assert_eq!(v["value"]["report"]["metrics"]["max_gouge_mm"], json!(0.0));
    v
}

fn text(v: &Value) -> &str {
    v["value"]["files"][0]["text"].as_str().unwrap()
}

/// The X and Y of every cutting move below the stock top (the WCS origin is the stock's top
/// front left corner, so they are job-frame X and Y).
fn cuts(text: &str) -> Vec<[f64; 2]> {
    let (mut pos, mut out) = ([0.0f64; 3], Vec::new());
    for line in text.lines() {
        let word = |c: char| {
            line.split_whitespace()
                .find_map(|w| w.strip_prefix(c).and_then(|v| v.parse::<f64>().ok()))
        };
        let next = [
            word('X').unwrap_or(pos[0]),
            word('Y').unwrap_or(pos[1]),
            word('Z').unwrap_or(pos[2]),
        ];
        let cutting = ["G1", "G2", "G3"].iter().any(|g| line.starts_with(g));
        if cutting && next[2] < 0.0 && pos[2] < 0.0 {
            out.push([next[0], next[1]]);
        }
        pos = next;
    }
    out
}

/// The box `[x0, x1, y0, y1]` around `points`.
fn extent<'a>(points: impl Iterator<Item = &'a [f64; 2]>) -> [f64; 4] {
    points.fold(
        [
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::INFINITY,
            f64::NEG_INFINITY,
        ],
        |b, p| {
            [
                b[0].min(p[0]),
                b[1].max(p[0]),
                b[2].min(p[1]),
                b[3].max(p[1]),
            ]
        },
    )
}

fn assert_extent(got: [f64; 4], want: [f64; 4]) {
    for (g, w) in got.iter().zip(want) {
        assert!((g - w).abs() < 2e-3, "{got:?} is not {want:?}");
    }
}

/// How often the program goes down into the stock: once per piece it cuts.
fn plunges(v: &Value) -> u64 {
    let mut n = 0;
    let mut down = false;
    for p in text(v).lines() {
        let z = p
            .split_whitespace()
            .find_map(|w| w.strip_prefix('Z').and_then(|z| z.parse::<f64>().ok()));
        if let Some(z) = z {
            if z < 0.0 && !down {
                n += 1;
            }
            down = z < 0.0;
        }
    }
    n
}

/// Two instances of one part are two toolpaths, each where its placement puts the part: the
/// first moved, the second turned a quarter turn and moved. The oracle judges the program
/// against both.
#[test]
fn two_instances_are_machined_where_their_placements_put_them() {
    let one = run(|_| {});
    let two = run(instances(json!([
        { "id": "tag-1", "part": "tag", "placement": { "offset": [15, 10, 0] } },
        { "id": "tag-2", "part": "tag",
          "placement": { "offset": [70, 20, 0], "rotation_deg": 90 } }
    ])));
    // The part alone: the cut runs the tool radius (3 mm) outside the tag.
    let alone = cuts(text(&one));
    assert_extent(extent(alone.iter()), [-3.0, 23.0, -3.0, 13.0]);
    let both = cuts(text(&two));
    // The first instance spans 15..35 × 10..20; the second, turned (x, y) -> (-y, x) and
    // moved, 60..70 × 20..40. Neither is cut where the part lies itself.
    let (left, right): (Vec<[f64; 2]>, Vec<[f64; 2]>) = both.iter().partition(|p| p[0] < 50.0);
    assert_extent(extent(left.iter()), [12.0, 38.0, 7.0, 23.0]);
    assert_extent(extent(right.iter()), [57.0, 73.0, 17.0, 43.0]);
    assert_eq!(plunges(&two), 2 * plunges(&one), "{}", text(&two));
    assert!(plunges(&one) > 0);
    // The oracle judged against a part derived from both instances.
    let note = two["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["code"] == json!("verify_part"))
        .unwrap_or_else(|| panic!("{:#}", two["diagnostics"]));
    assert!(
        note["message"].as_str().unwrap().contains("derived"),
        "{note}"
    );
}

/// An instance is machined exactly as the part would be with the placement in its own
/// `transform`: the same G-code, byte for byte.
#[test]
fn an_instance_is_machined_as_the_part_moved_the_same_way() {
    for (placement, transform) in [
        (
            json!({ "offset": [15, 10, 0] }),
            json!([[1, 0, 0, 15], [0, 1, 0, 10], [0, 0, 1, 21]]),
        ),
        (
            json!({ "offset": [70, 20, 0], "rotation_deg": 90 }),
            json!([[0, -1, 0, 70], [1, 0, 0, 20], [0, 0, 1, 21]]),
        ),
        (
            json!({ "offset": [40, 30, 0], "rotation_deg": -180 }),
            json!([[-1, 0, 0, 40], [0, -1, 0, 30], [0, 0, 1, 21]]),
        ),
    ] {
        let placed = run(instances(json!([
            { "id": "a", "part": "tag", "placement": placement }
        ])));
        let moved = run(|v| v["parts"][0]["transform"] = transform.clone());
        assert_eq!(text(&placed), text(&moved), "{placement}");
    }
    // A turn that is no quarter turn.
    let (sin, cos) = pathcraft_geom::m::sin_cos_deg(33.0);
    let placed = run(instances(json!([
        { "id": "a", "part": "tag", "placement": { "offset": [30, 20, 0], "rotation_deg": 33 } }
    ])));
    let moved = run(|v| {
        v["parts"][0]["transform"] = json!([[cos, -sin, 0, 30], [sin, cos, 0, 20], [0, 0, 1, 21]]);
    });
    assert_eq!(text(&placed), text(&moved));
    assert_ne!(text(&placed), text(&run(|_| {})));
}

/// D27: a job without instances gives the G-code it gave, also with nesting parameters and no
/// instance, and with one instance where the part lies.
#[test]
fn a_job_without_instances_is_machined_as_before() {
    let before = run(|_| {});
    let parameters = run(|v| {
        v["parts"][0]["nest_rotations"] = json!([0, 180]);
        v["setups"][0]["nesting"] = json!({
            "gap": 2,
            "keep_outs": [{ "name": "clamp", "shape": { "box": { "min": [90, 50, 0], "max": [100, 60, 30] } } }],
            "flaws": [{ "shape": { "box": { "min": [50, 0, 0], "max": [55, 5, 21] } } }]
        });
    });
    assert_eq!(text(&parameters), text(&before));
    let in_place = run(instances(json!([{ "id": "only", "part": "tag" }])));
    assert_eq!(text(&in_place), text(&before));
}

fn pointer(e: &CommandError) -> String {
    match &e.location {
        Some(Location::Param { pointer }) => pointer.clone(),
        other => panic!("{other:?}"),
    }
}

/// An instance that reaches beyond the stock is refused before anything is planned, at its
/// placement; one that touches the stock's edge is on it.
#[test]
fn an_instance_outside_the_stock_is_refused() {
    let outside = |placement: Value| {
        let e = try_run(instances(json!([
            { "id": "in", "part": "tag", "placement": { "offset": [10, 10, 0] } },
            { "id": "out", "part": "tag", "placement": placement }
        ])))
        .unwrap_err();
        assert_eq!(e.code, "invalid_job", "{e}");
        assert_eq!(pointer(&e), "/job/setups/0/nesting/instances/1/placement");
        assert!(
            e.message.contains("`out`") && e.message.contains("outside the stock"),
            "{e}"
        );
        e.message
    };
    // The stock is 100 × 60: 81 + 20 > 100.
    assert!(outside(json!({ "offset": [81, 10, 0] })).contains("in X"));
    assert!(outside(json!({ "offset": [10, 50.5, 0] })).contains("in Y"));
    assert!(outside(json!({ "offset": [-0.001, 10, 0] })).contains("in X"));
    // Turned a quarter turn the tag reaches 10 mm to the left of its origin.
    assert!(outside(json!({ "offset": [5, 10, 0], "rotation_deg": 90 })).contains("in X"));
    // On the edge it is on the stock (the cut then runs beside the stock, which is no error).
    try_run(instances(json!([
        { "id": "edge", "part": "tag", "placement": { "offset": [80, 50, 0] } }
    ])))
    .unwrap();
    // The other commands that read the setup's parts refuse it too.
    let (files, job) = tag_job(instances(json!([
        { "id": "out", "part": "tag", "placement": { "offset": [90, 0, 0] } }
    ])));
    let mut ctx = ctx_with(&files);
    let e = Registry::new()
        .invoke(&mut ctx, "toolpath.generate", json!({ "job": job }))
        .unwrap_err();
    assert_eq!(e.code, "invalid_job");
    assert_eq!(pointer(&e), "/job/setups/0/nesting/instances/0/placement");
}

/// The static problems of a nesting reach the commands as `invalid_job` with their pointers.
#[test]
fn job_validate_reports_the_problems_of_a_nesting() {
    let (files, job) = tag_job(|v| {
        v["parts"][0]["nest_rotations"] = json!([0, 180]);
        v["setups"][0]["nesting"] = json!({ "gap": -1, "instances": [
            { "id": "a", "part": "tag", "placement": { "rotation_deg": 90 } },
            { "id": "a", "part": "label" }
        ] });
    });
    let mut ctx = ctx_with(&files);
    let e = Registry::new()
        .invoke(&mut ctx, "job.validate", json!({ "job": job }))
        .unwrap_err();
    assert_eq!(e.code, "invalid_job");
    let found: Vec<(String, String)> = e
        .diagnostics
        .iter()
        .map(|d| {
            let at = match &d.location {
                Some(Location::Param { pointer }) => pointer.clone(),
                other => panic!("{other:?}"),
            };
            (d.code.to_owned(), at)
        })
        .collect();
    let want = [
        ("invalid_value", "/job/setups/0/nesting/gap"),
        (
            "invalid_value",
            "/job/setups/0/nesting/instances/0/placement/rotation_deg",
        ),
        ("duplicate_id", "/job/setups/0/nesting/instances/1/id"),
        (
            "unknown_reference",
            "/job/setups/0/nesting/instances/1/part",
        ),
    ];
    let want: Vec<(String, String)> = want
        .iter()
        .map(|(c, p)| ((*c).to_owned(), (*p).to_owned()))
        .collect();
    assert_eq!(found, want);
}

/// Placements are stored with one `job.edit` and machined from the session's job; a changed
/// placement is planned again, never taken from the plans the session keeps; undo takes the
/// instances away.
#[test]
fn placements_are_stored_and_changed_with_job_edit() {
    let (mut files, job) = tag_job(|_| {});
    files.push(("job.json", serde_json::to_vec(&job).unwrap()));
    let mut ctx = ctx_with(&files);
    let r = Registry::new();
    let call = |ctx: &mut Ctx, id: &str, params: Value| {
        r.invoke(ctx, id, params)
            .unwrap_or_else(|e| panic!("{id}: {e}\n{:#?}", e.diagnostics))
    };
    call(&mut ctx, "job.open", json!({ "path": "job.json" }));
    let plain = call(&mut ctx, "job.run", json!({ "session": true }));
    let v = call(
        &mut ctx,
        "job.edit",
        json!({ "patch": [{ "op": "add", "path": "/setups/0/nesting", "value": {
            "gap": 1,
            "instances": [
                { "id": "tag-1", "part": "tag", "placement": { "offset": [15, 10, 0] } },
                { "id": "tag-2", "part": "tag", "placement": { "offset": [60, 10, 0] } }
            ]
        } }] }),
    );
    assert_eq!(v["value"]["changed"], json!(["/setups/0/nesting"]));
    let nested = call(&mut ctx, "job.run", json!({ "session": true }));
    assert_eq!(nested["value"]["report"]["pass"], json!(true));
    let (left, right): (Vec<[f64; 2]>, Vec<[f64; 2]>) =
        cuts(text(&nested)).iter().partition(|p| p[0] < 47.5);
    assert_extent(extent(left.iter()), [12.0, 38.0, 7.0, 23.0]);
    assert_extent(extent(right.iter()), [57.0, 83.0, 7.0, 23.0]);

    // One placement changed: the same operation, part and stock, another program.
    let v = call(
        &mut ctx,
        "job.edit",
        json!({ "patch": [{ "op": "replace",
            "path": "/setups/0/nesting/instances/1/placement",
            "value": { "offset": [70, 40, 0], "rotation_deg": 180 } }] }),
    );
    assert_eq!(
        v["value"]["changed"],
        json!([
            "/setups/0/nesting/instances/1/placement/offset/0",
            "/setups/0/nesting/instances/1/placement/offset/1",
            "/setups/0/nesting/instances/1/placement/rotation_deg"
        ])
    );
    let moved = call(&mut ctx, "job.run", json!({ "session": true }));
    let (_, right): (Vec<[f64; 2]>, Vec<[f64; 2]>) =
        cuts(text(&moved)).iter().partition(|p| p[0] < 42.5);
    // Half a turn about the origin and the move: 50..70 × 30..40.
    assert_extent(extent(right.iter()), [47.0, 73.0, 27.0, 43.0]);
    // The stored job gives the same program in a fresh session (architecture §10).
    let stored = call(&mut ctx, "job.get", json!({}))["value"]["job"].clone();
    let mut fresh = ctx_with(&files);
    let again = call(&mut fresh, "job.run", json!({ "job": stored }));
    assert_eq!(text(&again), text(&moved));

    // A rejected edit changes nothing: a turn the part does not allow.
    call(
        &mut ctx,
        "job.edit",
        json!({ "patch": [{ "op": "add", "path": "/parts/0/nest_rotations", "value": [0, 180] }] }),
    );
    let e = r
        .invoke(
            &mut ctx,
            "job.edit",
            // `add`: a turn of 0 is the default and so not in the job as `job.get` shows it.
            json!({ "patch": [{ "op": "add",
                "path": "/setups/0/nesting/instances/0/placement/rotation_deg", "value": 90 }] }),
        )
        .unwrap_err();
    assert_eq!(e.code, "invalid_job");
    call(&mut ctx, "job.undo", json!({}));
    call(&mut ctx, "job.undo", json!({}));
    call(&mut ctx, "job.undo", json!({}));
    let back = call(&mut ctx, "job.run", json!({ "session": true }));
    assert_eq!(text(&back), text(&plain));
}

/// Instances of a 3D part: the solids together are the part the operation machines and the
/// oracle judges against. Two blocks 20 × 20 × 10 on a sheet, a raster over both.
#[test]
fn instances_of_a_solid_are_machined_and_judged_together() {
    let stl = box_stl(Vec3::new(0.0, 0.0, 0.0), Vec3::new(20.0, 20.0, 10.0));
    let job = crate::zlevel_tests::mesh_job(
        &stl,
        [0.0, 0.0, 0.0],
        [100.0, 60.0, 12.0],
        json!({ "kind": "ball", "d": 6 }),
        json!([{
            "id": "finish", "tool": "finisher",
            "kind": { "dropcutter": { "stepover": 3 } },
            "heights": { "bottom": -4 },
            "feeds": { "rpm": 18000, "cut": 600, "plunge": 300 }
        }]),
    );
    let nested = {
        let mut v = job.clone();
        v["setups"][0]["nesting"] = json!({ "instances": [
            { "id": "b-1", "part": "block", "placement": { "offset": [10, 10, 0] } },
            { "id": "b-2", "part": "block",
              "placement": { "offset": [80, 30, 0], "rotation_deg": 90 } }
        ] });
        v
    };
    let c = crate::zlevel_tests::check(stl, nested);
    crate::zlevel_tests::assert_passes(c.judged.report());
    // The verified part is both blocks: 24 triangles, spanning both placements (WCS = job
    // frame in X and Y; the second block turned spans 60..80 × 30..50).
    assert_eq!(c.input.part.triangle_count(), 24);
    let b = c.input.part.bbox();
    assert_eq!(
        (b.min.x, b.max.x, b.min.y, b.max.y),
        (10.0, 80.0, 10.0, 50.0)
    );
    // The tip rides 2 mm below the stock top on the blocks (their tops, z = 10 of 12) and
    // goes down to the bottom of -4 away from them: every raised tip lies over an instance
    // (within the ball's radius of it), none where the part lies itself.
    let tips: Vec<Vec3> = crate::zlevel_tests::cut_runs(&c.generated.program)
        .into_iter()
        .flatten()
        .collect();
    let blocks = [[10.0, 30.0, 10.0, 30.0], [60.0, 80.0, 30.0, 50.0]];
    let within = |p: &Vec3, b: &[f64; 4], grow: f64| {
        p.x >= b[0] - grow && p.x <= b[1] + grow && p.y >= b[2] - grow && p.y <= b[3] + grow
    };
    for b in &blocks {
        let on_top = tips
            .iter()
            .filter(|p| within(p, b, 0.0) && (p.z + 2.0).abs() < 1e-6)
            .count();
        assert!(on_top >= 4, "{on_top} tips on the block {b:?}");
    }
    let highest = tips.iter().map(|p| p.z).fold(f64::NEG_INFINITY, f64::max);
    assert!((highest + 2.0).abs() < 1e-6, "{highest}");
    let lowest = tips.iter().map(|p| p.z).fold(f64::INFINITY, f64::min);
    assert!((lowest + 4.0).abs() < 1e-6, "{lowest}");
    for p in tips.iter().filter(|p| p.z > -4.0 + 1e-6) {
        assert!(blocks.iter().any(|b| within(p, b, 3.01)), "{p:?}");
    }
}

/// `view.scene` shows a setup's instances where they are placed, on the stock or not.
#[test]
fn the_scene_shows_the_instances() {
    let (files, job) = tag_job(instances(json!([
        { "id": "a", "part": "tag", "placement": { "offset": [15, 10, 0] } },
        { "id": "b", "part": "tag", "placement": { "offset": [95, 10, 0], "rotation_deg": 90 } }
    ])));
    let mut ctx = ctx_with(&files);
    let v = Registry::new()
        .invoke(&mut ctx, "view.scene", json!({ "job": job }))
        .unwrap_or_else(|e| panic!("{e}"));
    let part = &v["value"]["parts"][0];
    assert_eq!(part["id"], json!("tag"));
    // Two curves, one per instance.
    assert_eq!(part["curve_lines"].as_array().unwrap().len(), 2, "{part:#}");
    // In the workpiece frame (the origin on the stock top): 15..95 × 10..30.
    assert_eq!(part["bbox"]["min"], json!([15.0, 10.0, 0.0]));
    assert_eq!(part["bbox"]["max"], json!([95.0, 30.0, 0.0]));
}

/// `op.region` shows the area an operation cuts on every instance.
#[test]
fn the_cut_area_covers_every_instance() {
    let (files, job) = tag_job(instances(json!([
        { "id": "a", "part": "tag", "placement": { "offset": [15, 10, 0] } },
        { "id": "b", "part": "tag", "placement": { "offset": [70, 20, 0], "rotation_deg": 90 } }
    ])));
    let mut pocket = job["setups"][0]["operations"][0].clone();
    pocket["kind"] = json!({ "pocket": {} });
    let mut ctx = ctx_with(&files);
    let v = Registry::new()
        .invoke(&mut ctx, "op.region", json!({ "job": job, "op": pocket }))
        .unwrap_or_else(|e| panic!("{e}"));
    let areas = v["value"]["areas"].as_array().unwrap();
    assert_eq!(areas.len(), 2, "{v:#}");
    let xs = |ring: &Value| -> [f64; 2] {
        let xs: Vec<f64> = ring
            .as_array()
            .unwrap()
            .iter()
            .map(|p| p[0].as_f64().unwrap())
            .collect();
        [
            xs.iter().copied().fold(f64::INFINITY, f64::min),
            xs.iter().copied().fold(f64::NEG_INFINITY, f64::max),
        ]
    };
    // Within the strategies' wall margin (0.001 mm) of the instances.
    for (area, want) in areas.iter().zip([[15.0, 35.0], [60.0, 70.0]]) {
        let got = xs(&area["outer"]);
        assert!(
            (got[0] - want[0]).abs() < 2e-3 && (got[1] - want[1]).abs() < 2e-3,
            "{got:?} is not {want:?}"
        );
    }
}
