//! The `vcarve` kind (M5.7) through the engine: `job.run` plans it on the drawing's regions,
//! links, posts and verifies it against the setup's `verify_part`, a model of the carved shape
//! built here from the closed form of a V-groove's roof, never from the strategy; a wrong bit
//! angle is a gouge there; a depth limit comes with its located diagnostics; a setup without
//! `verify_part` verifies against the part derived from the drawing, start depth included.

use crate::tests::ctx_with;
use crate::*;
use pathcraft_geom::Vec3;
use pathcraft_mesh::Mesh;
use serde_json::json;

/// The carved rectangle in the drawing (mm): 20 × 8 from (0, 0).
const W: f64 = 20.0;
const H: f64 = 8.0;
/// Where the job places it on the 100 × 60 × 21 mm block.
const AT: (f64, f64) = (30.0, 15.0);

/// A DXF in mm with the rectangle, sharp corners.
fn rect_dxf() -> Vec<u8> {
    let mut t = String::from(
        "0\nSECTION\n2\nHEADER\n9\n$INSUNITS\n70\n4\n0\nENDSEC\n0\nSECTION\n2\nENTITIES\n",
    );
    t += "0\nLWPOLYLINE\n8\n0\n90\n4\n70\n1\n";
    for (x, y) in [(0.0, 0.0), (W, 0.0), (W, H), (0.0, H)] {
        t += &format!("10\n{x}\n20\n{y}\n");
    }
    t += "0\nENDSEC\n0\nEOF\n";
    t.into_bytes()
}

/// The block from the origin to `hi` with the rectangle V-carved into its top by a sharp bit
/// of included angle `angle` (degrees), as binary STL. The carved surface over a rectangle
/// w × h (h the shorter side) is a hipped roof upside down: its depth at a point is the
/// distance to the nearest side over tan(angle / 2), so the ridge runs h / 2 from the short
/// sides, h / 2 / tan(angle / 2) deep, and four planes fall to it from the four sides.
fn carved_block_stl(hi: Vec3, angle: f64) -> Vec<u8> {
    let corner = |i: usize| {
        Vec3::new(
            if i & 1 == 0 { 0.0 } else { hi.x },
            if i & 2 == 0 { 0.0 } else { hi.y },
            if i & 4 == 0 { 0.0 } else { hi.z },
        )
    };
    let mut vertices: Vec<Vec3> = (0..8).map(corner).collect();
    // The rim (8..12), counter-clockwise seen from +Z, and the ridge's ends (12, 13).
    let (x0, y0) = AT;
    let rim = [(x0, y0), (x0 + W, y0), (x0 + W, y0 + H), (x0, y0 + H)];
    vertices.extend(rim.iter().map(|&(x, y)| Vec3::new(x, y, hi.z)));
    let half = H / 2.0;
    let ridge = hi.z - half / pathcraft_geom::m::tan(pathcraft_geom::m::deg_to_rad(angle / 2.0));
    vertices.push(Vec3::new(x0 + half, y0 + half, ridge));
    vertices.push(Vec3::new(x0 + W - half, y0 + half, ridge));
    let mut triangles = vec![
        // Bottom and the four outer sides (as `tests::box_stl`).
        [0, 2, 3],
        [0, 3, 1],
        [0, 1, 5],
        [0, 5, 4],
        [2, 6, 7],
        [2, 7, 3],
        [0, 4, 6],
        [0, 6, 2],
        [1, 3, 7],
        [1, 7, 5],
        // The roof: the long sides' planes and the short sides' triangles, facing up.
        [8, 9, 13],
        [8, 13, 12],
        [9, 10, 13],
        [10, 11, 12],
        [10, 12, 13],
        [11, 8, 12],
    ];
    // The top: the ring between the outer edge (4, 5, 7, 6) and the rim.
    let outer: [u32; 4] = [4, 5, 7, 6];
    for k in 0..4u32 {
        let (a, b) = (outer[k as usize], outer[((k + 1) % 4) as usize]);
        let (pa, pb) = (8 + k, 8 + (k + 1) % 4);
        triangles.push([a, b, pb]);
        triangles.push([a, pb, pa]);
    }
    pathcraft_mesh::stl::write_binary(&Mesh::new(vertices, triangles).unwrap())
}

