//! Inlays through the engine (M5.39, D79): one job, the pocket board and the plug board. The
//! plug's link resolves into a plain flat-bottom carving of the mirrored design inverted within
//! the margin (equal to the pair computed by hand here), both setups plan, post and verify
//! against their derived parts, the plug follows an edit of the pocket, the bounds that need the
//! stock are errors at the plug's fields, and the fit check refuses a bit with a tip flat.

use crate::tests::ctx_with;
use crate::*;
use serde_json::Value;
use serde_json::json;

/// The design (mm): a 16 × 6 bar and a triangle with an acute point, sharp corners.
fn design_dxf() -> Vec<u8> {
    let mut t = String::from(
        "0\nSECTION\n2\nHEADER\n9\n$INSUNITS\n70\n4\n0\nENDSEC\n0\nSECTION\n2\nENTITIES\n",
    );
    for shape in [
        &[(0.0, 0.0), (16.0, 0.0), (16.0, 6.0), (0.0, 6.0)][..],
        &[(2.0, 9.0), (14.0, 10.0), (4.0, 15.0)][..],
    ] {
        t += &format!("0\nLWPOLYLINE\n8\n0\n90\n{}\n70\n1\n", shape.len());
        for (x, y) in shape {
            t += &format!("10\n{x}\n20\n{y}\n");
        }
    }
    t += "0\nENDSEC\n0\nEOF\n";
    t.into_bytes()
}

/// A board 40 × 30 × 12 mm.
fn board(id: &str, ops: Value) -> Value {
    json!({
        "id": id,
        "stock": { "shape": { "box": { "min": [0, 0, 0], "max": [40, 30, 12] } },
                   "material": { "wood": { "kind": "maple" } } },
        "wcs": { "register": "G54", "origin": { "stock_corner": { "x": "min", "y": "min", "z": "top" } } },
        "operations": ops
    })
}

fn feeds() -> Value {
    json!({ "rpm": 18000, "cut": 600, "plunge": 300 })
}

/// The pair: the pocket 2 mm deep (`Df`), the plug with a 0.5 mm glue gap (`S` = 1.5), its
/// floor 2.5 mm deep and a 3 mm margin, each board's floor cleared by a 3 mm end mill. The
/// design lies at (12, 8) on the pocket board and mirrored about x = 20 on the plug board.
/// `tip_d` is the V-bit's tip flat; `edit` changes the job.
fn pair(tip_d: f64, edit: impl Fn(&mut Value)) -> Value {
    let sha = sha256::hex(&design_dxf());
    let source = json!({ "path": "design.dxf", "sha256": sha, "format": "dxf" });
    let mut v = commands::job::example_job_with(|v| {
        v["tools"] = json!([
            { "id": "flat3", "tool": {
                "number": 1, "name": "3 mm flat", "cutter": { "kind": "flat", "d": 3 },
                "flute_length": 12, "shank_d": 3, "stickout": 20, "gauge_length": 50,
                "flutes": 2, "center_cutting": true } },
            { "id": "v60", "tool": {
                "number": 2, "name": "60° V-bit",
                "cutter": { "kind": "vbit", "d": 12, "angle": 60, "tip_d": tip_d },
                "flute_length": 12, "shank_d": 6, "stickout": 25, "gauge_length": 55,
                "flutes": 2, "center_cutting": true } }
        ]);
        v["parts"] = json!([
            { "id": "design", "source": source,
              "transform": [[1, 0, 0, 12], [0, 1, 0, 8], [0, 0, 1, 12]] },
            { "id": "design-mirrored", "source": source,
              "transform": [[-1, 0, 0, 28], [0, 1, 0, 8], [0, 0, 1, 12]] }
        ]);
        v["setups"] = json!([
            board(
                "pocket-board",
                json!([
                    { "id": "pocket-clear", "tool": "flat3", "kind": { "pocket": { "clears": "pocket" } },
                      "feeds": feeds() },
                    { "id": "pocket", "tool": "v60", "kind": { "vcarve": { "flat_bottom": true } },
                      "geometry": { "part": "design" }, "feeds": feeds(), "heights": { "bottom": -2 } }
                ])
            ),
            board(
                "plug-board",
                json!([
                    { "id": "plug-clear", "tool": "flat3", "kind": { "pocket": { "clears": "plug" } },
                      "feeds": feeds() },
                    { "id": "plug", "tool": "v60",
                      "kind": { "vcarve": { "inlay": { "of": "pocket", "glue_gap": 0.5, "depth": 2.5, "margin": 3 } } },
                      "geometry": { "part": "design-mirrored" }, "feeds": feeds() }
                ])
            )
        ]);
    });
    edit(&mut v);
    v
}

