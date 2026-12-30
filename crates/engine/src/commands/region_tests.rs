//! `op.region` on the corpus (M2d.2): the area a pocket clears, a profile's band, drilling's
//! holes, and its errors.

use crate::Registry;
use crate::code;
use crate::sha256;
use crate::tests::ctx_with;
use serde_json::Value;
use serde_json::json;

fn corpus(dir: &str) -> Vec<(&'static str, Vec<u8>)> {
    let read = |f: &str| std::fs::read(format!("../../corpus/{dir}/{f}")).unwrap();
    vec![
        ("c/job.json", read("job.json")),
        ("c/part.dxf", read("part.dxf")),
    ]
}

/// The corpus job's operation `index`, changed by `edit`.
fn op_of(dir: &str, index: usize, edit: impl Fn(&mut Value)) -> Value {
    let text = std::fs::read_to_string(format!("../../corpus/{dir}/job.json")).unwrap();
    let job: Value = serde_json::from_str(&text).unwrap();
    let mut op = job["setups"][0]["operations"][index].clone();
    edit(&mut op);
    op
}

fn region(dir: &str, params: Value) -> Result<Value, crate::CommandError> {
    let r = Registry::new();
    let mut ctx = ctx_with(&corpus(dir));
    let mut p = params;
    p["path"] = json!("c/job.json");
    r.invoke(&mut ctx, "op.region", p)
}

/// Signed area of a ring of points (counter-clockwise positive).
fn ring_area(ring: &Value) -> f64 {
    let pts: Vec<(f64, f64)> = ring
        .as_array()
        .unwrap()
        .iter()
        .map(|p| (p[0].as_f64().unwrap(), p[1].as_f64().unwrap()))
        .collect();
    let n = pts.len();
    (0..n)
        .map(|i| {
            let (a, b) = (pts[i], pts[(i + 1) % n]);
            a.0 * b.1 - b.0 * a.1
        })
        .sum::<f64>()
        / 2.0
}

fn ring_contains(ring: &Value, x: f64, y: f64) -> bool {
    let pts: Vec<(f64, f64)> = ring
        .as_array()
        .unwrap()
        .iter()
        .map(|p| (p[0].as_f64().unwrap(), p[1].as_f64().unwrap()))
        .collect();
    let n = pts.len();
    let mut inside = false;
    for i in 0..n {
        let (a, b) = (pts[i], pts[(i + 1) % n]);
        if (a.1 > y) != (b.1 > y) && x < a.0 + (y - a.1) * (b.0 - a.0) / (b.1 - a.1) {
            inside = !inside;
        }
    }
    inside
}

/// Whether (x, y) lies in one of the result's areas.
fn covers(v: &Value, x: f64, y: f64) -> bool {
    v["areas"].as_array().unwrap().iter().any(|a| {
        ring_contains(&a["outer"], x, y)
            && !a["holes"]
                .as_array()
                .unwrap()
                .iter()
                .any(|h| ring_contains(h, x, y))
    })
}

