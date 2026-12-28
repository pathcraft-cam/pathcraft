//! `job.nest` (M5.19): instances packed onto the stock apart by the separation, clear of
//! fixtures, keep-outs and flaws, stored as one undo step; parts that do not fit named; the
//! nested job machined and verified; hand-placed layouts checked by `job.run`.

use crate::CommandError;
use crate::Ctx;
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

/// The docs' job (a 6 mm end mill, the stock from the job frame's zero, 21 high) with the tag as
/// its part on the stock top, profiled from outside 3 mm deep, the stock `w` × `h`; `edit`
/// changes the job.
fn tag_job(w: f64, h: f64, edit: impl Fn(&mut Value)) -> (Vec<(&'static str, Vec<u8>)>, Value) {
    let dxf = dxf_loop(&TAG);
    let job = example_job_with(|v| {
        v["parts"] = json!([{
            "id": "tag",
            "source": { "path": "tag.dxf", "sha256": sha256::hex(&dxf), "format": "dxf" },
            "transform": [[1, 0, 0, 0], [0, 1, 0, 0], [0, 0, 1, 21]]
        }]);
        v["setups"][0]["stock"]["shape"]["box"] = json!({ "min": [0, 0, 0], "max": [w, h, 21] });
        v["setups"][0]["operations"][0]["kind"] = json!({ "profile": {} });
        v["setups"][0]["operations"][0]["heights"] = json!({ "bottom": -3.0 });
        edit(v);
    });
    (vec![("tag.dxf", dxf)], job)
}

/// A session with `job` open.
fn open(files: &[(&str, Vec<u8>)], job: &Value) -> Ctx {
    let mut ctx = ctx_with(files);
    Registry::new()
        .invoke(&mut ctx, "job.open", json!({ "job": job }))
        .unwrap();
    ctx
}

fn nest(ctx: &mut Ctx, params: Value) -> Result<Value, CommandError> {
    Registry::new().invoke(ctx, "job.nest", params)
}

fn get(ctx: &mut Ctx) -> Value {
    Registry::new().invoke(ctx, "job.get", json!({})).unwrap()["value"].clone()
}

/// The axis-aligned boxes `[x0, y0, x1, y1]` of rectangles `w` × `h` drawn from their corner at
/// the instances' placements (quarter turns only).
fn boxes(instances: &Value, w: f64, h: f64) -> Vec<[f64; 4]> {
    instances
        .as_array()
        .unwrap()
        .iter()
        .map(|i| {
            let p = &i["placement"];
            let off = |k: usize| p["offset"][k].as_f64().unwrap_or(0.0);
            let deg = p["rotation_deg"].as_f64().unwrap_or(0.0);
            let (s, c) = pathcraft_geom::m::sin_cos_deg(deg);
            let corners = [(0.0, 0.0), (w, 0.0), (w, h), (0.0, h)]
                .map(|(x, y)| (c * x - s * y + off(0), s * x + c * y + off(1)));
            let xs = corners.map(|q| q.0);
            let ys = corners.map(|q| q.1);
            [
                xs.iter().copied().fold(f64::INFINITY, f64::min),
                ys.iter().copied().fold(f64::INFINITY, f64::min),
                xs.iter().copied().fold(f64::NEG_INFINITY, f64::max),
                ys.iter().copied().fold(f64::NEG_INFINITY, f64::max),
            ]
        })
        .collect()
}

/// The distance between two axis-aligned boxes (0 when they touch or overlap).
fn box_gap(a: [f64; 4], b: [f64; 4]) -> f64 {
    let dx = (b[0] - a[2]).max(a[0] - b[2]).max(0.0);
    let dy = (b[1] - a[3]).max(a[1] - b[3]).max(0.0);
    (dx * dx + dy * dy).sqrt()
}

/// Every box on the stock `w` × `h` and every two boxes at least `sep` apart.
fn assert_layout(b: &[[f64; 4]], w: f64, h: f64, sep: f64) {
    for (i, x) in b.iter().enumerate() {
        assert!(
            x[0] >= 0.0 && x[1] >= 0.0 && x[2] <= w && x[3] <= h,
            "{i}: {x:?}"
        );
        for (j, y) in b.iter().enumerate().skip(i + 1) {
            let g = box_gap(*x, *y);
            assert!(g >= sep, "{i} and {j} are {g} mm apart: {x:?} {y:?}");
        }
    }
}

#[test]
fn rectangles_that_fit_are_packed_and_stored() {
    let (files, job) = tag_job(100.0, 60.0, |_| {});
    let mut ctx = open(&files, &job);
    let v = nest(
        &mut ctx,
        json!({ "session": true, "parts": [{ "part": "tag", "copies": 6 }] }),
    )
    .unwrap_or_else(|e| panic!("{e} {:#?}", e.diagnostics));
    let out = &v["value"];
    assert_eq!(out["separation"], json!(6.0));
    assert_eq!(out["tool_diameter"], json!(6.0));
    assert_eq!(out["instances"].as_array().unwrap().len(), 6);
    let ids: Vec<&str> = out["instances"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["tag-1", "tag-2", "tag-3", "tag-4", "tag-5", "tag-6"]);
    assert_layout(&boxes(&out["instances"], 20.0, 10.0), 100.0, 60.0, 6.0);
    assert!(out["min_gap"].as_f64().unwrap() >= 6.0, "{out:#}");
    // One undo step, and the job holds what the result says.
    assert_eq!(out["edit"]["undo"], json!(1));
    let job = get(&mut ctx)["job"].clone();
    assert_eq!(job["setups"][0]["nesting"]["instances"], out["instances"]);
    for i in out["instances"].as_array().unwrap() {
        assert_eq!(i["placement"]["offset"][2], json!(0.0));
        let r = i["placement"]["rotation_deg"].as_f64().unwrap_or(0.0);
        assert!([0.0, 90.0, 180.0, 270.0].contains(&r), "{r}");
    }
}

/// A part 80 mm long goes on a stock 40 mm wide and 100 mm long only turned.
#[test]
fn a_turn_makes_a_part_fit() {
    let long = dxf_loop(&[(0.0, 0.0), (80.0, 0.0), (80.0, 10.0), (0.0, 10.0)]);
    let (_, job) = tag_job(40.0, 100.0, |v| {
        v["parts"][0]["source"]["sha256"] = json!(sha256::hex(&long));
    });
    let files = vec![("tag.dxf", long)];
    let mut ctx = open(&files, &job);
    let v = nest(&mut ctx, json!({ "session": true })).unwrap();
    let inst = &v["value"]["instances"][0];
    let r = inst["placement"]["rotation_deg"].as_f64().unwrap();
    assert!(r == 90.0 || r == 270.0, "{inst}");
    assert_layout(
        &boxes(&v["value"]["instances"], 80.0, 10.0),
        40.0,
        100.0,
        6.0,
    );

    // Held to its turns, it is larger than the stock: named, nothing stored.
    let (_, job) = tag_job(40.0, 100.0, |v| {
        v["parts"][0]["source"]["sha256"] = json!(sha256::hex(&files[0].1));
        v["parts"][0]["nest_rotations"] = json!([0, 180]);
    });
    let mut ctx = open(&files, &job);
    let e = nest(&mut ctx, json!({ "session": true })).unwrap_err();
    assert_eq!(e.code, "does_not_fit");
    assert!(e.message.contains("`tag-1` (part `tag`)"), "{e}");
    assert!(e.message.contains("larger than the stock"), "{e}");
    assert_eq!(get(&mut ctx)["undo"], json!([]));
}

#[test]
fn instances_that_do_not_fit_are_named_and_nothing_is_stored() {
    let (files, job) = tag_job(60.0, 40.0, |_| {});
    let mut ctx = open(&files, &job);
    let e = nest(
        &mut ctx,
        json!({ "session": true, "parts": [{ "part": "tag", "copies": 12 }], "budget": 2 }),
    )
    .unwrap_err();
    assert_eq!(e.code, "does_not_fit", "{e}");
    assert!(e.message.contains("in 2 attempts"), "{e}");
    assert!(!e.diagnostics.is_empty());
    for d in &e.diagnostics {
        assert_eq!(d.code, "does_not_fit");
        assert!(d.message.contains("(part `tag`)"), "{}", d.message);
    }
    assert!(get(&mut ctx)["job"]["setups"][0].get("nesting").is_none());
}

/// A keep-out across the middle of the stock, a flaw and a clamp: every instance keeps the
/// separation from each.
#[test]
fn keep_outs_flaws_and_fixtures_are_kept_clear() {
    let (files, job) = tag_job(120.0, 60.0, |v| {
        v["setups"][0]["fixtures"] = json!([
            { "name": "clamp", "shape": { "box": { "min": [0, 45, 21], "max": [30, 60, 30] } } }
        ]);
        v["setups"][0]["nesting"] = json!({
            "keep_outs": [{ "name": "middle", "shape": { "box": { "min": [50, 0, 0], "max": [70, 60, 21] } } }],
            "flaws": [{ "name": "knot", "shape": { "box": { "min": [95, 25, 0], "max": [100, 30, 21] } } }]
        });
    });
    let mut ctx = open(&files, &job);
    let v = nest(
        &mut ctx,
        json!({ "session": true, "parts": [{ "part": "tag", "copies": 4 }] }),
    )
    .unwrap_or_else(|e| panic!("{e} {:#?}", e.diagnostics));
    let b = boxes(&v["value"]["instances"], 20.0, 10.0);
    assert_layout(&b, 120.0, 60.0, 6.0);
    let holes = [
        [0.0, 45.0, 30.0, 60.0],
        [50.0, 0.0, 70.0, 60.0],
        [95.0, 25.0, 100.0, 30.0],
    ];
    for x in &b {
        for h in &holes {
            assert!(box_gap(*x, *h) >= 6.0, "{x:?} is near {h:?}");
        }
    }
    // The keep-outs and flaws stay as they were.
    let n = &get(&mut ctx)["job"]["setups"][0]["nesting"];
    assert_eq!(n["keep_outs"][0]["name"], json!("middle"));
    assert_eq!(n["flaws"][0]["name"], json!("knot"));
}

/// The gap adds to the tool diameter: 6 + 4 mm between the tags' material, measured on the
/// stored placements.
#[test]
fn the_gap_is_kept_on_top_of_the_tool() {
    let (files, job) = tag_job(100.0, 80.0, |v| {
        v["setups"][0]["nesting"] = json!({ "gap": 4 });
    });
    let mut ctx = open(&files, &job);
    let v = nest(
        &mut ctx,
        json!({ "session": true, "parts": [{ "part": "tag", "copies": 8 }] }),
    )
    .unwrap_or_else(|e| panic!("{e} {:#?}", e.diagnostics));
    assert_eq!(v["value"]["separation"], json!(10.0));
    assert_layout(
        &boxes(&v["value"]["instances"], 20.0, 10.0),
        100.0,
        80.0,
        10.0,
    );
    // Packed, not spread: some pair comes within a millimetre of the separation.
    let min = v["value"]["min_gap"].as_f64().unwrap();
    assert!((10.0..11.0).contains(&min), "{min}");
}

/// A drawing with a hole (a frame, the hole filled for packing) and a mesh part (a box,
/// its silhouette) nest together; the nested job runs, and the oracle passes without a gouge
/// in any part.
#[test]
fn a_drawing_with_a_hole_and_a_mesh_part_nest_and_run() {
    // A 30 × 30 frame with a 10 × 10 window.
    let mut t = String::from(
        "0\nSECTION\n2\nHEADER\n9\n$INSUNITS\n70\n4\n0\nENDSEC\n0\nSECTION\n2\nENTITIES\n",
    );
    for ring in [
        [(0.0, 0.0), (30.0, 0.0), (30.0, 30.0), (0.0, 30.0)],
        [(10.0, 10.0), (20.0, 10.0), (20.0, 20.0), (10.0, 20.0)],
    ] {
        t += "0\nLWPOLYLINE\n8\n0\n90\n4\n70\n1\n";
        for (x, y) in ring {
            t += &format!("10\n{x}\n20\n{y}\n");
        }
    }
    t += "0\nENDSEC\n0\nEOF\n";
    let frame = t.into_bytes();
    let stl = box_stl(Vec3::new(0.0, 0.0, 0.0), Vec3::new(25.0, 15.0, 21.0));
    let job = example_job_with(|v| {
        v["parts"] = json!([
            { "id": "frame",
              "source": { "path": "frame.dxf", "sha256": sha256::hex(&frame), "format": "dxf" },
              "transform": [[1, 0, 0, 0], [0, 1, 0, 0], [0, 0, 1, 21]] },
            { "id": "block",
              "source": { "path": "block.stl", "sha256": sha256::hex(&stl), "format": "stl" } }
        ]);
        v["setups"][0]["stock"]["shape"]["box"] = json!({ "min": [0, 0, 0], "max": [120, 80, 21] });
        v["setups"][0]["operations"] = json!([
            { "id": "op-1", "tool": "flat6", "kind": { "profile": {} },
              "geometry": { "part": "frame" },
              "feeds": { "rpm": 18000, "cut": 1200, "plunge": 300 }, "heights": { "bottom": -3 } },
        ]);
    });
    let files = vec![("frame.dxf", frame), ("block.stl", stl)];
    let mut ctx = open(&files, &job);
    let v = nest(
        &mut ctx,
        json!({ "session": true, "parts": [
            { "part": "frame", "copies": 2 }, { "part": "block", "copies": 2 }
        ] }),
    )
    .unwrap_or_else(|e| panic!("{e} {:#?}", e.diagnostics));
    let inst = v["value"]["instances"].as_array().unwrap();
    let parts: Vec<&str> = inst.iter().map(|i| i["part"].as_str().unwrap()).collect();
    assert_eq!(parts, ["frame", "frame", "block", "block"]);
    let mut b = boxes(&json!(inst[..2]), 30.0, 30.0);
    b.extend(boxes(&json!(inst[2..]), 25.0, 15.0));
    assert_layout(&b, 120.0, 80.0, 6.0);

    // Machine the frames only; the oracle judges the program against both placed frames.
    let run = Registry::new()
        .invoke(&mut ctx, "job.run", json!({ "session": true }))
        .unwrap_or_else(|e| panic!("{e} {:#?}", e.diagnostics));
    assert_eq!(run["value"]["report"]["pass"], json!(true), "{run:#}");
    assert_eq!(
        run["value"]["report"]["metrics"]["max_gouge_mm"],
        json!(0.0)
    );
    assert!(
        !run["diagnostics"].to_string().contains("nest_layout"),
        "{:#}",
        run["diagnostics"]
    );
}

/// A part of two rails 40 mm apart on a stock it fills: the tag goes between the rails (the
/// rails are joined by a bridge, not by their convex hull, which would leave it no room), the
/// same on 1 and 8 threads, and the job runs and verifies.
#[test]
fn a_part_is_nested_between_the_pieces_of_another() {
    let mut t = String::from(
        "0\nSECTION\n2\nHEADER\n9\n$INSUNITS\n70\n4\n0\nENDSEC\n0\nSECTION\n2\nENTITIES\n",
    );
    for ring in [
        [(0.0, 0.0), (10.0, 0.0), (10.0, 60.0), (0.0, 60.0)],
        [(50.0, 0.0), (60.0, 0.0), (60.0, 60.0), (50.0, 60.0)],
    ] {
        t += "0\nLWPOLYLINE\n8\n0\n90\n4\n70\n1\n";
        for (x, y) in ring {
            t += &format!("10\n{x}\n20\n{y}\n");
        }
    }
    t += "0\nENDSEC\n0\nEOF\n";
    let rails = t.into_bytes();
    let (mut files, job) = tag_job(62.0, 62.0, |v| {
        let mut part = v["parts"][0].clone();
        part["id"] = json!("rails");
        part["source"]["path"] = json!("rails.dxf");
        part["source"]["sha256"] = json!(sha256::hex(&rails));
        part["nest_rotations"] = json!([0]);
        v["parts"].as_array_mut().unwrap().push(part);
        let mut op = v["setups"][0]["operations"][0].clone();
        op["id"] = json!("op-rails");
        op["geometry"] = json!({ "part": "rails" });
        v["setups"][0]["operations"][0]["geometry"] = json!({ "part": "tag" });
        v["setups"][0]["operations"]
            .as_array_mut()
            .unwrap()
            .push(op);
    });
    files.push(("rails.dxf", rails));
    let both = || {
        let mut ctx = open(&files, &job);
        let v = nest(&mut ctx, json!({ "session": true, "seed": 3 }))
            .unwrap_or_else(|e| panic!("{e} {:#?}", e.diagnostics));
        let run = Registry::new()
            .invoke(&mut ctx, "job.run", json!({ "session": true }))
            .unwrap_or_else(|e| panic!("{e} {:#?}", e.diagnostics));
        (v["value"].clone(), run)
    };
    let (out, run) = pathcraft_strategy::par::with_threads(1, both).unwrap();
    let (eight, _) = pathcraft_strategy::par::with_threads(8, both).unwrap();
    assert_eq!(out["instances"], eight["instances"]);
    assert_eq!(out["separation"], json!(6.0));
    let inst = out["instances"].as_array().unwrap();
    let by = |part: &str| {
        let i = inst.iter().find(|i| i["part"] == json!(part)).unwrap();
        json!([i])
    };
    let rails = boxes(&by("rails"), 60.0, 60.0)[0];
    let tag = boxes(&by("tag"), 20.0, 10.0)[0];
    assert!(rails[0] >= 0.0 && rails[1] >= 0.0 && rails[2] <= 62.0 && rails[3] <= 62.0);
    // Between the rails, the separation from each, and within their length.
    assert!(
        tag[0] >= rails[0] + 16.0 && tag[2] <= rails[0] + 44.0,
        "{tag:?} {rails:?}"
    );
    assert!(
        tag[1] >= rails[1] && tag[3] <= rails[3],
        "{tag:?} {rails:?}"
    );
    assert!(out["min_gap"].as_f64().unwrap() >= 6.0, "{out:#}");

    assert_eq!(run["value"]["report"]["pass"], json!(true), "{run:#}");
    assert_eq!(
        run["value"]["report"]["metrics"]["max_gouge_mm"],
        json!(0.0)
    );
    assert!(!run["diagnostics"].to_string().contains("nest_layout"));
}

/// `job.run` after nesting: every instance profiled, the oracle passes with no gouge, and the
/// layout check has nothing to say.
#[test]
fn the_nested_job_runs_and_verifies() {
    let (files, job) = tag_job(100.0, 60.0, |_| {});
    let mut ctx = open(&files, &job);
    nest(
        &mut ctx,
        json!({ "session": true, "parts": [{ "part": "tag", "copies": 5 }] }),
    )
    .unwrap();
    let run = Registry::new()
        .invoke(&mut ctx, "job.run", json!({ "session": true }))
        .unwrap_or_else(|e| panic!("{e} {:#?}", e.diagnostics));
    assert_eq!(run["value"]["report"]["pass"], json!(true), "{run:#}");
    assert_eq!(
        run["value"]["report"]["metrics"]["max_gouge_mm"],
        json!(0.0)
    );
    assert!(!run["diagnostics"].to_string().contains("nest_layout"));
}

/// The same job, seed and budget give the same placements bit for bit; nesting the nested job
/// again (the default seed comes from the problem, not the placements) changes nothing.
#[test]
fn nesting_is_repeatable() {
    let (files, job) = tag_job(100.0, 60.0, |v| {
        v["parts"][0]["nest_rotations"] = json!([0, 90, 180, 270, 33]);
    });
    let params = json!({ "session": true, "parts": [{ "part": "tag", "copies": 7 }] });
    let mut a = open(&files, &job);
    let mut b = open(&files, &job);
    let va = nest(&mut a, params.clone()).unwrap();
    let vb = nest(&mut b, params.clone()).unwrap();
    assert_eq!(va["value"]["instances"], vb["value"]["instances"]);
    assert_eq!(va["value"]["seed"], vb["value"]["seed"]);
    let again = nest(&mut a, json!({ "session": true })).unwrap();
    assert_eq!(again["value"]["instances"], va["value"]["instances"]);
    assert_eq!(again["value"]["edit"]["changed"], json!([]));
    assert!(again["diagnostics"].to_string().contains("no_change"));
    // Another seed is another search.
    let other = nest(&mut b, json!({ "session": true, "seed": 12345 })).unwrap();
    assert_eq!(other["value"]["seed"], json!(12345));
    // An inline job comes back nested, the same way.
    let inline = nest(
        &mut ctx_with(&files),
        json!({ "job": job, "parts": [{ "part": "tag", "copies": 7 }] }),
    )
    .unwrap();
    assert_eq!(
        inline["value"]["job"]["setups"][0]["nesting"]["instances"],
        va["value"]["instances"]
    );
    assert!(inline["value"].get("edit").is_none());
}

#[test]
fn job_undo_takes_the_whole_nest_back() {
    let (files, job) = tag_job(100.0, 60.0, |_| {});
    let mut ctx = open(&files, &job);
    let before = get(&mut ctx)["job"].clone();
    let v = nest(
        &mut ctx,
        json!({ "session": true, "parts": [{ "part": "tag", "copies": 3 }] }),
    )
    .unwrap();
    assert_eq!(v["value"]["edit"]["changed"], json!(["/setups/0/nesting"]));
    let r = Registry::new();
    let u = r.invoke(&mut ctx, "job.undo", json!({})).unwrap();
    assert_eq!(u["value"]["undo"], json!(0));
    assert_eq!(get(&mut ctx)["job"], before);
    r.invoke(&mut ctx, "job.redo", json!({})).unwrap();
    assert_eq!(
        get(&mut ctx)["job"]["setups"][0]["nesting"]["instances"],
        v["value"]["instances"]
    );
}

#[test]
fn bad_parameters_are_refused() {
    let (files, job) = tag_job(100.0, 60.0, |_| {});
    let err = |params: Value| {
        let mut ctx = open(&files, &job);
        let mut p = params;
        p["session"] = json!(true);
        let e = nest(&mut ctx, p).unwrap_err();
        assert!(get(&mut ctx)["undo"].as_array().unwrap().is_empty());
        e
    };
    for (params, code, at) in [
        (json!({ "budget": 0 }), "invalid_params", "/budget"),
        (json!({ "budget": 1001 }), "invalid_params", "/budget"),
        (json!({ "separation": -1 }), "invalid_params", "/separation"),
        (
            json!({ "separation": 1e9 }),
            "invalid_params",
            "/separation",
        ),
        (json!({ "parts": [] }), "invalid_params", "/parts"),
        // No copy of the only part: nothing to nest.
        (
            json!({ "parts": [{ "part": "tag", "copies": 0 }] }),
            "invalid_params",
            "/parts",
        ),
        // Below the tool's diameter a profile would cut into the neighbour.
        (json!({ "separation": 2 }), "invalid_params", "/separation"),
        (
            json!({ "parts": [{ "part": "tag", "copies": 5000 }] }),
            "invalid_params",
            "/parts/0/copies",
        ),
        (
            json!({ "parts": [{ "part": "tag", "copies": 1 }, { "part": "tag", "copies": 2 }] }),
            "invalid_params",
            "/parts/1/part",
        ),
        (
            json!({ "parts": [{ "part": "lid", "copies": 1 }] }),
            "unknown_reference",
            "/parts/0/part",
        ),
        (json!({ "setup": "bottom" }), "unknown_reference", "/setup"),
        (json!({ "gap": -1 }), "invalid_params", "/gap"),
        (json!({ "gap": 1e9 }), "invalid_params", "/gap"),
        (
            json!({ "parts": [{ "part": "tag", "copies": 1, "rotations": [] }] }),
            "invalid_params",
            "/parts/0/rotations",
        ),
        (
            json!({ "parts": [{ "part": "tag", "copies": 1, "rotations": vec![0.0; 361] }] }),
            "invalid_params",
            "/parts/0/rotations",
        ),
    ] {
        let e = err(params.clone());
        assert_eq!(e.code, code, "{params}: {e}");
        assert_eq!(
            e.location,
            Some(crate::Location::Param { pointer: at.into() }),
            "{params}"
        );
    }
    // Garbage types are parse errors of the params.
    assert_eq!(err(json!({ "budget": "many" })).code, "invalid_params");
    assert_eq!(err(json!({ "seed": -3 })).code, "invalid_params");

    // No operation gives a tool: the separation must be given.
    let (files2, bare) = tag_job(100.0, 60.0, |v| v["setups"][0]["operations"] = json!([]));
    let mut ctx = open(&files2, &bare);
    let e = nest(
        &mut ctx,
        json!({ "session": true, "parts": [{ "part": "tag", "copies": 2 }] }),
    )
    .unwrap_err();
    assert_eq!(e.code, "invalid_params");
    let ok = nest(
        &mut ctx,
        json!({ "session": true, "parts": [{ "part": "tag", "copies": 2 }], "separation": 3 }),
    )
    .unwrap();
    assert_eq!(ok["value"]["separation"], json!(3.0));
    // Nothing to nest at all.
    let e = nest(&mut ctx_with(&files2), json!({ "job": bare })).unwrap_err();
    assert_eq!(e.code, "invalid_params");

    // A separation at least the tool's but below the tool's plus the gap is allowed with a
    // warning.
    let mut ctx = open(&files, &job);
    let v = nest(
        &mut ctx,
        json!({ "session": true, "separation": 7, "gap": 3 }),
    )
    .unwrap();
    assert!(
        v["diagnostics"].to_string().contains("nest_layout"),
        "{v:#}"
    );

    // A stock that is no box.
    let (_, from_part) = tag_job(100.0, 60.0, |v| {
        v["setups"][0]["stock"]["shape"] = json!({ "from_part": { "part": "tag", "offset": 5 } });
    });
    let e = nest(&mut ctx_with(&files), json!({ "job": from_part })).unwrap_err();
    assert_eq!(e.code, "unsupported", "{e}");

    // A changed part file.
    let (_, changed) = tag_job(100.0, 60.0, |v| {
        v["parts"][0]["source"]["sha256"] = json!("0".repeat(64));
    });
    let e = nest(&mut ctx_with(&files), json!({ "job": changed })).unwrap_err();
    assert_eq!(e.code, "part_changed");

    // Cancelled before anything is stored.
    let mut ctx = open(&files, &job);
    ctx.cancel = pathcraft_geom::Cancel::after(3);
    let e = nest(
        &mut ctx,
        json!({ "session": true, "parts": [{ "part": "tag", "copies": 3 }] }),
    )
    .unwrap_err();
    assert_eq!(e.code, "cancelled");
    ctx.cancel = pathcraft_geom::Cancel::never();
    assert!(get(&mut ctx)["undo"].as_array().unwrap().is_empty());
}

/// Hand-placed instances that come closer than the separation: `job.run` warns at the
/// instance's placement when they are at least the tool's diameter apart; one in another's hole is
/// `unsupported`.
#[test]
fn job_run_checks_hand_placed_layouts() {
    // 8 mm apart; the separation is 6 + 5 = 11.
    let (files, job) = tag_job(100.0, 60.0, |v| {
        v["setups"][0]["nesting"] = json!({ "gap": 5, "instances": [
            { "id": "a", "part": "tag", "placement": { "offset": [10, 10, 0] } },
            { "id": "b", "part": "tag", "placement": { "offset": [38, 10, 0] } }
        ] });
    });
    let mut ctx = ctx_with(&files);
    let v = Registry::new()
        .invoke(&mut ctx, "job.run", json!({ "job": job }))
        .unwrap_or_else(|e| panic!("{e} {:#?}", e.diagnostics));
    let warn: Vec<&Value> = v["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|d| d["code"] == json!("nest_layout"))
        .collect();
    assert_eq!(warn.len(), 1, "{:#}", v["diagnostics"]);
    let msg = warn[0]["message"].as_str().unwrap();
    assert!(
        msg.contains("instance `a`") && msg.contains("instance `b`"),
        "{msg}"
    );
    assert!(msg.contains("comes 8 mm"), "{msg}");
    assert_eq!(warn[0]["severity"], json!("warning"));
    assert_eq!(
        warn[0]["location"],
        json!({ "kind": "param", "pointer": "/job/setups/0/nesting/instances/0/placement" })
    );

    // A tag in the window of a frame part.
    let frame = {
        let mut t = String::from(
            "0\nSECTION\n2\nHEADER\n9\n$INSUNITS\n70\n4\n0\nENDSEC\n0\nSECTION\n2\nENTITIES\n",
        );
        for ring in [
            [(0.0, 0.0), (50.0, 0.0), (50.0, 40.0), (0.0, 40.0)],
            [(5.0, 5.0), (45.0, 5.0), (45.0, 35.0), (5.0, 35.0)],
        ] {
            t += "0\nLWPOLYLINE\n8\n0\n90\n4\n70\n1\n";
            for (x, y) in ring {
                t += &format!("10\n{x}\n20\n{y}\n");
            }
        }
        t += "0\nENDSEC\n0\nEOF\n";
        t.into_bytes()
    };
    let (mut files, job) = tag_job(100.0, 60.0, |v| {
        v["parts"].as_array_mut().unwrap().push(json!({
            "id": "frame",
            "source": { "path": "frame.dxf", "sha256": "0".repeat(64), "format": "dxf" },
            "transform": [[1, 0, 0, 0], [0, 1, 0, 0], [0, 0, 1, 21]]
        }));
        v["setups"][0]["operations"][0]["geometry"] = json!({ "part": "tag" });
        v["setups"][0]["nesting"] = json!({ "instances": [
            { "id": "f", "part": "frame", "placement": { "offset": [10, 10, 0] } },
            { "id": "t", "part": "tag", "placement": { "offset": [25, 25, 0] } }
        ] });
    });
    let mut job = job;
    job["parts"][1]["source"]["sha256"] = json!(sha256::hex(&frame));
    files.push(("frame.dxf", frame));
    let e = Registry::new()
        .invoke(&mut ctx_with(&files), "job.run", json!({ "job": job }))
        .unwrap_err();
    assert_eq!(e.code, "unsupported", "{e}");
    assert!(e.message.contains("hole"), "{e}");
}

/// The gap and a part's turns given to `job.nest` (M5.20, the UI's *Nest* editor) count for the
/// separation and the packing, and are stored with the placements as one undo step.
#[test]
fn the_gap_and_turns_given_are_stored_with_the_layout() {
    let (files, job) = tag_job(100.0, 80.0, |_| {});
    let mut ctx = open(&files, &job);
    let before = get(&mut ctx)["job"].clone();
    let v = nest(
        &mut ctx,
        json!({ "session": true, "gap": 3, "parts": [
            { "part": "tag", "copies": 6, "rotations": [0, 180] }
        ] }),
    )
    .unwrap_or_else(|e| panic!("{e} {:#?}", e.diagnostics));
    assert_eq!(v["value"]["separation"], json!(9.0));
    assert_eq!(v["value"]["gap"], json!(3.0));
    for i in v["value"]["instances"].as_array().unwrap() {
        let r = i["placement"]["rotation_deg"].as_f64().unwrap_or(0.0);
        assert!(r == 0.0 || r == 180.0, "{r}");
    }
    assert_layout(
        &boxes(&v["value"]["instances"], 20.0, 10.0),
        100.0,
        80.0,
        9.0,
    );
    let job = get(&mut ctx)["job"].clone();
    assert_eq!(job["setups"][0]["nesting"]["gap"], json!(3.0));
    assert_eq!(job["parts"][0]["nest_rotations"], json!([0.0, 180.0]));
    assert_eq!(v["value"]["edit"]["undo"], json!(1));
    // One undo takes back the layout, the gap and the turns together.
    Registry::new()
        .invoke(&mut ctx, "job.undo", json!({}))
        .unwrap();
    assert_eq!(get(&mut ctx)["job"], before);
    // Nesting the nested job again with the same values changes nothing.
    let (files, job) = tag_job(100.0, 80.0, |_| {});
    let mut a = open(&files, &job);
    let p = json!({ "session": true, "gap": 3, "parts": [
        { "part": "tag", "copies": 6, "rotations": [0, 180] }
    ] });
    let first = nest(&mut a, p.clone()).unwrap();
    let again = nest(&mut a, p).unwrap();
    assert_eq!(again["value"]["instances"], first["value"]["instances"]);
    assert_eq!(again["value"]["edit"]["changed"], json!([]));
}

/// `view.scene` tells each instance apart (M5.20): a part with instances comes with its
/// instances' ids, boxes and runs of triangles or curves, which add up to the part's.
#[test]
fn the_scene_names_each_instance_and_its_run() {
    let frame = dxf_loop(&[(0.0, 0.0), (30.0, 0.0), (30.0, 30.0), (0.0, 30.0)]);
    let stl = box_stl(Vec3::new(0.0, 0.0, 0.0), Vec3::new(25.0, 15.0, 21.0));
    let job = example_job_with(|v| {
        v["parts"] = json!([
            { "id": "frame",
              "source": { "path": "frame.dxf", "sha256": sha256::hex(&frame), "format": "dxf" },
              "transform": [[1, 0, 0, 0], [0, 1, 0, 0], [0, 0, 1, 21]] },
            { "id": "block",
              "source": { "path": "block.stl", "sha256": sha256::hex(&stl), "format": "stl" } }
        ]);
        v["setups"][0]["stock"]["shape"]["box"] = json!({ "min": [0, 0, 0], "max": [120, 80, 21] });
        v["setups"][0]["operations"][0]["kind"] = json!({ "profile": {} });
        v["setups"][0]["operations"][0]["geometry"] = json!({ "part": "frame" });
        v["setups"][0]["operations"][0]["heights"] = json!({ "bottom": -3.0 });
    });
    let files = vec![("frame.dxf", frame), ("block.stl", stl)];
    let mut ctx = open(&files, &job);
    let v = nest(
        &mut ctx,
        json!({ "session": true, "parts": [
            { "part": "frame", "copies": 2 }, { "part": "block", "copies": 3 }
        ] }),
    )
    .unwrap_or_else(|e| panic!("{e} {:#?}", e.diagnostics));
    let placed = v["value"]["instances"].as_array().unwrap().clone();
    let scene = Registry::new()
        .invoke(&mut ctx, "view.scene", json!({ "session": true }))
        .unwrap()["value"]
        .clone();
    for part in scene["parts"].as_array().unwrap() {
        let id = part["id"].as_str().unwrap();
        let inst = part["instances"].as_array().unwrap();
        let ids: Vec<&str> = inst.iter().map(|i| i["id"].as_str().unwrap()).collect();
        let want: Vec<&str> = placed
            .iter()
            .filter(|i| i["part"] == id)
            .map(|i| i["id"].as_str().unwrap())
            .collect();
        assert_eq!(ids, want, "{id}");
        let (key, total) = match part["kind"].as_str().unwrap() {
            "solid" => ("triangles", part["triangles"].as_u64().unwrap()),
            _ => (
                "curves",
                part["curve_lines"].as_array().unwrap().len() as u64,
            ),
        };
        let sum: u64 = inst.iter().map(|i| i[key].as_u64().unwrap()).sum();
        assert_eq!(sum, total, "{id}");
        // Each box is the instance's own: on the stock, and apart from the others.
        for (k, a) in inst.iter().enumerate() {
            let b = |v: &Value, m: &str, i: usize| v["bbox"][m][i].as_f64().unwrap();
            assert!(
                b(a, "min", 0) >= -1e-9 && b(a, "max", 0) <= 120.0 + 1e-9,
                "{a}"
            );
            for c in inst.iter().skip(k + 1) {
                let apart = b(a, "max", 0) <= b(c, "min", 0)
                    || b(c, "max", 0) <= b(a, "min", 0)
                    || b(a, "max", 1) <= b(c, "min", 1)
                    || b(c, "max", 1) <= b(a, "min", 1);
                assert!(apart, "{a} {c}");
            }
        }
    }
    // A part without instances has none.
    let (files, job) = tag_job(100.0, 60.0, |_| {});
    let mut ctx = open(&files, &job);
    let scene = Registry::new()
        .invoke(&mut ctx, "view.scene", json!({ "session": true }))
        .unwrap()["value"]
        .clone();
    assert!(scene["parts"][0].get("instances").is_none());
}

/// `output` writes the nested job of a `path` or inline job in its canonical form, the same
/// job that comes back in `job` without it; the session's job and a failed nest write nothing.
#[test]
fn output_writes_the_nested_job() {
    let (mut files, job) = tag_job(100.0, 60.0, |_| {});
    files.push(("job.json", serde_json::to_vec(&job).unwrap()));
    let mut ctx = ctx_with(&files);
    let read = |ctx: &Ctx, path: &str| ctx.host.read(path).ok();
    let params =
        json!({ "path": "job.json", "parts": [{ "part": "tag", "copies": 4 }], "seed": 9 });
    let plain = nest(&mut ctx, params.clone()).unwrap();
    assert!(plain["value"].get("written").is_none());
    let mut with = params.clone();
    with["output"] = json!("nested.json");
    let v = nest(&mut ctx, with).unwrap();
    assert!(v["value"].get("job").is_none(), "{v:#}");
    assert!(!v["diagnostics"].to_string().contains("part_paths_relative"));
    let bytes = read(&ctx, "nested.json").unwrap();
    let written = &v["value"]["written"];
    assert_eq!(written["path"], json!("nested.json"));
    assert_eq!(written["bytes"], json!(bytes.len()));
    assert_eq!(written["sha256"], json!(sha256::hex(&bytes)));
    // The file is the job `job` gives, as job.save writes one, and nests to itself.
    let text = String::from_utf8(bytes.clone()).unwrap();
    assert!(text.ends_with("}\n"));
    let stored: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(stored, plain["value"]["job"]);
    assert_eq!(
        stored["setups"][0]["nesting"]["instances"],
        v["value"]["instances"]
    );
    let again = nest(
        &mut ctx,
        json!({ "path": "nested.json", "output": "nested.json", "seed": 9 }),
    )
    .unwrap();
    assert_eq!(again["value"]["instances"], v["value"]["instances"]);
    assert_eq!(read(&ctx, "nested.json").unwrap(), bytes);
    // The input was not touched.
    assert_eq!(
        read(&ctx, "job.json").unwrap(),
        serde_json::to_vec(&job).unwrap()
    );

    // Another directory, or an inline job: the relative part path is named.
    let mut moved = params.clone();
    moved["output"] = json!("out/nested.json");
    let v = nest(&mut ctx, moved).unwrap();
    assert!(v["diagnostics"].to_string().contains("part_paths_relative"));
    let v = nest(&mut ctx, json!({ "job": job, "output": "inline.json" })).unwrap();
    assert!(v["diagnostics"].to_string().contains("part_paths_relative"));
    assert!(read(&ctx, "inline.json").is_some());

    // Nothing is written when the parts do not fit, or for the session's job.
    let mut many = params.clone();
    many["parts"][0]["copies"] = json!(60);
    many["output"] = json!("many.json");
    assert_eq!(nest(&mut ctx, many).unwrap_err().code, "does_not_fit");
    assert!(read(&ctx, "many.json").is_none());
    let mut ctx = open(&files, &job);
    let e = nest(&mut ctx, json!({ "session": true, "output": "s.json" })).unwrap_err();
    assert_eq!(e.code, "invalid_params");
    assert!(read(&ctx, "s.json").is_none());
    assert!(get(&mut ctx)["job"]["setups"][0].get("nesting").is_none());
}

/// `job.run` on `job`.
fn job_run(files: &[(&str, Vec<u8>)], job: &Value) -> Result<Value, CommandError> {
    Registry::new().invoke(&mut ctx_with(files), "job.run", json!({ "job": job }))
}

/// The `nest_layout` diagnostics of an error.
fn layout_diagnostics(e: &CommandError) -> Vec<&crate::Diagnostic> {
    e.diagnostics
        .iter()
        .filter(|d| d.code == "nest_layout")
        .collect()
}

/// Two hand-placed instances of a drawing that overlap, or come closer than the 6 mm end mill
/// that profiles them, refuse the setup (the oracle's derived part cannot see a cut of one in
/// the other, D36); at the tool's diameter but below the separation it is a warning.
#[test]
fn instances_closer_than_the_tool_refuse_the_setup() {
    let at = |bx: f64| {
        tag_job(100.0, 60.0, move |v| {
            v["setups"][0]["nesting"] = json!({ "gap": 5, "instances": [
                { "id": "a", "part": "tag", "placement": { "offset": [10, 10, 0] } },
                { "id": "b", "part": "tag", "placement": { "offset": [bx, 10, 0] } }
            ] });
        })
    };
    // Overlapping (a spans x 10 to 30).
    let (files, job) = at(20.0);
    let e = job_run(&files, &job).unwrap_err();
    assert_eq!(e.code, "nest_layout", "{e}");
    assert!(
        e.message.contains("instance `a`") && e.message.contains("instance `b`"),
        "{e}"
    );
    assert!(
        e.message.contains("overlaps") && e.message.contains("near"),
        "{e}"
    );
    assert_eq!(
        e.location,
        Some(crate::Location::Param {
            pointer: "/job/setups/0/nesting/instances/0/placement".into()
        })
    );
    let d = layout_diagnostics(&e);
    assert_eq!(d.len(), 1, "{d:#?}");
    assert_eq!(d[0].severity, crate::Severity::Error);
    // 1 mm apart: a 6 mm profile cuts into the neighbour.
    let (files, job) = at(31.0);
    let e = job_run(&files, &job).unwrap_err();
    assert_eq!(e.code, "nest_layout", "{e}");
    assert!(e.message.contains("comes 1 mm"), "{e}");
    assert!(e.message.contains("6 mm cutting diameter"), "{e}");
    // The other commands that machine the setup refuse it too.
    let e = Registry::new()
        .invoke(
            &mut ctx_with(&files),
            "toolpath.generate",
            json!({ "job": job }),
        )
        .unwrap_err();
    assert_eq!(e.code, "nest_layout", "{e}");
    // 6 mm apart, the tool's diameter: below the separation of 11 mm, a warning.
    let (files, job) = at(36.0);
    let v = job_run(&files, &job).unwrap_or_else(|e| panic!("{e} {:#?}", e.diagnostics));
    let warn: Vec<&Value> = v["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|d| d["code"] == json!("nest_layout"))
        .collect();
    assert_eq!(warn.len(), 1, "{:#}", v["diagnostics"]);
    assert_eq!(warn[0]["severity"], json!("warning"));
    assert!(warn[0]["message"].as_str().unwrap().contains("comes 6 mm"));
}

/// A tag at (60, 30) to (80, 40), drawn where it lies: the second part of [`two_part_job`].
const LID: [(f64, f64); 4] = [(60.0, 30.0), (80.0, 30.0), (80.0, 40.0), (60.0, 40.0)];

/// The tag job with a second part `lid` (where it lies, [`LID`]) that a second profile
/// machines; `nesting` is the setup's nesting.
fn two_part_job(nesting: Value) -> (Vec<(&'static str, Vec<u8>)>, Value) {
    let lid = dxf_loop(&LID);
    let hash = sha256::hex(&lid);
    let (mut files, job) = tag_job(100.0, 60.0, move |v| {
        v["parts"].as_array_mut().unwrap().push(json!({
            "id": "lid",
            "source": { "path": "lid.dxf", "sha256": hash, "format": "dxf" },
            "transform": [[1, 0, 0, 0], [0, 1, 0, 0], [0, 0, 1, 21]]
        }));
        let mut op = v["setups"][0]["operations"][0].clone();
        v["setups"][0]["operations"][0]["geometry"] = json!({ "part": "tag" });
        op["id"] = json!("profile-lid");
        op["geometry"] = json!({ "part": "lid" });
        v["setups"][0]["operations"]
            .as_array_mut()
            .unwrap()
            .push(op);
        v["setups"][0]["nesting"] = nesting.clone();
    });
    files.push(("lid.dxf", lid));
    (files, job)
}

/// A part the setup machines without instances is in the layout check where it lies: an
/// instance of another part placed on it refuses the setup, one beside it does not.
#[test]
fn a_part_machined_where_it_lies_is_in_the_layout_check() {
    let (files, job) = two_part_job(json!({ "instances": [
        { "id": "t1", "part": "tag", "placement": { "offset": [0, 0, 0] } },
        { "id": "t2", "part": "tag", "placement": { "offset": [0, 40, 0] } },
        { "id": "t3", "part": "tag", "placement": { "offset": [65, 32, 0] } }
    ] }));
    let e = job_run(&files, &job).unwrap_err();
    assert_eq!(e.code, "nest_layout", "{e}");
    assert!(
        e.message.contains("instance `t3`")
            && e.message.contains("part `lid` (machined where it lies"),
        "{e}"
    );
    // Moved clear of the lid by more than the separation: machined and verified.
    let (files, job) = two_part_job(json!({ "instances": [
        { "id": "t1", "part": "tag", "placement": { "offset": [0, 0, 0] } },
        { "id": "t2", "part": "tag", "placement": { "offset": [0, 40, 0] } },
        { "id": "t3", "part": "tag", "placement": { "offset": [30, 0, 0] } }
    ] }));
    let v = job_run(&files, &job).unwrap_or_else(|e| panic!("{e} {:#?}", e.diagnostics));
    assert_eq!(v["value"]["report"]["pass"], json!(true), "{v:#}");
    assert!(
        !v["diagnostics"].to_string().contains("nest_layout"),
        "{v:#}"
    );
}

/// `copies: 0` leaves a machined part off the sheet: it gets no instance, is machined where it
/// lies, the instances are packed around it, and the nested job runs without a layout problem.
#[test]
fn zero_copies_leave_a_part_where_it_lies() {
    let (files, job) = two_part_job(Value::Null);
    let mut ctx = open(&files, &job);
    let v = nest(
        &mut ctx,
        json!({ "session": true, "parts": [
            { "part": "tag", "copies": 4 }, { "part": "lid", "copies": 0 }
        ] }),
    )
    .unwrap_or_else(|e| panic!("{e} {:#?}", e.diagnostics));
    let out = &v["value"];
    assert_eq!(out["fixed"], json!(["lid"]));
    let inst = out["instances"].as_array().unwrap();
    assert_eq!(inst.len(), 4);
    assert!(inst.iter().all(|i| i["part"] == json!("tag")), "{out:#}");
    // Every tag keeps the separation from the lid's box.
    let lid = [60.0, 30.0, 80.0, 40.0];
    for b in boxes(&out["instances"], 20.0, 10.0) {
        assert!(box_gap(b, lid) >= 6.0 - 1e-9, "{b:?}");
    }
    let run = Registry::new()
        .invoke(&mut ctx, "job.run", json!({ "session": true }))
        .unwrap_or_else(|e| panic!("{e} {:#?}", e.diagnostics));
    assert_eq!(run["value"]["report"]["pass"], json!(true), "{run:#}");
    assert!(!run["diagnostics"].to_string().contains("nest_layout"));
    // Without `copies: 0` the lid is packed as one instance.
    let mut ctx = open(&files, &job);
    let v = nest(
        &mut ctx,
        json!({ "session": true, "parts": [{ "part": "tag", "copies": 4 }] }),
    )
    .unwrap();
    assert!(v["value"].get("fixed").is_none(), "{v:#}");
    assert_eq!(v["value"]["instances"].as_array().unwrap().len(), 5);
}

/// Rule 3: 4096 coincident instances of a small drawing (every pair overlaps, 8,386,560 pairs)
/// are refused with a bounded report: at most `MAX_REPORTED` problems and a note of more, the
/// check stopped early.
#[test]
fn a_flood_of_overlapping_instances_is_reported_bounded() {
    let n = pathcraft_job::MAX_INSTANCES;
    let list: Vec<Value> = (0..n)
        .map(|k| json!({ "id": format!("t{k}"), "part": "tag" }))
        .collect();
    let (files, job) = tag_job(100.0, 60.0, move |v| {
        v["setups"][0]["nesting"] = json!({ "instances": list.clone() });
    });
    let e = job_run(&files, &job).unwrap_err();
    assert_eq!(e.code, "nest_layout", "{e}");
    let d = layout_diagnostics(&e);
    assert_eq!(d.len(), crate::nesting::MAX_REPORTED + 1, "{d:#?}");
    assert!(d.iter().all(|d| d.severity == crate::Severity::Error));
    assert!(
        d.last().unwrap().message.contains("more layout problems"),
        "{:?}",
        d.last()
    );
}

/// The cheap check comes first: an instance beyond the stock is refused as such, before the
/// outlines are compared.
#[test]
fn an_instance_beyond_the_stock_is_refused_before_the_layout() {
    let (files, job) = tag_job(100.0, 60.0, |v| {
        v["setups"][0]["nesting"] = json!({ "instances": [
            { "id": "a", "part": "tag", "placement": { "offset": [85, 10, 0] } },
            { "id": "b", "part": "tag", "placement": { "offset": [80, 10, 0] } }
        ] });
    });
    let e = job_run(&files, &job).unwrap_err();
    assert_eq!(e.code, "invalid_job", "{e}");
    assert!(e.message.contains("outside the stock"), "{e}");
}

/// The review's input: a grid of hand-placed tags 7 mm apart (at least the 6 mm tool, below the
/// separation of 8 mm: 24 warnings, more than the cap) and, after them in the sweep (by the
/// boxes' left edges), two tags 1 mm apart above the grid: curves that do not cross, so nothing
/// else stops the profile cutting one into the other. That problem comes after the cap and
/// still refuses the setup.
#[test]
fn a_refusal_after_more_warnings_than_the_cap_refuses_the_setup() {
    let mut list = Vec::new();
    for c in 0..4 {
        for r in 0..4 {
            list.push(json!({ "id": format!("g{c}{r}"), "part": "tag",
                "placement": { "offset": [f64::from(c) * 27.0, f64::from(r) * 17.0, 0] } }));
        }
    }
    list.push(json!({ "id": "x", "part": "tag", "placement": { "offset": [82, 70, 0] } }));
    list.push(json!({ "id": "y", "part": "tag", "placement": { "offset": [82, 81, 0] } }));
    let (files, job) = tag_job(110.0, 100.0, move |v| {
        v["setups"][0]["nesting"] = json!({ "gap": 2, "instances": list.clone() });
    });
    let e = job_run(&files, &job).unwrap_err();
    assert_eq!(e.code, "nest_layout", "{e}");
    assert!(
        e.message.contains("instance `x`") && e.message.contains("comes 1 mm"),
        "{e}"
    );
    assert_eq!(
        e.location,
        Some(crate::Location::Param {
            pointer: "/job/setups/0/nesting/instances/16/placement".into()
        })
    );
    let d = layout_diagnostics(&e);
    assert_eq!(d.len(), crate::nesting::MAX_REPORTED + 1, "{d:#?}");
    assert_eq!(
        d.iter()
            .filter(|d| d.severity == crate::Severity::Error)
            .count(),
        2,
        "the refusal and the note of more: {d:#?}"
    );
}

/// A part of open curves only has no outline: its instances are checked by their boxes, and
/// one whose box comes within the tool's diameter of another instance refuses the setup.
#[test]
fn a_part_without_an_outline_is_checked_by_its_boxes() {
    // An open L of two lines.
    let mark = {
        let mut t = String::from(
            "0\nSECTION\n2\nHEADER\n9\n$INSUNITS\n70\n4\n0\nENDSEC\n0\nSECTION\n2\nENTITIES\n",
        );
        t += "0\nLWPOLYLINE\n8\n0\n90\n3\n70\n0\n";
        for (x, y) in [(0.0, 10.0), (0.0, 0.0), (10.0, 0.0)] {
            t += &format!("10\n{x}\n20\n{y}\n");
        }
        t += "0\nENDSEC\n0\nEOF\n";
        t.into_bytes()
    };
    let hash = sha256::hex(&mark);
    let at = |mx: f64| {
        let hash = hash.clone();
        tag_job(100.0, 60.0, move |v| {
            v["parts"].as_array_mut().unwrap().push(json!({
                "id": "mark",
                "source": { "path": "mark.dxf", "sha256": hash, "format": "dxf" },
                "transform": [[1, 0, 0, 0], [0, 1, 0, 0], [0, 0, 1, 21]]
            }));
            v["setups"][0]["operations"][0]["geometry"] = json!({ "part": "tag" });
            v["setups"][0]["nesting"] = json!({ "instances": [
                { "id": "a", "part": "tag", "placement": { "offset": [10, 10, 0] } },
                { "id": "m", "part": "mark", "placement": { "offset": [mx, 10, 0] } }
            ] });
        })
    };
    // On the tag.
    let (mut files, job) = at(15.0);
    files.push(("mark.dxf", mark.clone()));
    let e = job_run(&files, &job).unwrap_err();
    assert_eq!(e.code, "nest_layout", "{e}");
    assert!(
        e.message.contains("instance `m`") && e.message.contains("no outline"),
        "{e}"
    );
    // Far from it: machined, with a warning that its outline is not checked.
    let (mut files, job) = at(70.0);
    files.push(("mark.dxf", mark));
    let v = job_run(&files, &job).unwrap_or_else(|e| panic!("{e} {:#?}", e.diagnostics));
    assert!(
        v["diagnostics"]
            .to_string()
            .contains("checked by their boxes only"),
        "{:#}",
        v["diagnostics"]
    );
}

/// `keep_outs` and `flaws` as parameters (M2n.6): the nest avoids a keep-out and a flaw by the
/// separation, and both are stored with the placements in the one undo step; an empty list
/// removes them; a region that is no box of finite size is refused at its parameter and
/// changes nothing.
#[test]
fn a_nest_avoids_a_keep_out_and_a_flaw_given_as_params() {
    let (files, job) = tag_job(100.0, 60.0, |_| {});
    let mut ctx = open(&files, &job);
    // A keep-out across the stock's middle and a flaw in its front left corner.
    let keep_out = [40.0, 0.0, 60.0, 60.0];
    let flaw = [0.0, 0.0, 12.0, 12.0];
    let region = |name: &str, r: [f64; 4]| json!({ "name": name, "shape": { "box": { "min": [r[0], r[1], 0.0], "max": [r[2], r[3], 21.0] } } });
    let v = nest(
        &mut ctx,
        json!({
            "session": true,
            "parts": [{ "part": "tag", "copies": 4 }],
            "keep_outs": [region("clamp rail", keep_out)],
            "flaws": [region("knot", flaw)],
        }),
    )
    .unwrap();
    let sep = v["value"]["separation"].as_f64().unwrap();
    assert_eq!(sep, 6.0);
    let b = boxes(&v["value"]["instances"], 20.0, 10.0);
    assert_eq!(b.len(), 4);
    assert_layout(&b, 100.0, 60.0, sep - 1e-6);
    for (i, x) in b.iter().enumerate() {
        for (what, r) in [("keep-out", keep_out), ("flaw", flaw)] {
            let g = box_gap(*x, r);
            assert!(g >= sep - 1e-6, "{i} is {g} mm from the {what}: {x:?}");
        }
    }
    // Stored with the placements, one undo step.
    assert_eq!(v["value"]["edit"]["undo"], json!(1));
    let stored = get(&mut ctx)["job"]["setups"][0]["nesting"].clone();
    assert_eq!(stored["keep_outs"], json!([region("clamp rail", keep_out)]));
    assert_eq!(stored["flaws"], json!([region("knot", flaw)]));
    assert_eq!(stored["instances"].as_array().unwrap().len(), 4);
    // Left out, they stay; an empty list removes them.
    nest(&mut ctx, json!({ "session": true, "seed": 3 })).unwrap();
    let stored = get(&mut ctx)["job"]["setups"][0]["nesting"].clone();
    assert_eq!(stored["flaws"], json!([region("knot", flaw)]));
    nest(&mut ctx, json!({ "session": true, "flaws": [] })).unwrap();
    let stored = get(&mut ctx)["job"]["setups"][0]["nesting"].clone();
    assert_eq!(stored.get("flaws"), None);
    assert_eq!(stored["keep_outs"], json!([region("clamp rail", keep_out)]));
    // A box turned inside out is refused at its parameter; nothing changes.
    let before = get(&mut ctx);
    let e = nest(
        &mut ctx,
        json!({ "session": true, "flaws": [region("bad", [30.0, 0.0, 10.0, 5.0])] }),
    )
    .unwrap_err();
    assert_eq!(e.code, "invalid_params");
    let at = serde_json::to_value(&e.location).unwrap();
    assert!(
        at["pointer"]
            .as_str()
            .is_some_and(|p| p.starts_with("/flaws/0")),
        "{at}"
    );
    assert_eq!(get(&mut ctx), before);
}

/// Regions sized by input are bounded (rule 3): more keep-outs and flaws than the packer's
/// `MAX_HOLES` are refused as `too_large`, naming the count and the cap, before any search;
/// nothing is stored.
#[test]
fn too_many_regions_are_refused_before_the_search() {
    let (files, job) = tag_job(100.0, 60.0, |_| {});
    let mut ctx = open(&files, &job);
    let before = get(&mut ctx);
    let n = pathcraft_nest::MAX_HOLES + 904;
    let flaws: Vec<Value> = (0..n)
        .map(|i| {
            let x = 90.0 + (i % 100) as f64 * 0.01;
            json!({ "shape": { "box": { "min": [x, 50.0, 0.0], "max": [x + 0.005, 50.005, 21.0] } } })
        })
        .collect();
    let started = std::time::Instant::now();
    let e = nest(
        &mut ctx,
        json!({ "session": true, "parts": [{ "part": "tag", "copies": 2 }], "flaws": flaws }),
    )
    .unwrap_err();
    assert_eq!(e.code, "too_large", "{e}");
    assert!(e.message.contains(&n.to_string()), "{e}");
    assert!(
        e.message.contains(&pathcraft_nest::MAX_HOLES.to_string()),
        "{e}"
    );
    assert!(started.elapsed().as_secs() < 20, "{:?}", started.elapsed());
    assert_eq!(get(&mut ctx), before);
}