fn files(job: &Value) -> Vec<(&'static str, Vec<u8>)> {
    vec![
        ("j/design.dxf", design_dxf()),
        ("j/job.json", serde_json::to_vec_pretty(job).unwrap()),
    ]
}

fn run(job: &Value, setup: &str) -> Result<Value, CommandError> {
    let mut ctx = ctx_with(&files(job));
    Registry::new().invoke(
        &mut ctx,
        "job.run",
        json!({ "path": "j/job.json", "setup": setup }),
    )
}

/// The job as the engine resolves it.
fn resolved(job: &Value) -> (crate::load::Loaded, crate::load::Loaded) {
    let ctx = ctx_with(&files(job));
    let loaded = crate::load::load_job(
        &ctx,
        &crate::load::JobSource {
            path: Some("j/job.json".into()),
            job: None,
            session: false,
        },
    )
    .unwrap();
    let r = crate::inlay::resolve(&ctx, &loaded).unwrap().unwrap();
    (loaded, r)
}

fn tan30() -> f64 {
    pathcraft_geom::m::tan(pathcraft_geom::m::deg_to_rad(30.0))
}

/// The resolution is the pair worked out by hand: the plug a flat-bottom carving with the
/// pocket's V-bit, `S = Df − glue_gap = 1.5`, its floor 2.5 below its stock top, on its own
/// drawing (the design's two outlines and the margin's); each clearing pocket on its carving's
/// part and floor with the allowance `(F − S)·tan 30°`.
#[test]
fn the_links_resolve_to_the_pair_worked_out_by_hand() {
    let (_, r) = resolved(&pair(0.0, |_| {}));
    let ops = |s: usize| serde_json::to_value(&r.job.setups[s].operations).unwrap();
    let t = tan30();
    let plug = &ops(1)[1];
    assert_eq!(
        plug["kind"],
        json!({ "vcarve": { "flat_bottom": true, "start_depth": 1.5 } })
    );
    assert_eq!(plug["tool"], json!("v60"));
    assert_eq!(plug["heights"]["bottom"], json!(-2.5));
    assert_eq!(
        plug["geometry"],
        json!({ "part": "plug#inlay", "select": "all" })
    );
    let clear = |s: usize, part: &str, bottom: f64, allowance: f64| {
        let o = &ops(s)[0];
        assert_eq!(o["kind"]["pocket"].get("clears"), None, "{o}");
        assert_eq!(o["geometry"]["part"], json!(part), "{o}");
        assert_eq!(o["heights"]["bottom"], json!(bottom), "{o}");
        let a = o["heights"]["allowance_xy"].as_f64().unwrap();
        assert!((a - allowance).abs() < 1e-12, "{a} vs {allowance}");
    };
    clear(0, "design", -2.0, 2.0 * t);
    clear(1, "plug#inlay", -2.5, 1.0 * t);
    // The plug's drawing: the two outlines of the design placed mirrored, and the margin's
    // outer boundary (the 3 mm margins of bar and triangle merge into one region).
    let inlays = r.inlays.as_ref().unwrap();
    let Some(crate::PartGeom::Drawing { curves, z }) = inlays.drawings.get("plug#inlay") else {
        panic!("no drawing")
    };
    assert_eq!(*z, 12.0);
    assert_eq!(curves.len(), 3, "{curves:?}");
    // The bar's outline mirrored about x = 20: from x = 12 to 28, y = 8 to 14.
    let bar = curves
        .iter()
        .find(|c| c.vertices().len() == 4)
        .expect("the bar");
    let b = bar.bbox();
    assert_eq!(
        (b.min.x, b.min.y, b.max.x, b.max.y),
        (12.0, 8.0, 28.0, 14.0)
    );
    // The margin bounds everything 3 mm out.
    let outer = curves.iter().map(|c| c.bbox()).fold(b, |a, c| a.union(c));
    assert!(
        (outer.min.x - 9.0).abs() < 1e-9 && (outer.min.y - 5.0).abs() < 1e-9,
        "{outer:?}"
    );
    // The other setups' operations stay as they were; the original job keeps its links.
    assert_eq!(
        ops(0)[1]["kind"],
        json!({ "vcarve": { "flat_bottom": true } })
    );
    assert!(crate::inlay::resolve(&ctx_with(&[]), &r).unwrap().is_none());
}