/// The block job with a V-bit of included angle `bit` (12.7 mm, sharp) carving the rectangle,
/// verified against the block carved at `model` degrees when that is given; `edit` changes the
/// operation.
fn job(bit: f64, model: Option<f64>, edit: impl Fn(&mut Value)) -> (Value, Vec<u8>) {
    let dxf = rect_dxf();
    let stl = carved_block_stl(Vec3::new(100.0, 60.0, 21.0), model.unwrap_or(bit));
    let (dh, sh) = (sha256::hex(&dxf), sha256::hex(&stl));
    let j = commands::job::example_job_with(|v| {
        v["tools"].as_array_mut().unwrap().push(json!({
            "id": "vbit",
            "tool": {
                "number": 2, "name": "V-bit", "cutter": { "kind": "vbit", "d": 12.7, "angle": bit, "tip_d": 0 },
                "flute_length": 12, "shank_d": 6.35, "stickout": 30, "gauge_length": 70,
                "flutes": 2, "center_cutting": true
            }
        }));
        v["parts"] = json!([
            { "id": "sign", "source": { "path": "sign.dxf", "sha256": dh, "format": "dxf" },
              "transform": [[1,0,0,AT.0],[0,1,0,AT.1],[0,0,1,21]] },
            { "id": "carved", "source": { "path": "carved.stl", "sha256": sh, "format": "stl" } }
        ]);
        let mut op = json!({ "id": "carve", "tool": "vbit", "kind": { "vcarve": {} },
            "geometry": { "part": "sign" },
            "feeds": { "rpm": 18000, "cut": 600, "plunge": 300 } });
        edit(&mut op);
        v["setups"][0]["operations"] = json!([op]);
        if model.is_some() {
            v["setups"][0]["verify_part"] = json!("carved");
        }
    });
    (j, stl)
}

fn files(job: &Value, stl: &[u8]) -> Vec<(&'static str, Vec<u8>)> {
    vec![
        ("j/sign.dxf", rect_dxf()),
        ("j/carved.stl", stl.to_vec()),
        ("j/job.json", serde_json::to_vec_pretty(job).unwrap()),
    ]
}

fn run(job: &(Value, Vec<u8>)) -> Result<Value, CommandError> {
    let mut ctx = ctx_with(&files(&job.0, &job.1));
    Registry::new().invoke(&mut ctx, "job.run", json!({ "path": "j/job.json" }))
}

/// The Z words of a program's feed and rapid moves.
fn z_words(text: &str) -> Vec<f64> {
    text.split_whitespace()
        .filter_map(|w| w.strip_prefix('Z'))
        .filter_map(|z| z.parse().ok())
        .collect()
}