fn total_area(v: &Value) -> f64 {
    v["areas"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| {
            ring_area(&a["outer"])
                + a["holes"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(ring_area)
                    .sum::<f64>()
        })
        .sum()
}

#[test]
fn a_pocket_clears_its_rectangle_in_the_workpiece_frame() {
    // Corpus 07: a 60 × 40 mm pocket with 4 mm corner radii at (10, 10) on the stock, the
    // WCS at the stock's top front left corner; the 6 mm tool reaches every corner.
    let op = op_of("07-pocket-rect", 0, |_| {});
    let r = region("07-pocket-rect", json!({ "op": op })).unwrap();
    let v = &r["value"];
    assert_eq!(v["setup"], json!("top"));
    assert_eq!(v["op"], json!("pocket"));
    assert_eq!(v["kind"], json!("pocket"));
    assert_eq!(v["axis"], json!([0.0, 0.0, 1.0]));
    assert_eq!(v["z"], json!(-4.0));
    assert_eq!(v["tool_diameter"], json!(6.0));
    assert_eq!(v["areas"].as_array().unwrap().len(), 1);
    assert!(
        ring_area(&v["areas"][0]["outer"]) > 0.0,
        "outer counter-clockwise"
    );
    let want = 60.0 * 40.0 - (4.0 - std::f64::consts::PI) * 16.0;
    let got = total_area(v);
    assert!((got - want).abs() < 0.5, "{got} vs {want}");
    assert!(covers(v, 10.1, 30.0) && covers(v, 40.0, 49.9));
    assert!(!covers(v, 9.9, 30.0) && !covers(v, 40.0, 50.1));
    assert!(v["holes"].as_array().unwrap().is_empty());
    assert_eq!(v["points"].as_u64().unwrap() as usize, {
        v["areas"][0]["outer"].as_array().unwrap().len()
    });
    // Only the drawing's size (an info): nothing is left uncut.
    assert!(
        r["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .all(|d| d["severity"] == json!("info")),
        "{}",
        r["diagnostics"]
    );
}

/// Adaptive clearing (M4.11) keeps its passes in the pocket's zone: the same area as the
/// pocket's, under its own kind.
#[test]
fn adaptive_clearing_shows_the_pockets_area() {
    let pocket = region(
        "07-pocket-rect",
        json!({ "op": op_of("07-pocket-rect", 0, |_| {}) }),
    )
    .unwrap();
    let op = op_of("07-pocket-rect", 0, |op| {
        op["kind"] = json!({ "adaptive": {} });
        // Its entries are its own: the pocket's helix does not apply to it.
        op.as_object_mut().unwrap().remove("linking");
    });
    let r = region("07-pocket-rect", json!({ "op": op })).unwrap();
    let (a, p) = (&r["value"], &pocket["value"]);
    assert_eq!(a["kind"], json!("adaptive"));
    assert_eq!(a["areas"], p["areas"]);
    assert_eq!(
        (&a["z"], &a["tool_diameter"]),
        (&p["z"], &p["tool_diameter"])
    );
}

#[test]
fn a_pocket_of_the_outer_and_inner_contour_leaves_the_inner_one_standing() {
    // Corpus 12: the 60 × 40 mm rectangle (5 mm radii) and the 20 mm circle in its middle,
    // chosen together (a choice not applied: the operation as it would be).
    let op = op_of("12-nested-pockets", 0, |o| {
        o["geometry"]["select"] = json!({ "curves": [0, 1] });
    });
    let r = region("12-nested-pockets", json!({ "op": op, "setup": "top" })).unwrap();
    let v = &r["value"];
    assert_eq!(v["op"], json!("outer"));
    let areas = v["areas"].as_array().unwrap();
    assert_eq!(areas.len(), 1);
    assert_eq!(areas[0]["holes"].as_array().unwrap().len(), 1);
    assert!(ring_area(&areas[0]["holes"][0]) < 0.0, "hole clockwise");
    assert!(!covers(v, 40.0, 30.0) && !covers(v, 49.9, 30.0));
    assert!(covers(v, 50.1, 30.0) && covers(v, 10.1, 30.0));
    let pi = std::f64::consts::PI;
    let want = 60.0 * 40.0 - (4.0 - pi) * 25.0 - pi * 100.0;
    let got = total_area(v);
    assert!((got - want).abs() < 0.5, "{got} vs {want}");
    // The circle alone, as the job chooses it for the second pocket: a disc.
    let op = op_of("12-nested-pockets", 1, |_| {});
    let v = region("12-nested-pockets", json!({ "op": op })).unwrap()["value"].clone();
    assert_eq!(v["z"], json!(-8.0));
    assert!(covers(&v, 40.0, 30.0) && !covers(&v, 50.1, 30.0));
}

#[test]
fn a_profile_sweeps_a_band_as_wide_as_the_tool_outside_or_inside() {
    // Corpus 06: an 80 × 50 mm plate at (1.5, 1.5) on the stock, profiled outside.
    let op = op_of("06-profile-plate", 0, |_| {});
    let v = region("06-profile-plate", json!({ "op": op })).unwrap()["value"].clone();
    assert_eq!(v["kind"], json!("profile"));
    assert_eq!(v["side"], json!("outside"));
    // Below the bottom edge (y = 1.5): from the wall out to the tool's diameter.
    assert!(covers(&v, 40.0, 1.4) && covers(&v, 40.0, -4.4));
    assert!(!covers(&v, 40.0, 1.6) && !covers(&v, 40.0, -4.6));
    assert!(!covers(&v, 40.0, 25.0));
    let op = op_of("06-profile-plate", 0, |o| {
        o["kind"]["profile"]["side"] = json!("inside");
    });
    let v = region("06-profile-plate", json!({ "op": op })).unwrap()["value"].clone();
    assert_eq!(v["side"], json!("inside"));
    assert!(covers(&v, 40.0, 1.6) && covers(&v, 40.0, 7.4));
    assert!(!covers(&v, 40.0, 1.4) && !covers(&v, 40.0, 7.6));
    assert!(!covers(&v, 40.0, 25.0));
    // The allowance moves the band away from the wall.
    let op = op_of("06-profile-plate", 0, |o| {
        o["heights"]["allowance_xy"] = json!(0.5);
    });
    let v = region("06-profile-plate", json!({ "op": op })).unwrap()["value"].clone();
    assert!(!covers(&v, 40.0, 1.1) && covers(&v, 40.0, 0.9));
    assert!(covers(&v, 40.0, -4.9) && !covers(&v, 40.0, -5.1));
}

#[test]
fn drilling_lists_its_holes_and_what_it_leaves_out() {
    // Corpus 09: twelve 6.5 mm circles and an outline that is not a circle.
    let op = op_of("09-drill-grid", 0, |_| {});
    let r = region("09-drill-grid", json!({ "op": op })).unwrap();
    let v = &r["value"];
    assert_eq!(v["kind"], json!("drill"));
    assert!(v["areas"].as_array().unwrap().is_empty());
    let holes = v["holes"].as_array().unwrap();
    assert_eq!(holes.len(), 12);
    assert!(holes.iter().all(|h| h["diameter"] == json!(6.5)));
    assert_eq!(v["tool_diameter"], json!(6.5));
    let codes: Vec<&str> = r["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| d["code"].as_str().unwrap())
        .collect();
    assert!(codes.contains(&"not_drilled"), "{codes:?}");
}

/// A drawing of a closed square and an open line, and a job that pockets it.
fn open_curve_job() -> (Vec<(&'static str, Vec<u8>)>, Value) {
    let svg =
        br#"<svg xmlns="http://www.w3.org/2000/svg" width="60mm" height="40mm" viewBox="0 0 60 40">
<path d="M 5 5 L 35 5 L 35 35 L 5 35 Z"/>
<path d="M 40 5 L 55 5 L 55 30"/>
</svg>"#
            .to_vec();
    let hash = sha256::hex(&svg);
    let job = crate::commands::job::example_job_with(|j| {
        j["parts"][0] = json!({
            "id": "plate",
            "source": { "path": "plate.svg", "sha256": hash, "format": "svg" }
        });
    });
    (vec![("w/plate.svg", svg)], job)
}

fn pocket_of(curves: Value) -> Value {
    json!({
        "id": "op-1", "tool": "flat6", "kind": { "pocket": {} },
        "feeds": { "rpm": 18000, "cut": 1200, "plunge": 300 },
        "heights": { "bottom": -3 },
        "geometry": { "select": { "curves": curves } }
    })
}

#[test]
fn an_open_contour_in_a_pocket_is_the_error_its_calculation_gives() {
    let (files, job) = open_curve_job();
    let r = Registry::new();
    let mut ctx = ctx_with(&files);
    let e = r
        .invoke(
            &mut ctx,
            "op.region",
            json!({ "job": open_job_at(&job, "w/"), "op": pocket_of(json!([0, 1])) }),
        )
        .unwrap_err();
    assert_eq!(e.code, code::INVALID_VALUE);
    assert!(e.message.contains("contour 2 is open"), "{}", e.message);
    // The square alone is a pocket; the open line as a profile on it, a slot.
    let v = r
        .invoke(
            &mut ctx,
            "op.region",
            json!({ "job": open_job_at(&job, "w/"), "op": pocket_of(json!([0])) }),
        )
        .unwrap();
    assert_eq!(v["value"]["areas"].as_array().unwrap().len(), 1);
    let mut on = pocket_of(json!([1]));
    on["kind"] = json!({ "profile": { "side": "on" } });
    let v = r
        .invoke(
            &mut ctx,
            "op.region",
            json!({ "job": open_job_at(&job, "w/"), "op": on }),
        )
        .unwrap();
    let pi = std::f64::consts::PI;
    // A slot along 40 mm with a right-angle turn: 2rL + πr², less the overlap inside the
    // turn r²(1 − π/4).
    let want = 40.0 * 6.0 + pi * 9.0 - 9.0 * (1.0 - pi / 4.0);
    let got = total_area(&v["value"]);
    assert!((got - want).abs() < 0.5, "{got} vs {want}");
}

/// The job with its part's path under `dir` (an inline job reads paths as they are).
fn open_job_at(job: &Value, dir: &str) -> Value {
    let mut j = job.clone();
    let p = j["parts"][0]["source"]["path"].as_str().unwrap().to_owned();
    j["parts"][0]["source"]["path"] = json!(format!("{dir}{p}"));
    j
}

#[test]
fn the_area_is_capped_never_cut_short() {
    let op = op_of("07-pocket-rect", 0, |_| {});
    let e = region(
        "07-pocket-rect",
        json!({ "op": op.clone(), "max_points": 10 }),
    )
    .unwrap_err();
    assert_eq!(e.code, code::TOO_LARGE);
    let e = region("07-pocket-rect", json!({ "op": op, "max_points": 0 })).unwrap_err();
    assert_eq!(e.code, code::INVALID_PARAMS);
}

#[test]
fn the_session_job_with_a_library_tool_and_other_errors() {
    let (files, job) = open_curve_job();
    let r = Registry::new();
    let mut ctx = ctx_with(&files);
    // A tool the job does not have yet comes with the call.
    let mut op = pocket_of(json!([0]));
    op["tool"] = json!("lib-flat8");
    let tool = json!({ "id": "lib-flat8", "tool": {
        "number": 2, "name": "8 mm flat", "cutter": { "kind": "flat", "d": 8 },
        "flute_length": 20, "shank_d": 8, "stickout": 30, "gauge_length": 70,
        "flutes": 2, "center_cutting": true
    } });
    let job = open_job_at(&job, "w/");
    let v = r
        .invoke(
            &mut ctx,
            "op.region",
            json!({ "job": job.clone(), "op": op.clone(), "tools": [tool] }),
        )
        .unwrap();
    assert_eq!(v["value"]["tool_diameter"], json!(8.0));
    // Nothing changed in the job: the operation is not in it.
    let e = r
        .invoke(
            &mut ctx,
            "op.region",
            json!({ "job": job.clone(), "op": op }),
        )
        .unwrap_err();
    assert_eq!(e.code, code::INVALID_JOB);
    // A tool axis other than +Z: the job validator's `unsupported_axis_mode` at the axis.
    let mut op = pocket_of(json!([0]));
    op["tool_axis"] = json!({ "fixed": [1, 0, 0] });
    let e = r
        .invoke(
            &mut ctx,
            "op.region",
            json!({ "job": job.clone(), "op": op }),
        )
        .unwrap_err();
    assert_eq!(e.code, code::INVALID_JOB);
    assert_eq!(e.diagnostics[0].code, code::UNSUPPORTED_AXIS_MODE, "{e:?}");
    // A non-object operation.
    let e = r
        .invoke(&mut ctx, "op.region", json!({ "job": job, "op": [1] }))
        .unwrap_err();
    assert_eq!(e.code, code::INVALID_PARAMS);
}

/// Thread milling (M5.45): an M7 × 1 thread at each of corpus 09's 6.5 mm circles, internal or
/// external, either hand: one ring per circle, from the hole's wall out to the major diameter
/// or from the boss's wall in to the minor diameter; the outline that is not a circle is the
/// strategy's `not_threaded`, and a thread the tool cannot cut is the calculation's error.
#[test]
fn thread_milling_shows_a_ring_at_each_circle() {
    let holes = region(
        "09-drill-grid",
        json!({ "op": op_of("09-drill-grid", 0, |_| {}) }),
    )
    .unwrap()["value"]["holes"]
        .clone();
    let centres: Vec<(f64, f64)> = holes
        .as_array()
        .unwrap()
        .iter()
        .map(|h| (h["at"][0].as_f64().unwrap(), h["at"][1].as_f64().unwrap()))
        .collect();
    // The crest's flat is the mating root's: P/8 for a nut, P/4 for a bolt.
    let tools_for = |side: &str| {
        let crest = if side == "external" { 0.25 } else { 0.125 };
        json!([{ "id": "tm", "tool": {
            "number": 2, "name": "thread mill",
            "cutter": { "kind": "thread_mill", "d": 4.8, "form_angle": 60, "crest_flat": crest,
                        "teeth": 1, "neck_d": 3.4, "neck_len": 14 },
            "flute_length": 1.5, "shank_d": 6, "stickout": 30, "gauge_length": 70, "flutes": 3,
            "center_cutting": false, "max_ramp_angle": 30 } }])
    };
    let tools = tools_for("internal");
    let thread = |side: &str, hand: &str, major: f64| {
        op_of("09-drill-grid", 0, |op| {
            op["tool"] = json!("tm");
            op["kind"] =
                json!({ "thread": { "major_d": major, "pitch": 1, "side": side, "hand": hand } });
            op["heights"] = json!({ "bottom": -10 });
        })
    };
    let minor_r = (7.0 - 1.25 * 3f64.sqrt() / 2.0) / 2.0;
    for hand in ["right", "left"] {
        for (side, lo, hi) in [("internal", 3.25, 3.5), ("external", minor_r, 3.25)] {
            let r = region(
                "09-drill-grid",
                json!({ "op": thread(side, hand, 7.0), "tools": tools_for(side) }),
            )
            .unwrap_or_else(|e| panic!("{side} {hand}: {e}"));
            let v = &r["value"];
            assert_eq!(v["kind"], json!("thread"));
            assert_eq!(v["tool_diameter"], json!(4.8));
            assert!(v["holes"].as_array().unwrap().is_empty());
            assert_eq!(v["areas"].as_array().unwrap().len(), 12, "{side} {hand}");
            for &(x, y) in &centres {
                let mid = (lo + hi) / 2.0;
                assert!(covers(v, x + mid, y), "{side} {hand} at ({x}, {y})");
                assert!(!covers(v, x + lo - 0.05, y) && !covers(v, x + hi + 0.05, y));
            }
            let want = 12.0 * std::f64::consts::PI * (hi * hi - lo * lo);
            assert!(
                (total_area(v) - want).abs() < 0.02 * want,
                "{}",
                total_area(v)
            );
            let codes: Vec<&str> = r["diagnostics"]
                .as_array()
                .unwrap()
                .iter()
                .map(|d| d["code"].as_str().unwrap())
                .collect();
            assert!(codes.contains(&"not_threaded"), "{codes:?}");
        }
    }
    // An M8 × 1 hole needs at least its 6.9 mm minor diameter: the circles are too small, the
    // error Calculate gives.
    let e = region(
        "09-drill-grid",
        json!({ "op": thread("internal", "right", 8.0), "tools": tools }),
    )
    .unwrap_err();
    assert_ne!(e.code, code::UNSUPPORTED, "{e:?}");
    assert!(e.message.contains("minor diameter"), "{}", e.message);
}

/// M2n.5: a new pocket that clears a carving's floor (`pocket.clears`) is placed before its
/// carving with `before`, and its area is the carving's regions less the wall allowance; at the
/// setup's end the validator refuses it. A `before` that names nothing, or comes with an
/// operation the setup has, is an error.
#[test]
fn a_new_clearing_pocket_goes_before_its_carving() {
    let dir = "32-vcarve-flat-drawing";
    let text = std::fs::read_to_string(format!("../../corpus/{dir}/job.json")).unwrap();
    let mut job: Value = serde_json::from_str(&text).unwrap();
    let ops = job["setups"][0]["operations"].as_array_mut().unwrap();
    let plain = ops[0].clone();
    ops.drain(0..2);
    let mut files = corpus(dir);
    files[0].1 = job.to_string().into_bytes();
    // Resolving the link reads the setup's frame, whose stock is this part's.
    let stl = std::fs::read(format!("../../corpus/{dir}/part.stl")).unwrap();
    files.push(("c/part.stl", stl));
    let r = Registry::new();
    let mut ctx = ctx_with(&files);
    let mut call = |params: Value| {
        let mut p = params;
        p["path"] = json!("c/job.json");
        r.invoke(&mut ctx, "op.region", p)
    };
    let pocket = json!({ "tool": "flat3", "kind": { "pocket": { "clears": "carve" } },
                         "feeds": plain["feeds"] });
    let v = call(json!({ "op": pocket, "before": "carve" })).unwrap();
    // The carving's floor and wall allowance, as the plain pocket of the corpus has them.
    let own = call(json!({ "op": plain })).unwrap();
    assert_eq!(v["value"]["z"], json!(-2.0));
    assert_eq!(v["value"]["tool_diameter"], json!(3.0));
    let (a, b) = (total_area(&v["value"]), total_area(&own["value"]));
    assert!(a > 100.0 && (a - b).abs() < 1e-6, "{a} {b}");
    // At the end of the setup the carving comes before it.
    let e = call(json!({ "op": pocket })).unwrap_err();
    assert_eq!(e.code, code::INVALID_JOB);
    assert!(
        e.diagnostics[0].message.contains("comes before the pocket"),
        "{e:?}"
    );
    let e = call(json!({ "op": pocket, "before": "nope" })).unwrap_err();
    assert_eq!(e.code, code::INVALID_PARAMS);
    assert!(e.message.contains("no operation `nope`"), "{e:?}");
    let e = call(json!({ "op": { "id": "carve" }, "before": "carve" })).unwrap_err();
    assert_eq!(e.code, code::INVALID_PARAMS);
    assert!(e.message.contains("has `carve` already"), "{e:?}");
}