/// Every program must pass the verifier: `setup`'s board plans, posts and verifies against
/// the part derived from its drawings (`pathcraft-reference`, which sees plain operations),
/// with no gouge and no error; its diagnostics.
fn verifies(job: &Value, setup: &str) -> Vec<Value> {
    let v = run(job, setup).unwrap_or_else(|e| panic!("{setup}: {e}\n{:#?}", e.diagnostics));
    let r = &v["value"]["report"];
    assert_eq!(r["pass"], json!(true), "{setup}: {r:#}");
    assert_eq!(r["metrics"]["max_gouge_mm"], json!(0.0), "{setup}: {r:#}");
    let diags = v["diagnostics"].as_array().unwrap().clone();
    assert!(
        diags.iter().all(|d| d["severity"] != json!("error")),
        "{setup}: {diags:#?}"
    );
    let mut out = diags;
    out.push(json!({ "files": v["value"]["files"] }));
    out
}

/// The pocket board verifies; it carries no fit report (that is the plug's).
#[test]
fn the_pocket_verifies() {
    let diags = verifies(&pair(0.0, |_| {}), "pocket-board");
    assert!(
        diags.iter().all(|d| d["code"] != json!("inlay_fit")),
        "{diags:#?}"
    );
}

/// The plug board verifies, and reports how the plug fits: walls that meet. Its tip runs no
/// deeper than its floor, 2.5 mm below the stock top.
#[test]
fn the_plug_verifies() {
    let diags = verifies(&pair(0.0, |_| {}), "plug-board");
    let fit = diags
        .iter()
        .find(|d| d["code"] == json!("inlay_fit"))
        .unwrap_or_else(|| panic!("no inlay_fit in {diags:#?}"));
    let m = fit["message"].as_str().unwrap();
    assert!(m.contains("start depth S = 1.5 mm"), "{m}");
    assert!(m.contains("smallest gap of 0 mm"), "{m}");
    assert_eq!(
        fit["location"]["pointer"],
        json!("/setups/1/operations/1/kind/vcarve/inlay")
    );
    let files = &diags.last().unwrap()["files"];
    let text = files[0]["text"].as_str().unwrap();
    let deepest = text
        .split_whitespace()
        .filter_map(|w| w.strip_prefix('Z'))
        .filter_map(|z| z.parse::<f64>().ok())
        .fold(0.0, f64::min);
    assert!((-2.5 - 1e-9..-1.5).contains(&deepest), "{deepest}");
}

/// The plug stores only its own values: a deeper pocket moves the plug's start depth at the
/// next plan, with no edit of the plug.
#[test]
fn the_plug_follows_an_edit_of_the_pocket() {
    let deeper = pair(0.0, |v| {
        v["setups"][0]["operations"][1]["heights"]["bottom"] = json!(-2.4);
        v["setups"][1]["operations"][1]["kind"]["vcarve"]["inlay"]["depth"] = json!(3);
    });
    let (_, r) = resolved(&deeper);
    let plug = serde_json::to_value(&r.job.setups[1].operations[1]).unwrap();
    let s = plug["kind"]["vcarve"]["start_depth"].as_f64().unwrap();
    assert!((s - 1.9).abs() < 1e-12, "{s}");
}

/// The bounds that need the stock, each an error at the plug's field when its setup runs; the
/// pocket's setup runs regardless.
#[test]
fn the_plugs_bounds_are_errors_at_its_fields() {
    let at = |field: &str| Location::File {
        path: "j/job.json".into(),
        pointer: Some(format!("/setups/1/operations/1/kind/vcarve/inlay/{field}")),
        line: None,
        column: None,
    };
    // The glue gap is the pocket's depth: the plug's face would be at the board's surface.
    let thick = pair(0.0, |v| {
        v["setups"][1]["operations"][1]["kind"]["vcarve"]["inlay"]["glue_gap"] = json!(2)
    });
    let e = run(&thick, "plug-board").unwrap_err();
    assert_eq!(
        (e.code.as_str(), e.location.clone()),
        (code::INVALID_VALUE, Some(at("glue_gap")))
    );
    assert!(
        e.message
            .contains("not below the pocket's floor depth 2 mm"),
        "{e}"
    );
    assert!(run(&thick, "pocket-board").is_ok());
    // The plug's floor 0.4 below S = 1.5, less than the 0.5 glue gap.
    let shallow = pair(0.0, |v| {
        v["setups"][1]["operations"][1]["kind"]["vcarve"]["inlay"]["depth"] = json!(1.9)
    });
    let e = run(&shallow, "plug-board").unwrap_err();
    assert_eq!(
        (e.code.as_str(), e.location.clone()),
        (code::INVALID_VALUE, Some(at("depth")))
    );
    assert!(e.message.contains("at least 2 mm deep"), "{e}");
    // A floor below the V-bit's reach (its 10.39 mm cone): the plug sets no `heights.bottom`,
    // so the error is at its `depth`.
    let deep = pair(0.0, |v| {
        v["setups"][1]["operations"][1]["kind"]["vcarve"]["inlay"]["depth"] = json!(11)
    });
    let e = run(&deep, "plug-board").unwrap_err();
    assert_eq!(
        (e.code.as_str(), e.location.clone()),
        (code::INVALID_VALUE, Some(at("depth")))
    );
    assert!(
        e.message.contains("below the cutting depth 10.392 mm"),
        "{e}"
    );
    // Exactly the glue gap below S is enough.
    let v = run(
        &pair(0.0, |v| {
            v["setups"][1]["operations"][1]["kind"]["vcarve"]["inlay"]["depth"] = json!(2)
        }),
        "plug-board",
    );
    assert!(v.is_ok(), "{:?}", v.err());
}