/// Every program must pass the verifier: the carved rectangle verifies against the analytic
/// V-groove (the hipped roof) with no gouge and nothing left, for a 90° and a 60° bit; the tip
/// runs along the ridge at half the width over tan(angle / 2), less the wall margin.
#[test]
fn a_carved_rectangle_verifies_against_the_analytic_v_groove() {
    for (bit, ridge) in [(90.0, 4.0), (60.0, 4.0 * 3f64.sqrt())] {
        let v = run(&job(bit, Some(bit), |_| {}))
            .unwrap_or_else(|e| panic!("{bit}°: {e}\n{:#?}", e.diagnostics));
        let r = &v["value"]["report"];
        assert_eq!(r["pass"], json!(true), "{r:#}");
        assert_eq!(r["metrics"]["max_gouge_mm"], json!(0.0), "{r:#}");
        assert_eq!(r["metrics"]["coverage_pct"], json!(100.0), "{r:#}");
        let diags = v["diagnostics"].as_array().unwrap();
        assert!(
            diags
                .iter()
                .all(|d| d["severity"] != json!("warning") && d["severity"] != json!("error")),
            "{diags:#?}"
        );
        assert!(
            diags.iter().any(|d| d["code"] == json!("verify_part")
                && d["message"].as_str().unwrap().contains("`carved`")),
            "{diags:#?}"
        );
        // The deepest Z word is the ridge: the WCS is on the stock top.
        let text = v["value"]["files"][0]["text"].as_str().unwrap();
        let deepest = z_words(text).into_iter().fold(0.0, f64::min);
        let t = pathcraft_geom::m::tan(pathcraft_geom::m::deg_to_rad(bit / 2.0));
        let margin = pathcraft_strategy::vcarve::margin(t);
        assert!(
            (deepest + ridge - margin / t).abs() <= 0.0006,
            "{bit}°: the deepest Z word is {deepest}, the ridge {}",
            -(ridge - margin / t)
        );
        // The V-bit is called, and the program is the same every time.
        assert!(text.contains("T2"), "{text}");
        let again = run(&job(bit, Some(bit), |_| {})).unwrap();
        assert_eq!(again["value"]["files"], v["value"]["files"]);
    }
}

/// The oracle judges the walls: the rectangle carved with a 60° bit is nearly twice as deep as
/// the model of a 90° carving, a gouge that blocks the run, and no file is written.
#[test]
fn a_wrong_bit_angle_is_a_gouge() {
    let e = run(&job(60.0, Some(90.0), |_| {})).unwrap_err();
    assert_eq!(e.code, "verification_failed", "{e}");
    assert!(
        e.diagnostics.iter().any(|d| d.code == "gouge"),
        "{:#?}",
        e.diagnostics
    );
    // The other way round the 90° bit stays above the 60° model's walls: nothing is gouged, so
    // the run passes (what a blunter bit cannot reach of a model is not leftover to the oracle:
    // its achievable surface, oracle.md §2).
    let v = run(&job(90.0, Some(60.0), |_| {})).unwrap();
    let r = &v["value"]["report"];
    assert_eq!(r["pass"], json!(true));
    assert_eq!(r["metrics"]["max_gouge_mm"], json!(0.0), "{r:#}");
}

/// A depth limit is never silent: with `heights.bottom` above the ridge the tool follows the
/// centre line at the bottom, the plan says which limit held (`depth_limited`) and where the
/// walls stay uncut (`unreachable`), both located at the operation's geometry, and the oracle
/// reports the material left against the model of the full carving.
#[test]
fn a_depth_limit_comes_with_located_diagnostics() {
    let limited = job(90.0, Some(90.0), |op| {
        op["heights"] = json!({ "bottom": -2.5 })
    });
    let v = run(&limited).unwrap_or_else(|e| panic!("{e}\n{:#?}", e.diagnostics));
    assert_eq!(v["value"]["report"]["pass"], json!(true));
    let text = v["value"]["files"][0]["text"].as_str().unwrap();
    assert_eq!(z_words(text).into_iter().fold(0.0, f64::min), -2.5);
    let diags = v["diagnostics"].as_array().unwrap();
    let found = |code: &str, severity: &str| -> &Value {
        diags
            .iter()
            .find(|d| d["code"] == json!(code) && d["severity"] == json!(severity))
            .unwrap_or_else(|| panic!("no {severity} {code} in {diags:#?}"))
    };
    let info = found("depth_limited", "info");
    assert!(
        info["message"]
            .as_str()
            .unwrap()
            .contains("limited to 2.500 mm by the operation's maximum depth (`heights.bottom`)"),
        "{info}"
    );
    let warning = found("unreachable", "warning");
    assert!(
        warning["message"]
            .as_str()
            .unwrap()
            .contains("a strip up to 1.498 mm wide is left uncut along them"),
        "{warning}"
    );
    for d in [info, warning] {
        assert_eq!(
            d["location"]["pointer"],
            json!("/setups/0/operations/0/geometry"),
            "{d}"
        );
    }
    found("unexpected_leftover", "warning");
    assert!(explain::explain("depth_limited").is_some());

    // In passes: the same walls, the Z words on the levels on the way down.
    let passes = job(90.0, Some(90.0), |op| {
        op["heights"] = json!({ "step_down": 1.5 })
    });
    let v = run(&passes).unwrap_or_else(|e| panic!("{e}\n{:#?}", e.diagnostics));
    let r = &v["value"]["report"];
    assert_eq!(r["pass"], json!(true), "{r:#}");
    assert_eq!(r["metrics"]["max_gouge_mm"], json!(0.0), "{r:#}");
    assert_eq!(r["metrics"]["coverage_pct"], json!(100.0), "{r:#}");
    let zs = z_words(v["value"]["files"][0]["text"].as_str().unwrap());
    // Three levels down to 3.998: 1.333, 2.665 and the ridge.
    for level in [-1.333, -2.665, -3.998] {
        assert!(zs.iter().any(|z| (z - level).abs() < 0.0006), "{level}");
    }
}

/// A bit with a tip flat through the oracle: it stays above the sharp model's ridge by the
/// flat's depth (no gouge), every corner it cannot enter is reported by the plan, and a
/// `heights.top` below the stock top is refused before anything is planned.
#[test]
fn a_tip_flat_and_a_lowered_top_through_the_engine() {
    let (mut j, stl) = job(90.0, Some(90.0), |_| {});
    j["tools"][1]["tool"]["cutter"]["tip_d"] = json!(0.4);
    let v = run(&(j, stl)).unwrap_or_else(|e| panic!("{e}\n{:#?}", e.diagnostics));
    let r = &v["value"]["report"];
    assert_eq!(r["pass"], json!(true), "{r:#}");
    assert_eq!(r["metrics"]["max_gouge_mm"], json!(0.0), "{r:#}");
    let text = v["value"]["files"][0]["text"].as_str().unwrap();
    // (4 − 0.2 − 0.002) / tan 45°.
    assert_eq!(z_words(text).into_iter().fold(0.0, f64::min), -3.798);
    assert!(
        v["diagnostics"].as_array().unwrap().iter().any(|d| {
            d["code"] == json!("unreachable")
                && d["message"]
                    .as_str()
                    .unwrap()
                    .contains("narrower than the bit's tip flat (0.4 mm)")
        }),
        "{v:#}"
    );

    let e = run(&job(90.0, Some(90.0), |op| {
        op["heights"] = json!({ "top": -5 })
    }))
    .unwrap_err();
    assert_eq!(e.code, code::UNSUPPORTED, "{e}");
    assert_eq!(
        e.location,
        Some(Location::File {
            path: "j/job.json".into(),
            pointer: Some("/setups/0/operations/0/heights/top".into()),
            line: None,
            column: None,
        })
    );
}