/// A V-bit with a tip flat rounds the pocket's convex corners and leaves the plug's sharp: the
/// fit check refuses the plug with the place of the overlap, and nothing is written.
#[test]
fn a_tip_flat_is_an_interference() {
    let e = run(&pair(0.2, |_| {}), "plug-board").unwrap_err();
    assert_eq!(e.code, code::INLAY_INTERFERENCE, "{e}");
    assert_eq!(
        e.location,
        Some(Location::File {
            path: "j/job.json".into(),
            pointer: Some("/setups/1/operations/1/kind/vcarve/inlay".into()),
            line: None,
            column: None,
        })
    );
    let Some(Location::Point { at }) = e.diagnostics.first().and_then(|d| d.location.clone())
    else {
        panic!("no point in {:#?}", e.diagnostics)
    };
    // On the plug board, inside the margin around the mirrored design.
    assert!(
        (9.0..=31.0).contains(&at[0]) && (5.0..=26.0).contains(&at[1]),
        "{at:?}"
    );
    assert!((-1.5..=0.0).contains(&at[2]), "{at:?}");
}

/// A plug's drawing is derived from its pocket's design and read from no file: a page anchor
/// on it is an error that says so (M2m.13, the lead's review), never "the file names no page".
#[test]
fn a_plugs_derived_drawing_has_no_page() {
    let job = pair(0.0, |_| {});
    let (_, r) = resolved(&job);
    let ctx = ctx_with(&files(&job));
    let i = r
        .job
        .parts
        .iter()
        .position(|p| p.id == "plug#inlay")
        .unwrap();
    let mut part = r.job.parts[i].clone();
    part.anchor = pathcraft_job::Anchor::Page(pathcraft_job::BoxPoint {
        x: pathcraft_job::Along::Min,
        y: pathcraft_job::Along::Min,
        z: pathcraft_job::Along::Min,
    });
    let e = crate::commands::part::own_box(&ctx, &r, i, &part).unwrap_err();
    assert_eq!(e.code, "invalid_params", "{e}");
    assert!(e.message.contains("inlay plug's drawing"), "{e}");
    assert!(!e.message.contains("names no page"), "{e}");
}

/// A drawing turned face down (half a turn about X) is read mirrored along the tool axis. The
/// pocket was carved mirrored, the plug stayed as it was and `inlay_fit` passed the pair, since
/// the handedness was read from the 3×3 determinant, which a half turn leaves positive.
#[test]
fn a_face_down_drawing_is_refused_not_carved_mirrored() {
    let face_down = json!([[1, 0, 0, 12], [0, -1, 0, 30], [0, 0, -1, 12]]);
    let pointer = |e: &CommandError| match &e.location {
        Some(Location::File { pointer, .. }) => pointer.clone().unwrap_or_default(),
        _ => String::new(),
    };
    // The pair: both drawings are mirrored in their plane, so the plug does not fit.
    let both = pair(0.0, |v| v["parts"][0]["transform"] = face_down.clone());
    for setup in ["pocket-board", "plug-board"] {
        let e = run(&both, setup).unwrap_err();
        assert_eq!(
            pointer(&e),
            "/setups/1/operations/1/kind/vcarve/inlay/of",
            "{e}"
        );
    }
    // The pocket alone: no inlay to compare with, so the drawing itself is refused.
    let alone = pair(0.0, |v| {
        v["parts"][0]["transform"] = face_down.clone();
        v["parts"].as_array_mut().unwrap().truncate(1);
        v["setups"].as_array_mut().unwrap().truncate(1);
    });
    let e = run(&alone, "pocket-board").unwrap_err();
    assert_eq!(
        (e.code.as_str(), pointer(&e).as_str()),
        (code::UNSUPPORTED, "/parts/0/transform"),
        "{e}"
    );
    assert!(e.message.contains("face down"), "{e}");
}