/// Without `verify_part` the run verifies against the part derived from the drawing and the
/// operations (`pathcraft-reference`), which carves the V-groove with its sloped walls: from
/// the stock top and with a start depth, which sinks the whole groove, ridge and walls, that
/// far. The deepest Z word is the ridge, `start_depth` deeper than from the top.
#[test]
fn without_verify_part_a_carving_verifies_against_the_derived_part() {
    let t = pathcraft_geom::m::tan(pathcraft_geom::m::deg_to_rad(45.0));
    let margin = pathcraft_strategy::vcarve::margin(t);
    for start in [0.0, 1.0] {
        let j = job(90.0, None, |op| {
            op["kind"]["vcarve"]["start_depth"] = json!(start)
        });
        let v = run(&j).unwrap_or_else(|e| panic!("start {start}: {e}\n{:#?}", e.diagnostics));
        let r = &v["value"]["report"];
        assert_eq!(r["pass"], json!(true), "start {start}: {r:#}");
        assert_eq!(
            r["metrics"]["max_gouge_mm"],
            json!(0.0),
            "start {start}: {r:#}"
        );
        let diags = v["diagnostics"].as_array().unwrap();
        assert!(
            diags.iter().any(|d| d["code"] == json!("verify_part")
                && d["message"]
                    .as_str()
                    .unwrap()
                    .contains("part derived from the drawing")),
            "start {start}: {diags:#?}"
        );
        assert!(
            diags.iter().all(|d| d["severity"] != json!("error")),
            "start {start}: {diags:#?}"
        );
        let text = v["value"]["files"][0]["text"].as_str().unwrap();
        let deepest = z_words(text).into_iter().fold(0.0, f64::min);
        let ridge = start + H / 2.0 / t - margin / t;
        assert!(
            (deepest + ridge).abs() <= 0.0006,
            "start {start}: the deepest Z word is {deepest}, the ridge {}",
            -ridge
        );
    }
    // The derived part models a sharp V-bit only: with a tip flat the run asks for
    // `verify_part` and writes nothing.
    let mut j = job(90.0, None, |_| {});
    for t in j.0["tools"].as_array_mut().unwrap() {
        if t["id"] == json!("vbit") {
            t["tool"]["cutter"]["tip_d"] = json!(0.5);
        }
    }
    let e = run(&j).unwrap_err();
    assert_eq!(e.code, code::UNSUPPORTED, "{e}");
    assert!(e.message.contains("verify_part"), "{}", e.message);
}

/// An end mill, a chamfer mill or an engraver given to `vcarve` is refused by the job's
/// validation at the operation's tool.
#[test]
fn vcarve_with_another_cutter_is_unsupported_at_its_tool() {
    let e = run(&job(90.0, Some(90.0), |op| op["tool"] = json!("flat6"))).unwrap_err();
    assert_eq!(e.code, "invalid_job", "{e}");
    let d = e
        .diagnostics
        .iter()
        .find(|d| d.code == "unsupported")
        .unwrap_or_else(|| panic!("{:?}", e.diagnostics));
    assert_eq!(
        d.message,
        "operation `carve` (vcarve) does not cut with flat end mills, and tool `flat6` is one \
         (cutter kind `flat`); vcarve cuts with V-bits"
    );
    assert_eq!(
        d.location,
        Some(Location::File {
            path: "j/job.json".into(),
            pointer: Some("/setups/0/operations/0/tool".into()),
            line: None,
            column: None,
        })
    );
}

/// Runs the corpus job `32-vcarve-flat-drawing` (M5.8: a star and an arrow carved with a flat
/// bottom: a clearing pocket, a `rest` pocket for the corners, the V-bit) after `edit`, its
/// files in memory.
fn run_flat_drawing(edit: impl Fn(&mut Value)) -> Result<Value, CommandError> {
    let dir = crate::corpus_tests::root().join("corpus/32-vcarve-flat-drawing");
    let read = |f: &str| std::fs::read(dir.join(f)).unwrap();
    let mut job: Value = serde_json::from_slice(&read("job.json")).unwrap();
    edit(&mut job);
    let mut ctx = ctx_with(&[
        ("j/part.dxf", read("part.dxf")),
        ("j/part.stl", read("part.stl")),
        ("j/job.json", serde_json::to_vec_pretty(&job).unwrap()),
    ]);
    Registry::new().invoke(&mut ctx, "job.run", json!({ "path": "j/job.json" }))
}

/// The warnings of the flat-bottom carving (operation 2) for floor material no tool reached:
/// each piece's area (mm²) and place.
fn floor_warnings(v: &Value) -> Vec<(f64, (f64, f64))> {
    v["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|d| d["location"]["pointer"] == json!("/setups/0/operations/2/geometry"))
        .map(|d| {
            assert_eq!(d["severity"], json!("warning"), "{d:#}");
            assert_eq!(d["code"], json!("unreachable"), "{d:#}");
            let m = d["message"].as_str().unwrap();
            assert!(m.contains("flat floor"), "{m}");
            let area: f64 = m
                .strip_prefix("about ")
                .and_then(|s| s.split(' ').next())
                .and_then(|s| s.parse().ok())
                .unwrap();
            let xy: Vec<f64> = m
                .rsplit("near ")
                .next()
                .unwrap()
                .trim_matches(|c| c == '(' || c == ')')
                .split(", ")
                .map(|s| s.parse().unwrap())
                .collect();
            (area, (xy[0], xy[1]))
        })
        .collect()
}

/// The drawing's sharp corners (mm, in the workpiece frame): the star's four points, the
/// arrow's tip and barbs, and the two corners at the end of its shaft.
const SHARP_CORNERS: [(f64, f64); 9] = [
    (16.0, 31.0),
    (3.0, 18.0),
    (16.0, 5.0),
    (29.0, 18.0),
    (66.0, 18.0),
    (50.0, 8.0),
    (50.0, 28.0),
    (32.0, 14.0),
    (32.0, 22.0),
];

/// Which of [`SHARP_CORNERS`] each warning lies in front of: the nearest one.
fn corners_of(warnings: &[(f64, (f64, f64))]) -> Vec<usize> {
    let mut out: Vec<usize> = warnings
        .iter()
        .map(|&(_, (x, y))| {
            let d = |k: usize| {
                let (dx, dy) = (SHARP_CORNERS[k].0 - x, SHARP_CORNERS[k].1 - y);
                (dx * dx + dy * dy).sqrt()
            };
            let k = (0..SHARP_CORNERS.len())
                .min_by(|&a, &b| d(a).total_cmp(&d(b)))
                .unwrap();
            assert!(d(k) < 9.0, "({x}, {y}) is {} from the nearest corner", d(k));
            k
        })
        .collect();
    out.sort_unstable();
    out
}

/// M5.8's exit criterion on the sharp-cornered drawing with a flat bottom: the three
/// operations verify against the analytic model (no gouge, nothing left beyond what the tools
/// can reach, the walls and the floor within the oracle's tolerances). What the 1 mm end mill
/// leaves in the floor's corners, the acute ones too, the bit carves with its tip on the
/// floor (`strategy::vcarve::flat`, "The floor's corners"): no place is left that no tool
/// reached, so the carving warns of none.
#[test]
fn a_flat_carving_verifies_and_carves_the_floors_corners() {
    let v = run_flat_drawing(|_| {}).unwrap_or_else(|e| panic!("{e}\n{:#?}", e.diagnostics));
    let r = &v["value"]["report"];
    assert_eq!(r["pass"], json!(true), "{r:#}");
    assert_eq!(r["metrics"]["max_gouge_mm"], json!(0.0), "{r:#}");
    assert_eq!(r["metrics"]["max_leftover_mm"], json!(0.0), "{r:#}");
    assert_eq!(r["metrics"]["coverage_pct"], json!(100.0), "{r:#}");
    let w = floor_warnings(&v);
    assert_eq!(w, vec![], "{w:?}");
}

/// Passes (the engrave review of #334): every operation of the flat carving in several levels,
/// through `job.run`, verifies as the single-level one does. The oracle sweeps each rapid as the
/// tool's body: a later pass's descent and lift beside the groove, and the end mills' levels,
/// must clear the material that stands.
#[test]
fn a_flat_carving_in_several_passes_verifies() {
    // The bit carves the floor's corners only as far in as a step of it reaches (step · tan 45°):
    // at 0.3 mm the star's points, where the 1 mm tool leaves more, stay, a warning of the
    // carving and the oracle's leftover.
    for (pockets, bit, left) in [
        (0.5, 0.5, vec![]),
        (0.4, 0.7, vec![]),
        (1.0, 0.3, vec![0, 1, 2, 3]),
    ] {
        let v = run_flat_drawing(|job| {
            for (o, step) in [(0, pockets), (1, pockets), (2, bit)] {
                job["setups"][0]["operations"][o]["heights"]["step_down"] = json!(step);
            }
        })
        .unwrap_or_else(|e| panic!("{pockets} {bit}: {e}\n{:#?}", e.diagnostics));
        let r = &v["value"]["report"];
        assert_eq!(r["pass"], json!(true), "{pockets} {bit}: {r:#}");
        assert_eq!(r["metrics"]["max_gouge_mm"], json!(0.0), "{r:#}");
        let w = floor_warnings(&v);
        assert_eq!(corners_of(&w), left, "{pockets} {bit}: {w:?}");
        // The oracle judges the final stock at the finishing allowance (D82): the material the
        // carving warns of is leftover there, at the same places, and none elsewhere.
        let leftover: Vec<(f64, (f64, f64))> = r["findings"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|f| f["code"] == json!("unexpected_leftover"))
            .map(|f| {
                let at = f["at"].as_array().unwrap();
                (
                    f["value"].as_f64().unwrap(),
                    (at[0].as_f64().unwrap(), at[1].as_f64().unwrap()),
                )
            })
            .collect();
        assert_eq!(corners_of(&leftover), left, "{pockets} {bit}: {r:#}");
        if left.is_empty() {
            assert_eq!(r["metrics"]["max_leftover_mm"], json!(0.0), "{r:#}");
            assert_eq!(r["metrics"]["coverage_pct"], json!(100.0), "{r:#}");
        }
    }
}

/// The exit criterion's test: without the corner cleanup's end mill the warnings appear. The
/// clearing end mill alone leaves every corner of the floor; the bit carves the square ones
/// (the 3 mm tool leaves 1.5·(1 − sin 45°) ≈ 0.44 mm there, within `flat::CORNER`), not the
/// acute ones it leaves more than that in: the carving names those seven places (the star's
/// points, the arrow's tip and barbs), and the program still verifies (the walls do not depend
/// on the floor).
#[test]
fn a_flat_carving_without_its_corner_cleanup_warns_where() {
    let v = run_flat_drawing(|j| j["setups"][0]["operations"][1]["enabled"] = json!(false))
        .unwrap_or_else(|e| panic!("{e}\n{:#?}", e.diagnostics));
    assert_eq!(v["value"]["report"]["pass"], json!(true));
    assert_eq!(v["value"]["report"]["metrics"]["max_gouge_mm"], json!(0.0));
    let without = floor_warnings(&v);
    assert_eq!(
        corners_of(&without),
        vec![0, 1, 2, 3, 4, 5, 6],
        "{without:?}"
    );
    assert!(without.iter().all(|&(a, _)| a > 0.1), "{without:?}");
}

/// A flat-bottom carving alone clears no floor: the whole floor of each region is a warning
/// that says which operation is missing, and the floor's height is required.
#[test]
fn a_flat_carving_without_its_pockets_says_what_is_missing() {
    let v = run_flat_drawing(|j| {
        for k in [0, 1] {
            j["setups"][0]["operations"][k]["enabled"] = json!(false);
        }
    })
    .unwrap_or_else(|e| panic!("{e}\n{:#?}", e.diagnostics));
    let w = floor_warnings(&v);
    assert_eq!(w.len(), 2, "{w:?}");
    assert!(w.iter().all(|&(a, _)| a > 30.0), "{w:?}");
    let diags = v["diagnostics"].as_array().unwrap();
    assert!(
        diags
            .iter()
            .filter(|d| d["code"] == json!("unreachable"))
            .all(|d| d["message"].as_str().unwrap().contains("add the pocket")),
        "{diags:#?}"
    );
    let e = run_flat_drawing(|j| {
        j["setups"][0]["operations"][2]["heights"]
            .as_object_mut()
            .unwrap()
            .remove("bottom");
    })
    .unwrap_err();
    assert!(
        e.diagnostics
            .iter()
            .any(|d| format!("{d:?}").contains("heights/bottom")),
        "{e}\n{:#?}",
        e.diagnostics
    );
}
